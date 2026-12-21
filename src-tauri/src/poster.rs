//! The `poster` protocol: `http://poster.localhost/<kind>/<id>` in the page.

use tauri::http::{HeaderValue, Response, StatusCode, header};

use crate::session::{Kind, Session};

/// The request comes from the page, so only these two forms are accepted.
fn parse_path(path: &str) -> Option<(Kind, u64)> {
    let (kind, id) = path.strip_prefix('/')?.split_once('/')?;
    let kind = match kind {
        "show" => Kind::Show,
        "collection" => Kind::Collection,
        _ => return None,
    };
    // `parse` alone would accept a plus sign.
    if !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some((kind, id.parse().ok()?))
}

pub async fn respond(session: &Session, path: &str) -> Response<Vec<u8>> {
    let image = match parse_path(path) {
        Some((kind, id)) => session.poster(kind, id).await,
        None => None,
    };
    let Some(image) = image else {
        let mut response = Response::new(Vec::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        return response;
    };
    let mut response = Response::new(image.bytes);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(image.mime));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_kind_and_a_number_are_accepted() {
        assert_eq!(parse_path("/show/1"), Some((Kind::Show, 1)));
        assert_eq!(
            parse_path("/collection/18446744073709551615"),
            Some((Kind::Collection, u64::MAX))
        );
        for path in [
            "",
            "/",
            "show/1",
            "/show",
            "/show/",
            "/show/-1",
            "/show/+1",
            "/show/1/2",
            "/show/1/",
            "/movie/1",
            "/show/abc",
            "/show/%31",
            "/sho%77/1",
            "/show%2F1",
            "//show/1",
            "/collection/18446744073709551616",
        ] {
            assert_eq!(parse_path(path), None, "{path}");
        }
    }

    #[tokio::test]
    async fn an_unknown_poster_is_404_without_a_body() {
        for path in ["/show/1", "/movie/1"] {
            let response = respond(&Session::default(), path).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            assert!(response.body().is_empty());
        }
    }
}
