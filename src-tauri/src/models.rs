//! Types that the clients return, and the results that the page displays.

use jiff::civil::Date;
use serde::Serialize;

// Values from Plex and TMDb ---------------------------------------------

/// A show or a film in the Plex library.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryItem {
    pub id: u64,
    pub title: String,
    pub year: Option<i16>,
    pub summary: String,
    pub tmdb_id: Option<u64>,
    pub thumb: Option<String>,
}

/// A season as TMDb describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbSeason {
    pub number: u32,
    pub name: String,
    pub air_date: Option<Date>,
    pub episode_count: u32,
    /// Empty unless the caller asked for the episodes of this season.
    pub episodes: Vec<Episode>,
}

/// The collection that a film belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionRef {
    pub id: u64,
    pub name: String,
}

/// A collection as TMDb describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbCollection {
    pub name: String,
    pub overview: String,
    pub poster_path: Option<String>,
    pub movies: Vec<TmdbMovie>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TmdbMovie {
    pub id: u64,
    pub title: String,
    pub release_date: Option<Date>,
}

// Results ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub number: u32,
    pub title: String,
    pub air_date: Option<Date>,
}

/// The status of a show, a season or a collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Missing,
    Partial,
    Complete,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Season {
    pub number: u32,
    pub name: String,
    pub status: Status,
    /// The aired episodes that are on Plex, so that it is never more than `aired_count`.
    pub owned_count: usize,
    pub aired_count: usize,
    pub missing_episodes: Vec<Episode>,
}

