//! The TMDb client. The wire formats stay private to this file.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use jiff::civil::Date;
use reqwest::{Client, RequestBuilder, Response, StatusCode, header};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::http::{self, ApiError, Image};
use crate::models::{CollectionRef, Episode, TmdbCollection, TmdbMovie, TmdbSeason};
use crate::secret::Secret;

const API_BASE: &str = "https://api.themoviedb.org/3";
const IMAGE_BASE: &str = "https://image.tmdb.org/t/p/w342";
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_ATTEMPTS: u32 = 3;
const MAX_RETRY_WAIT: Duration = Duration::from_secs(30);
/// TMDb's limit on the entries of `append_to_response`.
const MAX_APPEND: usize = 20;

#[derive(Clone)]
pub struct TmdbClient {
    client: Client,
    key: Secret,
    api_base: String,
    image_base: String,
}

impl TmdbClient {
    pub fn new(key: Secret) -> Result<Self, ApiError> {
        Self::with_base_urls(key, API_BASE, IMAGE_BASE)
    }

    pub(crate) fn with_base_urls(
        key: Secret,
        api_base: &str,
        image_base: &str,
    ) -> Result<Self, ApiError> {
        Ok(Self {
            client: http::client(TIMEOUT).build()?,
            key,
            api_base: api_base.to_owned(),
            image_base: image_base.to_owned(),
        })
    }

    pub async fn search_show(
        &self,
        title: &str,
        year: Option<i16>,
    ) -> Result<Option<u64>, ApiError> {
        self.search("/search/tv", "first_air_date_year", title, year)
            .await
    }

    pub async fn search_movie(
        &self,
        title: &str,
        year: Option<i16>,
    ) -> Result<Option<u64>, ApiError> {
        self.search("/search/movie", "year", title, year).await
    }

    /// Returns every season of the show, with the episodes of the seasons in `with_episodes`.
    pub async fn seasons(
        &self,
        show_id: u64,
        with_episodes: &BTreeSet<u32>,
    ) -> Result<Vec<TmdbSeason>, ApiError> {
        let requested: Vec<u32> = with_episodes.iter().copied().collect();
        let (appended, further) = requested.split_at(requested.len().min(MAX_APPEND));
        let names: Vec<String> = appended.iter().map(|n| format!("season/{n}")).collect();
        let names = names.join(",");
        let append = [("append_to_response", names.as_str())];
        let query: &[_] = if names.is_empty() { &[] } else { &append };

        let mut show: WireShow = self.get(&format!("/tv/{show_id}"), query).await?;
        let listed = show.seasons.unwrap_or_default();

        let mut details = HashMap::new();
        for &number in appended {
            if let Some(value) = show.appended.remove(&format!("season/{number}")) {
                let detail: Option<WireSeasonDetail> =
                    serde_json::from_value(value).map_err(ApiError::Format)?;
                details.extend(detail.map(|detail| (number, detail)));
            }
        }
        for &number in further {
            if listed.iter().any(|season| season.season_number == number) {
                let path = format!("/tv/{show_id}/season/{number}");
                details.insert(number, self.get(&path, &[]).await?);
            }
        }

        Ok(listed
            .into_iter()
            .map(|season| {
                let detail = details.remove(&season.season_number);
                season.into_model(detail)
            })
            .collect())
    }

    pub async fn collection_of(&self, movie_id: u64) -> Result<Option<CollectionRef>, ApiError> {
        let movie: WireMovie = self.get(&format!("/movie/{movie_id}"), &[]).await?;
        Ok(movie.belongs_to_collection.map(|collection| CollectionRef {
            id: collection.id,
            name: collection.name.unwrap_or_default(),
        }))
    }

    pub async fn collection(&self, id: u64) -> Result<TmdbCollection, ApiError> {
        let collection: WireCollection = self.get(&format!("/collection/{id}"), &[]).await?;
        Ok(TmdbCollection {
            name: collection.name.unwrap_or_default(),
            overview: collection.overview.unwrap_or_default(),
            poster_path: non_empty(collection.poster_path),
            movies: collection
                .parts
                .unwrap_or_default()
                .into_iter()
                .map(|part| TmdbMovie {
                    id: part.id,
                    title: non_empty(part.title)
                        .or_else(|| non_empty(part.original_title))
                        .unwrap_or_else(|| "Untitled".to_owned()),
                    release_date: date(part.release_date),
                })
                .collect(),
        })
    }

