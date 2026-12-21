//! The Plex Media Server client. The wire format does not leave this file.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use reqwest::header::{ACCEPT, HeaderValue};
use reqwest::{Client, RequestBuilder, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::http::{self, ApiError, Image};
use crate::models::LibraryItem;
use crate::secret::Secret;

const TIMEOUT: Duration = Duration::from_secs(30);
const PAGE_SIZE: usize = 500;
const POSTER_WIDTH: u32 = 400;
const POSTER_HEIGHT: u32 = 600;
const TOKEN_HEADER: &str = "X-Plex-Token";

#[derive(Clone)]
pub struct PlexClient {
    http: Client,
    server_url: Url,
    token: HeaderValue,
}

impl PlexClient {
    pub fn new(server_url: Url, token: &Secret) -> Result<Self, ApiError> {
        // A token that cannot be a header value cannot be a valid Plex token.
        let mut token =
            HeaderValue::from_str(token.expose()).map_err(|_| ApiError::Unauthorized)?;
        token.set_sensitive(true);
        Ok(Self {
            // A proxy would receive the token in clear text if the server URL is `http`.
            http: http::client(TIMEOUT).no_proxy().build()?,
            server_url,
            token,
        })
    }

    pub async fn shows(&self) -> Result<Vec<LibraryItem>, ApiError> {
        self.library("show", "2").await
    }

    pub async fn movies(&self) -> Result<Vec<LibraryItem>, ApiError> {
        self.library("movie", "1").await
    }

    /// Maps each season number to the episode numbers on the server.
    pub async fn owned_episodes(
        &self,
        show_id: u64,
    ) -> Result<BTreeMap<u32, BTreeSet<u32>>, ApiError> {
        let id = show_id.to_string();
        let episodes: Vec<Leaf> = self
            .all_pages(&["library", "metadata", &id, "allLeaves"], &[])
            .await?;
        let mut owned = BTreeMap::<u32, BTreeSet<u32>>::new();
        for episode in episodes {
            if let (Some(season), Some(number)) = (episode.season, episode.number) {
                owned.entry(season).or_default().insert(number);
            }
        }
        Ok(owned)
    }

    pub async fn poster(&self, thumb: &str) -> Result<Image, ApiError> {
        // `thumb` comes from a response. It must be a path on the server, not a different host.
        if !thumb.starts_with('/') || thumb.starts_with("//") {
            return Err(ApiError::NotAnImage);
        }
        let response = self
            .get(&["photo", ":", "transcode"])
            .query(&[("url", thumb)])
            .query(&[("width", POSTER_WIDTH), ("height", POSTER_HEIGHT)])
            .query(&[("minSize", 1), ("upscale", 1)])
            .send()
            .await?;
        http::read_image(response).await
    }

    /// Reads every section of one type, sorted by the sort title.
    async fn library(
        &self,
        section_type: &str,
        item_type: &str,
    ) -> Result<Vec<LibraryItem>, ApiError> {
        let response = self
            .get(&["library", "sections"])
            .header(ACCEPT, "application/json")
            .send()
            .await?;
        let sections = http::read_json::<Envelope<Sections>>(response)
            .await?
            .container
            .directory;

        let mut items = Vec::new();
        for section in sections {
            if section.kind.as_deref() != Some(section_type) {
                continue;
            }
            let key = match section.key {
                Some(Value::String(key)) => key,
                Some(Value::Number(key)) => key.to_string(),
                _ => continue,
            };
            // A URL drops dot segments, so such a key would request a different path.
            if matches!(key.as_str(), "" | "." | "..") {
                continue;
            }
            let page_items: Vec<Metadata> = self
                .all_pages(
                    &["library", "sections", &key, "all"],
                    &[("type", item_type), ("includeGuids", "1")],
                )
                .await?;
            items.extend(page_items.into_iter().filter_map(library_item));
        }
        items.sort_by_cached_key(|(sort_title, _)| sort_title.to_lowercase());
        Ok(items.into_iter().map(|(_, item)| item).collect())
    }

    async fn all_pages<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Vec<T>, ApiError> {
        let mut items = Vec::new();
        loop {
            let response = self
                .get(path)
                .query(query)
                .header(ACCEPT, "application/json")
                .header("X-Plex-Container-Start", items.len())
                .header("X-Plex-Container-Size", PAGE_SIZE)
                .send()
                .await?;
            let page = http::read_json::<Envelope<Page<T>>>(response)
                .await?
                .container;
            let received = page.metadata.len();
            items.extend(page.metadata);
            // Without a total, the first page is the full result.
            if received == 0 || page.total_size.is_none_or(|total| items.len() >= total) {
                return Ok(items);
            }
        }
    }

    /// Adds the path to the path of the server URL, which a reverse proxy can set.
    fn get(&self, path: &[&str]) -> RequestBuilder {
        let mut url = self.server_url.clone();
        // This fails only for a URL that is not HTTP, and then the request fails.
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.pop_if_empty().extend(path);
        }
        self.http.get(url).header(TOKEN_HEADER, self.token.clone())
    }
}

