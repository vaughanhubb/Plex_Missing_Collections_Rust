use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jiff::civil::date;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::*;
use crate::models::{LibraryItem, Movie, MovieStatus, Season, Status};
use crate::secret::Secret;

const TODAY: Date = date(2020, 6, 15);
const YESTERDAY: &str = "2020-06-14";
const TODAY_TEXT: &str = "2020-06-15";
const TOMORROW: &str = "2020-06-16";
const OLD: &str = "2001-01-01";

// Mock library ------------------------------------------------------------

pub(crate) struct Servers {
    pub(crate) plex: MockServer,
    pub(crate) tmdb: MockServer,
}

/// A Plex item with a TMDb ID. A test removes or adds the fields that it needs.
pub(crate) fn item(id: u64, title: &str, tmdb_id: u64) -> Value {
    json!({
        "ratingKey": id.to_string(),
        "title": title,
        "year": 2001,
        "Guid": [{ "id": format!("tmdb://{tmdb_id}") }],
    })
}

fn without_tmdb_id(mut item: Value) -> Value {
    item.as_object_mut().unwrap().remove("Guid");
    item
}

pub(crate) fn with_thumb(mut item: Value, thumb: &str) -> Value {
    item["thumb"] = json!(thumb);
    item
}

/// A TMDb season. `episodes` are (number, air date) pairs.
fn season(number: u32, air_date: Option<&str>, count: u32) -> Value {
    json!({
        "season_number": number,
        "name": format!("Part {number}"),
        "air_date": air_date,
        "episode_count": count,
    })
}

fn with_episodes(mut season: Value, episodes: &[(u32, Option<&str>)]) -> Value {
    let episodes: Vec<_> = episodes
        .iter()
        .map(|(number, date)| {
            json!({ "episode_number": number, "name": format!("Episode {number}"), "air_date": date })
        })
        .collect();
    season["episodes"] = json!(episodes);
    season
}

/// A released season with one released episode.
pub(crate) fn simple_season(number: u32) -> Value {
    with_episodes(season(number, Some(OLD), 1), &[(1, Some(OLD))])
}