    /// Downloads a poster. The image server needs no credential.
    pub async fn poster(&self, path: &str) -> Result<Image, ApiError> {
        // The path is response text. These characters cannot change the host, the folder or the query.
        let is_file_name = path.strip_prefix('/').is_some_and(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        });
        if !is_file_name {
            return Err(ApiError::NotAnImage);
        }
        let request = self.client.get(format!("{}{path}", self.image_base));
        http::read_image(send(request).await?).await
    }

    async fn search(
        &self,
        path: &str,
        year_name: &str,
        title: &str,
        year: Option<i16>,
    ) -> Result<Option<u64>, ApiError> {
        let query = ("query", clean_title(title));
        if let Some(year) = year {
            let year = year.to_string();
            let found = self
                .first_result(path, &[query, (year_name, &year)])
                .await?;
            if found.is_some() {
                return Ok(found);
            }
        }
        self.first_result(path, &[query]).await
    }

    async fn first_result(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Option<u64>, ApiError> {
        let search: WireSearch = self.get(path, query).await?;
        let first = search.results.unwrap_or_default().into_iter().next();
        Ok(first.map(|result| result.id))
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, ApiError> {
        let request = self
            .client
            .get(format!("{}{path}", self.api_base))
            .query(query);
        let key = self.key.expose();
        // A read access token is a JWT, which starts with `eyJ`. `bearer_auth` marks the header as sensitive.
        let request = if key.starts_with("eyJ") {
            request.bearer_auth(key)
        } else {
            request.query(&[("api_key", key)])
        };
        http::read_json(send(request).await?).await
    }
}

/// Sends a request, and sends it again while TMDb limits the rate. Dropping the future cancels the wait.
async fn send(mut request: RequestBuilder) -> Result<Response, ApiError> {
    for attempt in 1..MAX_ATTEMPTS {
        // Only a streamed body prevents a copy, and these requests have no body.
        let Some(next) = request.try_clone() else {
            break;
        };
        let response = request.send().await?;
        if response.status() != StatusCode::TOO_MANY_REQUESTS {
            return Ok(response);
        }
        let retry_after = response.headers().get(header::RETRY_AFTER);
        let retry_after = retry_after.and_then(|value| value.to_str().ok());
        tokio::time::sleep(retry_wait(retry_after, attempt)).await;
        request = next;
    }
    Ok(request.send().await?)
}

/// The wait after a failed attempt: `Retry-After` in seconds, else 1 second for each attempt so far.
fn retry_wait(retry_after: Option<&str>, attempt: u32) -> Duration {
    let seconds = retry_after.and_then(|value| value.parse().ok());
    Duration::from_secs(seconds.unwrap_or(u64::from(attempt))).min(MAX_RETRY_WAIT)
}

/// Removes one final tag such as `(2005)` or `(US)`, which the TMDb search does not match.
fn clean_title(title: &str) -> &str {
    let untagged = title
        .trim_end()
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once('('))
        .filter(|(_, tag)| {
            (tag.len() == 4 && tag.bytes().all(|b| b.is_ascii_digit()))
                || (matches!(tag.len(), 2 | 3) && tag.bytes().all(|b| b.is_ascii_uppercase()))
        })
        .map_or(title, |(name, _)| name)
        .trim();
    if untagged.is_empty() { title } else { untagged }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.is_empty())
}

/// An unknown or invalid date is `None`, so that it does not fail the whole response.
fn date(value: Option<String>) -> Option<Date> {
    value.and_then(|text| text.parse().ok())
}

#[derive(Deserialize)]
struct WireSearch {
    results: Option<Vec<WireId>>,
}

#[derive(Deserialize)]
struct WireId {
    id: u64,
}

#[derive(Deserialize)]
struct WireShow {
    seasons: Option<Vec<WireSeason>>,
    /// The appended objects, with keys such as `season/1`.
    #[serde(flatten)]
    appended: HashMap<String, Value>,
}

#[derive(Deserialize)]
struct WireSeason {
    season_number: u32,
    name: Option<String>,
    air_date: Option<String>,
    episode_count: Option<u32>,
}