/// Returns the sort title with the item, or `None` if the item has no usable ID.
fn library_item(metadata: Metadata) -> Option<(String, LibraryItem)> {
    let id = match metadata.rating_key? {
        Value::String(key) => key.parse().ok()?,
        key => key.as_u64()?,
    };
    let tmdb_id = metadata
        .guids
        .unwrap_or_default()
        .iter()
        .find_map(|guid| guid.id.as_deref()?.strip_prefix("tmdb://")?.parse().ok());
    let title = metadata.title.unwrap_or_else(|| "Untitled".to_owned());
    let sort_title = metadata
        .title_sort
        .filter(|sort_title| !sort_title.is_empty())
        .unwrap_or_else(|| title.clone());
    let item = LibraryItem {
        id,
        title,
        year: metadata.year,
        summary: metadata.summary.unwrap_or_default(),
        tmdb_id,
        thumb: metadata.thumb,
    };
    Some((sort_title, item))
}

/// A value of the wrong type counts as absent, so that one bad item does not fail the library.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(rename = "MediaContainer")]
    container: T,
}

#[derive(Deserialize)]
struct Sections {
    #[serde(rename = "Directory", default)]
    directory: Vec<Section>,
}

#[derive(Deserialize)]
struct Section {
    key: Option<Value>,
    #[serde(rename = "type", default, deserialize_with = "lenient")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Page<T> {
    #[serde(rename = "totalSize", default, deserialize_with = "lenient")]
    total_size: Option<usize>,
    #[serde(rename = "Metadata", default = "Vec::new")]
    metadata: Vec<T>,
}

#[derive(Deserialize)]
struct Metadata {
    #[serde(rename = "ratingKey")]
    rating_key: Option<Value>,
    #[serde(default, deserialize_with = "lenient")]
    title: Option<String>,
    #[serde(rename = "titleSort", default, deserialize_with = "lenient")]
    title_sort: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    year: Option<i16>,
    #[serde(default, deserialize_with = "lenient")]
    summary: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    thumb: Option<String>,
    #[serde(rename = "Guid", default, deserialize_with = "lenient")]
    guids: Option<Vec<Guid>>,
}

#[derive(Deserialize)]
struct Guid {
    id: Option<String>,
}

#[derive(Deserialize)]
struct Leaf {
    #[serde(rename = "parentIndex", default, deserialize_with = "lenient")]
    season: Option<u32>,
    #[serde(rename = "index", default, deserialize_with = "lenient")]
    number: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{any, header, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TOKEN: &str = "test-token";
    const JPEG: [u8; 4] = [0xFF, 0xD8, 0xFF, 0xE0];

    fn plex(url: &str) -> PlexClient {
        PlexClient::new(Url::parse(url).unwrap(), &Secret::new(TOKEN)).unwrap()
    }

    fn container(value: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({ "MediaContainer": value }))
    }

    async fn serve(server: &MockServer, route: &str, value: Value) {
        Mock::given(path(route))
            .respond_with(container(value))
            .mount(server)
            .await;
    }

    async fn serve_sections(server: &MockServer, sections: Value) {
        serve(
            server,
            "/library/sections",
            json!({ "Directory": sections }),
        )
        .await;
    }

