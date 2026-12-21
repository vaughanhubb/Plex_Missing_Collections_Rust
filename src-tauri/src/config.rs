//! The settings file, the credential store and the import from the Python version.

use std::collections::HashMap;
use std::fs;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;

use keyring_core::api::CredentialStore;
use keyring_core::{Entry, Error as StoreError};
use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::secret::Secret;

/// The Python version uses the same service name and user names.
const SERVICE: &str = "PlexMissingCollections";
const PLEX_TOKEN: &str = "plex_token";
const TMDB_KEY: &str = "tmdb_api_key";
const DEFAULT_SERVER_URL: &str = "http://localhost:32400";
const MAX_CREDENTIAL_CHARS: usize = 1000;

/// No variant holds a value from the store or the input, because either can contain a credential.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("the server URL is not valid")]
    InvalidUrl,
    #[error("a credential is too long or contains a character that is not permitted")]
    InvalidCredential,
    #[error("the server URL is missing")]
    MissingUrl,
    #[error("the Plex token is missing")]
    MissingPlexToken,
    #[error("the TMDb key is missing")]
    MissingTmdbKey,
    #[error("the credential store of Windows failed")]
    Store,
    #[error("the settings file could not be written")]
    File(#[source] std::io::Error),
}

/// Drops the detail, because some `keyring_core` errors hold the bytes of a credential.
impl From<StoreError> for ConfigError {
    fn from(_: StoreError) -> Self {
        Self::Store
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub server_url: String,
    pub has_plex_token: bool,
    pub has_tmdb_key: bool,
    pub unencrypted: bool,
}

#[derive(Debug)]
pub struct Connection {
    pub server_url: Url,
    pub plex_token: Secret,
    pub tmdb_key: Secret,
}

/// The content of `settings.json`.
#[derive(Serialize, Deserialize)]
struct Settings {
    server_url: String,
}

pub struct Config {
    dir: PathBuf,
    store: Arc<CredentialStore>,
}

impl Config {
    pub fn open(dir: PathBuf) -> Result<Self, ConfigError> {
        Ok(Self::with_store(
            dir,
            windows_native_keyring_store::Store::new()?,
        ))
    }

    fn with_store(dir: PathBuf, store: Arc<CredentialStore>) -> Self {
        Self { dir, store }
    }

    pub fn view(&self) -> Result<SettingsView, ConfigError> {
        let server_url = self.server_url();
        let unencrypted = parse_url(&server_url).is_ok_and(|url| is_unencrypted(&url));
        Ok(SettingsView {
            server_url,
            has_plex_token: self.credential(PLEX_TOKEN)?.is_some(),
            has_tmdb_key: self.credential(TMDB_KEY)?.is_some(),
            unencrypted,
        })
    }

    /// A credential that is `None` or blank keeps the stored value.
    pub fn save(
        &self,
        server_url: &str,
        plex_token: Option<&str>,
        tmdb_key: Option<&str>,
    ) -> Result<(), ConfigError> {
        let server_url = server_url.trim();
        parse_url(server_url)?;
        let plex_token = new_credential(plex_token)?;
        let tmdb_key = new_credential(tmdb_key)?;

        let settings = Settings {
            server_url: server_url.to_owned(),
        };
        let json = serde_json::to_vec_pretty(&settings)
            .map_err(|error| ConfigError::File(error.into()))?;
        fs::create_dir_all(&self.dir).map_err(ConfigError::File)?;
        fs::write(self.settings_path(), json).map_err(ConfigError::File)?;

        for (user, value) in [(PLEX_TOKEN, plex_token), (TMDB_KEY, tmdb_key)] {
            if let Some(value) = value {
                self.entry(user)?.set_password(value)?;
            }
        }
        Ok(())
    }

    pub fn connection(&self) -> Result<Connection, ConfigError> {
        Ok(Connection {
            server_url: parse_url(&self.server_url())?,
            plex_token: self
                .credential(PLEX_TOKEN)?
                .ok_or(ConfigError::MissingPlexToken)?,
            tmdb_key: self
                .credential(TMDB_KEY)?
                .ok_or(ConfigError::MissingTmdbKey)?,
        })
    }

