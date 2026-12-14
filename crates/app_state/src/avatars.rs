//! The application's one avatar service. It is absent until the user turns avatars on,
//! and while it is absent nothing is fetched and no cache directory exists (M14 T14.3).

use crate::AppEvent;
use avatars::{Cache, Lookup, Queue, Source, fallback};
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::broadcast;

const MAX_PICTURE_BYTES: usize = 512 * 1024;

fn cached_picture(path: &std::path::Path) -> io::Result<Option<String>> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_PICTURE_BYTES as u64 {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or_default() + 1);
    std::fs::File::open(path)?
        .take(MAX_PICTURE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok((bytes.len() <= MAX_PICTURE_BYTES).then(|| diff_engine::data_url("image/png", &bytes)))
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Author {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AvatarRow {
    pub email: String,
    pub initials: String,
    pub color: String,
    /// A `data:` URL, so the webview needs no access to the cache directory.
    pub image: Option<String>,
}

pub struct Avatars {
    cache: Arc<Cache>,
    queue: Queue,
}

impl std::fmt::Debug for Avatars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Avatars").finish_non_exhaustive()
    }
}

impl Avatars {
    pub fn source(&self) -> Arc<dyn Source> {
        self.queue.source()
    }

    pub fn new(
        dir: PathBuf,
        source: Arc<dyn Source>,
        events: broadcast::Sender<AppEvent>,
    ) -> Result<Self, avatars::CacheError> {
        let cache = Arc::new(Cache::open(dir)?);
        let queue = Queue::from_source(Arc::clone(&cache), source, move |email: &str| {
            let _ = events.send(AppEvent::AvatarReady {
                email: email.to_string(),
            });
        });
        Ok(Self { cache, queue })
    }

    /// The addresses on screen. Everything not named here is dropped from the queue,
    /// so scrolling past a thousand rows does not cost a thousand requests. Cheap by
    /// design: the caller sends it on every scroll, and it touches no file.
    pub fn window(&self, emails: &[String]) {
        self.queue.request(emails);
    }

    /// Reads the pictures for these authors. Each one costs a file read and a base64
    /// encode, so the caller asks only for what it does not already hold.
    pub fn rows(&self, authors: &[Author]) -> Vec<AvatarRow> {
        authors.iter().map(|a| self.row(a)).collect()
    }

    fn row(&self, author: &Author) -> AvatarRow {
        let look = fallback(&author.name, &author.email);
        let image = match self.cache.lookup(&author.email) {
            Lookup::Hit(path) => cached_picture(&path).unwrap_or_else(|err| {
                tracing::error!(error = ?err, context = "reading a cached avatar");
                None
            }),
            _ => None,
        };
        AvatarRow {
            email: author.email.clone(),
            initials: look.initials,
            color: look.color,
            image,
        }
    }

    pub fn drain(&self) {
        self.queue.drain();
    }
}

/// Every author is drawable without a service; this is the whole of the `off` path.
pub fn rows_without_pictures(authors: &[Author]) -> Vec<AvatarRow> {
    authors
        .iter()
        .map(|author| {
            let look = fallback(&author.name, &author.email);
            AvatarRow {
                email: author.email.clone(),
                initials: look.initials,
                color: look.color,
                image: None,
            }
        })
        .collect()
}
