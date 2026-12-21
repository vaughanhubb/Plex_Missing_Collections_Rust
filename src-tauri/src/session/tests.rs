use std::time::{Duration, Instant};

use futures_util::future::join_all;
use jiff::civil::date;
use serde_json::{Value, json};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::config::ConfigError;
use crate::scanner::tests::{Servers, fail, item, part, serve, simple_season, with_thumb};

const JPEG: [u8; 4] = [0xFF, 0xD8, 0xFF, 0xE0];
const TRANSCODE: &str = "/photo/:/transcode";

type Connect = Result<(PlexClient, TmdbClient), CommandError>;

async fn run_scan(session: &Session, connect: impl Future<Output = Connect>) -> Vec<Value> {
    let mut messages = Vec::new();
    session
        .scan(connect, date(2020, 6, 15), |message| {
            messages.push(serde_json::to_value(message).unwrap());
        })
        .await;
    messages
}

async fn connected(servers: &Servers) -> Connect {
    Ok(servers.clients())
}

/// One show (ID 1) and one collection (ID 50), each with a poster on Plex.
async fn library() -> Servers {
    let show = with_thumb(item(1, "Amber Harbour", 100), "/thumb/show");
    let film = with_thumb(item(2, "Copper Road", 10), "/thumb/film");
    let servers = Servers::with_library(vec![show], vec![film]).await;
    servers.episodes(1, &[(1, 1)]).await;
    servers.tmdb_show(100, vec![simple_season(1)]).await;
    servers.film(10, Some((50, "Road Films"))).await;
    let parts = vec![part(10, "Copper Road", Some("2001-01-01"))];
    servers
        .collection(50, "Road Films", Some("/road.jpg"), parts)
        .await;
    servers
}

/// The Plex server answers after 30 seconds.
async fn slow_library() -> Servers {
    let servers = Servers::with_library(vec![], vec![]).await;
    Mock::given(path("/library/sections"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(30)))
        .with_priority(1)
        .mount(&servers.plex)
        .await;
    servers
}

async fn serve_image(server: &MockServer, delay: Duration) {
    let image = ResponseTemplate::new(200)
        .set_body_bytes(JPEG)
        .set_delay(delay);
    serve(server, TRANSCODE, image).await;
}

fn finished(outcome: &str) -> Value {
    json!({ "type": "finished", "outcome": outcome, "error": null })
}

fn assert_one_finished_last(messages: &[Value]) {
    let count = messages.iter().filter(|m| m["type"] == "finished").count();
    assert_eq!(count, 1);
    assert_eq!(messages.last().unwrap()["type"], "finished");
}

#[tokio::test]
async fn a_completed_scan_ends_with_finished() {
    let servers = library().await;
    let messages = run_scan(&Session::default(), connected(&servers)).await;
    assert_one_finished_last(&messages);
    assert_eq!(messages.last(), Some(&finished("completed")));
    assert_eq!(messages[0]["type"], "total");
    // The poster sources are not part of the message.
    let show = messages.iter().find(|m| m["type"] == "show").unwrap();
    assert_eq!(show.as_object().unwrap().len(), 2);
}

#[tokio::test]
async fn missing_settings_and_a_rejected_token_are_failed_outcomes() {
    let session = Session::default();
    let missing = async { Err(ConfigError::MissingPlexToken.into()) };
    let messages = run_scan(&session, missing).await;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["outcome"], "failed");
    assert_eq!(messages[0]["error"]["code"], "missingPlexToken");

    let servers = library().await;
    fail(&servers.plex, "/library/sections", 401).await;
    let messages = run_scan(&session, connected(&servers)).await;
    assert_one_finished_last(&messages);
    assert_eq!(
        messages.last(),
        Some(&json!({
            "type": "finished",
            "outcome": "failed",
            "error": {
                "code": "plexUnauthorized",
                "message": "Plex rejected the token. Check the Plex token in Settings.",
            },
        }))
    );
}

#[tokio::test]
async fn cancel_ends_a_slow_scan_and_a_slow_settings_read() {
    let session = Session::default();
    session.cancel();
    let servers = slow_library().await;
    let cancel = async || {
        tokio::time::sleep(Duration::from_millis(100)).await;
        session.cancel();
    };

    let start = Instant::now();
    let (messages, ()) = tokio::join!(run_scan(&session, connected(&servers)), cancel());
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(messages, [finished("cancelled")]);

    let settings = std::future::pending();
    let (messages, ()) = tokio::join!(run_scan(&session, settings), cancel());
    assert_eq!(messages, [finished("cancelled")]);
}

#[tokio::test]
async fn a_second_scan_cancels_the_first_and_can_still_be_cancelled() {
    let session = Session::default();
    let servers = slow_library().await;
    let start = Instant::now();
    let (first, second, ()) = tokio::join!(
        run_scan(&session, connected(&servers)),
        run_scan(&session, connected(&servers)),
        async {
            // The first scan has ended by now.
            tokio::time::sleep(Duration::from_millis(100)).await;
            session.cancel();
        }
    );
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(first, [finished("cancelled")]);
    assert_eq!(second, [finished("cancelled")]);
}

#[tokio::test]
async fn poster_sources_exist_when_the_result_arrives() {
    let servers = library().await;
    let session = Session::default();
    let mut found = Vec::new();
    session
        .scan(connected(&servers), date(2020, 6, 15), |message| {
            let key = match &message {
                Message::Progress(ScanEvent::Show { result, .. }) => (Kind::Show, result.id),
                Message::Progress(ScanEvent::Collection { result, .. }) => {
                    (Kind::Collection, result.id)
                }
                _ => return,
            };
            let posters = Arc::clone(&lock(&session.current).posters);
            found.push((key, lock(&posters.sources).contains_key(&key)));
        })
        .await;
    assert_eq!(
        found,
        [((Kind::Show, 1), true), ((Kind::Collection, 50), true)]
    );
}

#[tokio::test]
async fn a_poster_comes_from_the_first_source_that_works() {
    let servers = library().await;
    serve_image(&servers.plex, Duration::ZERO).await;
    let session = Session::default();
    assert_eq!(session.poster(Kind::Show, 1).await, None);
    run_scan(&session, connected(&servers)).await;

    assert_eq!(
        session.poster(Kind::Show, 1).await.unwrap().mime,
        "image/jpeg"
    );
    // The TMDb image is not served, so the Plex thumb is used.
    let image = session.poster(Kind::Collection, 50).await.unwrap();
    assert_eq!(image.bytes, JPEG);
    assert!(
        servers
            .tmdb
            .received_requests()
            .await
            .unwrap()
            .iter()
            .any(|request| request.url.path() == "/road.jpg")
    );
    assert_eq!(session.poster(Kind::Show, 50).await, None);
    assert_eq!(session.poster(Kind::Collection, 1).await, None);
}

#[tokio::test]
async fn a_poster_without_a_working_source_gives_nothing() {
    let servers = library().await;
    let session = Session::default();
    run_scan(&session, connected(&servers)).await;
    assert_eq!(session.poster(Kind::Collection, 50).await, None);
}

#[tokio::test]
async fn at_most_8_posters_are_downloaded_at_the_same_time() {
    let delay = Duration::from_millis(200);
    let servers = library().await;
    serve_image(&servers.plex, delay).await;
    let session = Session::default();
    run_scan(&session, connected(&servers)).await;

    let start = Instant::now();
    let downloads = (0..MAX_POSTER_DOWNLOADS + 1).map(|_| session.poster(Kind::Show, 1));
    assert!(join_all(downloads).await.iter().all(Option::is_some));
    assert!(start.elapsed() >= delay * 2);
}