    fn settings_path(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    /// The stored text, which can be invalid. A file that cannot be used gives the default.
    fn server_url(&self) -> String {
        fs::read(self.settings_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
            .map_or_else(
                || DEFAULT_SERVER_URL.to_owned(),
                |settings| settings.server_url.trim().to_owned(),
            )
    }

    fn entry(&self, user: &str) -> Result<Entry, ConfigError> {
        Ok(Entry::new_in_store(&self.store, SERVICE, user)?)
    }

    fn credential(&self, user: &str) -> Result<Option<Secret>, ConfigError> {
        match self.entry(user)?.get_password() {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(StoreError::NoEntry) => self.import(user, |target| self.python_entry(user, target)),
            Err(error) => Err(error.into()),
        }
    }

    /// Copies the Python credential of `user` to the Rust entry. `find` returns the user name and
    /// the entry at a target. Python gives the plain target to the credential that it saved last,
    /// so the user name decides, and the plain target is newer than `<user>@<service>`.
    fn import(
        &self,
        user: &str,
        mut find: impl FnMut(&str) -> Result<Option<(String, Entry)>, ConfigError>,
    ) -> Result<Option<Secret>, ConfigError> {
        for target in [SERVICE.to_owned(), format!("{user}@{SERVICE}")] {
            if let Some((username, python)) = find(&target)?
                && username == user
            {
                let value = Secret::new(python.get_password()?);
                self.entry(user)?.set_password(value.expose())?;
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    fn python_entry(
        &self,
        user: &str,
        target: &str,
    ) -> Result<Option<(String, Entry)>, ConfigError> {
        let modifiers = HashMap::from([("target", target)]);
        let entry = match Entry::new_in_store_with_modifiers(&self.store, SERVICE, user, &modifiers)
        {
            Ok(entry) => entry,
            // Only a store without targets, such as the mock store: it has no Python entries.
            Err(StoreError::NotSupportedByStore(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        match entry.get_attributes() {
            Ok(mut attributes) => Ok(attributes.remove("username").map(|name| (name, entry))),
            Err(StoreError::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

fn new_credential(value: Option<&str>) -> Result<Option<&str>, ConfigError> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    // The value goes into an HTTP header.
    if value.len() > MAX_CREDENTIAL_CHARS || !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ConfigError::InvalidCredential);
    }
    Ok(Some(value))
}

fn parse_url(text: &str) -> Result<Url, ConfigError> {
    if text.is_empty() {
        return Err(ConfigError::MissingUrl);
    }
    let url = Url::parse(text).map_err(|_| ConfigError::InvalidUrl)?;
    let permitted = matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if permitted {
        Ok(url)
    } else {
        Err(ConfigError::InvalidUrl)
    }
}

/// True if the Plex token would leave the local network without encryption.
fn is_unencrypted(url: &Url) -> bool {
    if url.scheme() != "http" {
        return false;
    }
    let host = url.host_str().unwrap_or_default();
    // An IPv6 host has brackets.
    let local = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(address) => match address.to_canonical() {
            IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
            IpAddr::V6(ip) => {
                ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
            }
        },
        // `localhost` is a name without a dot.
        Err(_) => {
            let name = host.trim_end_matches('.');
            !name.contains('.') || name.ends_with(".local") || name.ends_with(".lan")
        }
    };
    !local
}

#[cfg(test)]
mod tests {
    use keyring_core::mock;
    use tempfile::TempDir;

    use super::*;

    fn setup() -> (TempDir, Config) {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::with_store(dir.path().join("app"), mock::Store::new().unwrap());
        (dir, config)
    }

    fn write_settings(config: &Config, text: &str) {
        fs::create_dir_all(&config.dir).unwrap();
        fs::write(config.settings_path(), text).unwrap();
    }

    fn stored(config: &Config, user: &str) -> Option<String> {
        config.entry(user).unwrap().get_password().ok()
    }

    /// A stand-in for a Python entry: the mock store has no targets and no user name attribute.
    fn python(config: &Config, target: &str, value: &str) -> Entry {
        let entry = Entry::new_in_store(&config.store, target, "python").unwrap();
        entry.set_password(value).unwrap();
        entry
    }

    fn fail_next(config: &Config, user: &str, error: StoreError) {
        let entry = config.entry(user).unwrap();
        let cred: &mock::Cred = entry.as_any().downcast_ref().unwrap();
        cred.set_error(error);
    }

    #[test]
    fn missing_or_unusable_file_gives_the_default_url() {
        let (_dir, config) = setup();
        assert_eq!(config.view().unwrap().server_url, DEFAULT_SERVER_URL);
        for text in ["", "not json", "[]", "{}", r#"{"server_url": 5}"#] {
            write_settings(&config, text);
            assert_eq!(config.view().unwrap().server_url, DEFAULT_SERVER_URL);
        }
        fs::remove_file(config.settings_path()).unwrap();
        fs::create_dir(config.settings_path()).unwrap();
        assert_eq!(config.view().unwrap().server_url, DEFAULT_SERVER_URL);
    }

    #[test]
    fn save_creates_the_directory_and_writes_only_the_url() {
        let (_dir, config) = setup();
        config
            .save(
                " https://plex.example.com/plex ",
                Some("tok-1"),
                Some("key-1"),
            )
            .unwrap();
        let text = fs::read_to_string(config.settings_path()).unwrap();
        assert!(!text.contains("tok-1") && !text.contains("key-1"));
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"server_url": "https://plex.example.com/plex"})
        );
    }

    #[test]
    fn save_removes_other_keys() {
        let (_dir, config) = setup();
        write_settings(
            &config,
            r#"{"server_url": "http://a", "plex_token": "old"}"#,
        );
        config.save("http://b", None, None).unwrap();
        let text = fs::read_to_string(config.settings_path()).unwrap();
        assert!(!text.contains("plex_token"));
    }

    #[test]
    fn save_reports_a_file_failure() {
        let (_dir, config) = setup();
        fs::write(&config.dir, "a file, not a directory").unwrap();
        let result = config.save("http://plex", Some("tok-1"), None);
        assert!(matches!(result, Err(ConfigError::File(_))));
        assert_eq!(stored(&config, PLEX_TOKEN), None);
    }

    #[test]
    fn url_rules() {
        for good in [
            "http://plex:32400",
            "https://example.com/plex/",
            "http://[::1]:32400",
        ] {
            assert!(parse_url(good).is_ok(), "{good}");
        }
        for bad in [
            "plex:32400",
            "ftp://plex",
            "file:///c:/x",
            "http://",
            "http://user@plex",
            "http://:pw@plex",
            "http://plex?a=1",
            "http://plex?",
            "http://plex#a",
            "not a url",
        ] {
            assert!(
                matches!(parse_url(bad), Err(ConfigError::InvalidUrl)),
                "{bad}"
            );
        }
        assert!(matches!(parse_url(""), Err(ConfigError::MissingUrl)));
    }

    #[test]
    fn invalid_stored_url_is_shown_and_refused() {
        let (_dir, config) = setup();
        write_settings(&config, r#"{"server_url": "ftp://plex"}"#);
        let view = config.view().unwrap();
        assert_eq!(view.server_url, "ftp://plex");
        assert!(!view.unencrypted);
        assert!(matches!(config.connection(), Err(ConfigError::InvalidUrl)));
    }

    #[test]
    fn unencrypted_only_for_http_to_a_remote_host() {
        for local in [
            "https://example.com",
            "http://localhost:32400",
            "http://127.0.0.1",
            "http://10.0.0.1",
            "http://172.16.0.1",
            "http://172.31.255.255",
            "http://192.168.1.2",
            "http://169.254.1.1",
            "http://[::1]",
            "http://[fc00::1]",
            "http://[fdff::1]",
            "http://[fe80::1]",
            "http://[::ffff:192.168.1.2]",
            "http://nas",
            "http://nas.local",
            "http://NAS.LAN.",
        ] {
            assert!(!is_unencrypted(&parse_url(local).unwrap()), "{local}");
        }
        for remote in [
            "http://example.com",
            "http://8.8.8.8",
            "http://172.15.255.255",
            "http://172.32.0.0",
            "http://192.169.0.1",
            "http://[2001:db8::1]",
            "http://[fec0::1]",
            "http://[::ffff:8.8.8.8]",
            "http://local.example.com",
            "http://examplelan.com",
        ] {
            assert!(is_unencrypted(&parse_url(remote).unwrap()), "{remote}");
        }
    }

    #[test]
    fn blank_credentials_keep_the_stored_values() {
        let (_dir, config) = setup();
        config
            .save("http://plex", Some(" tok-1 "), Some("key-1"))
            .unwrap();
        config.save("http://plex", None, Some("  ")).unwrap();
        assert_eq!(stored(&config, PLEX_TOKEN).as_deref(), Some("tok-1"));
        assert_eq!(stored(&config, TMDB_KEY).as_deref(), Some("key-1"));
    }

    #[test]
    fn credential_limits() {
        let longest = "a".repeat(MAX_CREDENTIAL_CHARS);
        assert!(new_credential(Some(&longest)).is_ok());
        let too_long = "a".repeat(MAX_CREDENTIAL_CHARS + 1);
        for bad in [&too_long, "a b", "a\nb", "a\u{7f}b", "caf\u{e9}"] {
            assert!(matches!(
                new_credential(Some(bad)),
                Err(ConfigError::InvalidCredential)
            ));
        }
    }

    #[test]
    fn nothing_is_written_if_one_value_is_invalid() {
        let (_dir, config) = setup();
        for (url, token, key) in [
            ("ftp://plex", "tok-1", "key-1"),
            ("http://plex", "tok 1", "key-1"),
            ("http://plex", "tok-1", "key 1"),
        ] {
            assert!(config.save(url, Some(token), Some(key)).is_err());
        }
        assert!(!config.dir.exists());
        assert_eq!(stored(&config, PLEX_TOKEN), None);
        assert_eq!(stored(&config, TMDB_KEY), None);
    }

    #[test]
    fn connection_needs_each_value() {
        let (_dir, config) = setup();
        write_settings(&config, r#"{"server_url": " "}"#);
        assert!(matches!(config.connection(), Err(ConfigError::MissingUrl)));
        fs::remove_file(config.settings_path()).unwrap();
        assert!(matches!(
            config.connection(),
            Err(ConfigError::MissingPlexToken)
        ));
        config.save("http://plex", Some("tok-1"), None).unwrap();
        assert!(matches!(
            config.connection(),
            Err(ConfigError::MissingTmdbKey)
        ));
        config.save("http://plex", None, Some("key-1")).unwrap();
        let connection = config.connection().unwrap();
        assert_eq!(connection.server_url.as_str(), "http://plex/");
        assert_eq!(connection.plex_token.expose(), "tok-1");
        assert_eq!(connection.tmdb_key.expose(), "key-1");
        let debug = format!("{connection:?}");
        assert!(!debug.contains("tok-1") && !debug.contains("key-1"));
    }

    #[test]
    fn view_reports_which_credentials_exist() {
        let (_dir, config) = setup();
        config.save("http://plex", Some("tok-1"), None).unwrap();
        let json = serde_json::to_value(config.view().unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "serverUrl": "http://plex",
                "hasPlexToken": true,
                "hasTmdbKey": false,
                "unencrypted": false,
            })
        );
    }

    #[test]
    fn entries_use_the_service_and_user_names() {
        let (_dir, config) = setup();
        config
            .save("http://plex", Some("tok-1"), Some("key-1"))
            .unwrap();
        for (user, value) in [("plex_token", "tok-1"), ("tmdb_api_key", "key-1")] {
            let entry = Entry::new_in_store(&config.store, "PlexMissingCollections", user).unwrap();
            assert_eq!(entry.get_password().unwrap(), value);
        }
    }

    type PythonEntries<'a> = &'a [(&'a str, &'a str, &'a str)];

    /// Imports the token from Python entries given as (target, user name, value).
    fn import_from(config: &Config, entries: PythonEntries) -> Option<Secret> {
        config
            .import(PLEX_TOKEN, |target| {
                Ok(entries
                    .iter()
                    .find(|(t, _, _)| *t == target)
                    .map(|(t, name, value)| ((*name).to_owned(), python(config, t, value))))
            })
            .unwrap()
    }

    #[test]
    fn import_chooses_the_entry_by_user_name() {
        let plain = "PlexMissingCollections";
        let compound = "plex_token@PlexMissingCollections";
        let other = (plain, "tmdb_api_key", "key-1");
        let cases: [(PythonEntries, Option<&str>); 5] = [
            (&[(plain, "plex_token", "tok-new")], Some("tok-new")),
            (&[other, (compound, "plex_token", "tok-1")], Some("tok-1")),
            (
                &[
                    (compound, "plex_token", "tok-old"),
                    (plain, "plex_token", "tok-new"),
                ],
                Some("tok-new"),
            ),
            (&[other], None),
            (&[], None),
        ];
        for (entries, expected) in cases {
            let (_dir, config) = setup();
            let imported = import_from(&config, entries);
            assert_eq!(imported.as_ref().map(Secret::expose), expected);
            assert_eq!(stored(&config, PLEX_TOKEN).as_deref(), expected);
        }
    }

    #[test]
    fn import_does_not_change_the_python_entry() {
        let (_dir, config) = setup();
        import_from(&config, &[(SERVICE, PLEX_TOKEN, "tok-1")]);
        let entry = Entry::new_in_store(&config.store, SERVICE, "python").unwrap();
        assert_eq!(entry.get_password().unwrap(), "tok-1");
    }

    #[test]
    fn store_failure_is_an_error_without_the_credential() {
        let (_dir, config) = setup();
        fail_next(
            &config,
            PLEX_TOKEN,
            StoreError::BadEncoding(b"tok-1".to_vec()),
        );
        let error = config.view().err().unwrap();
        assert!(matches!(error, ConfigError::Store));
        assert_eq!(format!("{error:?}"), "Store");

        fail_next(
            &config,
            TMDB_KEY,
            StoreError::Invalid("a".into(), "b".into()),
        );
        let result = config.save("http://plex", None, Some("key-1"));
        assert!(matches!(result, Err(ConfigError::Store)));
        let text = fs::read_to_string(config.settings_path()).unwrap();
        assert!(!text.contains("key-1"));
    }

    #[test]
    fn a_failed_search_for_python_entries_is_an_error() {
        let (_dir, config) = setup();
        let result = config.import(PLEX_TOKEN, |_| Err(ConfigError::Store));
        assert!(matches!(result, Err(ConfigError::Store)));
    }
}
