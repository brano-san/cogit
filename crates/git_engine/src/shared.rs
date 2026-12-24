use crate::repo::env_free;
use crate::{GitError, RepoHandle, Result};
use gix::index::entry::Flags;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A repository opened once — discovery, config files, ref store — and handed out as a
/// fresh [`RepoHandle`] per call; opening it anew cost ~0.8 ms a call.
///
/// What the snapshot does not follow by itself is the config, so every file it was read
/// from (and the repository's own, even if absent) is stamped; [`SharedRepo::is_current`]
/// says whether one changed. Refs, HEAD and new objects are read from disk as they are
/// asked for; the index through `RepoHandle::current_index`. Nothing stays mapped between
/// calls: Windows refuses to replace or delete a mapped file, and `git` rewrites
/// `packed-refs` and deletes packs.
pub struct SharedRepo {
    template: gix::ThreadSafeRepository,
    mailmap_cache: std::sync::Arc<crate::mailmap::Cache>,
    stamps: Vec<(PathBuf, Option<Stamp>)>,
    packed_refs: std::sync::Mutex<Option<Stamp>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: SystemTime,
    len: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok()?,
        len: meta.len(),
    })
}

impl std::fmt::Debug for SharedRepo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedRepo")
            .field("git_dir", &self.template.git_dir())
            .finish_non_exhaustive()
    }
}

impl SharedRepo {
    /// Opens the repository whose root is `root`, as [`RepoHandle::open_root`] does.
    pub fn open(root: &Path) -> Result<Self> {
        if !root.exists() {
            return Err(GitError::RepoMissing(root.display().to_string()));
        }
        let mut template = gix::ThreadSafeRepository::discover_opts(
            root,
            gix::discover::upwards::Options::default(),
            |_, _| env_free(),
        )
        .map_err(|err| crate::repo::not_opened(root, &err))?;
        crate::repo::rooted_at(
            template.work_dir().unwrap_or_else(|| template.git_dir()),
            root,
        )?;
        crate::repo::readable_refs(&template.to_thread_local(), root)?;
        template.refs.set_packed_buffer_mmap_threshold(u64::MAX);
        let stamps = config_sources(&template.to_thread_local())
            .into_iter()
            .map(|path| {
                let now = stamp(&path);
                (path, now)
            })
            .collect();
        let packed_refs = std::sync::Mutex::new(stamp(&template.refs.packed_refs_path()));
        Ok(Self {
            template,
            mailmap_cache: std::sync::Arc::default(),
            stamps,
            packed_refs,
        })
    }

    /// False once a config file it read has changed, appeared or gone — or the repository
    /// itself has, since its `config` goes with it.
    #[must_use]
    pub fn is_current(&self) -> bool {
        self.stamps.iter().all(|(path, was)| stamp(path) == *was)
    }

    /// A handle with an object store of its own, so the packs it maps are let go with it.
    pub fn handle(&self) -> Result<RepoHandle> {
        self.refresh_packed_refs();
        let mut sync = self.template.clone();
        // Not `Store::try_from(&template)`: that copies the slot count counted once, at open,
        // and every lookup fails once more packs than that exist. Counted anew per handle.
        let objects = &*self.template.objects;
        let store = gix::odb::Store::at_opts(
            objects.path().into(),
            objects.object_hash(),
            &mut objects.replacements(),
            gix::odb::store::init::Options {
                use_multi_pack_index: objects.use_multi_pack_index(),
                ..Default::default()
            },
        )
        .map_err(|err| GitError::Internal(format!("cannot open the object store: {err}")))?;
        sync.objects = gix::parallel::OwnShared::new(store);
        Ok(RepoHandle::with_mailmap(
            sync.to_thread_local(),
            self.mailmap_cache.clone(),
        ))
    }
}

impl SharedRepo {
    /// gix keeps the `packed-refs` it read until the file has a strictly newer mtime, so a
    /// rewrite within one tick of the file system clock went unseen (as for the index, R-481).
    /// A changed size or time is a reason to read it anew; the size catches the same tick.
    fn refresh_packed_refs(&self) {
        let now = stamp(&self.template.refs.packed_refs_path());
        let mut seen = self
            .packed_refs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *seen == now {
            return;
        }
        *seen = now;
        // Gone, gix drops its copy by itself.
        if now.is_some()
            && let Err(error) = self.template.refs.force_refresh_packed_buffer()
        {
            tracing::error!(?error, context = "rereading packed-refs");
        }
    }
}

