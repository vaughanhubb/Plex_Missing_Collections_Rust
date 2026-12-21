//! The HTTP rules that the Plex and TMDb clients share.

use std::time::Duration;

use reqwest::{ClientBuilder, Response, StatusCode, redirect};
use serde::de::DeserializeOwned;

const MAX_JSON_BYTES: usize = 32 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;

/// A failed request. No variant contains a URL, because a URL can contain the TMDb key.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("the credential was rejected")]
    Unauthorized,
    #[error("the server returned status {0}")]
    Status(u16),
    #[error("the request failed: {0}")]
    Request(#[source] reqwest::Error),
    #[error("the response is larger than {0} bytes")]
    TooLarge(usize),
    #[error("the response has an unexpected format: {0}")]
    Format(#[source] serde_json::Error),
    #[error("the response is not a JPEG, PNG or WebP image")]
    NotAnImage,
}

impl From<reqwest::Error> for ApiError {
    fn from(error: reqwest::Error) -> Self {
        Self::Request(error.without_url())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// Redirects are off, because a redirect could send a credential to a different host.
pub fn client(timeout: Duration) -> ClientBuilder {
    ClientBuilder::new()
        .timeout(timeout)
        .redirect(redirect::Policy::none())
}

pub fn check_status(response: Response) -> Result<Response, ApiError> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err(ApiError::Unauthorized),
        status => Err(ApiError::Status(status.as_u16())),
    }
}

/// Checks the status, then reads the body as JSON.
pub async fn read_json<T: DeserializeOwned>(response: Response) -> Result<T, ApiError> {
    let body = read_limited(check_status(response)?, MAX_JSON_BYTES).await?;
    serde_json::from_slice(&body).map_err(ApiError::Format)
}

/// Checks the status, then reads the body as an image. The type comes from the data, not from the header.
pub async fn read_image(response: Response) -> Result<Image, ApiError> {
    let bytes = read_limited(check_status(response)?, MAX_IMAGE_BYTES).await?;
    let mime = image_type(&bytes).ok_or(ApiError::NotAnImage)?;
    Ok(Image { mime, bytes })
}

async fn read_limited(mut response: Response, limit: usize) -> Result<Vec<u8>, ApiError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > limit {
            return Err(ApiError::TooLarge(limit));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::any};

    async fn respond(template: ResponseTemplate) -> (MockServer, Response) {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(template)
            .mount(&server)
            .await;
        let client = client(Duration::from_secs(5)).build().unwrap();
        let response = client.get(server.uri()).send().await.unwrap();
        (server, response)
    }

    #[tokio::test]
    async fn an_error_does_not_contain_the_url() {
        let error = client(Duration::from_secs(5))
            .build()
            .unwrap()
            .get("http://127.0.0.1:1/movie?api_key=test-key")
            .send()
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("test-key"),
            "the guard is needed"
        );
        let error = ApiError::from(error);
        assert!(!format!("{error} {error:?}").contains("test-key"));
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let template = ResponseTemplate::new(302).insert_header("Location", "http://127.0.0.1:1/");
        let (_server, response) = respond(template).await;
        let error = read_json::<serde_json::Value>(response).await.unwrap_err();
        assert!(matches!(error, ApiError::Status(302)));
    }

    #[tokio::test]
    async fn status_401_is_a_rejected_credential() {
        let (_server, response) = respond(ResponseTemplate::new(401)).await;
        let error = read_json::<serde_json::Value>(response).await.unwrap_err();
        assert!(matches!(error, ApiError::Unauthorized));
    }

    #[tokio::test]
    async fn a_body_over_the_limit_is_rejected() {
        let template = || ResponseTemplate::new(200).set_body_bytes(vec![0; 11]);
        let (_server, response) = respond(template()).await;
        assert!(matches!(
            read_limited(response, 10).await,
            Err(ApiError::TooLarge(10))
        ));
        let (_server, response) = respond(template()).await;
        assert_eq!(read_limited(response, 11).await.unwrap().len(), 11);
    }

    #[tokio::test]
    async fn only_known_image_data_is_accepted() {
        let jpeg = ResponseTemplate::new(200).set_body_bytes([0xFF, 0xD8, 0xFF, 0xE0]);
        let (_server, response) = respond(jpeg).await;
        assert_eq!(read_image(response).await.unwrap().mime, "image/jpeg");

        let svg = ResponseTemplate::new(200).set_body_raw("<svg/>", "image/png");
        let (_server, response) = respond(svg).await;
        assert!(matches!(
            read_image(response).await,
            Err(ApiError::NotAnImage)
        ));
        assert_eq!(image_type(b"RIFF1234WEBPVP8 "), Some("image/webp"));
        assert_eq!(image_type(b"RIFF1234WAVE"), None);
        assert_eq!(image_type(b"\x89PNG\r\n\x1a\n"), Some("image/png"));
    }
}
