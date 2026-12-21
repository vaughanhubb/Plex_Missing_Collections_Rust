//! Compares the Plex library with TMDb.

use std::collections::{BTreeMap, BTreeSet};

use futures_util::future::try_join;
use futures_util::stream::{self, StreamExt};
use jiff::civil::Date;
use serde::Serialize;

use crate::http::ApiError;
use crate::models::{
    CollectionRef, CollectionResult, LibraryItem, Movie, Season, ShowResult, TmdbCollection,
    TmdbSeason,
};
use crate::plex::PlexClient;
use crate::tmdb::TmdbClient;

#[cfg(test)]
pub(crate) mod tests;

const SHOW_CHECKS: usize = 4;
/// The limit for films, and then for collections.
const FILM_CHECKS: usize = 6;

/// The page displays these texts, with the HTTP status after a failure if there is one.
const NO_MATCH: &str = "No TMDb match found";
const NO_SEASONS: &str = "TMDb has no released seasons for this show";
const PLEX_FAILED: &str = "Plex did not return the episodes of this show";
const TMDB_FAILED: &str = "TMDb did not return the data for this title";

/// Progress of a scan, in the order that the page receives it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ScanEvent {
    Total {
        shows: usize,
        movies: usize,
    },
    Show {
        result: ShowResult,
        #[serde(skip)]
        posters: Vec<PosterSource>,
    },
    Movie {
        title: String,
        error: Option<String>,
    },
    CollectionsFound {
        count: usize,
    },
    Collection {
        result: CollectionResult,
        #[serde(skip)]
        posters: Vec<PosterSource>,
    },
}

/// Where a poster comes from. A result lists its sources in the order to try them.
#[derive(Debug, Clone, PartialEq)]
pub enum PosterSource {
    Plex(String),
    Tmdb(String),
}