impl WireSeason {
    fn into_model(self, detail: Option<WireSeasonDetail>) -> TmdbSeason {
        let episodes = detail.and_then(|detail| detail.episodes);
        TmdbSeason {
            number: self.season_number,
            name: non_empty(self.name).unwrap_or_else(|| format!("Season {}", self.season_number)),
            air_date: date(self.air_date),
            episode_count: self.episode_count.unwrap_or_default(),
            episodes: episodes
                .unwrap_or_default()
                .into_iter()
                .map(|episode| Episode {
                    number: episode.episode_number,
                    title: episode.name.unwrap_or_default(),
                    air_date: date(episode.air_date),
                })
                .collect(),
        }
    }
}

#[derive(Deserialize)]
struct WireSeasonDetail {
    episodes: Option<Vec<WireEpisode>>,
}

#[derive(Deserialize)]
struct WireEpisode {
    episode_number: u32,
    name: Option<String>,
    air_date: Option<String>,
}

#[derive(Deserialize)]
struct WireMovie {
    belongs_to_collection: Option<WireCollectionRef>,
}

#[derive(Deserialize)]
struct WireCollectionRef {
    id: u64,
    name: Option<String>,
}

#[derive(Deserialize)]
struct WireCollection {
    name: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    parts: Option<Vec<WirePart>>,
}

#[derive(Deserialize)]
struct WirePart {
    id: u64,
    title: Option<String>,
    original_title: Option<String>,
    release_date: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date as day;
    use serde_json::json;
    use wiremock::matchers::{any, path, query_param};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    const KEY: &str = "invented-v3-key";
    const TOKEN: &str = "eyJ.invented.token";

    async fn setup_with(key: &str) -> (MockServer, TmdbClient) {
        let server = MockServer::start().await;
        let images = format!("{}/img", server.uri());
        let client = TmdbClient::with_base_urls(Secret::new(key), &server.uri(), &images).unwrap();
        (server, client)
    }

    async fn setup() -> (MockServer, TmdbClient) {
        setup_with(KEY).await
    }

    fn ok(body: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(body)
    }

    fn limited() -> ResponseTemplate {
        ResponseTemplate::new(429).insert_header("Retry-After", "0")
    }

    async fn serve(server: &MockServer, route: &str, template: ResponseTemplate) {
        Mock::given(path(route))
            .respond_with(template)
            .mount(server)
            .await;
    }

    async fn requests(server: &MockServer) -> Vec<Request> {
        server.received_requests().await.unwrap()
    }

    fn param(request: &Request, name: &str) -> Option<String> {
        request
            .url
            .query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    }

    #[test]
    fn the_public_client_uses_the_tmdb_addresses() {
        let client = TmdbClient::new(Secret::new(KEY)).unwrap();
        assert_eq!(client.api_base, "https://api.themoviedb.org/3");
        assert_eq!(client.image_base, "https://image.tmdb.org/t/p/w342");
        assert_eq!(TIMEOUT, Duration::from_secs(15));
    }

    #[tokio::test]
    async fn a_v3_key_goes_in_the_query() {
        let (server, client) = setup().await;
        serve(&server, "/movie/7", ok(json!({}))).await;
        client.collection_of(7).await.unwrap();
        let request = &requests(&server).await[0];
        assert_eq!(param(request, "api_key").as_deref(), Some(KEY));
        assert!(!request.headers.contains_key("authorization"));
    }

    #[tokio::test]
    async fn a_read_access_token_goes_in_the_header() {
        let (server, client) = setup_with(TOKEN).await;
        serve(&server, "/movie/7", ok(json!({}))).await;
        client.collection_of(7).await.unwrap();
        let request = &requests(&server).await[0];
        assert_eq!(request.headers["authorization"], format!("Bearer {TOKEN}"));
        assert_eq!(request.url.query(), None);
    }

