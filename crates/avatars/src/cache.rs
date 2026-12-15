//! Pictures on disk, flat, plus one index that remembers misses as well as hits.

use crate::identity::hash_bytes;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Weak};

const FOUND_TTL: u64 = 30 * 24 * 60 * 60;
const MISSING_TTL: u64 = 7 * 24 * 60 * 60;
const DEFAULT_LIMIT: u64 = 64 * 1024 * 1024;
const INDEX_LIMIT: usize = 64 * 1024 * 1024;
const INDEX: &str = "index.json";
static OPEN: LazyLock<Mutex<HashMap<PathBuf, Weak<SharedIndex>>>> = LazyLock::new(Mutex::default);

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

fn prepare(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<tempfile::NamedTempFile> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut temp = tempfile::Builder::new().make_in(dir, |name| options.open(name))?;
    write(temp.as_file_mut())?;
    Ok(temp)
}

fn publish(mut temp: tempfile::NamedTempFile, path: &Path) -> std::io::Result<()> {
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

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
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
    shared: Arc<SharedIndex>,
    limit: u64,
    clock: Clock,
}

#[derive(Default)]
struct SharedIndex {
    index: Mutex<Index>,
    /// Use times changed since the last write. They only order eviction, so they are
    /// worth a flush at the end, never a file write per row of a scrolling list.
    touched: AtomicBool,
    /// Entries changed since the last write: written once the downloads settle, not once
    /// per picture — the index is the whole cache.
    dirty: AtomicBool,
    /// Four download threads store at once; one writer at a time, each with a snapshot
    /// taken inside, so an older one can never land after a newer one.
    writing: Mutex<usize>,
}

impl SharedIndex {
    fn for_directory(dir: &Path) -> std::io::Result<Arc<Self>> {
        let key = dir.canonicalize()?;
        let mut open = OPEN.lock();
        let slot = open.entry(key).or_default();
        if let Some(shared) = slot.upgrade() {
            return Ok(shared);
        }
        let shared = Arc::new(Self::default());
        *slot = Arc::downgrade(&shared);
        Ok(shared)
    }
}