/// A failure that stops the scan.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("Plex failed: {0}")]
    Plex(#[source] ApiError),
    #[error("TMDb failed: {0}")]
    Tmdb(#[source] ApiError),
}

/// Checks every show, then every film collection. To cancel the scan, drop the future.
pub async fn scan(
    plex: &PlexClient,
    tmdb: &TmdbClient,
    today: Date,
    mut emit: impl FnMut(ScanEvent),
) -> Result<(), ScanError> {
    let (shows, movies) = try_join(plex.shows(), plex.movies())
        .await
        .map_err(ScanError::Plex)?;
    emit(ScanEvent::Total {
        shows: shows.len(),
        movies: movies.len(),
    });

    // No tasks are spawned, so that dropping this future also drops every request.
    // Each list of futures is collected first: a lazy `map` inside the stream makes this future not `Send`.
    let checks: Vec<_> = shows
        .iter()
        .map(|show| check_show(plex, tmdb, show, today))
        .collect();
    let mut checks = stream::iter(checks).buffer_unordered(SHOW_CHECKS);
    while let Some(event) = checks.next().await {
        emit(event?);
    }

    let lookups: Vec<_> = movies
        .iter()
        .enumerate()
        .map(|(position, movie)| async move { (position, movie, look_up_movie(tmdb, movie).await) })
        .collect();
    let mut lookups = stream::iter(lookups).buffer_unordered(FILM_CHECKS);
    let mut groups = BTreeMap::<u64, Group>::new();
    // The TMDb IDs of all films on Plex, so that a film with a failed lookup is not reported as missing.
    let mut owned = BTreeSet::new();
    while let Some((position, movie, (tmdb_id, found))) = lookups.next().await {
        owned.extend(tmdb_id);
        let error = match found {
            Ok(collection) => {
                if let Some(collection) = collection {
                    let group = groups
                        .entry(collection.id)
                        .or_insert_with(|| Group::new(collection));
                    group.add(position, movie);
                }
                tmdb_id.is_none().then(|| NO_MATCH.to_owned())
            }
            Err(error) => Some(item_error(error, ScanError::Tmdb, TMDB_FAILED)?),
        };
        emit(ScanEvent::Movie {
            title: movie.title.clone(),
            error,
        });
    }
    emit(ScanEvent::CollectionsFound {
        count: groups.len(),
    });

    let checks: Vec<_> = groups
        .into_values()
        .map(|group| check_collection(tmdb, group, &owned, today))
        .collect();
    let mut checks = stream::iter(checks).buffer_unordered(FILM_CHECKS);
    while let Some(event) = checks.next().await {
        emit(event?);
    }
    Ok(())
}

/// The films on Plex that belong to one collection.
struct Group {
    collection: CollectionRef,
    /// The library position and the thumb of the first film that has a thumb.
    thumb: Option<(usize, String)>,
}

impl Group {
    fn new(collection: CollectionRef) -> Self {
        Self {
            collection,
            thumb: None,
        }
    }

    /// Lookups finish in any order, so `position` decides which thumb is first.
    fn add(&mut self, position: usize, movie: &LibraryItem) {
        if let Some(thumb) = &movie.thumb
            && self
                .thumb
                .as_ref()
                .is_none_or(|(first, _)| position < *first)
        {
            self.thumb = Some((position, thumb.clone()));
        }
    }
}

/// An invalid credential stops the scan. Any other failure belongs to one title only.
fn item_error(
    error: ApiError,
    stop: fn(ApiError) -> ScanError,
    message: &str,
) -> Result<String, ScanError> {
    match error {
        ApiError::Unauthorized => Err(stop(error)),
        ApiError::Status(status) => Ok(format!("{message} (status {status})")),
        _ => Ok(message.to_owned()),
    }
}

async fn check_show(
    plex: &PlexClient,
    tmdb: &TmdbClient,
    show: &LibraryItem,
    today: Date,
) -> Result<ScanEvent, ScanError> {
    let event = |result| {
        let posters = show.thumb.iter().cloned().map(PosterSource::Plex).collect();
        Ok(ScanEvent::Show { result, posters })
    };
    let failed = |tmdb_id, message: &str| event(ShowResult::failed(show, tmdb_id, message));

    let owned = match plex.owned_episodes(show.id).await {
        Ok(owned) => owned,
        Err(error) => {
            let message = item_error(error, ScanError::Plex, PLEX_FAILED)?;
            return failed(show.tmdb_id, &message);
        }
    };
    let found = match show.tmdb_id {
        Some(id) => Ok(Some(id)),
        None => tmdb.search_show(&show.title, show.year).await,
    };
    let tmdb_id = match found {
        Ok(Some(id)) => id,
        Ok(None) => return failed(None, NO_MATCH),
        Err(error) => return failed(None, &item_error(error, ScanError::Tmdb, TMDB_FAILED)?),
    };
    // Season 0 holds the specials.
    let numbers = owned
        .keys()
        .copied()
        .filter(|&number| number != 0)
        .collect();
    let listed = match tmdb.seasons(tmdb_id, &numbers).await {
        Ok(listed) => listed,
        Err(error) => {
            let message = item_error(error, ScanError::Tmdb, TMDB_FAILED)?;
            return failed(Some(tmdb_id), &message);
        }
    };

    let seasons = compare_seasons(&owned, listed, today);
    if seasons.is_empty() {
        return failed(Some(tmdb_id), NO_SEASONS);
    }
    event(ShowResult::checked(show, tmdb_id, seasons))
}

/// `owned` maps each season on Plex to its episode numbers.
fn compare_seasons(
    owned: &BTreeMap<u32, BTreeSet<u32>>,
    listed: Vec<TmdbSeason>,
    today: Date,
) -> Vec<Season> {
    let released = |date: Option<Date>| date.is_some_and(|date| date <= today);
    // A season that only Plex has stays complete. TMDb replaces each season that it also has.
    let mut seasons: BTreeMap<u32, Season> = owned
        .iter()
        .map(|(&number, episodes)| {
            let name = format!("Season {number}");
            let count = episodes.len();
            (number, Season::new(number, name, count, count, Vec::new()))
        })
        .collect();
    for season in listed {
        let number = season.number;
        let compared = match owned.get(&number) {
            Some(numbers) => {
                let mut missing = season.episodes;
                missing.retain(|episode| released(episode.air_date));
                let aired_count = missing.len();
                missing.retain(|episode| !numbers.contains(&episode.number));
                Season::new(number, season.name, numbers.len(), aired_count, missing)
            }
            None if released(season.air_date) && season.episode_count > 0 => {
                let count = season.episode_count as usize;
                Season::new(number, season.name, 0, count, Vec::new())
            }
            None => continue,
        };
        seasons.insert(number, compared);
    }
    seasons.remove(&0);
    seasons.into_values().collect()
}

/// Returns the TMDb ID of the film, or `None` if TMDb has no match, and its collection. The ID is
/// also returned if only the request for the collection fails.
async fn look_up_movie(
    tmdb: &TmdbClient,
    movie: &LibraryItem,
) -> (Option<u64>, Result<Option<CollectionRef>, ApiError>) {
    let found = match movie.tmdb_id {
        Some(id) => Ok(Some(id)),
        None => tmdb.search_movie(&movie.title, movie.year).await,
    };
    match found {
        Ok(Some(id)) => (Some(id), tmdb.collection_of(id).await),
        Ok(None) => (None, Ok(None)),
        Err(error) => (None, Err(error)),
    }
}

async fn check_collection(
    tmdb: &TmdbClient,
    group: Group,
    owned: &BTreeSet<u64>,
    today: Date,
) -> Result<ScanEvent, ScanError> {
    let mut posters = Vec::new();
    let result = match tmdb.collection(group.collection.id).await {
        Ok(found) => {
            posters.extend(found.poster_path.clone().map(PosterSource::Tmdb));
            compare_collection(group.collection, found, owned, today)
        }
        Err(error) => {
            let message = item_error(error, ScanError::Tmdb, TMDB_FAILED)?;
            CollectionResult::failed(group.collection, &message)
        }
    };
    posters.extend(group.thumb.map(|(_, thumb)| PosterSource::Plex(thumb)));
    Ok(ScanEvent::Collection { result, posters })
}

fn compare_collection(
    collection: CollectionRef,
    mut found: TmdbCollection,
    owned: &BTreeSet<u64>,
    today: Date,
) -> CollectionResult {
    // The sort is stable, so films with the same date keep the order of the response.
    found
        .movies
        .sort_by_key(|movie| (movie.release_date.is_none(), movie.release_date));
    let movies = found
        .movies
        .into_iter()
        .map(|movie| {
            let is_owned = owned.contains(&movie.id);
            Movie::new(movie, is_owned, today)
        })
        .collect();
    let title = if found.name.is_empty() {
        collection.name
    } else {
        found.name
    };
    CollectionResult::checked(collection.id, title, found.overview, movies)
}