pub(crate) fn part(id: u64, title: &str, release_date: Option<&str>) -> Value {
    json!({ "id": id, "title": title, "release_date": release_date })
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

fn status(code: u16) -> ResponseTemplate {
    ResponseTemplate::new(code)
}

/// Like TMDb, returns the episodes only for the seasons in `append_to_response`.
fn show_response(seasons: &[Value], request: &Request) -> Value {
    let appended: String = request
        .url
        .query_pairs()
        .filter(|(name, _)| name == "append_to_response")
        .map(|(_, value)| value.into_owned())
        .collect();
    let mut body = json!({ "seasons": seasons });
    for season in seasons {
        let key = format!("season/{}", season["season_number"]);
        if appended.split(',').any(|name| name == key) {
            body[key] = json!({ "episodes": season["episodes"] });
        }
    }
    body
}

pub(crate) async fn serve(server: &MockServer, route: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .mount(server)
        .await;
}

/// Takes priority over the normal answer for the same route.
pub(crate) async fn fail(server: &MockServer, route: &str, code: u16) {
    Mock::given(path(route))
        .respond_with(status(code))
        .with_priority(1)
        .mount(server)
        .await;
}

impl Servers {
    pub(crate) async fn with_library(shows: Vec<Value>, movies: Vec<Value>) -> Self {
        let servers = Self {
            plex: MockServer::start().await,
            tmdb: MockServer::start().await,
        };
        let sections = json!([{ "key": "1", "type": "movie" }, { "key": "2", "type": "show" }]);
        let sections = json!({ "MediaContainer": { "Directory": sections } });
        serve(&servers.plex, "/library/sections", ok(sections)).await;
        for (key, items) in [("1", movies), ("2", shows)] {
            let body = json!({ "MediaContainer": { "Metadata": items } });
            let route = format!("/library/sections/{key}/all");
            serve(&servers.plex, &route, ok(body)).await;
        }
        servers
    }

    /// `owned` are (season, episode) pairs.
    pub(crate) async fn episodes(&self, show_id: u64, owned: &[(u32, u32)]) {
        let leaves: Vec<_> = owned
            .iter()
            .map(|(season, number)| json!({ "parentIndex": season, "index": number }))
            .collect();
        let body = json!({ "MediaContainer": { "Metadata": leaves } });
        let route = format!("/library/metadata/{show_id}/allLeaves");
        serve(&self.plex, &route, ok(body)).await;
    }

    pub(crate) async fn tmdb_show(&self, id: u64, seasons: Vec<Value>) {
        Mock::given(path(format!("/tv/{id}")))
            .respond_with(move |request: &Request| ok(show_response(&seasons, request)))
            .mount(&self.tmdb)
            .await;
    }

    pub(crate) async fn film(&self, id: u64, collection: Option<(u64, &str)>) {
        let collection = collection.map(|(id, name)| json!({ "id": id, "name": name }));
        let body = json!({ "belongs_to_collection": collection });
        serve(&self.tmdb, &format!("/movie/{id}"), ok(body)).await;
    }

    pub(crate) async fn collection(
        &self,
        id: u64,
        name: &str,
        poster: Option<&str>,
        parts: Vec<Value>,
    ) {
        let body = json!({ "name": name, "overview": "", "poster_path": poster, "parts": parts });
        serve(&self.tmdb, &format!("/collection/{id}"), ok(body)).await;
    }

    async fn search(&self, route: &str, ids: &[u64]) {
        let results: Vec<_> = ids.iter().map(|id| json!({ "id": id })).collect();
        serve(&self.tmdb, route, ok(json!({ "results": results }))).await;
    }

    pub(crate) fn clients(&self) -> (PlexClient, TmdbClient) {
        let url = self.plex.uri().parse().unwrap();
        let plex = PlexClient::new(url, &Secret::new("test-token")).unwrap();
        let base = self.tmdb.uri();
        let tmdb = TmdbClient::with_base_urls(Secret::new("test-key"), &base, &base).unwrap();
        (plex, tmdb)
    }

    async fn try_scan(&self) -> (Result<(), ScanError>, Vec<ScanEvent>) {
        let (plex, tmdb) = self.clients();
        let mut events = Vec::new();
        let result = scan(&plex, &tmdb, TODAY, |event| events.push(event)).await;
        (result, events)
    }

    async fn scan(&self) -> Vec<ScanEvent> {
        let (result, events) = self.try_scan().await;
        result.expect("the scan must finish");
        events
    }
}

/// One show (Plex ID 1, TMDb ID 100) with its Plex episodes and TMDb seasons.
async fn one_show(owned: &[(u32, u32)], seasons: Vec<Value>) -> Servers {
    let servers = Servers::with_library(vec![item(1, "Amber Harbour", 100)], vec![]).await;
    servers.episodes(1, owned).await;
    servers.tmdb_show(100, seasons).await;
    servers
}

/// One owned film (TMDb ID 10) in collection 50, which has these parts.
async fn one_collection(parts: Vec<Value>) -> Servers {
    let servers = Servers::with_library(vec![], vec![item(1, "Copper Road", 10)]).await;
    servers.film(10, Some((50, "Road Films"))).await;
    servers.collection(50, "Road Films", None, parts).await;
    servers
}

// Readers of the events -----------------------------------------------------

fn shows(events: &[ScanEvent]) -> Vec<(&ShowResult, &[PosterSource])> {
    events
        .iter()
        .filter_map(|event| match event {
            ScanEvent::Show { result, posters } => Some((result, posters.as_slice())),
            _ => None,
        })
        .collect()
}

fn show(events: &[ScanEvent], id: u64) -> &ShowResult {
    let found = shows(events).into_iter().find(|(show, _)| show.id == id);
    found.expect("a result for the show").0
}

fn only_season(events: &[ScanEvent]) -> &Season {
    let seasons = &show(events, 1).seasons;
    assert_eq!(seasons.len(), 1, "{seasons:?}");
    &seasons[0]
}

fn season_numbers(events: &[ScanEvent]) -> Vec<u32> {
    show(events, 1).seasons.iter().map(|s| s.number).collect()
}

fn movie_events(events: &[ScanEvent]) -> Vec<(&str, Option<&str>)> {
    let mut movies: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            ScanEvent::Movie { title, error } => Some((title.as_str(), error.as_deref())),
            _ => None,
        })
        .collect();
    movies.sort_unstable();
    movies
}

fn collections(events: &[ScanEvent]) -> Vec<(&CollectionResult, &[PosterSource])> {
    events
        .iter()
        .filter_map(|event| match event {
            ScanEvent::Collection { result, posters } => Some((result, posters.as_slice())),
            _ => None,
        })
        .collect()
}

fn only_collection(events: &[ScanEvent]) -> (&CollectionResult, &[PosterSource]) {
    let found = collections(events);
    assert_eq!(found.len(), 1, "{found:?}");
    found[0]
}

fn with_status(message: &str, status: u16) -> String {
    format!("{message} (status {status})")
}

fn statuses(movies: &[Movie]) -> Vec<(u64, MovieStatus)> {
    let mut statuses: Vec<_> = movies.iter().map(|m| (m.id, m.status)).collect();
    statuses.sort_unstable_by_key(|(id, _)| *id);
    statuses
}

async fn requests_to(server: &MockServer, prefix: &str) -> Vec<Request> {
    let requests = server.received_requests().await.unwrap();
    requests
        .into_iter()
        .filter(|r| r.url.path().starts_with(prefix))
        .collect()
}

// Shows ---------------------------------------------------------------------

#[tokio::test]
async fn season_0_on_plex_is_ignored() {
    let servers = one_show(&[(0, 1), (1, 1)], vec![simple_season(1)]).await;
    let events = servers.scan().await;
    assert_eq!(season_numbers(&events), [1]);
}

#[tokio::test]
async fn season_0_on_tmdb_is_ignored() {
    let servers = one_show(&[(1, 1)], vec![simple_season(0), simple_season(1)]).await;
    let events = servers.scan().await;
    assert_eq!(season_numbers(&events), [1]);
    assert_eq!(show(&events, 1).status, Status::Complete);
}