impl Drop for SharedIndex {
    fn drop(&mut self) {
        OPEN.lock().retain(|_, index| index.strong_count() != 0);
    }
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
        let shared = SharedIndex::for_directory(dir)?;
        let _writing = shared.writing.lock();
        let mut index = shared.index.lock();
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
        *index = Index::default();
        shared.touched.store(false, Ordering::SeqCst);
        shared.dirty.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Creating the directory is what "avatars are on" means; `off` never calls this.
    pub fn open(dir: PathBuf) -> Result<Self, CacheError> {
        let shared = std::fs::create_dir_all(&dir)
            .and_then(|()| check_directory(&dir))
            .and_then(|()| SharedIndex::for_directory(&dir))
            .map_err(|source| CacheError::Io {
                path: dir.clone(),
                source,
            })?;
        {
            let mut owners = shared.writing.lock();
            if *owners == 0 {
                let path = dir.join(INDEX);
                *shared.index.lock() = read_index(&path, INDEX_LIMIT)
                    .map_err(|source| CacheError::Io { path, source })?;
            }
            *owners += 1;
        }
        Ok(Self {
            dir,
            shared,
            limit: DEFAULT_LIMIT,
            clock: Box::new(now),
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
        let bytes = hash_bytes(email);
        let key = String::from_utf8_lossy(&bytes);
        let mut expired = false;
        let result = self.find(&key, &mut expired);
        if expired {
            let now = (self.clock)();
            self.shared.index.lock().expire_misses(now);
            self.save();
        }
        match result {
            None => Lookup::Unknown,
            Some(entry) if entry.missing => Lookup::Missing,
            Some(_) => Lookup::Hit(self.file(&key)),
        }
    }

    pub(crate) fn known_in_window(&self, key: &[u8; 32], expired: &mut bool) -> bool {
        self.find(&String::from_utf8_lossy(key), expired).is_some()
    }

    fn find(&self, key: &str, expired: &mut bool) -> Option<Entry> {
        let now = (self.clock)();
        let mut index = self.shared.index.lock();

        let entry = index.entries.get_mut(key)?;
        let ttl = if entry.missing {
            MISSING_TTL
        } else {
            FOUND_TTL
        };
        if now.saturating_sub(entry.fetched_at) >= ttl {
            let missing = entry.missing;
            index.remove(key);
            if !missing {
                let _ = std::fs::remove_file(self.file(key));
            }
            *expired = true;
            self.shared.dirty.store(true, Ordering::SeqCst);
            return None;
        }

        if !entry.missing {
            entry.used_at = now;
            self.shared.touched.store(true, Ordering::Relaxed);
        }
        Some(*entry)
    }

    pub fn store(&self, email: &str, bytes: &[u8]) -> Result<PathBuf, CacheError> {
        let key = cache_key(email);
        let path = self.file(&key);
        let error = |source| CacheError::Io {
            path: path.clone(),
            source,
        };
        let temp = prepare(&path, |file| file.write_all(bytes)).map_err(error)?;

        let now = (self.clock)();
        let mut index = self.shared.index.lock();
        publish(temp, &path).map_err(error)?;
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
            self.shared.dirty.store(true, Ordering::SeqCst);
        }
        Ok(path)
    }

    pub fn store_missing(&self, email: &str) -> Result<(), CacheError> {
        let now = (self.clock)();
        let key = cache_key(email);
        let missing = Entry {
            fetched_at: now,
            used_at: now,
            bytes: 0,
            missing: true,
        };
        let mut index = self.shared.index.lock();
        match index.entries.entry(key) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(missing);
            }
            std::collections::hash_map::Entry::Occupied(slot) if !slot.get().missing => {
                let key = slot.key().clone();
                drop(index);
                return self.replace_hit(key, missing);
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                let old = slot.insert(missing);
                index.bytes -= u128::from(old.bytes);
            }
        }
        self.shared.dirty.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn replace_hit(&self, key: Arc<str>, missing: Entry) -> Result<(), CacheError> {
        let _writing = self.shared.writing.lock();
        let path = self.dir.join(INDEX);
        let mut snapshot = self.shared.index.lock().entries.clone();
        snapshot.insert(key.clone(), missing);
        publish_index(&path, &snapshot, INDEX_LIMIT)
            .map_err(|source| CacheError::Io { path, source })?;
        let mut index = self.shared.index.lock();
        let path = self.file(&key);
        if let Err(source) = std::fs::remove_file(&path)
            && source.kind() != std::io::ErrorKind::NotFound
        {
            self.shared.dirty.store(true, Ordering::SeqCst);
            return Err(CacheError::Io { path, source });
        }
        index.insert(key, missing);
        Ok(())
    }

    /// Writes what the downloads stored since the last write. Called when they settle.
    pub fn settle(&self) {
        let _writing = self.shared.writing.lock();
        if self.shared.dirty.swap(false, Ordering::SeqCst) {
            self.shared.touched.store(false, Ordering::SeqCst);
            self.write_index();
        }
    }

    /// Writes the use times as well. Called on drop.
    pub fn flush(&self) {
        let _writing = self.shared.writing.lock();
        self.flush_locked();
    }

