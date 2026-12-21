//! The commands that the page can call.

use std::process::Command;
use std::sync::Arc;

use tauri::State;
use tauri::ipc::Channel;

use crate::config::{Config, ConfigError, SettingsView};
use crate::error::CommandError;
use crate::plex::PlexClient;
use crate::scanner::ScanError;
use crate::session::{Kind, Message, Session};
use crate::tmdb::TmdbClient;

/// `None` if the credential store could not be opened.
pub type ConfigState = Option<Arc<Config>>;

/// The settings file and the credential store block, so they run outside the async runtime.
async fn with_config<T: Send + 'static>(
    config: ConfigState,
    work: impl FnOnce(&Config) -> Result<T, ConfigError> + Send + 'static,
) -> Result<T, CommandError> {
    let config = config.ok_or(ConfigError::Store)?;
    let result = tauri::async_runtime::spawn_blocking(move || work(&config)).await;
    // The task fails only if the credential store code panics.
    Ok(result.map_err(|_| ConfigError::Store)??)
}

#[tauri::command]
pub async fn get_settings(config: State<'_, ConfigState>) -> Result<SettingsView, CommandError> {
    with_config(config.inner().clone(), Config::view).await
}

#[tauri::command]
pub async fn save_settings(
    config: State<'_, ConfigState>,
    server_url: String,
    plex_token: Option<String>,
    tmdb_key: Option<String>,
) -> Result<(), CommandError> {
    with_config(config.inner().clone(), move |config| {
        config.save(&server_url, plex_token.as_deref(), tmdb_key.as_deref())
    })
    .await
}

async fn connect(config: ConfigState) -> Result<(PlexClient, TmdbClient), CommandError> {
    let connection = with_config(config, Config::connection).await?;
    let plex =
        PlexClient::new(connection.server_url, &connection.plex_token).map_err(ScanError::Plex)?;
    let tmdb = TmdbClient::new(connection.tmdb_key).map_err(ScanError::Tmdb)?;
    Ok((plex, tmdb))
}

/// Never rejects: a failure is the outcome in the `finished` message.
#[tauri::command]
pub async fn start_scan(
    config: State<'_, ConfigState>,
    session: State<'_, Session>,
    channel: Channel<Message>,
) -> Result<(), CommandError> {
    let today = jiff::ZonedDateTime::now().date();
    session
        .scan(connect(config.inner().clone()), today, |message| {
            // A send fails only if the window is gone, and then nothing can show the failure.
            let _ = channel.send(message);
        })
        .await;
    Ok(())
}

#[tauri::command]
pub fn cancel_scan(session: State<'_, Session>) {
    session.cancel();
}

fn tmdb_url(kind: Kind, id: u64) -> Option<String> {
    let folder = match kind {
        Kind::Show => "tv",
        Kind::Collection => "collection",
    };
    (id >= 1).then(|| format!("https://www.themoviedb.org/{folder}/{id}"))
}

#[tauri::command]
pub fn open_tmdb(kind: Kind, id: u64) -> Result<(), CommandError> {
    let url = tmdb_url(kind, id).ok_or_else(CommandError::browser)?;
    // Explorer opens the default browser without a shell. Its exit code is not zero after
    // success, so only the start is checked.
    Command::new("explorer.exe")
        .arg(url)
        .spawn()
        .map_err(|_| CommandError::browser())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tmdb_address_is_built_from_the_kind_and_the_id() {
        assert_eq!(
            tmdb_url(Kind::Show, 1).as_deref(),
            Some("https://www.themoviedb.org/tv/1")
        );
        assert_eq!(
            tmdb_url(Kind::Collection, 50).as_deref(),
            Some("https://www.themoviedb.org/collection/50")
        );
        assert_eq!(tmdb_url(Kind::Show, 0), None);
    }

    #[test]
    fn only_the_two_kinds_are_accepted() {
        let kind = |text| serde_json::from_str::<Kind>(text).ok();
        assert_eq!(kind(r#""show""#), Some(Kind::Show));
        assert_eq!(kind(r#""collection""#), Some(Kind::Collection));
        assert_eq!(kind(r#""movie""#), None);
    }

    #[tokio::test]
    async fn without_a_credential_store_the_error_says_so() {
        let error = with_config(None, Config::view).await.err().unwrap();
        assert_eq!(error.code, "credentialStore");
    }
}