#[tokio::test]
async fn an_episode_counts_if_it_aired_today_or_earlier() {
    let episodes = [
        (1, Some(YESTERDAY)),
        (2, Some(TODAY_TEXT)),
        (3, Some(TOMORROW)),
    ];
    let seasons = vec![with_episodes(season(1, Some(OLD), 3), &episodes)];
    let servers = one_show(&[(1, 1)], seasons).await;

    let events = servers.scan().await;

    let season = only_season(&events);
    assert_eq!(season.aired_count, 2);
    let missing: Vec<_> = season.missing_episodes.iter().map(|e| e.number).collect();
    assert_eq!(missing, [2]);
}

#[tokio::test]
async fn an_undated_episode_does_not_count() {
    let episodes = [(1, Some(OLD)), (2, None)];
    let seasons = vec![with_episodes(season(1, Some(OLD), 2), &episodes)];
    let servers = one_show(&[(1, 1)], seasons).await;

    let events = servers.scan().await;

    let season = only_season(&events);
    assert_eq!(season.aired_count, 1);
    assert!(season.missing_episodes.is_empty());
}

#[tokio::test]
async fn owned_count_is_the_number_of_aired_episodes_on_plex() {
    let episodes = [(1, Some(OLD)), (2, Some(OLD)), (3, Some(TOMORROW))];
    let seasons = vec![with_episodes(season(1, Some(OLD), 3), &episodes)];
    // Episode 1 has two files, episode 3 has not aired and TMDb does not list episode 9.
    let servers = one_show(&[(1, 1), (1, 1), (1, 3), (1, 9)], seasons).await;

    let events = servers.scan().await;

    let season = only_season(&events);
    assert_eq!((season.owned_count, season.aired_count), (1, 2));
}

#[tokio::test]
async fn a_released_season_that_plex_does_not_have_is_missing() {
    let seasons = vec![simple_season(1), season(2, Some(TODAY_TEXT), 1)];
    let servers = one_show(&[(1, 1)], seasons).await;

    let events = servers.scan().await;

    let missing = &show(&events, 1).seasons[1];
    assert_eq!(missing.number, 2);
    assert_eq!(missing.status, Status::Missing);
    assert_eq!((missing.owned_count, missing.aired_count), (0, 1));
}

#[tokio::test]
async fn the_aired_count_of_a_missing_season_is_its_episode_count() {
    let seasons = vec![simple_season(1), season(2, Some(YESTERDAY), 8)];
    let servers = one_show(&[(1, 1)], seasons).await;

    let events = servers.scan().await;

    assert_eq!(show(&events, 1).seasons[1].aired_count, 8);
}

#[tokio::test]
async fn an_unreleased_or_empty_season_that_plex_does_not_have_is_not_reported() {
    let seasons = vec![
        simple_season(1),
        season(2, Some(TOMORROW), 8),
        season(3, None, 8),
        season(4, Some(OLD), 0),
    ];
    let servers = one_show(&[(1, 1)], seasons).await;

    let events = servers.scan().await;

    assert_eq!(season_numbers(&events), [1]);
}

#[tokio::test]
async fn a_season_that_tmdb_does_not_have_is_kept_as_complete() {
    let servers = one_show(&[(1, 1), (3, 1), (3, 2)], vec![simple_season(1)]).await;

    let events = servers.scan().await;

    let extra = &show(&events, 1).seasons[1];
    let expected = Season::new(3, "Season 3".into(), 2, 2, vec![]);
    assert_eq!(*extra, expected);
    assert_eq!(extra.status, Status::Complete);
}

#[tokio::test]
async fn seasons_are_in_ascending_order() {
    let seasons = vec![simple_season(4), season(3, Some(OLD), 2), simple_season(1)];
    let servers = one_show(&[(4, 1), (2, 1), (1, 1)], seasons).await;

    let events = servers.scan().await;

    assert_eq!(season_numbers(&events), [1, 2, 3, 4]);
}

#[tokio::test]
async fn a_show_without_a_remaining_season_is_an_error() {
    let seasons = vec![simple_season(0), season(1, Some(TOMORROW), 8)];
    let servers = one_show(&[(0, 1)], seasons).await;

    let events = servers.scan().await;

    let result = show(&events, 1);
    assert_eq!(result.status, Status::Error);
    assert_eq!(result.description, NO_SEASONS);
}

#[tokio::test]
async fn the_tmdb_id_from_plex_is_used_without_a_search() {
    let servers = one_show(&[(1, 1)], vec![simple_season(1)]).await;

    let events = servers.scan().await;

    assert_eq!(show(&events, 1).tmdb_id, Some(100));
    assert!(requests_to(&servers.tmdb, "/search").await.is_empty());
}

#[tokio::test]
async fn a_show_without_a_tmdb_id_is_searched_by_title_and_year() {
    let library = vec![without_tmdb_id(item(1, "Amber Harbour", 0))];
    let servers = Servers::with_library(library, vec![]).await;
    servers.episodes(1, &[(1, 1)]).await;
    servers.search("/search/tv", &[100]).await;
    servers.tmdb_show(100, vec![simple_season(1)]).await;

    let events = servers.scan().await;

    assert_eq!(show(&events, 1).tmdb_id, Some(100));
    assert_eq!(show(&events, 1).status, Status::Complete);
    let searches = requests_to(&servers.tmdb, "/search/tv").await;
    let query: Vec<_> = searches[0].url.query_pairs().into_owned().collect();
    assert!(query.contains(&("query".into(), "Amber Harbour".into())));
    assert!(query.contains(&("first_air_date_year".into(), "2001".into())));
}