impl Season {
    /// `on_plex` is the number of episodes on Plex. It can include episodes that TMDb does not list or
    /// that have not aired.
    pub fn new(
        number: u32,
        name: String,
        on_plex: usize,
        aired_count: usize,
        missing_episodes: Vec<Episode>,
    ) -> Self {
        let owned_count = if on_plex == 0 {
            0
        } else {
            aired_count.saturating_sub(missing_episodes.len())
        };
        let status = if on_plex == 0 {
            Status::Missing
        } else if missing_episodes.is_empty() {
            Status::Complete
        } else {
            Status::Partial
        };
        Self {
            number,
            name,
            status,
            owned_count,
            aired_count,
            missing_episodes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowResult {
    pub id: u64,
    pub tmdb_id: Option<u64>,
    pub title: String,
    pub year: Option<i16>,
    pub summary: String,
    pub status: Status,
    pub description: String,
    pub missing_season_count: usize,
    pub missing_episode_count: usize,
    pub seasons: Vec<Season>,
}

impl ShowResult {
    pub fn checked(show: &LibraryItem, tmdb_id: u64, seasons: Vec<Season>) -> Self {
        let missing: Vec<_> = with_status(&seasons, Status::Missing).collect();
        let partial: Vec<_> = with_status(&seasons, Status::Partial).collect();
        let missing_season_count = missing.len();
        let missing_episode_count = partial.iter().map(|s| s.missing_episodes.len()).sum();

        let mut parts = Vec::new();
        if !missing.is_empty() {
            let names = join(&missing, |s| format!("Season {}", s.number));
            parts.push(format!("Missing {names}"));
        }
        if !partial.is_empty() {
            let counts = join(&partial, |s| {
                format!("S{}: {}", s.number, s.missing_episodes.len())
            });
            parts.push(format!(
                "{missing_episode_count} missing episode(s) ({counts})"
            ));
        }
        let (status, description) = if parts.is_empty() {
            (Status::Complete, "Complete".to_owned())
        } else if missing.is_empty() {
            (Status::Partial, parts.join(" | "))
        } else {
            (Status::Missing, parts.join(" | "))
        };
        Self {
            missing_season_count,
            missing_episode_count,
            seasons,
            ..Self::empty(show, Some(tmdb_id), status, description)
        }
    }

    /// `message` goes to the page, so it must be a fixed text.
    pub fn failed(show: &LibraryItem, tmdb_id: Option<u64>, message: &str) -> Self {
        Self::empty(show, tmdb_id, Status::Error, message.to_owned())
    }

    fn empty(
        show: &LibraryItem,
        tmdb_id: Option<u64>,
        status: Status,
        description: String,
    ) -> Self {
        Self {
            id: show.id,
            tmdb_id,
            title: show.title.clone(),
            year: show.year,
            summary: show.summary.clone(),
            status,
            description,
            missing_season_count: 0,
            missing_episode_count: 0,
            seasons: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MovieStatus {
    Complete,
    Missing,
    Upcoming,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Movie {
    pub id: u64,
    pub title: String,
    pub release_date: Option<Date>,
    pub status: MovieStatus,
}

impl Movie {
    pub fn new(movie: TmdbMovie, owned: bool, today: Date) -> Self {
        let status = if owned {
            MovieStatus::Complete
        } else if movie.release_date.is_some_and(|date| date <= today) {
            MovieStatus::Missing
        } else {
            MovieStatus::Upcoming
        };
        Self {
            id: movie.id,
            title: movie.title,
            release_date: movie.release_date,
            status,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionResult {
    /// The TMDb ID of the collection.
    pub id: u64,
    pub title: String,
    pub overview: String,
    pub status: Status,
    pub description: String,
    pub owned_count: usize,
    /// Released films, and owned films whatever their date is.
    pub released_count: usize,
    pub missing_count: usize,
    pub movies: Vec<Movie>,
}

impl CollectionResult {
    pub fn checked(id: u64, title: String, overview: String, movies: Vec<Movie>) -> Self {
        let count = |status| movies.iter().filter(|m| m.status == status).count();
        let owned_count = count(MovieStatus::Complete);
        let missing_count = count(MovieStatus::Missing);
        let released_count = owned_count + missing_count;
        let (status, description) = if missing_count == 0 {
            let text = format!("Complete ({owned_count} of {released_count} owned)");
            (Status::Complete, text)
        } else {
            let missing: Vec<_> = movies
                .iter()
                .filter(|m| m.status == MovieStatus::Missing)
                .collect();
            let titles = join(&missing, |m| match m.release_date {
                Some(date) => format!("{} ({})", m.title, date.year()),
                None => m.title.clone(),
            });
            let text = format!("Missing {missing_count} of {released_count}: {titles}");
            (Status::Missing, text)
        };
        Self {
            id,
            title,
            overview,
            status,
            description,
            owned_count,
            released_count,
            missing_count,
            movies,
        }
    }

    /// `message` goes to the page, so it must be a fixed text.
    pub fn failed(collection: CollectionRef, message: &str) -> Self {
        Self {
            id: collection.id,
            title: collection.name,
            overview: String::new(),
            status: Status::Error,
            description: message.to_owned(),
            owned_count: 0,
            released_count: 0,
            missing_count: 0,
            movies: Vec::new(),
        }
    }
}

fn with_status(seasons: &[Season], status: Status) -> impl Iterator<Item = &Season> {
    seasons.iter().filter(move |s| s.status == status)
}

fn join<T>(items: &[&T], text: impl Fn(&T) -> String) -> String {
    let texts: Vec<_> = items.iter().map(|item| text(item)).collect();
    texts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use serde_json::json;

    fn show() -> LibraryItem {
        LibraryItem {
            id: 7,
            title: "Amber Harbour".into(),
            year: Some(2001),
            summary: "A summary.".into(),
            tmdb_id: None,
            thumb: Some("/thumb".into()),
        }
    }

    fn episode(number: u32) -> Episode {
        Episode {
            number,
            title: format!("Episode {number}"),
            air_date: Some(date(2001, 2, 3)),
        }
    }

    fn season(number: u32, owned: usize, missing: &[u32]) -> Season {
        let missing = missing.iter().copied().map(episode).collect();
        Season::new(number, format!("Season {number}"), owned, 8, missing)
    }

    fn movie(id: u64, release_date: Option<Date>, owned: bool) -> Movie {
        let movie = TmdbMovie {
            id,
            title: format!("Film {id}"),
            release_date,
        };
        Movie::new(movie, owned, date(2020, 6, 15))
    }

    #[test]
    fn a_show_reports_missing_seasons_before_missing_episodes() {
        let seasons = vec![
            season(1, 8, &[]),
            season(2, 6, &[7, 8]),
            season(3, 0, &[]),
            season(4, 7, &[1]),
            season(5, 0, &[]),
        ];
        let result = ShowResult::checked(&show(), 99, seasons);
        assert_eq!(result.status, Status::Missing);
        assert_eq!(result.missing_season_count, 2);
        assert_eq!(result.missing_episode_count, 3);
        assert_eq!(
            result.description,
            "Missing Season 3, Season 5 | 3 missing episode(s) (S2: 2, S4: 1)"
        );
    }

    #[test]
    fn a_show_with_only_missing_episodes_is_partial() {
        let result = ShowResult::checked(&show(), 99, vec![season(1, 7, &[8])]);
        assert_eq!(result.status, Status::Partial);
        assert_eq!(result.description, "1 missing episode(s) (S1: 1)");
    }

    #[test]
    fn a_show_without_gaps_is_complete() {
        let result = ShowResult::checked(&show(), 99, vec![season(1, 8, &[])]);
        assert_eq!(result.status, Status::Complete);
        assert_eq!(result.description, "Complete");
    }

    #[test]
    fn a_failed_show_keeps_its_identity() {
        let result = ShowResult::failed(&show(), None, "No TMDb match found");
        assert_eq!((result.id, result.status), (7, Status::Error));
        assert_eq!(result.description, "No TMDb match found");
    }

    #[test]
    fn a_film_is_missing_from_its_release_day() {
        assert_eq!(
            movie(1, Some(date(2020, 6, 15)), false).status,
            MovieStatus::Missing
        );
        assert_eq!(
            movie(1, Some(date(2020, 6, 16)), false).status,
            MovieStatus::Upcoming
        );
        assert_eq!(movie(1, None, false).status, MovieStatus::Upcoming);
        assert_eq!(movie(1, None, true).status, MovieStatus::Complete);
    }

    #[test]
    fn a_collection_ignores_upcoming_films_and_counts_owned_films_as_released() {
        let movies = vec![
            movie(1, Some(date(1999, 1, 1)), true),
            movie(2, Some(date(2003, 1, 1)), false),
            movie(3, Some(date(2030, 1, 1)), true),
            movie(4, None, false),
        ];
        let result = CollectionResult::checked(5, "Set".into(), String::new(), movies);
        assert_eq!(result.status, Status::Missing);
        assert_eq!(
            (
                result.owned_count,
                result.released_count,
                result.missing_count
            ),
            (2, 3, 1)
        );
        assert_eq!(result.description, "Missing 1 of 3: Film 2 (2003)");
    }

    #[test]
    fn a_collection_with_only_upcoming_gaps_is_complete() {
        let movies = vec![
            movie(1, Some(date(1999, 1, 1)), true),
            movie(2, None, false),
        ];
        let result = CollectionResult::checked(5, "Set".into(), String::new(), movies);
        assert_eq!(result.status, Status::Complete);
        assert_eq!(result.description, "Complete (1 of 1 owned)");
    }

    #[test]
    fn the_page_receives_the_agreed_field_names() {
        let result = ShowResult::checked(&show(), 99, vec![season(2, 7, &[8])]);
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({
                "id": 7, "tmdbId": 99, "title": "Amber Harbour", "year": 2001,
                "summary": "A summary.", "status": "partial",
                "description": "1 missing episode(s) (S2: 1)",
                "missingSeasonCount": 0, "missingEpisodeCount": 1,
                "seasons": [{
                    "number": 2, "name": "Season 2", "status": "partial",
                    "ownedCount": 7, "airedCount": 8,
                    "missingEpisodes": [
                        {"number": 8, "title": "Episode 8", "airDate": "2001-02-03"}
                    ]
                }]
            })
        );
        let movies = vec![movie(1, None, false)];
        let result = CollectionResult::checked(5, "Set".into(), "About".into(), movies);
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({
                "id": 5, "title": "Set", "overview": "About", "status": "complete",
                "description": "Complete (0 of 0 owned)",
                "ownedCount": 0, "releasedCount": 0, "missingCount": 0,
                "movies": [{"id": 1, "title": "Film 1", "releaseDate": null, "status": "upcoming"}]
            })
        );
    }
}
