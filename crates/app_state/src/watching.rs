//! On Windows only the repository the panels show is watched: it refuses to rename a folder
//! while a watch handle is open anywhere below it (R-351). Elsewhere the last three shown keep
//! theirs, so a switch back does not walk the tree again (R-924).

use crate::{AppEvent, AppState, RepoId, RepoOverview};
use git_engine::IgnoredPaths;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const KEPT_WATCHERS: usize = if cfg!(windows) { 1 } else { 3 };

impl AppState {
    /// What changed while it was not watched is read afresh: its row here, its graph by
    /// the refs print (R-300), the rest by the open that brought it back.
    pub fn show_repository(&self, repo: Option<RepoId>) {
        let started = std::time::Instant::now();
        self.worktree_counts.lock().clear();
        let lock;
        let left: Vec<fs_watcher::RepoWatcher> = {
            let mut watchers = self.watchers.write();
            lock = started.elapsed();
            *self.shown.lock() = repo;
            let kept = {
                let mut recent = self.recently_shown.lock();
                if let Some(repo) = repo {
                    recent.retain(|id| *id != repo);
                    recent.insert(0, repo);
                    recent.truncate(KEPT_WATCHERS);
                } else if KEPT_WATCHERS == 1 {
                    recent.clear();
                }
                recent.clone()
            };
            let others: Vec<RepoId> = watchers
                .keys()
                .copied()
                .filter(|id| Some(*id) != repo && !kept.contains(id))
                .collect();
            others.iter().filter_map(|id| watchers.remove(id)).collect()
        };
        let stopped = left.len();
        let step = std::time::Instant::now();
        // Outside the lock: dropping one joins the thread that delivers its events (R-126).
        drop(left);
        let stop = step.elapsed();
        let step = std::time::Instant::now();
        let remote = repo.filter(|repo| self.is_remote(*repo));
        let watched_again = repo
            .filter(|_| remote.is_none())
            .is_some_and(|repo| self.watch_again(repo));
        if let Some(repo) = repo.filter(|_| !watched_again) {
            self.forget_row(repo);
        }
        let watch = step.elapsed();
        let step = std::time::Instant::now();
        self.show_on_agents();
        git_engine::log_timed!(
            started.elapsed(),
            repo = repo.map(|repo| repo.0),
            stopped,
            watched_again,
            lock_ms = lock.as_millis(),
            stop_ms = stop.as_millis(),
            watch_ms = watch.as_millis(),
            agents_ms = step.elapsed().as_millis(),
            elapsed_ms = started.elapsed().as_millis(),
            "showing a repository"
        );
    }

    pub(crate) fn is_shown(&self, repo: RepoId) -> bool {
        *self.shown.lock() == Some(repo)
    }

    /// A watcher whose folder went away is not watching: it is dropped, outside the lock
    /// (R-126), so that the next start replaces it.
    fn is_watched(&self, repo: RepoId) -> bool {
        let dead = {
            let mut watchers = self.watchers.write();
            if watchers
                .get(&repo)
                .is_some_and(|watcher| !watcher.is_alive())
            {
                watchers.remove(&repo)
            } else {
                return watchers.contains_key(&repo);
            }
        };
        drop(dead);
        false
    }

    fn watch_again(&self, repo: RepoId) -> bool {
        if self.is_watched(repo) {
            return false;
        }
        let handle = match self.handle(repo) {
            Ok(handle) => handle,
            Err(err) => {
                tracing::error!(error = ?err, context = "watching the repository shown");
                return false;
            }
        };
        self.start_watching(repo, handle.root(), handle.git_dir(), handle.common_dir());
        // Once the watcher is up, a change forgets the row by itself.
        self.forget_row(repo);
        true
    }

    /// With no watcher nothing says the row of a repository left behind went stale; its
    /// pulse, read from the disk, does. One that agrees keeps the row: a row costs a status.
    #[must_use]
    pub fn pulse(&self, root: &Path) -> git_engine::RepoPulse {
        let registered = self.registered_root(root);
        let crate::repo_rows::RowSample { pulse, state } = self.pulse_of(root, registered);
        let Some(repo) = registered else {
            return pulse;
        };
        // `is_watched`, not the map: a watcher of a removed folder is in it and hears nothing.
        if self.is_watched(repo) {
            return pulse;
        }
        let Some(row) = self.cached_rows.write().for_pulse(repo) else {
            return pulse;
        };
        let stale = contradicts(&row, &pulse) || state.is_none_or(|state| state != row.state);
        if stale {
            self.forget_row(repo);
        }
        pulse
    }
}

fn contradicts(row: &RepoOverview, pulse: &git_engine::RepoPulse) -> bool {
    row.missing != pulse.missing
        || row.branch != pulse.branch
        || (row.ahead, row.behind) != (pulse.ahead, pulse.behind)
        || pulse.dirty != row.dirty
        || pulse.sparse != row.sparse
}

/// The global excludes file is outside every watch: how long a change of it goes unseen.
const RULES_FOR: Duration = Duration::from_secs(60);