    async fn one_show_section(items: Value) -> MockServer {
        let server = MockServer::start().await;
        serve_sections(&server, json!([{ "key": "1", "type": "show" }])).await;
        serve(
            &server,
            "/library/sections/1/all",
            json!({ "Metadata": items }),
        )
        .await;
        server
    }

    fn titles(items: &[LibraryItem]) -> Vec<&str> {
        items.iter().map(|item| item.title.as_str()).collect()
    }

    #[tokio::test]
    async fn every_section_of_the_type_is_read_and_sorted() {
        let server = MockServer::start().await;
        serve_sections(
            &server,
            json!([
                { "key": "1", "type": "show" },
                { "key": "2", "type": "movie" },
                { "key": 3, "type": "show" },
            ]),
        )
        .await;
        for (route, item_type, items) in [
            (
                "/library/sections/1/all",
                "2",
                json!([
                    { "ratingKey": "10", "title": "zebra Road" },
                    { "ratingKey": "11", "title": "The Lantern", "titleSort": "Lantern" },
                ]),
            ),
            (
                "/library/sections/3/all",
                "2",
                json!([{ "ratingKey": 12, "title": "Amber Coast", "titleSort": "" }]),
            ),
            (
                "/library/sections/2/all",
                "1",
                json!([{ "ratingKey": "20", "title": "Paper Moon Pier" }]),
            ),
        ] {
            Mock::given(path(route))
                .and(query_param("type", item_type))
                .and(query_param("includeGuids", "1"))
                .respond_with(container(json!({ "Metadata": items })))
                .expect(1)
                .mount(&server)
                .await;
        }
        let client = plex(&server.uri());

        let shows = client.shows().await.unwrap();
        assert_eq!(titles(&shows), ["Amber Coast", "The Lantern", "zebra Road"]);
        let movies = client.movies().await.unwrap();
        assert_eq!(titles(&movies), ["Paper Moon Pier"]);
    }

    #[tokio::test]
    async fn all_pages_are_read_by_the_number_of_items_that_arrived() {
        let server = MockServer::start().await;
        serve_sections(&server, json!([{ "key": "1", "type": "movie" }])).await;
        for (start, ids) in [("0", vec![1, 2]), ("2", vec![3, 4]), ("4", vec![5])] {
            let items: Vec<Value> = ids.iter().map(|id| json!({ "ratingKey": id })).collect();
            Mock::given(path("/library/sections/1/all"))
                .and(header("X-Plex-Container-Start", start))
                .and(header("X-Plex-Container-Size", "500"))
                .respond_with(container(json!({ "totalSize": 5, "Metadata": items })))
                .expect(1)
                .mount(&server)
                .await;
        }

        let movies = plex(&server.uri()).movies().await.unwrap();
        let ids: Vec<u64> = movies.iter().map(|movie| movie.id).collect();
        assert_eq!(ids, [1, 2, 3, 4, 5]);
    }