#[tokio::test]
async fn a_show_without_a_match_is_an_error() {
    let library = vec![without_tmdb_id(item(1, "Amber Harbour", 0))];
    let servers = Servers::with_library(library, vec![]).await;
    servers.episodes(1, &[(1, 1)]).await;
    servers.search("/search/tv", &[]).await;

    let events = servers.scan().await;

    let result = show(&events, 1);
    assert_eq!(result.status, Status::Error);
    assert_eq!(result.description, NO_MATCH);
}

/// Two shows. The test makes a request for the first one fail.
async fn two_shows() -> Servers {
    let library = vec![item(1, "Amber Harbour", 100), item(2, "Birch Lane", 200)];
    let servers = Servers::with_library(library, vec![]).await;
    for (id, tmdb_id) in [(1, 100), (2, 200)] {
        servers.episodes(id, &[(1, 1)]).await;
        servers.tmdb_show(tmdb_id, vec![simple_season(1)]).await;
    }
    servers
}

fn assert_only_the_first_show_failed(events: &[ScanEvent], message: &str) {
    assert_eq!(show(events, 1).status, Status::Error);
    assert_eq!(show(events, 1).description, message);
    assert_eq!(show(events, 2).status, Status::Complete);
}

#[tokio::test]
async fn a_plex_failure_for_one_show_does_not_stop_the_other_shows() {
    let servers = two_shows().await;
    fail(&servers.plex, "/library/metadata/1/allLeaves", 500).await;

    let events = servers.scan().await;

    assert_only_the_first_show_failed(&events, &with_status(PLEX_FAILED, 500));
}

#[tokio::test]
async fn a_tmdb_server_error_for_one_show_does_not_stop_the_other_shows() {
    let servers = two_shows().await;
    fail(&servers.tmdb, "/tv/100", 500).await;

    let events = servers.scan().await;

    assert_only_the_first_show_failed(&events, &with_status(TMDB_FAILED, 500));
}

#[tokio::test]
async fn a_show_that_tmdb_does_not_find_by_id_is_a_tmdb_failure() {
    let servers = two_shows().await;
    fail(&servers.tmdb, "/tv/100", 404).await;

    let events = servers.scan().await;

    assert_only_the_first_show_failed(&events, &with_status(TMDB_FAILED, 404));
}

#[tokio::test]
async fn a_failed_show_search_is_a_tmdb_failure_and_not_a_missing_match() {
    let library = vec![without_tmdb_id(item(1, "Amber Harbour", 0))];
    let servers = Servers::with_library(library, vec![]).await;
    servers.episodes(1, &[(1, 1)]).await;
    fail(&servers.tmdb, "/search/tv", 500).await;

    let events = servers.scan().await;

    assert_eq!(show(&events, 1).description, with_status(TMDB_FAILED, 500));
}

// Films ---------------------------------------------------------------------

#[tokio::test]
async fn a_film_without_a_collection_produces_no_collection() {
    let servers = Servers::with_library(vec![], vec![item(1, "Copper Road", 10)]).await;
    servers.film(10, None).await;

    let events = servers.scan().await;

    assert_eq!(movie_events(&events), [("Copper Road", None)]);
    assert!(collections(&events).is_empty());
    assert!(events.contains(&ScanEvent::CollectionsFound { count: 0 }));
}

#[tokio::test]
async fn two_films_of_one_collection_give_one_collection_with_both_owned() {
    let library = vec![item(1, "Copper Road", 10), item(2, "Copper Sky", 11)];
    let servers = Servers::with_library(vec![], library).await;
    for id in [10, 11] {
        servers.film(id, Some((50, "Copper Films"))).await;
    }
    let parts = vec![
        part(10, "Copper Road", Some(OLD)),
        part(11, "Copper Sky", Some(OLD)),
    ];
    servers.collection(50, "Copper Films", None, parts).await;

    let events = servers.scan().await;

    let (result, _) = only_collection(&events);
    assert_eq!(
        statuses(&result.movies),
        [(10, MovieStatus::Complete), (11, MovieStatus::Complete)]
    );
    assert!(events.contains(&ScanEvent::CollectionsFound { count: 1 }));
}

#[tokio::test]
async fn two_plex_copies_of_a_film_count_once_but_give_two_movie_events() {
    let library = vec![item(1, "Copper Road", 10), item(2, "Copper Road", 10)];
    let servers = Servers::with_library(vec![], library).await;
    servers.film(10, Some((50, "Road Films"))).await;
    let parts = vec![part(10, "Copper Road", Some(OLD))];
    servers.collection(50, "Road Films", None, parts).await;

    let events = servers.scan().await;

    let (result, _) = only_collection(&events);
    assert_eq!((result.owned_count, result.movies.len()), (1, 1));
    assert_eq!(movie_events(&events).len(), 2);
}