    #[tokio::test]
    async fn the_image_request_carries_no_credential() {
        for key in [KEY, TOKEN] {
            let (server, client) = setup_with(key).await;
            let jpeg = ResponseTemplate::new(200).set_body_bytes([0xFF, 0xD8, 0xFF, 0xE0]);
            serve(&server, "/img/a_B-1.jpg", jpeg).await;
            let image = client.poster("/a_B-1.jpg").await.unwrap();
            assert_eq!(image.mime, "image/jpeg");
            let request = &requests(&server).await[0];
            assert_eq!(request.url.query(), None);
            assert!(!request.headers.contains_key("authorization"));
        }
    }

    #[tokio::test]
    async fn an_unsafe_poster_path_sends_no_request() {
        let (server, client) = setup().await;
        for bad in [
            "",
            "/",
            "a.jpg",
            "//host/a.jpg",
            "/a/b.jpg",
            "/a.jpg?x=1",
            "/a.jpg#x",
            "/%2e%2e",
            "/a b.jpg",
            "/\u{e9}.jpg",
        ] {
            let result = client.poster(bad).await;
            assert!(matches!(result, Err(ApiError::NotAnImage)), "{bad}");
        }
        assert!(requests(&server).await.is_empty());
    }

    #[test]
    fn the_wait_follows_retry_after_with_a_maximum() {
        assert_eq!(retry_wait(None, 1), Duration::from_secs(1));
        assert_eq!(retry_wait(None, 2), Duration::from_secs(2));
        assert_eq!(retry_wait(Some("soon"), 2), Duration::from_secs(2));
        assert_eq!(retry_wait(Some("0"), 2), Duration::ZERO);
        assert_eq!(retry_wait(Some("7"), 1), Duration::from_secs(7));
        assert_eq!(retry_wait(Some("30"), 1), Duration::from_secs(30));
        assert_eq!(retry_wait(Some("31"), 1), Duration::from_secs(30));
    }

    #[tokio::test]
    async fn status_429_is_retried_until_success() {
        let (server, client) = setup().await;
        Mock::given(any())
            .respond_with(limited())
            .up_to_n_times(2)
            .mount(&server)
            .await;
        let body = json!({"belongs_to_collection": {"id": 3, "name": "Invented Saga"}});
        serve(&server, "/movie/7", ok(body)).await;
        let found = client.collection_of(7).await.unwrap().unwrap();
        assert_eq!((found.id, found.name.as_str()), (3, "Invented Saga"));
        assert_eq!(requests(&server).await.len(), 3);
    }

    #[tokio::test]
    async fn status_429_stops_after_three_attempts() {
        let (server, client) = setup().await;
        Mock::given(any())
            .respond_with(limited())
            .mount(&server)
            .await;
        let error = client.collection_of(7).await.unwrap_err();
        assert!(matches!(error, ApiError::Status(429)));
        assert_eq!(requests(&server).await.len(), 3);
        let error = client.poster("/a.jpg").await.unwrap_err();
        assert!(matches!(error, ApiError::Status(429)));
        assert_eq!(requests(&server).await.len(), 6);
    }

