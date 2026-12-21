//! The error that the page receives.

use serde::Serialize;

use crate::config::ConfigError;
use crate::http::ApiError;
use crate::scanner::ScanError;

/// `code` is stable. `message` is fixed text that the page displays: it contains no URL, path,
/// title or credential.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CommandError {
    pub code: &'static str,
    pub message: String,
}

impl CommandError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn browser() -> Self {
        Self::new(
            "browser",
            "The TMDb page could not be opened. Check that Windows has a default browser.",
        )
    }
}

impl From<ConfigError> for CommandError {
    fn from(error: ConfigError) -> Self {
        let (code, message) = match error {
            ConfigError::InvalidUrl => (
                "invalidUrl",
                "Check the server URL in Settings. It must be an http or https address without a \
                 user name, password, query or fragment.",
            ),
            ConfigError::InvalidCredential => (
                "invalidCredential",
                "Check the Plex token and the TMDb key. One is too long or contains a character \
                 that is not permitted.",
            ),
            ConfigError::MissingUrl => ("missingUrl", "Enter the server URL in Settings."),
            ConfigError::MissingPlexToken => {
                ("missingPlexToken", "Enter your Plex token in Settings.")
            }
            ConfigError::MissingTmdbKey => ("missingTmdbKey", "Enter your TMDb key in Settings."),
            ConfigError::Store => (
                "credentialStore",
                "Windows Credential Manager failed. Check that it is available, then try again.",
            ),
            ConfigError::File(_) => (
                "settingsFile",
                "The settings could not be saved. Check that your user folder is writable.",
            ),
        };
        Self::new(code, message)
    }
}

impl From<ScanError> for CommandError {
    fn from(error: ScanError) -> Self {
        match error {
            ScanError::Plex(ApiError::Unauthorized) => Self::new(
                "plexUnauthorized",
                "Plex rejected the token. Check the Plex token in Settings.",
            ),
            ScanError::Tmdb(ApiError::Unauthorized) => Self::new(
                "tmdbUnauthorized",
                "TMDb rejected the key. Check the TMDb key in Settings.",
            ),
            ScanError::Plex(ApiError::Status(status)) => Self::new(
                "plexFailed",
                format!(
                    "Plex returned status {status}. Check the server URL and that the server \
                     is running."
                ),
            ),
            ScanError::Plex(_) => Self::new(
                "plexFailed",
                "Plex did not answer correctly. Check the server URL and that the server is \
                 running.",
            ),
            ScanError::Tmdb(ApiError::Status(status)) => Self::new(
                "tmdbFailed",
                format!("TMDb returned status {status}. Try again later."),
            ),
            ScanError::Tmdb(_) => Self::new(
                "tmdbFailed",
                "TMDb did not answer correctly. Check your internet connection, then try again.",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn request_error() -> ApiError {
        let error = crate::http::client(std::time::Duration::from_secs(5))
            .build()
            .unwrap()
            .get("http://127.0.0.1:1/movie?api_key=test-key")
            .send()
            .await
            .unwrap_err();
        ApiError::from(error)
    }

    #[tokio::test]
    async fn each_error_has_its_code_and_a_message_without_secrets() {
        let io = std::io::Error::other("C:\\test-path test-token");
        let cases: [(CommandError, &str); 15] = [
            (ConfigError::InvalidUrl.into(), "invalidUrl"),
            (ConfigError::InvalidCredential.into(), "invalidCredential"),
            (ConfigError::MissingUrl.into(), "missingUrl"),
            (ConfigError::MissingPlexToken.into(), "missingPlexToken"),
            (ConfigError::MissingTmdbKey.into(), "missingTmdbKey"),
            (ConfigError::Store.into(), "credentialStore"),
            (ConfigError::File(io).into(), "settingsFile"),
            (CommandError::browser(), "browser"),
            (
                ScanError::Plex(ApiError::Unauthorized).into(),
                "plexUnauthorized",
            ),
            (
                ScanError::Tmdb(ApiError::Unauthorized).into(),
                "tmdbUnauthorized",
            ),
            (ScanError::Plex(ApiError::Status(503)).into(), "plexFailed"),
            (ScanError::Tmdb(ApiError::Status(503)).into(), "tmdbFailed"),
            (ScanError::Plex(request_error().await).into(), "plexFailed"),
            (ScanError::Tmdb(request_error().await).into(), "tmdbFailed"),
            (ScanError::Plex(ApiError::NotAnImage).into(), "plexFailed"),
        ];
        for (error, code) in cases {
            assert_eq!(error.code, code);
            let message = &error.message;
            for secret in ["test-token", "test-key", "test-path", "://", "127.0.0.1"] {
                assert!(!message.contains(secret), "{message}");
            }
        }
        let status = CommandError::from(ScanError::Plex(ApiError::Status(503)));
        assert!(status.message.contains("503"));
    }
}