#[tokio::test]
async fn a_film_without_a_tmdb_id_is_found_by_search() {
    let library = vec![without_tmdb_id(item(1, "Copper Road", 0))];
    let servers = Servers::with_library(vec![], library).await;
    servers.search("/search/movie", &[10]).await;
    servers.film(10, Some((50, "Road Films"))).await;
    let parts = vec![part(10, "Copper Road", Some(OLD))];
    servers.collection(50, "Road Films", None, parts).await;

    let events = servers.scan().await;

    assert_eq!(movie_events(&events), [("Copper Road", None)]);
    assert_eq!(only_collection(&events).0.owned_count, 1);
}

#[tokio::test]
async fn a_film_without_a_match_has_an_error() {
    let library = vec![without_tmdb_id(item(1, "Copper Road", 0))];
    let servers = Servers::with_library(vec![], library).await;
    servers.search("/search/movie", &[]).await;

    let events = servers.scan().await;

    assert_eq!(movie_events(&events), [("Copper Road", Some(NO_MATCH))]);
}

#[tokio::test]
async fn a_tmdb_failure_for_one_film_does_not_stop_the_other_films() {
    let library = vec![item(1, "Copper Road", 10), item(2, "Dune Lake", 20)];
    let servers = Servers::with_library(vec![], library).await;
    fail(&servers.tmdb, "/movie/10", 500).await;
    servers.film(20, None).await;

    let events = servers.scan().await;

    assert_eq!(
        movie_events(&events),
        [
            ("Copper Road", Some(&*with_status(TMDB_FAILED, 500))),
            ("Dune Lake", None)
        ]
    );
}

#[tokio::test]
async fn an_owned_film_is_not_missing_after_its_own_lookup_failed() {
    // Film 2 has its TMDb ID from Plex, and film 3 has it from a search.
    let servers = Servers::with_library(
        vec![],
        vec![
            item(1, "Copper Road", 11),
            item(2, "Copper Road 2", 12),
            json!({ "ratingKey": "3", "title": "Copper Road 3" }),
        ],
    )
    .await;
    servers.search("/search/movie", &[13]).await;
    servers.film(11, Some((50, "Copper Collection"))).await;
    fail(&servers.tmdb, "/movie/12", 500).await;
    fail(&servers.tmdb, "/movie/13", 500).await;
    let parts = [11, 12, 13].map(|id| part(id, "Copper Road", Some(OLD)));
    servers
        .collection(50, "Copper Collection", None, parts.to_vec())
        .await;

    let events = servers.scan().await;
    let (result, _) = only_collection(&events);
    assert_eq!((result.owned_count, result.missing_count), (3, 0));
}

#[tokio::test]
async fn a_failed_film_search_is_a_tmdb_failure() {
    let library = vec![without_tmdb_id(item(1, "Copper Road", 0))];
    let servers = Servers::with_library(vec![], library).await;
    fail(&servers.tmdb, "/search/movie", 500).await;

    let events = servers.scan().await;

    assert_eq!(
        movie_events(&events),
        [("Copper Road", Some(&*with_status(TMDB_FAILED, 500)))]
    );
}

#[tokio::test]
async fn a_release_today_is_missing_and_a_later_or_undated_film_is_upcoming() {
    let parts = vec![
        part(10, "Owned", Some(OLD)),
        part(11, "Yesterday", Some(YESTERDAY)),
        part(12, "Today", Some(TODAY_TEXT)),
        part(13, "Tomorrow", Some(TOMORROW)),
        part(14, "Undated", None),
    ];
    let servers = one_collection(parts).await;

    let events = servers.scan().await;

    assert_eq!(
        statuses(&only_collection(&events).0.movies),
        [
            (10, MovieStatus::Complete),
            (11, MovieStatus::Missing),
            (12, MovieStatus::Missing),
            (13, MovieStatus::Upcoming),
            (14, MovieStatus::Upcoming),
        ]
    );
}

#[tokio::test]
async fn films_are_sorted_by_release_date_with_undated_films_last() {
    let parts = vec![
        part(12, "Undated", None),
        part(11, "Later", Some("2005-01-01")),
        part(10, "Earlier", Some("1999-01-01")),
    ];
    let servers = one_collection(parts).await;

    let events = servers.scan().await;

    let movies = &only_collection(&events).0.movies;
    let ids: Vec<_> = movies.iter().map(|m| m.id).collect();
    assert_eq!(ids, [10, 11, 12]);
}

/// The title of the result for these two names.
async fn collection_title(from_film: &str, from_collection: &str) -> String {
    let servers = Servers::with_library(vec![], vec![item(1, "Copper Road", 10)]).await;
    servers.film(10, Some((50, from_film))).await;
    let parts = vec![part(10, "Copper Road", Some(OLD))];
    servers.collection(50, from_collection, None, parts).await;
    let events = servers.scan().await;
    only_collection(&events).0.title.clone()
}

#[tokio::test]
async fn the_title_is_the_name_from_the_collection_response() {
    let title = collection_title("Name from film", "Name from collection").await;
    assert_eq!(title, "Name from collection");
}

#[tokio::test]
async fn without_a_collection_name_the_title_is_the_name_from_the_film() {
    let title = collection_title("Name from film", "").await;
    assert_eq!(title, "Name from film");
}

