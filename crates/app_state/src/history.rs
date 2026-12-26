//! Reads of history: commits and their files, blame, the history of a file, a line or a
//! fragment, content search and lookups.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{AppState, RepoId};

/// Object stores whose scan is kept: the ones on screen lately, not every one ever opened.
const SCANNED_STORES: usize = 8;
pub(crate) type ScannedStore = (PathBuf, Arc<parking_lot::Mutex<git_engine::Reachable>>);

#[derive(Default)]
pub(crate) struct ProjectionCache {
    ticket: u64,
    pub(crate) entry: Option<(RepoId, git_engine::RenameProjection)>,
}

impl AppState {
    pub(crate) fn local_commit_messages(
        &self,
        repo: RepoId,
        oids: &[String],
    ) -> Result<Option<Vec<String>>, git_engine::GitError> {
        self.handle(repo)?.commit_messages(oids).map(Some)
    }

    pub(crate) fn local_commit_details(
        &self,
        repo: RepoId,
        rev: &str,
    ) -> Result<git_engine::CommitDetails, git_engine::GitError> {
        self.handle(repo)?.commit_details(rev)
    }

    pub(crate) fn local_commit_files(
        &self,
        repo: RepoId,
        rev: &str,
    ) -> Result<Vec<git_engine::FileEntry>, git_engine::GitError> {
        let handle = self.handle(repo)?;
        let ticket = {
            let mut cache = self.projection.lock();
            cache.ticket = cache.ticket.wrapping_add(1);
            cache.ticket
        };
        let (files, projection) = handle.commit_projection(rev)?;
        let retired = {
            let repos = self.repos.read();
            let mut cache = self.projection.lock();
            if cache.ticket == ticket && repos.contains_key(&repo) {
                std::mem::replace(&mut cache.entry, projection.map(|p| (repo, p)))
            } else {
                None
            }
        };
        drop(retired);
        Ok(files)
    }

    pub(crate) fn local_tree_files(
        &self,
        repo: RepoId,
        rev: &str,
    ) -> Result<Vec<String>, git_engine::GitError> {
        self.handle(repo)?.tree_files(rev)
    }

    pub(crate) fn local_file_count(
        &self,
        repo: RepoId,
        rev: Option<&str>,
    ) -> Result<u32, git_engine::GitError> {
        self.handle(repo)?.file_count(rev)
    }

    /// Looks inside files, handing matches over in batches as they are found.
    pub fn search_contents(
        &self,
        repo: RepoId,
        request: &git_engine::SearchRequest<'_>,
        cancelled: &dyn Fn() -> bool,
        on_batch: &mut dyn FnMut(Vec<git_engine::ContentMatch>),
    ) -> Result<(), git_engine::GitError> {
        if let Some(remote) = self.remote(repo) {
            return self.search_through(&remote, request, cancelled, on_batch);
        }
        self.handle(repo)?
            .search_contents(request, cancelled, on_batch)
    }

    pub(crate) fn local_find(
        &self,
        repo: RepoId,
        query: &str,
        limit: u32,
    ) -> Result<Vec<git_engine::Found>, git_engine::GitError> {
        self.handle(repo)?.find(query, limit as usize)
    }

    pub(crate) fn local_ref_dates(
        &self,
        repo: RepoId,
    ) -> Result<Vec<git_engine::RefDate>, git_engine::GitError> {
        self.handle(repo)?.ref_dates()
    }

    pub(crate) fn local_other_refs(
        &self,
        repo: RepoId,
    ) -> Result<Vec<git_engine::OtherRef>, git_engine::GitError> {
        self.handle(repo)?.other_refs()
    }

    pub(crate) fn local_lost_commits(
        &self,
        repo: RepoId,
        limit: u32,
    ) -> Result<Vec<git_engine::CommitRow>, git_engine::GitError> {
        let handle = self.handle(repo)?;
        let store = handle.common_dir();
        let store = store.canonicalize().unwrap_or_else(|_| store.to_path_buf());
        let cache = self.scanned_store(&store);
        // Held through the scan: another worktree of the store waits for it instead of opening
        // the same objects a second time.
        let mut cache = cache.lock();
        handle.lost_commits_with(limit as usize, &mut cache)
    }

