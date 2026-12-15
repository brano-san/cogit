//! Rows of the Repositories tree, cached until the repository changes.

use crate::{AppState, OpenRepo, RepoId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

/// Commits arrive with their lane placement so the UI never computes layout (INV-02).
/// One row of the repository tree: enough to draw it without opening every repository.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoOverview {
    pub repo: RepoId,
    pub name: String,
    pub root: String,
    pub branch: Option<String>,
    /// On a detached HEAD, a branch whose tip it is, else `abc1234: subject`.
    pub branch_at: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub dirty: bool,
    /// The folder is gone. The row stays so the user can remove it on purpose (T3.7).
    pub missing: bool,
    /// An operation stopped half way, or a detached HEAD: the row labels it (#22).
    pub state: git_engine::RepoState,
    /// Sparse checkout is on: the size of its set (F-955).
    pub sparse: Option<u32>,
}

/// Tree rows by repository. A row read while its repository changed is not kept: the read
/// began before the change and may describe the state before it.
#[derive(Debug, Default)]
pub(crate) struct RowCache {
    /// Per repository: a change in one says nothing about a row of another.
    rows: HashMap<RepoId, Arc<OnceLock<RepoOverview>>>,
}

impl RowCache {
    fn begin(&mut self, repo: RepoId) -> Arc<OnceLock<RepoOverview>> {
        self.rows.entry(repo).or_default().clone()
    }

    pub(crate) fn get(&self, repo: RepoId) -> Option<&RepoOverview> {
        self.rows.get(&repo)?.get()
    }

    pub(crate) fn for_pulse(&mut self, repo: RepoId) -> Option<RepoOverview> {
        let slot = self.rows.get(&repo)?;
        if let Some(row) = slot.get() {
            return Some(row.clone());
        }
        self.forget(repo);
        None
    }

    pub(crate) fn forget(&mut self, repo: RepoId) {
        self.rows.remove(&repo);
    }
}

impl AppState {
    /// Sorted by name so the tree does not reshuffle when a repository is reopened.
    #[must_use]
    pub fn overviews(&self) -> Vec<RepoOverview> {
        let mut rows = Vec::new();
        let mut missing = Vec::new();
        {
            let repos = self.repos.read();
            let cache = self.cached_rows.read();
            rows.reserve(repos.len());
            for open in repos.values().filter(|open| open.listed) {
                if let Some(row) = cache.get(open.id) {
                    rows.push(row.clone());
                } else {
                    missing.push(open.clone());
                }
            }
        }
        missing.sort_unstable_by_key(|open| open.id);
        rows.extend(missing.iter().filter_map(|open| self.row_for(open)));
        rows.sort_unstable_by(|a, b| a.name.cmp(&b.name).then(a.repo.cmp(&b.repo)));
        rows
    }

    /// Reading a row costs a `head`, a `branches` and a `status`; the panel asks for the
    /// whole tree on every refresh, and most rows have not moved since it last asked.
    fn row_for(&self, open: &OpenRepo) -> Option<RepoOverview> {
        let pending = {
            let repos = self.repos.read();
            repos.get(&open.id)?;
            self.cached_rows.write().begin(open.id)
        };
        let row = pending.get_or_init(|| {
            let row = self.overview_of(open);
            self.rows_read.fetch_add(1, Ordering::Relaxed);
            row
        });
        Some(row.clone())
    }

    fn overview_of(&self, open: &OpenRepo) -> RepoOverview {
        if let Some(remote) = self.remote(open.id) {
            return self.overview_through(open, &remote);
        }
        self.local_overview_of(open)
    }