impl RepoHandle {
    /// The index as it is on disk now. gix rereads the snapshot every handle of a
    /// `SharedRepo` shares only on a strictly newer mtime, so two writes within one tick of
    /// the file system's clock left it at the first (R-481). The checksum git writes at the
    /// end of the file tells; `index.skipHash` writes zeros, and then it is read anew.
    pub(crate) fn current_index(&self) -> Result<gix::worktree::IndexPersistedOrInMemory> {
        let snapshot = self
            .repo
            .index_or_empty()
            .map_err(|err| GitError::Internal(format!("cannot read the index: {err}")))?;
        let current = match snapshot.checksum() {
            None => true,
            Some(sum) if sum.is_null() => false,
            Some(sum) => ends_with(&self.repo.index_path(), sum.as_slice()),
        };
        if current {
            return Ok(snapshot.into());
        }
        match self.repo.open_index() {
            Ok(fresh) => Ok(fresh.into()),
            Err(err) => {
                tracing::error!(error = ?err, context = "rereading the index, the shared snapshot is used");
                Ok(snapshot.into())
            }
        }
    }

    /// `repo.status()` against [`RepoHandle::current_index`], read as git reads it: gix
    /// passes over every skip-worktree entry, git not over one whose file is on disk.
    pub(crate) fn status_platform(
        &self,
    ) -> Result<gix::status::Platform<'_, gix::progress::Discard>> {
        let mut index = self.current_index()?;
        let present = self.present_outside_sparse(&index);
        if !present.is_empty() {
            let mut own = gix::index::File::clone(&index);
            for at in present {
                own.entries_mut()[at].flags.remove(Flags::SKIP_WORKTREE);
            }
            index = own.into();
        }
        Ok(self.start_status()?.index(index))
    }

    /// Whether git itself drops skip-worktree from a file it finds on disk.
    pub(crate) fn tracks_present_files(&self) -> bool {
        let config = self.repo.config_snapshot();
        self.sparse_checkout()
            && config.boolean("sparse.expectFilesOutsideOfPatterns") != Some(true)
    }

    /// The positions of the skip-worktree entries whose file is on disk all the same.
    pub(crate) fn present_outside_sparse(&self, index: &gix::index::State) -> Vec<usize> {
        let mut present = Vec::new();
        if !self.tracks_present_files() {
            return present;
        }
        let on_disk = |path: &[u8]| {
            gix::path::from_byte_slice(path)
                .is_ok_and(|path| self.root().join(path).symlink_metadata().is_ok())
        };
        // Most entries are in folders that are not there: one look answers for them all.
        let mut missing: Option<&[u8]> = None;
        for (at, entry) in index.entries().iter().enumerate() {
            let path: &[u8] = entry.path(index);
            if !entry.flags.contains(Flags::SKIP_WORKTREE)
                || missing.is_some_and(|folder| path.starts_with(folder))
            {
                continue;
            }
            if on_disk(path) {
                present.push(at);
                continue;
            }
            let slashes = path.iter().enumerate().filter(|(_, byte)| **byte == b'/');
            missing = slashes
                .map(|(at, _)| &path[..=at])
                .find(|folder| !on_disk(folder));
        }
        present
    }

    pub(crate) fn start_status(&self) -> Result<gix::status::Platform<'_, gix::progress::Discard>> {
        self.repo
            .status(gix::progress::Discard)
            .map_err(|err| GitError::Internal(format!("cannot start status: {err}")))
    }
}

/// Whether the file ends in `trailer`, a checksum: at most 64 bytes, read onto the stack.
fn ends_with(path: &Path, trailer: &[u8]) -> bool {
    use std::io::{Read as _, Seek as _};
    let mut bytes = [0; 64];
    let Some(bytes) = bytes.get_mut(..trailer.len()) else {
        return false;
    };
    let Ok(back) = i64::try_from(trailer.len()) else {
        return false;
    };
    std::fs::File::open(path)
        .and_then(|mut file| {
            file.seek(std::io::SeekFrom::End(-back))?;
            file.read_exact(bytes)
        })
        .is_ok_and(|()| bytes == trailer)
}

/// Every file the config came from, plus the repository's own two in case they appear.
fn config_sources(repo: &gix::Repository) -> Vec<PathBuf> {
    let snapshot = repo.config_snapshot();
    let mut sources: Vec<_> = snapshot
        .plumbing()
        .sections()
        .filter_map(|section| section.meta().path.as_ref())
        .collect();
    sources.sort_unstable();
    sources.dedup();
    let mut paths: Vec<_> = sources.into_iter().cloned().collect();
    paths.push(repo.common_dir().join("config"));
    paths.push(repo.git_dir().join("config.worktree"));
    // `includeIf "onbranch:…"` is decided by HEAD at open.
    paths.push(repo.git_dir().join("HEAD"));
    paths.sort();
    paths.dedup();
    paths
}