/// Whether a change at a path, relative to `root`, shows nowhere because Git ignores it. The
/// rules are read again once `epoch` moved: every other event and write of ours moves it, and
/// so an edited `.gitignore` or index does.
fn ignored_by_git(root: PathBuf, epoch: Arc<AtomicU64>) -> impl Fn(&Path) -> bool + Send + 'static {
    let kept: Mutex<Option<(u64, Instant, IgnoredPaths)>> = Mutex::new(None);
    move |path| {
        let now = epoch.load(Ordering::Acquire);
        let mut kept = kept.lock();
        if kept
            .as_ref()
            .is_none_or(|(at, read, _)| *at != now || read.elapsed() > RULES_FOR)
        {
            *kept = git_engine::RepoHandle::open_root(&root)
                .and_then(|handle| handle.ignored_paths())
                .inspect_err(
                    |err| tracing::error!(error = ?err, context = "ignore rules of the watcher"),
                )
                .ok()
                .map(|rules| (now, Instant::now(), rules));
        }
        kept.as_mut()
            .is_some_and(|(_, _, rules)| rules.covers(path))
    }
}

pub(crate) struct Quiet<'a> {
    state: &'a AppState,
    repo: RepoId,
    /// The whole mutation, not a timer per git process (R-445).
    _held: Option<fs_watcher::QuietHold>,
}

impl Quiet<'_> {
    /// Held to the end of the mutation, not only silenced for a window after it starts.
    #[cfg(test)]
    pub(crate) fn is_held(&self) -> bool {
        self._held.is_some()
    }
}

impl Drop for Quiet<'_> {
    fn drop(&mut self) {
        self.state.silence(self.repo);
    }
}

impl AppState {
    /// A repository is watched once, and only while it is shown; reopening the same path
    /// must not stack watchers.
    pub(crate) fn start_watching(
        &self,
        repo: RepoId,
        root: &Path,
        git_dir: &Path,
        common_dir: &Path,
    ) {
        if self.is_watched(repo) || !self.is_shown(repo) {
            return;
        }
        let events = self.events.clone();
        let rows = Arc::clone(&self.cached_rows);
        let walks = self.walks.epoch();
        let silence = self.silence_of(repo);
        let ignored = ignored_by_git(root.to_path_buf(), self.walks.epoch());
        match fs_watcher::RepoWatcher::start_silenced(
            root,
            git_dir,
            common_dir,
            silence,
            ignored,
            move |change| {
                walks.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                rows.write().forget(repo);
                let _ = events.send(AppEvent::RepoChanged {
                    repo,
                    kind: change.kind,
                });
            },
        ) {
            Ok(watcher) => {
                // Checked again under the lock: a second open of the same repository, a
                // close or a switch may have finished while this watcher was starting.
                let mut watchers = self.watchers.write();
                if watchers.contains_key(&repo)
                    || !self.repos.read().contains_key(&repo)
                    || !self.is_shown(repo)
                {
                    drop(watchers);
                    drop(watcher);
                } else {
                    if let Some(error) = watcher.degraded() {
                        let _ = self.events.send(AppEvent::WatchLimited {
                            repo,
                            error: error.to_owned(),
                        });
                    }
                    watchers.insert(repo, watcher);
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, repo = repo.0, "cannot watch the repository");
            }
        }
    }

    /// Called before every mutation: the UI reloads itself afterwards, so reacting to our
    /// own writes only makes it reload twice (doc/12-risks.md, R-25).
    /// Our own writes are the one change the watcher must not report: the UI reloads
    /// itself after a mutation. The watcher stays quiet while the guard lives and for one
    /// window after it drops, so a mutation that outlasts the window does not echo (R-445).
    #[must_use = "hold the guard until the mutation is done"]
    pub(crate) fn quiet(&self, repo: RepoId) -> Quiet<'_> {
        self.silence(repo);
        Quiet {
            state: self,
            repo,
            _held: Some(self.silence_of(repo).hold()),
        }
    }

    /// Held by the state, not by a watcher: one started during the mutation shares it.
    fn silence_of(&self, repo: RepoId) -> fs_watcher::Silence {
        self.silences.lock().entry(repo).or_default().clone()
    }

    pub(crate) fn forget_silence(&self, repo: RepoId) {
        self.silences.lock().remove(&repo);
    }

    /// For a talk with a remote, minutes long, that writes at its end: a hold would keep
    /// the edits made meanwhile in an editor off the panels until it finished.
    #[must_use = "hold the guard until the mutation is done"]
    pub(crate) fn quiet_briefly(&self, repo: RepoId) -> Quiet<'_> {
        self.silence(repo);
        Quiet {
            state: self,
            repo,
            _held: None,
        }
    }

    fn silence(&self, repo: RepoId) {
        // The watcher will not report these writes, so the row has to be dropped here.
        self.walks.moved();
        self.forget_row(repo);
        self.silence_of(repo).quiet_for(fs_watcher::DEFAULT_QUIET);
    }

    /// Test seam: whether the watcher of `repo` is inside a quiet window right now.
    #[must_use]
    pub(crate) fn local_watcher_is_quiet(&self, repo: RepoId) -> bool {
        self.watchers
            .read()
            .get(&repo)
            .is_some_and(fs_watcher::RepoWatcher::is_quiet)
    }
}

#[cfg(all(test, windows, not(feature = "loopback")))]
#[test]
fn clearing_selection_releases_the_watcher() {
    let f = test_fixtures::linear(1).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    state.show_repository(Some(repo));
    assert!(state.is_watched(repo));
    state.show_repository(None);
    assert!(!state.is_watched(repo));
}