    pub(crate) fn local_overview_of(&self, open: &OpenRepo) -> RepoOverview {
        let mut row = RepoOverview {
            repo: open.id,
            name: open.display_name.clone(),
            root: git_engine::slash_path(&open.root),
            branch: None,
            branch_at: None,
            ahead: 0,
            behind: 0,
            dirty: false,
            missing: false,
            state: git_engine::RepoState::Clean,
            sparse: None,
        };

        let Ok(handle) = git_engine::RepoHandle::open_root(&open.root) else {
            self.handles.forget(open.id);
            row.missing = true;
            return row;
        };
        // A part that cannot be read leaves its default in the row, and says why in the log.
        let logged = |part: &'static str| {
            move |err: &git_engine::GitError| {
                tracing::error!(error = ?err, context = part, root = %open.root.display());
            }
        };
        match handle.head().inspect_err(logged("repository row: head")) {
            Ok(git_engine::Head::Branch { name, .. }) => row.branch = Some(name),
            Ok(git_engine::Head::Detached { oid }) => {
                row.branch_at = Some(handle.detached_name(&oid))
            }
            _ => {}
        }
        (row.ahead, row.behind) = handle.head_divergence().unwrap_or_default();
        if let Ok(status) = self
            .walked(open.id)
            .map(|files| files.state.status)
            .inspect_err(logged("repository row: status"))
        {
            row.dirty = !status.is_clean();
        }
        if let Ok(state) = handle.state().inspect_err(logged("repository row: state")) {
            row.state = state;
        }
        row.sparse = handle.sparse_size();
        row
    }

    /// Whatever this repository's row said is no longer true.
    pub fn forget_row(&self, repo: RepoId) {
        self.cached_rows.write().forget(repo);
    }

    /// How many rows were built from git rather than served from the last look.
    #[must_use]
    pub fn rows_read(&self) -> u32 {
        self.rows_read.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(feature = "loopback"))]
    fn review_unwatched_pulse_retires_an_unpublished_overview() {
        let fixture = test_fixtures::linear(2).unwrap();
        let state = AppState::new();
        let repo = state.register(fixture.path().to_owned(), "test".into());
        let slot = state.cached_rows.write().begin(repo);
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                slot.get_or_init(|| {
                    let row = state.overview_of(&state.get(repo).unwrap());
                    barrier.wait();
                    barrier.wait();
                    row
                })
            });
            barrier.wait();
            fixture.write_file("new.txt", "edit").unwrap();
            let pulse = state.pulse(fixture.path());
            barrier.wait();
            assert!(pulse.dirty);
            assert!(!first.join().unwrap().dirty);
            assert!(state.overviews()[0].dirty);
        });
    }

    #[test]
    fn simultaneous_panels_share_one_overview_until_invalidation() {
        let fixture = test_fixtures::linear(2).unwrap();
        let state = AppState::new();
        let repo = state.register(fixture.path().to_path_buf(), "history".into());
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    start.wait();
                    let rows = state.overviews();
                    assert_eq!(rows.len(), 1);
                    assert!(!rows[0].dirty);
                });
            }
        });
        assert_eq!(state.rows_read(), 1);
        fixture.write_file("new.txt", "changed").unwrap();
        state.forget_row(repo);
        assert!(state.overviews()[0].dirty);
        assert_eq!(state.rows_read(), 2);
    }

    fn row(repo: u32) -> RepoOverview {
        RepoOverview {
            repo: RepoId(repo),
            name: "a".into(),
            root: "/a".into(),
            branch: None,
            branch_at: None,
            ahead: 0,
            behind: 0,
            dirty: false,
            missing: false,
            state: git_engine::RepoState::Clean,
            sparse: None,
        }
    }

    // The watcher dropped the row while the tree was reading it, and the read then put back
    // what it saw before the commit: the row stayed stale until the next change.
    #[test]
    fn a_row_read_across_a_change_is_not_kept() {
        let mut cache = RowCache::default();
        let since = cache.begin(RepoId(1));
        cache.forget(RepoId(1));
        since.set(row(1)).unwrap();
        assert!(cache.rows.is_empty());
    }

    // One counter for every repository: a change in a noisy one threw away rows of all the
    // others read meanwhile, and the next list read them again with a full status.
    #[test]
    fn a_change_in_another_repository_does_not_throw_the_row_away() {
        let mut cache = RowCache::default();
        let since = cache.begin(RepoId(1));
        cache.forget(RepoId(2));
        since.set(row(1)).unwrap();
        assert!(cache.get(RepoId(1)).is_some());
    }

    #[cfg(not(feature = "loopback"))]
    #[test]
    fn ten_open_show_close_cycles_release_tasks_and_row_state() {
        let fixture = test_fixtures::linear(2).unwrap();
        let state = AppState::new();
        let readers = || std::sync::Arc::strong_count(&state.cached_rows);
        let initial = readers();
        for _ in 0..10 {
            let repo = state.open_repository(fixture.path()).unwrap().repo;
            state.show_repository(Some(repo));
            assert!(readers() > initial);
            assert_eq!(state.overviews().len(), 1);
            state.forget_row(repo);
            assert!(state.close_repository(repo));
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while readers() != initial && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(readers(), initial);
        assert!(state.watchers.read().is_empty());
        assert!(state.silences.lock().is_empty());
        assert_eq!(state.handles.held(), 0);
        assert!(state.cached_rows.read().rows.is_empty());
    }

    #[test]
    fn an_older_row_read_cannot_complete_a_newer_read() {
        let mut cache = RowCache::default();
        let old = cache.begin(RepoId(1));
        cache.forget(RepoId(1));
        let current = cache.begin(RepoId(1));
        old.set(row(1)).unwrap();
        assert!(cache.get(RepoId(1)).is_none());
        current.set(row(1)).unwrap();
        assert_eq!(cache.rows.len(), 1);
        assert!(cache.get(RepoId(1)).is_some());
    }

    #[test]
    fn a_row_read_undisturbed_is_kept() {
        let mut cache = RowCache::default();
        let since = cache.begin(RepoId(1));
        since.set(row(1)).unwrap();
        assert!(cache.get(RepoId(1)).is_some());
    }
}