#[tokio::test]
async fn a_failed_collection_keeps_its_id_and_name() {
    let servers = Servers::with_library(vec![], vec![item(1, "Copper Road", 10)]).await;
    servers.film(10, Some((50, "Road Films"))).await;
    fail(&servers.tmdb, "/collection/50", 500).await;

    let events = servers.scan().await;

    let (result, _) = only_collection(&events);
    assert_eq!((result.id, result.title.as_str()), (50, "Road Films"));
    assert_eq!(result.status, Status::Error);
    assert_eq!(result.description, with_status(TMDB_FAILED, 500));
}

// Event order ---------------------------------------------------------------

fn kind(event: &ScanEvent) -> &'static str {
    match event {
        ScanEvent::Total { .. } => "total",
        ScanEvent::Show { .. } => "show",
        ScanEvent::Movie { .. } => "movie",
        ScanEvent::CollectionsFound { .. } => "found",
        ScanEvent::Collection { .. } => "collection",
    }
}

#[tokio::test]
async fn events_arrive_in_groups() {
    let films = vec![item(3, "Copper Road", 10), item(4, "Dune Lake", 20)];
    let library = vec![item(1, "Amber Harbour", 100), item(2, "Birch Lane", 200)];
    let servers = Servers::with_library(library, films).await;
    servers.episodes(1, &[(1, 1)]).await;
    servers.episodes(2, &[(1, 1)]).await;
    servers.tmdb_show(100, vec![simple_season(1)]).await;
    // A slow last show must still come before the first film.
    let body = json!({ "seasons": [] });
    serve(
        &servers.tmdb,
        "/tv/200",
        ok(body).set_delay(Duration::from_millis(100)),
    )
    .await;
    for (film, collection) in [(10, 50), (20, 60)] {
        servers.film(film, Some((collection, "Films"))).await;
        let parts = vec![part(film, "Film", Some(OLD))];
        servers.collection(collection, "Films", None, parts).await;
    }

    let events = servers.scan().await;

    assert_eq!(
        events[0],
        ScanEvent::Total {
            shows: 2,
            movies: 2
        }
    );
    let kinds: Vec<_> = events.iter().map(kind).collect();
    assert_eq!(
        kinds,
        [
            "total",
            "show",
            "show",
            "movie",
            "movie",
            "found",
            "collection",
            "collection"
        ]
    );
}

#[tokio::test]
async fn an_empty_library_gives_the_total_and_no_collections() {
    let servers = Servers::with_library(vec![], vec![]).await;

    let events = servers.scan().await;

    assert_eq!(
        events,
        [
            ScanEvent::Total {
                shows: 0,
                movies: 0
            },
            ScanEvent::CollectionsFound { count: 0 },
        ]
    );
}

// Concurrency ---------------------------------------------------------------

const HOLD: Duration = Duration::from_millis(150);

type Arrivals = Arc<Mutex<Vec<Instant>>>;

/// Answers every matching request after `HOLD`, and records when each one arrived.
async fn serve_slowly(server: &MockServer, routes: &str, body: Value) -> Arrivals {
    let arrivals = Arrivals::default();
    let record = arrivals.clone();
    Mock::given(path_regex(routes))
        .respond_with(move |_: &Request| {
            record.lock().unwrap().push(Instant::now());
            ok(body.clone()).set_delay(HOLD)
        })
        .mount(server)
        .await;
    arrivals
}

/// A request is open for at least `HOLD`, so arrivals closer than that were open together.
fn most_at_once(arrivals: &Arrivals) -> usize {
    let times = arrivals.lock().unwrap();
    let open_at = |now: &Instant| {
        let open = |t: &&Instant| *t <= now && now.duration_since(**t) < HOLD;
        times.iter().filter(open).count()
    };
    times.iter().map(open_at).max().unwrap_or(0)
}

#[tokio::test]
async fn at_most_4_shows_are_checked_at_the_same_time() {
    let library = (1..=10).map(|id| item(id, "Show", id + 100)).collect();
    let servers = Servers::with_library(library, vec![]).await;
    let leaves = json!({ "MediaContainer": { "Metadata": [] } });
    let plex = serve_slowly(&servers.plex, "/allLeaves$", leaves).await;
    let seasons = json!({ "seasons": [] });
    let tmdb = serve_slowly(&servers.tmdb, "^/tv/", seasons).await;

    servers.scan().await;

    for arrivals in [plex, tmdb] {
        assert_eq!(arrivals.lock().unwrap().len(), 10);
        let most = most_at_once(&arrivals);
        assert!((2..=4).contains(&most), "{most} requests at once");
    }
}

#[tokio::test]
async fn at_most_6_films_are_checked_at_the_same_time() {
    let library = (1..=14).map(|id| item(id, "Film", id + 100)).collect();
    let servers = Servers::with_library(vec![], library).await;
    let film = json!({ "belongs_to_collection": null });
    let arrivals = serve_slowly(&servers.tmdb, "^/movie/", film).await;

    servers.scan().await;

    assert_eq!(arrivals.lock().unwrap().len(), 14);
    let most = most_at_once(&arrivals);
    assert!((2..=6).contains(&most), "{most} requests at once");
}

// Stop and cancel -----------------------------------------------------------