    /// What is known of the commits in the object store at `store`, newest used last.
    fn scanned_store(&self, store: &Path) -> Arc<parking_lot::Mutex<git_engine::Reachable>> {
        let mut stores = self.scanned_stores.lock();
        let held = stores
            .iter()
            .position(|(path, _)| path == store)
            .map(|at| stores.remove(at).1);
        let cache = held.unwrap_or_default();
        stores.push((store.to_path_buf(), Arc::clone(&cache)));
        if stores.len() > SCANNED_STORES {
            stores.remove(0);
        }
        cache
    }

    pub(crate) fn local_blame(
        &self,
        repo: RepoId,
        path: &str,
        rev: &str,
    ) -> Result<Vec<git_engine::BlameLine>, git_engine::GitError> {
        self.handle(repo)?.blame(path, rev)
    }

    pub(crate) fn local_line_history(
        &self,
        repo: RepoId,
        path: &str,
        rev: &str,
        line: u32,
        limit: usize,
    ) -> Result<Vec<git_engine::LineVersion>, git_engine::GitError> {
        self.handle(repo)?.line_history(path, rev, line, limit)
    }

    pub(crate) fn local_file_revisions(
        &self,
        repo: RepoId,
        path: &str,
        rev: &str,
        limit: usize,
    ) -> Result<Vec<git_engine::CommitRow>, git_engine::GitError> {
        self.handle(repo)?.file_revisions(path, rev, limit)
    }

    /// Every commit that changed a fragment of a file, newest first.
    pub(crate) fn local_investigate(
        &self,
        repo: RepoId,
        path: &str,
        from: u32,
        to: u32,
        limit: u32,
    ) -> Result<Vec<git_engine::InvestigationStep>, git_engine::GitError> {
        self.handle(repo)?
            .investigate(path, from, to, limit as usize)
    }
}

#[cfg(not(feature = "loopback"))]
#[test]
fn late_commit_files_cannot_evict_active_projection() {
    use git_engine::probes::{Operation::Comparison, observe, trace};
    let f = test_fixtures::linear(1).unwrap();
    let commit = |i| {
        f.git(&["add", "."]).unwrap();
        f.commit_staged(i, "edit").unwrap()
    };
    f.write_file("tracked", "one").unwrap();
    commit(2);
    f.write_file("tracked", "two").unwrap();
    f.write_file("mixed", "other").unwrap();
    let a = commit(3);
    for path in ["x", "y"] {
        f.write_file(path, path).unwrap();
    }
    let b = commit(4);
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let (ready, wait) = std::sync::mpsc::channel();
    let (resume, paused) = std::sync::mpsc::channel();
    let limit = std::time::Duration::from_secs(30);
    std::thread::scope(|scope| {
        let first = std::cell::Cell::new(true);
        let slow = scope.spawn(|| {
            observe(
                move |op| {
                    if op == Comparison && first.replace(false) {
                        ready.send(()).unwrap();
                        paused.recv_timeout(limit).unwrap();
                    }
                },
                || state.commit_files(repo, &a).unwrap(),
            )
        });
        wait.recv_timeout(limit).unwrap();
        assert_eq!(state.commit_files(repo, &b).unwrap().len(), 2);
        resume.send(()).unwrap();
        assert_eq!(slow.join().unwrap().len(), 2);
    });
    let spec = git_engine::DiffSpec::CommitVsParent { oid: b };
    let (_, events) = trace(|| {
        for path in ["x", "y"] {
            state
                .diff_preview(repo, &spec, path, &Default::default())
                .unwrap();
        }
    });
    assert_eq!(events.iter().filter(|&&op| op == Comparison).count(), 0);
}
