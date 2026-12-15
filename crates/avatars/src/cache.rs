//! Pictures on disk, flat, plus one index that remembers misses as well as hits.

use crate::identity::hash_bytes;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const FOUND_TTL: u64 = 30 * 24 * 60 * 60;
const MISSING_TTL: u64 = 7 * 24 * 60 * 60;
const DEFAULT_LIMIT: u64 = 64 * 1024 * 1024;
const INDEX_LIMIT: usize = 64 * 1024 * 1024;
const INDEX: &str = "index.json";

fn valid_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn check_directory(dir: &Path) -> std::io::Result<()> {
    if !std::fs::symlink_metadata(dir)?.is_dir() {
        return Err(std::io::Error::other(
            "The avatar cache must be a regular directory.",
        ));
    }
    Ok(())
}

fn cache_key(email: &str) -> Arc<str> {
    Arc::from(String::from_utf8_lossy(&hash_bytes(email)).as_ref())
}

fn replace(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut temp = tempfile::Builder::new().make_in(dir, |name| options.open(name))?;
    write(temp.as_file_mut())?;
    retry_sharing(|| std::fs::rename(temp.path(), path))?;
    temp.disable_cleanup(true);
    Ok(())
}

fn retry_sharing(mut publish: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    #[cfg(windows)]
    for delay in [1, 2] {
        const ERROR_SHARING_VIOLATION: i32 = 32;
        match publish() {
            Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            result => return result,
        }
    }
    publish()
}

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("avatar cache at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Hit(PathBuf),
    /// Asked for and not there. Kept so the graph does not ask again every repaint.
    Missing,
    /// Never asked, or asked too long ago to trust.
    Unknown,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Entry {
    fetched_at: u64,
    used_at: u64,
    #[serde(default, skip_serializing_if = "no_bytes")]
    bytes: u64,
    #[serde(default)]
    missing: bool,
}

fn no_bytes(bytes: &u64) -> bool {
    *bytes == 0
}

type Entries = HashMap<Arc<str>, Entry>;

#[derive(Default)]
struct Index {
    entries: Entries,
    bytes: u128,
}

impl Index {
    fn insert(&mut self, key: Arc<str>, entry: Entry) {
        self.bytes += u128::from(entry.bytes);
        if let Some(old) = self.entries.insert(key, entry) {
            self.bytes -= u128::from(old.bytes);
        }
    }

    fn remove(&mut self, key: &str) {
        if let Some(old) = self.entries.remove(key) {
            self.bytes -= u128::from(old.bytes);
        }
    }

    fn expire_misses(&mut self, now: u64) {
        self.entries.retain(|_, entry| {
            let expired = entry.missing && now.saturating_sub(entry.fetched_at) >= MISSING_TTL;
            if expired {
                self.bytes -= u128::from(entry.bytes);
            }
            !expired
        });
    }
}

type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

pub struct Cache {
    dir: PathBuf,
    index: Mutex<Index>,
    limit: u64,
    clock: Clock,
    /// Use times changed since the last write. They only order eviction, so they are
    /// worth a flush at the end, never a file write per row of a scrolling list.
    touched: AtomicBool,
    /// Entries changed since the last write: written once the downloads settle, not once
    /// per picture — the index is the whole cache.
    dirty: AtomicBool,
    /// Four download threads store at once; one writer at a time, each with a snapshot
    /// taken inside, so an older one can never land after a newer one.
    writing: Mutex<()>,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cache")
            .field("dir", &self.dir)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl Cache {
    pub fn clear_files(dir: &Path) -> std::io::Result<()> {
        if !dir.try_exists()? {
            return Ok(());
        }
        check_directory(dir)?;
        for item in std::fs::read_dir(dir)? {
            let item = item?;
            let name = item.file_name();
            let name = name.to_string_lossy();
            let picture = name.strip_suffix(".png").is_some_and(valid_key);
            if item.file_type()?.is_file()
                && (picture || matches!(name.as_ref(), INDEX | "index.json.partial"))
            {
                std::fs::remove_file(item.path())?;
            }
        }
        Ok(())
    }

    /// Creating the directory is what "avatars are on" means; `off` never calls this.
    pub fn open(dir: PathBuf) -> Result<Self, CacheError> {
        std::fs::create_dir_all(&dir)
            .and_then(|()| check_directory(&dir))
            .map_err(|source| CacheError::Io {
                path: dir.clone(),
                source,
            })?;
        let path = dir.join(INDEX);
        let index =
            read_index(&path, INDEX_LIMIT).map_err(|source| CacheError::Io { path, source })?;
        Ok(Self {
            dir,
            index: Mutex::new(index),
            limit: DEFAULT_LIMIT,
            clock: Box::new(now),
            touched: AtomicBool::new(false),
            dirty: AtomicBool::new(false),
            writing: Mutex::new(()),
        })
    }

    pub fn with_limit(mut self, bytes: u64) -> Self {
        self.limit = bytes;
        self
    }

    pub fn with_clock(mut self, clock: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    pub fn lookup(&self, email: &str) -> Lookup {
        let mut expired = false;
        let result = self.lookup_in_window(email, &mut expired);
        if expired {
            let now = (self.clock)();
            self.index.lock().expire_misses(now);
            self.save();
        }
        result
    }

    pub(crate) fn lookup_in_window(&self, email: &str, expired: &mut bool) -> Lookup {
        let bytes = hash_bytes(email);
        let key = String::from_utf8_lossy(&bytes);
        let now = (self.clock)();
        let mut index = self.index.lock();

        let Some(entry) = index.entries.get_mut(key.as_ref()) else {
            return Lookup::Unknown;
        };
        let ttl = if entry.missing {
            MISSING_TTL
        } else {
            FOUND_TTL
        };
        if now.saturating_sub(entry.fetched_at) >= ttl {
            let missing = entry.missing;
            index.remove(key.as_ref());
            if !missing {
                let _ = std::fs::remove_file(self.file(&key));
            }
            *expired = true;
            self.dirty.store(true, Ordering::SeqCst);
            return Lookup::Unknown;
        }

        if entry.missing {
            return Lookup::Missing;
        }
        entry.used_at = now;
        let path = self.file(&key);
        drop(index);
        self.touched.store(true, Ordering::Relaxed);
        Lookup::Hit(path)
    }

    pub fn store(&self, email: &str, bytes: &[u8]) -> Result<PathBuf, CacheError> {
        let key = cache_key(email);
        let path = self.file(&key);
        replace(&path, |file| file.write_all(bytes)).map_err(|source| CacheError::Io {
            path: path.clone(),
            source,
        })?;

        let now = (self.clock)();
        let mut index = self.index.lock();
        index.insert(
            key,
            Entry {
                fetched_at: now,
                used_at: now,
                bytes: bytes.len() as u64,
                missing: false,
            },
        );
        let evicted = self.evict(&mut index);
        drop(index);
        // A deleted picture must not stay in the index on disk until the next settle.
        if evicted {
            self.save();
        } else {
            self.dirty.store(true, Ordering::SeqCst);
        }
        Ok(path)
    }

    pub fn store_missing(&self, email: &str) -> Result<(), CacheError> {
        let now = (self.clock)();
        self.index.lock().insert(
            cache_key(email),
            Entry {
                fetched_at: now,
                used_at: now,
                bytes: 0,
                missing: true,
            },
        );
        self.dirty.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Writes what the downloads stored since the last write. Called when they settle.
    pub fn settle(&self) {
        let _writing = self.writing.lock();
        if self.dirty.swap(false, Ordering::SeqCst) {
            self.touched.store(false, Ordering::SeqCst);
            self.write_index();
        }
    }

    /// Writes the use times as well. Called on drop.
    pub fn flush(&self) {
        let _writing = self.writing.lock();
        let dirty = self.dirty.swap(false, Ordering::SeqCst);
        if self.touched.swap(false, Ordering::SeqCst) || dirty {
            self.write_index();
        }
    }

    fn file(&self, key: &str) -> PathBuf {
        let mut path =
            PathBuf::with_capacity(self.dir.as_os_str().len() + 1 + key.len() + ".png".len());
        path.push(&self.dir);
        path.push(key);
        path.as_mut_os_string().push(".png");
        path
    }

    /// Oldest use first, until the pictures fit. Misses weigh nothing and are never evicted.
    /// Whether anything went.
    fn evict(&self, index: &mut Index) -> bool {
        if index.bytes <= u128::from(self.limit) {
            return false;
        }

        let mut order: Vec<_> = index
            .entries
            .iter()
            .filter(|(_, e)| !e.missing)
            .map(|(k, e)| (k.clone(), e.used_at))
            .collect();
        order.sort_by_key(|(_, used_at)| *used_at);

        for (key, _) in order {
            if index.bytes <= u128::from(self.limit) {
                break;
            }
            let _ = std::fs::remove_file(self.file(&key));
            index.remove(&key);
        }
        true
    }

    fn save(&self) {
        let _writing = self.writing.lock();
        self.dirty.store(false, Ordering::SeqCst);
        self.touched.store(false, Ordering::SeqCst);
        self.write_index();
    }

    /// Under `writing`. Through a temporary file: a write cut short, or read half-way by
    /// the next run, would cost the whole cache. Losing the index costs a refetch, never
    /// the run, so a failed write is only logged.
    fn write_index(&self) {
        let path = self.dir.join(INDEX);
        let snapshot = self.index.lock().entries.clone();
        let written = publish_index(&path, &snapshot, INDEX_LIMIT);
        if let Err(error) = written {
            self.dirty.store(true, Ordering::SeqCst);
            tracing::warn!(?error, ?path, "could not write the avatar cache index");
        }
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        self.flush();
    }
}

fn publish_index(path: &Path, entries: &Entries, limit: usize) -> std::io::Result<()> {
    replace(path, |file| {
        let mut target = std::io::BufWriter::with_capacity(64 * 1024, file);
        serde_json::to_writer(&mut target, entries).map_err(std::io::Error::other)?;
        target.flush()?;
        if target.get_ref().metadata()?.len() > limit as u64 {
            return Err(std::io::Error::other("Avatar cache index is too large."));
        }
        Ok(())
    })
}

fn read_index(path: &Path, limit: usize) -> std::io::Result<Index> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return Ok(Index::default()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Index::default()),
        Err(error) => return Err(error),
    };
    let legacy = metadata.len() > limit as u64;
    let max = if legacy {
        2 * limit as u64
    } else {
        limit as u64
    };
    if metadata.len() > max {
        return Err(std::io::Error::other("Avatar cache index is too large."));
    }
    let mut file = std::fs::File::open(path)?.take(max + 1);
    let mut entries: Entries = if legacy {
        serde_json::from_reader(std::io::BufReader::new(&mut file))
            .map_err(std::io::Error::other)?
    } else {
        let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
        file.read_to_end(&mut bytes)?;
        serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            tracing::warn!(
                ?error,
                ?path,
                "avatar cache index unreadable, starting over"
            );
            Entries::new()
        })
    };
    if file.limit() == 0 {
        return Err(std::io::Error::other("Avatar cache index is too large."));
    }
    let mut bytes = 0;
    entries.retain(|key, entry| {
        if !valid_key(key) {
            return false;
        }
        bytes += u128::from(entry.bytes);
        true
    });
    if legacy {
        publish_index(path, &entries, limit)?;
    }
    Ok(Index { entries, bytes })
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn only_a_sharing_violation_retries_publication() -> std::io::Result<()> {
        use std::os::windows::fs::OpenOptionsExt as _;

        let dir = tempfile::tempdir()?;
        let from = dir.path().join("pending");
        let to = dir.path().join("published");
        std::fs::write(&from, b"new")?;
        std::fs::write(&to, b"old")?;
        let mut reader = Some(
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(3)
                .open(&from)?,
        );
        let mut attempts = 0;
        retry_sharing(|| {
            attempts += 1;
            let result = std::fs::rename(&from, &to);
            drop(reader.take());
            result
        })?;
        assert_eq!(attempts, 2);
        assert_eq!(std::fs::read(&to)?, b"new");
        for (code, expected) in [(5, 1), (32, 3)] {
            let mut attempts = 0;
            let result = retry_sharing(|| {
                attempts += 1;
                Err(std::io::Error::from_raw_os_error(code))
            });
            assert_eq!(result.unwrap_err().raw_os_error(), Some(code));
            assert_eq!(attempts, expected);
        }
        Ok(())
    }

    #[test]
    fn a_window_removes_stale_entries_together() -> Result<(), CacheError> {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path().into())?.with_clock(|| 1);
        cache.store("a@test", b"picture")?;
        cache.store_missing("b@test")?;
        cache.settle();
        let cache = cache.with_clock(|| 1 + FOUND_TTL);
        let mut expired = false;
        for email in ["a@test", "b@test", "unknown@test"] {
            assert_eq!(cache.lookup_in_window(email, &mut expired), Lookup::Unknown);
        }
        assert!(expired);
        let path = dir.path().join(INDEX);
        assert_eq!(read_index(&path, INDEX_LIMIT).unwrap().entries.len(), 2);
        cache.settle();
        assert!(read_index(&path, INDEX_LIMIT).unwrap().entries.is_empty());
        Ok(())
    }

    #[test]
    fn legacy_hits_and_misses_survive_bounded_migration() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(INDEX);
        let hit = cache_key("a@test");
        let miss = cache_key("b@test");
        let old = format!(
            r#"{{"{hit}":{{"fetched_at":1,"used_at":1,"bytes":3,"missing":false}},"{miss}":{{"fetched_at":1,"used_at":1,"bytes":0,"missing":true}}}}"#
        );
        std::fs::write(&path, &old)?;
        let limit = old.len() - 1;
        let index = read_index(&path, limit)?;
        assert_eq!(index.bytes, 3);
        assert_eq!(index.entries[&hit].bytes, 3);
        assert!(index.entries[&miss].missing);
        let size = std::fs::metadata(&path)?.len() as usize;
        assert!(size <= limit);
        assert_eq!(read_index(&path, size)?.entries.len(), 2);
        Ok(())
    }

    #[test]
    fn a_failed_migration_never_replaces_the_original() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(INDEX);
        let mut entries = Entries::new();
        entries.insert(
            cache_key("hit"),
            Entry {
                fetched_at: u64::MAX,
                used_at: u64::MAX,
                bytes: u64::MAX,
                missing: false,
            },
        );
        publish_index(&path, &entries, INDEX_LIMIT)?;
        let original = std::fs::read(&path)?;
        for limit in [original.len() - 1, 16] {
            assert!(read_index(&path, limit).is_err());
            assert_eq!(std::fs::read(&path)?, original);
        }
        let invalid = b"{broken json";
        std::fs::write(&path, invalid)?;
        assert!(read_index(&path, invalid.len() - 1).is_err());
        assert_eq!(std::fs::read(&path)?, invalid);
        Ok(())
    }
}
