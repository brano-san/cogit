use crate::{AppState, RepoId};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The merge caches of every repository together; the least recently used go first.
const LIMIT: u64 = 64 << 20;
static WRITES_LEFT: AtomicUsize = AtomicUsize::new(0);

impl AppState {
    /// Merge verdicts and patch-ids outlive the run: they stay true while the objects exist,
    /// and the first judgement in a run cost seconds (R-1010).
    pub fn use_merge_cache(&self, cache_dir: PathBuf) {
        let _ = self.merge_store.set(cache_dir.join("merges"));
    }

    /// Branches ▸ merged marks (F-949); a newer scan, of any repository, stops this one.
    pub(crate) fn local_branch_merges(
        &self,
        repo: RepoId,
    ) -> Result<Vec<git_engine::BranchMerge>, git_engine::GitError> {
        let handle = self.handle(repo)?;
        let mine = self.merge_scan.fetch_add(1, Ordering::Relaxed) + 1;
        let cancelled = || self.merge_scan.load(Ordering::Relaxed) != mine;
        let started = std::time::Instant::now();
        let found = self.with_merge_cache(repo, |cache| handle.branch_merges(cache, &cancelled));
        git_engine::log_timed!(started.elapsed(), elapsed = ?started.elapsed(), cancelled = cancelled(), "branch merges");
        found
    }

    pub(crate) fn with_merge_cache<T>(
        &self,
        repo: RepoId,
        work: impl FnOnce(&mut git_engine::MergeCache) -> T,
    ) -> T {
        let file = self.merge_file(repo);
        let kept = self.merges.lock().remove(&repo);
        let mut cache = kept
            .or_else(|| file.as_deref().and_then(read))
            .unwrap_or_default();
        let before = cache.len();
        let answer = work(&mut cache);
        if cache.len() != before
            && let Some(file) = file
        {
            write_later(file, cache.encode());
        }
        let mut merges = self.merges.lock();
        if self.repos.read().contains_key(&repo) {
            merges.entry(repo).or_default().absorb(cache);
        }
        answer
    }

    fn merge_file(&self, repo: RepoId) -> Option<PathBuf> {
        let dir = self.merge_store.get()?;
        let common = self.handle(repo).ok()?.common_dir().canonicalize();
        let common = common
            .inspect_err(|err| tracing::warn!(?err, context = "merge cache identity"))
            .ok()?;
        let hash = Sha256::new()
            .chain_update(b"merges\0")
            .chain_update(common.as_os_str().as_encoded_bytes())
            .finalize();
        Some(dir.join(format!("{}.merges", crate::hex::encode(&hash))))
    }
}

fn read(file: &Path) -> Option<git_engine::MergeCache> {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            tracing::warn!(?err, context = "reading the merge cache");
            return None;
        }
    };
    let cache = git_engine::MergeCache::decode(&bytes);
    if cache.is_none() {
        tracing::warn!(path = %file.display(), "invalid merge cache");
    }
    cache
}

/// Off the caller's thread; one write at a time, so two scans never race on a file.
fn write_later(file: PathBuf, bytes: Vec<u8>) {
    WRITES_LEFT.fetch_add(1, Ordering::AcqRel);
    let spawned = std::thread::Builder::new()
        .name("merge-store".into())
        .spawn(move || {
            static WRITER: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
            let _guard = WRITER.lock();
            if let Err(err) = write(&file, &bytes) {
                tracing::warn!(?err, context = "saving the merge cache");
            }
            WRITES_LEFT.fetch_sub(1, Ordering::AcqRel);
        });
    if let Err(err) = spawned {
        WRITES_LEFT.fetch_sub(1, Ordering::AcqRel);
        tracing::warn!(?err, context = "starting the merge cache writer");
    }
}

fn write(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let Some(dir) = file.parent() else {
        return Ok(());
    };
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.persist(file).map_err(|err| err.error)?;
    crate::topology::trim(dir, "merges", LIMIT)
}

/// For tests and benchmarks: returns once every write started so far is on the disk.
pub fn wait_for_merge_cache_writes() {
    while WRITES_LEFT.load(Ordering::Acquire) > 0 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