async fn assert_stops_for_tmdb(servers: &Servers) {
    let (result, _) = servers.try_scan().await;
    assert!(
        matches!(result, Err(ScanError::Tmdb(ApiError::Unauthorized))),
        "{result:?}"
    );
}

async fn assert_stops_for_plex(servers: &Servers) {
    let (result, _) = servers.try_scan().await;
    assert!(
        matches!(result, Err(ScanError::Plex(ApiError::Unauthorized))),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_rejected_tmdb_key_for_a_show_stops_the_scan() {
    let servers = two_shows().await;
    fail(&servers.tmdb, "/tv/100", 401).await;
    assert_stops_for_tmdb(&servers).await;
}

#[tokio::test]
async fn a_rejected_tmdb_key_for_a_search_stops_the_scan() {
    let library = vec![without_tmdb_id(item(1, "Amber Harbour", 0))];
    let servers = Servers::with_library(library, vec![]).await;
    servers.episodes(1, &[(1, 1)]).await;
    fail(&servers.tmdb, "/search/tv", 401).await;
    assert_stops_for_tmdb(&servers).await;
}

#[tokio::test]
async fn a_rejected_tmdb_key_for_a_film_stops_the_scan() {
    let servers = Servers::with_library(vec![], vec![item(1, "Copper Road", 10)]).await;
    fail(&servers.tmdb, "/movie/10", 401).await;
    assert_stops_for_tmdb(&servers).await;
}

#[tokio::test]
async fn a_rejected_tmdb_key_for_a_collection_stops_the_scan() {
    let servers = Servers::with_library(vec![], vec![item(1, "Copper Road", 10)]).await;
    servers.film(10, Some((50, "Road Films"))).await;
    fail(&servers.tmdb, "/collection/50", 401).await;
    assert_stops_for_tmdb(&servers).await;
}

#[tokio::test]
async fn a_rejected_plex_token_for_the_library_stops_the_scan() {
    let servers = Servers::with_library(vec![], vec![]).await;
    fail(&servers.plex, "/library/sections", 401).await;
    assert_stops_for_plex(&servers).await;
}

#[tokio::test]
async fn a_rejected_plex_token_for_the_episodes_stops_the_scan() {
    let servers = two_shows().await;
    fail(&servers.plex, "/library/metadata/1/allLeaves", 401).await;
    assert_stops_for_plex(&servers).await;
}

#[tokio::test]
async fn a_plex_failure_while_listing_the_library_stops_the_scan() {
    for route in ["/library/sections", "/library/sections/1/all"] {
        let servers = Servers::with_library(vec![], vec![]).await;
        fail(&servers.plex, route, 500).await;

        let (result, _) = servers.try_scan().await;

        assert!(
            matches!(result, Err(ScanError::Plex(ApiError::Status(500)))),
            "{route}: {result:?}"
        );
    }
}

/// Drops the scan while it waits for a server, and returns the events up to then.
async fn cancel(servers: &Servers) -> Vec<ScanEvent> {
    let (plex, tmdb) = servers.clients();
    let mut events = Vec::new();
    let started = Instant::now();
    let running = scan(&plex, &tmdb, TODAY, |event| events.push(event));
    let outcome = tokio::time::timeout(Duration::from_millis(300), running).await;
    assert!(outcome.is_err(), "the scan must still wait for the server");
    assert!(started.elapsed() < Duration::from_secs(1));
    events
}

fn never_in_time() -> ResponseTemplate {
    ok(json!({})).set_delay(Duration::from_secs(10))
}

#[tokio::test]
async fn a_scan_that_waits_for_shows_can_be_cancelled() {
    let library = vec![item(1, "Amber Harbour", 100)];
    let servers = Servers::with_library(library, vec![]).await;
    servers.episodes(1, &[(1, 1)]).await;
    serve(&servers.tmdb, "/tv/100", never_in_time()).await;

    let events = cancel(&servers).await;

    assert_eq!(
        events,
        [ScanEvent::Total {
            shows: 1,
            movies: 0
        }]
    );
}

#[tokio::test]
async fn a_scan_that_waits_for_films_can_be_cancelled() {
    let servers = Servers::with_library(vec![], vec![item(1, "Copper Road", 10)]).await;
    serve(&servers.tmdb, "/movie/10", never_in_time()).await;

    let events = cancel(&servers).await;

    assert_eq!(
        events,
        [ScanEvent::Total {
            shows: 0,
            movies: 1
        }]
    );
}

// Posters -------------------------------------------------------------------

#[tokio::test]
async fn the_poster_of_a_show_is_its_plex_thumb() {
    let library = vec![
        with_thumb(item(1, "Amber Harbour", 100), "/thumb/1"),
        item(2, "Birch Lane", 200),
    ];
    let servers = Servers::with_library(library, vec![]).await;
    for (id, tmdb_id) in [(1, 100), (2, 200)] {
        servers.episodes(id, &[(1, 1)]).await;
        servers.tmdb_show(tmdb_id, vec![simple_season(1)]).await;
    }

    let events = servers.scan().await;

    for (result, posters) in shows(&events) {
        let expected = match result.id {
            1 => vec![PosterSource::Plex("/thumb/1".into())],
            _ => vec![],
        };
        assert_eq!(posters, expected, "show {}", result.id);
    }
    assert_eq!(shows(&events).len(), 2);
}

#[tokio::test]
async fn a_failed_show_keeps_its_plex_poster() {
    let library = vec![with_thumb(item(1, "Amber Harbour", 100), "/thumb/1")];
    let servers = Servers::with_library(library, vec![]).await;
    servers.episodes(1, &[(1, 1)]).await;
    fail(&servers.tmdb, "/tv/100", 500).await;

    let events = servers.scan().await;

    assert_eq!(shows(&events)[0].1, [PosterSource::Plex("/thumb/1".into())]);
}

#[tokio::test]
async fn a_collection_lists_the_tmdb_poster_then_the_thumb_of_the_first_owned_film() {
    // The Plex library is in title order: Alpha (no thumb), Beta, Gamma.
    let library = vec![
        with_thumb(item(3, "Gamma", 30), "/thumb/gamma"),
        item(1, "Alpha", 10),
        with_thumb(item(2, "Beta", 20), "/thumb/beta"),
    ];
    let servers = Servers::with_library(vec![], library).await;
    servers.film(10, Some((50, "Greek Films"))).await;
    servers.film(30, Some((50, "Greek Films"))).await;
    // The answer for Beta arrives last, so arrival order is not library order.
    let body = json!({ "belongs_to_collection": { "id": 50, "name": "Greek Films" } });
    serve(
        &servers.tmdb,
        "/movie/20",
        ok(body).set_delay(Duration::from_millis(100)),
    )
    .await;
    let parts = vec![
        part(30, "Gamma", Some("1999-01-01")),
        part(20, "Beta", Some("2000-01-01")),
        part(10, "Alpha", Some("2001-01-01")),
    ];
    servers
        .collection(50, "Greek Films", Some("/poster.jpg"), parts)
        .await;

    let events = servers.scan().await;

    assert_eq!(
        only_collection(&events).1,
        [
            PosterSource::Tmdb("/poster.jpg".into()),
            PosterSource::Plex("/thumb/beta".into()),
        ]
    );
}

async fn collection_posters(thumb: Option<&str>, poster: Option<&str>) -> Vec<PosterSource> {
    let mut film = item(1, "Copper Road", 10);
    if let Some(thumb) = thumb {
        film = with_thumb(film, thumb);
    }
    let servers = Servers::with_library(vec![], vec![film]).await;
    servers.film(10, Some((50, "Road Films"))).await;
    let parts = vec![part(10, "Copper Road", Some(OLD))];
    servers.collection(50, "Road Films", poster, parts).await;
    let events = servers.scan().await;
    only_collection(&events).1.to_vec()
}

#[tokio::test]
async fn without_a_tmdb_poster_a_collection_uses_the_plex_thumb() {
    let posters = collection_posters(Some("/thumb/1"), None).await;
    assert_eq!(posters, [PosterSource::Plex("/thumb/1".into())]);
}

#[tokio::test]
async fn without_a_thumb_a_collection_uses_only_the_tmdb_poster() {
    let posters = collection_posters(None, Some("/poster.jpg")).await;
    assert_eq!(posters, [PosterSource::Tmdb("/poster.jpg".into())]);
}

#[tokio::test]
async fn a_failed_collection_has_only_the_plex_poster() {
    let library = vec![with_thumb(item(1, "Copper Road", 10), "/thumb/1")];
    let servers = Servers::with_library(vec![], library).await;
    servers.film(10, Some((50, "Road Films"))).await;
    fail(&servers.tmdb, "/collection/50", 500).await;

    let events = servers.scan().await;

    assert_eq!(
        only_collection(&events).1,
        [PosterSource::Plex("/thumb/1".into())]
    );
}

// Serialised events ---------------------------------------------------------

#[test]
fn events_serialise_with_a_type_tag_and_without_poster_sources() {
    let posters = vec![PosterSource::Plex("/thumb/1".into())];
    let library_item = LibraryItem {
        id: 1,
        title: "Amber Harbour".into(),
        year: Some(2001),
        summary: String::new(),
        tmdb_id: None,
        thumb: None,
    };
    let show = ShowResult::failed(&library_item, None, NO_MATCH);
    let collection = CollectionResult::checked(50, "Road Films".into(), String::new(), vec![]);
    let cases = [
        (
            ScanEvent::Total {
                shows: 1,
                movies: 2,
            },
            json!({ "type": "total", "shows": 1, "movies": 2 }),
        ),
        (
            ScanEvent::Show {
                result: show.clone(),
                posters: posters.clone(),
            },
            json!({ "type": "show", "result": show }),
        ),
        (
            ScanEvent::Movie {
                title: "Copper Road".into(),
                error: None,
            },
            json!({ "type": "movie", "title": "Copper Road", "error": null }),
        ),
        (
            ScanEvent::CollectionsFound { count: 1 },
            json!({ "type": "collectionsFound", "count": 1 }),
        ),
        (
            ScanEvent::Collection {
                result: collection.clone(),
                posters,
            },
            json!({ "type": "collection", "result": collection }),
        ),
    ];
    for (event, expected) in cases {
        assert_eq!(serde_json::to_value(&event).unwrap(), expected);
    }
}