    #[tokio::test]
    async fn dropping_the_future_cancels_the_wait() {
        let (server, client) = setup().await;
        let template = ResponseTemplate::new(429).insert_header("Retry-After", "30");
        serve(&server, "/movie/7", template).await;
        let limit = Duration::from_millis(500);
        let result = tokio::time::timeout(limit, client.collection_of(7)).await;
        assert!(result.is_err());
        assert_eq!(requests(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn other_failures_are_not_retried() {
        for (status, unauthorized) in [(401, true), (404, false), (500, false)] {
            let (server, client) = setup().await;
            serve(&server, "/movie/7", ResponseTemplate::new(status)).await;
            let error = client.collection_of(7).await.unwrap_err();
            match error {
                ApiError::Unauthorized => assert!(unauthorized),
                ApiError::Status(code) => assert_eq!(code, status),
                other => panic!("unexpected error: {other}"),
            }
            assert_eq!(requests(&server).await.len(), 1);
        }
    }

    #[tokio::test]
    async fn an_error_does_not_contain_the_key() {
        let client =
            TmdbClient::with_base_urls(Secret::new(KEY), "http://127.0.0.1:1", "").unwrap();
        let error = client.collection_of(7).await.unwrap_err();
        assert!(matches!(error, ApiError::Request(_)));
        assert!(!format!("{error} {error:?}").contains(KEY));
    }

    #[tokio::test]
    async fn a_search_with_a_year_returns_the_first_result() {
        let (server, client) = setup().await;
        serve(
            &server,
            "/search/tv",
            ok(json!({"results": [{"id": 5}, {"id": 6}]})),
        )
        .await;
        let found = client.search_show("Lantern Bay (US)", Some(2005)).await;
        assert_eq!(found.unwrap(), Some(5));
        let sent = requests(&server).await;
        assert_eq!(sent.len(), 1);
        assert_eq!(param(&sent[0], "query").as_deref(), Some("Lantern Bay"));
        assert_eq!(
            param(&sent[0], "first_air_date_year").as_deref(),
            Some("2005")
        );
    }

    #[tokio::test]
    async fn an_empty_search_is_repeated_without_the_year() {
        let (server, client) = setup().await;
        Mock::given(query_param("year", "1999"))
            .respond_with(ok(json!({"results": []})))
            .mount(&server)
            .await;
        serve(
            &server,
            "/search/movie",
            ok(json!({"results": [{"id": 9}]})),
        )
        .await;
        let found = client.search_movie("Copper Sky", Some(1999)).await;
        assert_eq!(found.unwrap(), Some(9));
        let sent = requests(&server).await;
        assert_eq!(sent.len(), 2);
        assert_eq!(param(&sent[1], "year"), None);
        assert_eq!(param(&sent[1], "query").as_deref(), Some("Copper Sky"));
    }

    #[tokio::test]
    async fn a_search_without_results_is_none() {
        for body in [json!({"results": []}), json!({"results": null}), json!({})] {
            let (server, client) = setup().await;
            serve(&server, "/search/movie", ok(body)).await;
            assert_eq!(client.search_movie("Copper Sky", None).await.unwrap(), None);
            assert_eq!(requests(&server).await.len(), 1);
        }
    }

    #[test]
    fn one_final_tag_is_removed_from_a_title() {
        for (title, expected) in [
            ("Lantern Bay (2005)", "Lantern Bay"),
            ("Lantern Bay (US)", "Lantern Bay"),
            ("Lantern Bay (NZL)  ", "Lantern Bay"),
            ("Lantern Bay (UK) (2005)", "Lantern Bay (UK)"),
            ("Lantern Bay (Redux)", "Lantern Bay (Redux)"),
            ("Lantern Bay (A)", "Lantern Bay (A)"),
            ("Lantern Bay (ABCD)", "Lantern Bay (ABCD)"),
            ("Lantern Bay (205)", "Lantern Bay (205)"),
            ("(2005) Lantern Bay", "(2005) Lantern Bay"),
            ("(2005)", "(2005)"),
        ] {
            assert_eq!(clean_title(title), expected);
        }
    }

    fn numbers(count: u32) -> BTreeSet<u32> {
        (1..=count).collect()
    }

    fn show_with(seasons: u32) -> Value {
        let seasons: Vec<_> = (1..=seasons).map(|n| json!({"season_number": n})).collect();
        json!({ "seasons": seasons })
    }

    #[tokio::test]
    async fn twenty_seasons_need_one_request() {
        let (server, client) = setup().await;
        let mut body = show_with(20);
        body["season/20"] = json!({"episodes": [{"episode_number": 4}]});
        serve(&server, "/tv/1", ok(body)).await;
        let seasons = client.seasons(1, &numbers(20)).await.unwrap();
        assert_eq!(seasons[19].episodes[0].number, 4);
        let sent = requests(&server).await;
        assert_eq!(sent.len(), 1);
        let expected: Vec<_> = (1..=20).map(|n| format!("season/{n}")).collect();
        assert_eq!(
            param(&sent[0], "append_to_response"),
            Some(expected.join(","))
        );
    }

    #[tokio::test]
    async fn the_twenty_first_season_has_its_own_request() {
        let (server, client) = setup().await;
        serve(&server, "/tv/1", ok(show_with(21))).await;
        let body = json!({"episodes": [{"episode_number": 2}]});
        serve(&server, "/tv/1/season/21", ok(body)).await;
        let seasons = client.seasons(1, &numbers(21)).await.unwrap();
        assert_eq!(seasons[20].episodes[0].number, 2);
        let sent = requests(&server).await;
        assert_eq!(sent.len(), 2);
        let appended = param(&sent[0], "append_to_response").unwrap();
        assert!(appended.ends_with("season/20"));
    }

    #[tokio::test]
    async fn a_further_season_that_tmdb_does_not_list_is_not_requested() {
        let (server, client) = setup().await;
        serve(&server, "/tv/1", ok(show_with(20))).await;
        let seasons = client.seasons(1, &numbers(22)).await.unwrap();
        assert_eq!(seasons.len(), 20);
        assert_eq!(requests(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn every_listed_season_is_returned() {
        let (server, client) = setup().await;
        let body = json!({
            "seasons": [
                {"season_number": 0, "name": "Extras", "air_date": "2999-01-01", "episode_count": 2},
                {"season_number": 1, "name": null, "air_date": ""},
                {"season_number": 2, "name": "", "air_date": "not a date", "episode_count": null},
            ],
            "season/1": {"episodes": [
                {"episode_number": 1, "name": "Arrival", "air_date": "2020-02-29"},
                {"episode_number": 2, "name": null, "air_date": null},
                {"episode_number": 3, "air_date": "2021-02-29"},
            ]},
            "season/2": null,
        });
        serve(&server, "/tv/1", ok(body)).await;
        let seasons = client.seasons(1, &BTreeSet::from([1, 2, 9])).await.unwrap();

        let season = |number, name: &str, air_date, episode_count, episodes| TmdbSeason {
            number,
            name: name.to_owned(),
            air_date,
            episode_count,
            episodes,
        };
        let episode = |number, title: &str, air_date| Episode {
            number,
            title: title.to_owned(),
            air_date,
        };
        let episodes = vec![
            episode(1, "Arrival", Some(day(2020, 2, 29))),
            episode(2, "", None),
            episode(3, "", None),
        ];
        assert_eq!(
            seasons,
            [
                season(0, "Extras", Some(day(2999, 1, 1)), 2, vec![]),
                season(1, "Season 1", None, 0, episodes),
                season(2, "Season 2", None, 0, vec![]),
            ]
        );
        assert_eq!(requests(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn no_requested_season_omits_the_parameter() {
        let (server, client) = setup().await;
        serve(&server, "/tv/1", ok(json!({}))).await;
        assert!(
            client
                .seasons(1, &BTreeSet::new())
                .await
                .unwrap()
                .is_empty()
        );
        let request = &requests(&server).await[0];
        assert_eq!(param(request, "append_to_response"), None);
    }

    #[tokio::test]
    async fn a_film_can_have_no_collection() {
        let (server, client) = setup().await;
        let body = json!({"belongs_to_collection": null});
        serve(&server, "/movie/7", ok(body)).await;
        assert_eq!(client.collection_of(7).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_collection_keeps_the_order_of_the_response() {
        let (server, client) = setup().await;
        let body = json!({
            "name": "Invented Saga",
            "overview": "Three films.",
            "poster_path": "/p.jpg",
            "parts": [
                {"id": 3, "title": "Third", "release_date": "2003-04-05"},
                {"id": 1, "title": "", "original_title": "Premier", "release_date": ""},
                {"id": 2, "title": null},
            ],
        });
        serve(&server, "/collection/4", ok(body)).await;
        let collection = client.collection(4).await.unwrap();
        assert_eq!(collection.name, "Invented Saga");
        assert_eq!(collection.overview, "Three films.");
        assert_eq!(collection.poster_path.as_deref(), Some("/p.jpg"));
        let movies: Vec<_> = collection
            .movies
            .iter()
            .map(|m| (m.id, m.title.as_str(), m.release_date))
            .collect();
        assert_eq!(
            movies,
            [
                (3, "Third", Some(day(2003, 4, 5))),
                (1, "Premier", None),
                (2, "Untitled", None),
            ]
        );
    }

    #[tokio::test]
    async fn a_collection_with_missing_fields_is_accepted() {
        let (server, client) = setup().await;
        serve(&server, "/collection/4", ok(json!({"poster_path": null}))).await;
        let collection = client.collection(4).await.unwrap();
        assert_eq!(collection.name, "");
        assert_eq!(collection.overview, "");
        assert_eq!(collection.poster_path, None);
        assert!(collection.movies.is_empty());
    }
}