    fn flush_locked(&self) {
        let dirty = self.shared.dirty.swap(false, Ordering::SeqCst);
        if self.shared.touched.swap(false, Ordering::SeqCst) || dirty {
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
        let _writing = self.shared.writing.lock();
        self.shared.dirty.store(false, Ordering::SeqCst);
        self.shared.touched.store(false, Ordering::SeqCst);
        self.write_index();
    }

    /// Under `writing`. Through a temporary file: a write cut short, or read half-way by
    /// the next run, would cost the whole cache. Losing the index costs a refetch, never
    /// the run, so a failed write is only logged.
    fn write_index(&self) {
        let path = self.dir.join(INDEX);
        let snapshot = self.shared.index.lock().entries.clone();
        if let Err(error) = publish_index(&path, &snapshot, INDEX_LIMIT) {
            self.shared.dirty.store(true, Ordering::SeqCst);
            tracing::warn!(?error, ?path, "could not write the avatar cache index");
        }
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        let mut owners = self.shared.writing.lock();
        *owners -= 1;
        if *owners == 0 {
            self.flush_locked();
        }
    }
}

fn publish_index(path: &Path, entries: &Entries, limit: usize) -> std::io::Result<()> {
    let temp = prepare(path, |file| {
        let mut target = std::io::BufWriter::with_capacity(64 * 1024, file);
        serde_json::to_writer(&mut target, entries).map_err(std::io::Error::other)?;
        target.flush()?;
        if target.get_ref().metadata()?.len() > limit as u64 {
            return Err(std::io::Error::other("Avatar cache index is too large."));
        }
        Ok(())
    })?;
    publish(temp, path)
}

struct IndexReader(usize);

impl<'de> serde::de::Visitor<'de> for IndexReader {
    type Value = Index;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an avatar cache index")
    }

    fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Index, M::Error> {
        #[derive(serde::Deserialize)]
        struct Key<'a>(#[serde(borrow)] std::borrow::Cow<'a, str>);

        let mut index = Index {
            entries: Entries::with_capacity((self.0 / 96).min(16_384)),
            bytes: 0,
        };
        while let Some((Key(key), entry)) = map.next_entry::<Key<'_>, Entry>()? {
            if valid_key(&key) {
                index.insert(Arc::from(key.as_ref()), entry);
            }
        }
        Ok(index)
    }
}

fn decode_index<'de>(
    source: impl serde_json::de::Read<'de>,
    size: usize,
) -> serde_json::Result<Index> {
    let mut decoder = serde_json::Deserializer::new(source);
    let index = serde::Deserializer::deserialize_map(&mut decoder, IndexReader(size))?;
    decoder.end()?;
    Ok(index)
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
    let size = metadata.len() as usize;
    let index = if legacy {
        let source = serde_json::de::IoRead::new(std::io::BufReader::new(&mut file));
        decode_index(source, size).map_err(std::io::Error::other)?
    } else {
        let mut bytes = Vec::with_capacity(size + 1);
        file.read_to_end(&mut bytes)?;
        decode_index(serde_json::de::SliceRead::new(&bytes), size).unwrap_or_else(|error| {
            tracing::warn!(
                ?error,
                ?path,
                "avatar cache index unreadable, starting over"
            );
            Index::default()
        })
    };
    if file.limit() == 0 {
        return Err(std::io::Error::other("Avatar cache index is too large."));
    }
    if legacy {
        publish_index(path, &index.entries, limit)?;
    }
    Ok(index)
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
            assert!(!cache.known_in_window(&hash_bytes(email), &mut expired));
        }
        assert!(expired);
        let path = dir.path().join(INDEX);
        assert_eq!(read_index(&path, INDEX_LIMIT).unwrap().entries.len(), 2);
        cache.settle();
        assert!(read_index(&path, INDEX_LIMIT).unwrap().entries.is_empty());
        Ok(())
    }

    #[test]
    fn escaped_and_repeated_keys_use_only_the_last_weight() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(INDEX);
        let key = "a".repeat(32);
        let escaped = key.replace('a', r"\u0061");
        let row = |bytes| format!(r#"{{"fetched_at":1,"used_at":1,"bytes":{bytes}}}"#);
        let json = format!(
            r#"{{"{key}":{},"bad":{},"{escaped}":{}}}"#,
            row(7),
            row(4),
            row(9)
        );
        std::fs::write(&path, &json)?;
        let index = read_index(&path, INDEX_LIMIT)?;
        assert_eq!(index.entries.len(), 1);
        assert_eq!(index.bytes, 9);
        assert_eq!(index.entries[key.as_str()].bytes, 9);
        std::fs::write(&path, format!("{json} null"))?;
        assert!(read_index(&path, INDEX_LIMIT)?.entries.is_empty());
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
