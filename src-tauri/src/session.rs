//! The state that lives between commands: the cancel signal and the posters of the current scan.

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use futures_util::future::{Either, select};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, oneshot};

use crate::error::CommandError;
use crate::http::Image;
use crate::plex::PlexClient;
use crate::scanner::{self, PosterSource, ScanEvent};
use crate::tmdb::TmdbClient;

#[cfg(test)]
mod tests;

const MAX_POSTER_DOWNLOADS: usize = 8;

/// The type of a result, in `open_tmdb` and in a poster address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Show,
    Collection,
}

/// A message on the scan channel.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Message {
    Progress(ScanEvent),
    Finished(Finished),
}

/// The last message of each scan.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename = "finished")]
pub struct Finished {
    outcome: Outcome,
    error: Option<CommandError>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum Outcome {
    Completed,
    Cancelled,
    Failed,
}

/// The posters of one scan and the clients that download them.
#[derive(Default)]
struct Posters {
    clients: OnceLock<(PlexClient, TmdbClient)>,
    sources: Mutex<HashMap<(Kind, u64), Vec<PosterSource>>>,
}

#[derive(Default)]
struct Current {
    /// Dropping the sender cancels the scan.
    cancel: Option<oneshot::Sender<()>>,
    posters: Arc<Posters>,
}

pub struct Session {
    current: Mutex<Current>,
    downloads: Semaphore,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            current: Mutex::default(),
            downloads: Semaphore::new(MAX_POSTER_DOWNLOADS),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("no code panics while it holds a lock")
}

impl Session {
    /// Runs one scan and cancels the scan before it. `connect` reads the settings and makes the
    /// clients. The last message is always `finished`.
    pub async fn scan(
        &self,
        connect: impl Future<Output = Result<(PlexClient, TmdbClient), CommandError>>,
        today: Date,
        mut emit: impl FnMut(Message),
    ) {
        let (cancel, cancelled) = oneshot::channel();
        // Each scan writes only into its own posters, so an earlier scan cannot change these.
        let posters = Arc::<Posters>::default();
        *lock(&self.current) = Current {
            cancel: Some(cancel),
            posters: Arc::clone(&posters),
        };

        let run = async {
            let clients = connect.await?;
            let (plex, tmdb) = posters.clients.get_or_init(|| clients);
            let progress = |event: ScanEvent| {
                // The page requests a poster as soon as it has the result.
                let found = match &event {
                    ScanEvent::Show {
                        result,
                        posters: found,
                    } => Some(((Kind::Show, result.id), found)),
                    ScanEvent::Collection {
                        result,
                        posters: found,
                    } => Some(((Kind::Collection, result.id), found)),
                    _ => None,
                };
                if let Some((key, found)) = found {
                    lock(&posters.sources).insert(key, found.clone());
                }
                emit(Message::Progress(event));
            };
            scanner::scan(plex, tmdb, today, progress)
                .await
                .map_err(CommandError::from)
        };
        let (outcome, error) = match select(cancelled, pin!(run)).await {
            Either::Left(_) => (Outcome::Cancelled, None),
            Either::Right((Ok(()), _)) => (Outcome::Completed, None),
            Either::Right((Err(error), _)) => (Outcome::Failed, Some(error)),
        };
        emit(Message::Finished(Finished { outcome, error }));
    }

    /// Does nothing if no scan is active.
    pub fn cancel(&self) {
        lock(&self.current).cancel = None;
    }

    /// The first image that a source of this result gives.
    pub async fn poster(&self, kind: Kind, id: u64) -> Option<Image> {
        let posters = Arc::clone(&lock(&self.current).posters);
        let sources = lock(&posters.sources).get(&(kind, id))?.clone();
        let (plex, tmdb) = posters.clients.get()?;
        let _permit = self.downloads.acquire().await.ok()?;
        for source in sources {
            let image = match source {
                PosterSource::Plex(thumb) => plex.poster(&thumb).await,
                PosterSource::Tmdb(path) => tmdb.poster(&path).await,
            };
            if let Ok(image) = image {
                return Some(image);
            }
        }
        None
    }
}