    #[tokio::test]
    async fn an_empty_page_ends_the_paging() {
        let server = MockServer::start().await;
        Mock::given(header("X-Plex-Container-Start", "0"))
            .respond_with(container(json!({
                "totalSize": 9,
                "Metadata": [{ "parentIndex": 1, "index": 1 }],
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(header("X-Plex-Container-Start", "1"))
            .respond_with(container(json!({ "totalSize": 9 })))
            .expect(1)
            .mount(&server)
            .await;

        let owned = plex(&server.uri()).owned_episodes(7).await.unwrap();
        assert_eq!(owned, BTreeMap::from([(1, BTreeSet::from([1]))]));
    }

    #[tokio::test]
    async fn without_a_total_the_first_page_is_the_result() {
        let server = MockServer::start().await;
        Mock::given(path("/library/metadata/7/allLeaves"))
            .respond_with(container(json!({
                "Metadata": [{ "parentIndex": 1, "index": 1 }],
            })))
            .expect(1)
            .mount(&server)
            .await;

        let owned = plex(&server.uri()).owned_episodes(7).await.unwrap();
        assert_eq!(owned.len(), 1);
    }

    #[tokio::test]
    async fn an_empty_library_gives_no_items() {
        let server = MockServer::start().await;
        serve(&server, "/library/sections", json!({ "size": 0 })).await;
        assert!(plex(&server.uri()).shows().await.unwrap().is_empty());

        let server = MockServer::start().await;
        serve_sections(&server, json!([{ "key": "1", "type": "show" }])).await;
        serve(
            &server,
            "/library/sections/1/all",
            json!({ "totalSize": 0 }),
        )
        .await;
        assert!(plex(&server.uri()).shows().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_tmdb_id_is_the_first_valid_tmdb_guid() {
        let server = one_show_section(json!([
            {
                "ratingKey": "1", "title": "A",
                "Guid": [
                    { "id": "tvdb://456" }, {}, { "id": "tmdb://x" },
                    { "id": "tmdb://123" }, { "id": "tmdb://789" },
                ],
            },
            { "ratingKey": "2", "title": "B", "Guid": [{ "id": "imdb://tt1" }] },
        ]))
        .await;

        let shows = plex(&server.uri()).shows().await.unwrap();
        assert_eq!(shows[0].tmdb_id, Some(123));
        assert_eq!(shows[1].tmdb_id, None);
    }

    #[tokio::test]
    async fn an_incomplete_item_does_not_fail_the_library() {
        let server = one_show_section(json!([
            { "title": "No key" },
            { "ratingKey": "abc", "title": "Bad key" },
            { "ratingKey": -1, "title": "Negative key" },
            { "ratingKey": "1" },
            {
                "ratingKey": "2", "title": "Wrong types", "year": "soon",
                "summary": 5, "thumb": null, "Guid": "none",
            },
            {
                "ratingKey": "3", "title": "Complete", "year": 2001,
                "summary": "A story.", "thumb": "/library/metadata/3/thumb/1",
            },
        ]))
        .await;

        let shows = plex(&server.uri()).shows().await.unwrap();
        assert_eq!(titles(&shows), ["Complete", "Untitled", "Wrong types"]);
        assert_eq!(shows[0].year, Some(2001));
        assert_eq!(shows[0].summary, "A story.");
        assert_eq!(
            shows[0].thumb.as_deref(),
            Some("/library/metadata/3/thumb/1")
        );
        let bare = LibraryItem {
            id: 2,
            title: "Wrong types".to_owned(),
            year: None,
            summary: String::new(),
            tmdb_id: None,
            thumb: None,
        };
        assert_eq!(shows[2], bare);
    }

    #[tokio::test]
    async fn a_section_key_is_one_encoded_path_segment() {
        let server = MockServer::start().await;
        serve_sections(
            &server,
            json!([
                { "key": "..", "type": "show" },
                { "type": "show" },
                { "key": "a/b?c", "type": "show" },
            ]),
        )
        .await;
        serve(&server, "/library/sections/a%2Fb%3Fc/all", json!({})).await;

        assert!(plex(&server.uri()).shows().await.unwrap().is_empty());
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn owned_episodes_are_grouped_by_season() {
        let server = MockServer::start().await;
        for (start, episodes) in [
            (
                "0",
                json!([
                    { "parentIndex": 0, "index": 1 },
                    { "parentIndex": 1, "index": 2 },
                    { "parentIndex": 1 },
                    { "index": 3 },
                ]),
            ),
            (
                "4",
                json!([
                    { "parentIndex": 1, "index": 1 },
                    { "parentIndex": -1, "index": 1 },
                    { "parentIndex": 2, "index": -1 },
                    { "parentIndex": 2, "index": 4_294_967_296_u64 },
                ]),
            ),
        ] {
            Mock::given(path("/library/metadata/7/allLeaves"))
                .and(header("X-Plex-Container-Start", start))
                .respond_with(container(json!({ "totalSize": 8, "Metadata": episodes })))
                .expect(1)
                .mount(&server)
                .await;
        }

        let owned = plex(&server.uri()).owned_episodes(7).await.unwrap();
        let expected = BTreeMap::from([(0, BTreeSet::from([1])), (1, BTreeSet::from([1, 2]))]);
        assert_eq!(owned, expected);
    }

    #[tokio::test]
    async fn the_path_of_the_server_url_is_kept() {
        let server = MockServer::start().await;
        serve(&server, "/plex/library/sections", json!({})).await;
        serve(&server, "/plex/library/metadata/7/allLeaves", json!({})).await;
        Mock::given(path("/plex/photo/:/transcode"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(JPEG))
            .mount(&server)
            .await;

        for suffix in ["/plex", "/plex/"] {
            let client = plex(&format!("{}{suffix}", server.uri()));
            client.shows().await.unwrap();
            client.owned_episodes(7).await.unwrap();
            client.poster("/thumb").await.unwrap();
        }
    }

    #[tokio::test]
    async fn the_token_is_in_the_header_and_not_in_the_url() {
        let server = MockServer::start().await;
        serve(&server, "/library/sections", json!({})).await;
        serve(&server, "/library/metadata/7/allLeaves", json!({})).await;
        Mock::given(path("/photo/:/transcode"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(JPEG))
            .mount(&server)
            .await;
        let client = plex(&server.uri());
        client.movies().await.unwrap();
        client.owned_episodes(7).await.unwrap();
        client.poster("/thumb").await.unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 3);
        for request in requests {
            assert_eq!(request.headers[TOKEN_HEADER], TOKEN);
            assert!(!request.url.as_str().contains(TOKEN));
        }
        assert!(client.token.is_sensitive());
    }

    #[tokio::test]
    async fn a_poster_is_requested_with_an_encoded_thumb() {
        let server = MockServer::start().await;
        let thumb = "/library/metadata/3/thumb/1?a=b&width=9";
        Mock::given(path("/photo/:/transcode"))
            .and(query_param("url", thumb))
            .and(query_param("width", "400"))
            .and(query_param("height", "600"))
            .and(query_param("minSize", "1"))
            .and(query_param("upscale", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(JPEG))
            .expect(1)
            .mount(&server)
            .await;

        let image = plex(&server.uri()).poster(thumb).await.unwrap();
        assert_eq!(image.mime, "image/jpeg");
        assert_eq!(image.bytes, JPEG);
    }

    #[tokio::test]
    async fn a_thumb_that_is_not_a_server_path_makes_no_request() {
        let server = MockServer::start().await;
        let client = plex(&server.uri());
        for thumb in [
            "",
            "thumb",
            "//example.invalid/a",
            "http://example.invalid/a",
        ] {
            let error = client.poster(thumb).await.unwrap_err();
            assert!(matches!(error, ApiError::NotAnImage), "{thumb}");
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn status_401_is_reported_and_not_retried() {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(401))
            .expect(3)
            .mount(&server)
            .await;
        let client = plex(&server.uri());

        assert!(matches!(client.shows().await, Err(ApiError::Unauthorized)));
        assert!(matches!(
            client.owned_episodes(7).await,
            Err(ApiError::Unauthorized)
        ));
        assert!(matches!(
            client.poster("/thumb").await,
            Err(ApiError::Unauthorized)
        ));
    }

    #[test]
    fn a_token_that_is_not_a_header_value_is_rejected() {
        let url = Url::parse("http://127.0.0.1:1").unwrap();
        let result = PlexClient::new(url, &Secret::new("test\ntoken"));
        assert!(matches!(result, Err(ApiError::Unauthorized)));
    }

    /// The proxy variables apply to a whole process, so
    /// this test starts itself again with a proxy.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_token_does_not_go_to_a_proxy() {
        const CHILD: &str = "PLEX_PROXY_TEST";
        if std::env::var_os(CHILD).is_some() {
            let url = Url::parse("http://127.0.0.1:1").unwrap();
            let client = PlexClient::new(url, &Secret::new("test-token")).unwrap();
            assert!(client.shows().await.is_err());
            return;
        }
        let proxy = MockServer::start().await;
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "plex::tests::the_token_does_not_go_to_a_proxy"])
            .env(CHILD, "1")
            .env("HTTP_PROXY", proxy.uri())
            .env_remove("NO_PROXY")
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        assert!(proxy.received_requests().await.unwrap().is_empty());
    }
}
