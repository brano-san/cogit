//! Rows of the Repositories tree, cached until the repository changes.

use crate::{AppState, OpenRepo, RepoId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::Ordering;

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
    pub(crate) rows: HashMap<RepoId, RepoOverview>,
    /// Per repository: a change in one says nothing about a row of another.
    reading: HashMap<RepoId, u64>,
    next_read: u64,
}

impl RowCache {
    /// What `keep` needs to tell a read that raced a change of `repo`.
    fn begin(&mut self, repo: RepoId) -> u64 {
        self.next_read = self.next_read.wrapping_add(1);
        self.reading.insert(repo, self.next_read);
        self.next_read
    }

    fn keep(&mut self, since: u64, row: RepoOverview) {
        if self.reading.get(&row.repo) == Some(&since) {
            self.reading.remove(&row.repo);
            self.rows.insert(row.repo, row);
        }
    }

    pub(crate) fn forget(&mut self, repo: RepoId) {
        self.rows.remove(&repo);
        self.reading.remove(&repo);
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
                if let Some(row) = cache.rows.get(&open.id) {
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
        let since = {
            let repos = self.repos.read();
            repos.get(&open.id)?;
            let mut cache = self.cached_rows.write();
            if let Some(row) = cache.rows.get(&open.id) {
                return Some(row.clone());
            }
            cache.begin(open.id)
        };
        let row = self.overview_of(open);
        self.rows_read.fetch_add(1, Ordering::Relaxed);
        self.cached_rows.write().keep(since, row.clone());
        Some(row)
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
        cache.keep(since, row(1));
        assert!(cache.rows.is_empty());
    }

    // One counter for every repository: a change in a noisy one threw away rows of all the
    // others read meanwhile, and the next list read them again with a full status.
    #[test]
    fn a_change_in_another_repository_does_not_throw_the_row_away() {
        let mut cache = RowCache::default();
        let since = cache.begin(RepoId(1));
        cache.forget(RepoId(2));
        cache.keep(since, row(1));
        assert!(cache.rows.contains_key(&RepoId(1)));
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
        assert!(state.cached_rows.read().reading.is_empty());
    }

    #[test]
    fn an_older_row_read_cannot_complete_a_newer_read() {
        let mut cache = RowCache::default();
        let old = cache.begin(RepoId(1));
        cache.forget(RepoId(1));
        let current = cache.begin(RepoId(1));
        cache.keep(old, row(1));
        assert!(cache.rows.is_empty());
        cache.keep(current, row(1));
        assert_eq!(cache.rows.len(), 1);
        assert!(cache.reading.is_empty());
    }

    #[test]
    fn a_row_read_undisturbed_is_kept() {
        let mut cache = RowCache::default();
        let since = cache.begin(RepoId(1));
        cache.keep(since, row(1));
        assert!(cache.rows.contains_key(&RepoId(1)));
    }
}
