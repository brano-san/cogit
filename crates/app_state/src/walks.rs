use crate::{AppState, RepoId};
use git_engine::{GitError, RepoHandle, WorktreeFiles};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const SPARE_FOR: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spare {
    Make,
    Take,
    Leave,
}

struct Walk {
    epoch: u64,
    done: OnceLock<Option<Arc<WorktreeFiles>>>,
    spare: AtomicBool,
    finished: OnceLock<Instant>,
}

impl Walk {
    fn joinable(&self, epoch: u64) -> bool {
        self.epoch == epoch && (self.done.get().is_none() || self.spare())
    }

    fn spare(&self) -> bool {
        self.spare.load(Ordering::Acquire)
            && self
                .finished
                .get()
                .is_some_and(|at| at.elapsed() < SPARE_FOR)
    }
}

#[derive(Default)]
pub(crate) struct Walks {
    epoch: Arc<AtomicU64>,
    by_root: parking_lot::Mutex<HashMap<PathBuf, Arc<Walk>>>,
}

pub(crate) struct OpenWalk<'a> {
    walks: &'a Walks,
    root: &'a std::path::Path,
    pending: Option<Arc<Walk>>,
}

impl OpenWalk<'_> {
    pub(crate) fn registered(mut self) {
        self.pending = None;
    }
}

impl Drop for OpenWalk<'_> {
    fn drop(&mut self) {
        let Some(pending) = &self.pending else { return };
        let mut roots = self.walks.by_root.lock();
        if roots
            .get(self.root)
            .is_some_and(|walk| Arc::ptr_eq(walk, pending))
        {
            roots.remove(self.root);
        }
    }
}

impl Walks {
    pub(crate) fn moved(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn epoch(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.epoch)
    }

    pub(crate) fn start<'a>(&'a self, handle: &'a RepoHandle) -> Option<OpenWalk<'a>> {
        let Reservation::Lead(leader) = self.reserve(handle.root(), Spare::Make) else {
            return None;
        };
        let opening = OpenWalk {
            walks: self,
            root: handle.root(),
            pending: Some(leader.0.clone()),
        };
        let handle = handle.clone();
        let spawned = std::thread::Builder::new()
            .name("status-walk".to_owned())
            .spawn(move || {
                if let Err(err) = leader.read(&handle) {
                    tracing::warn!(error = ?err, context = "status walk started by an open");
                }
            });
        if let Err(err) = spawned {
            tracing::error!(error = ?err, context = "could not start the status walk of an open");
            return None;
        }
        Some(opening)
    }

    pub(crate) fn forget(&self, root: &std::path::Path) {
        let removed = self.by_root.lock().remove(root);
        drop(removed);
    }

    fn reserve(&self, root: &std::path::Path, spare: Spare) -> Reservation {
        let epoch = self.epoch.load(Ordering::Acquire);
        let mut by_root = self.by_root.lock();
        by_root.retain(|_, walk| walk.joinable(epoch));
        let mut save = spare == Spare::Make;
        if let Some(walk) = by_root.get(root) {
            if walk.done.get().is_none() {
                if spare == Spare::Take {
                    walk.spare.store(false, Ordering::Release);
                }
                return Reservation::Join(Arc::clone(walk));
            }
            save |= spare == Spare::Leave && walk.spare();
            if spare == Spare::Take
                && let Some(walk) = by_root.remove(root)
            {
                return Reservation::Join(walk);
            }
        }
        let walk = Arc::new(Walk {
            epoch,
            done: OnceLock::new(),
            spare: AtomicBool::new(save),
            finished: OnceLock::new(),
        });
        by_root.insert(root.to_path_buf(), Arc::clone(&walk));
        Reservation::Lead(Leader(walk))
    }

    fn walk(&self, handle: &RepoHandle, spare: Spare) -> Result<Arc<WorktreeFiles>, GitError> {
        match self.reserve(handle.root(), spare) {
            Reservation::Lead(leader) => return leader.read(handle),
            Reservation::Join(walk) => {
                if let Some(files) = walk.done.wait() {
                    return Ok(Arc::clone(files));
                }
            }
        }
        handle.worktree_files().map(Arc::new)
    }
}

enum Reservation {
    Lead(Leader),
    Join(Arc<Walk>),
}

struct Leader(Arc<Walk>);

impl Leader {
    fn read(self, handle: &RepoHandle) -> Result<Arc<WorktreeFiles>, GitError> {
        let result = handle.worktree_files().map(Arc::new);
        let _ = self.0.finished.set(Instant::now());
        let _ = self.0.done.set(result.as_ref().ok().map(Arc::clone));
        result
    }
}

impl Drop for Leader {
    fn drop(&mut self) {
        let _ = self.0.done.set(None);
    }
}

impl AppState {
    pub(crate) fn walked(&self, repo: RepoId) -> Result<Arc<WorktreeFiles>, GitError> {
        self.walks.walk(&self.handle(repo)?, Spare::Leave)
    }

    pub(crate) fn walked_for_list(&self, repo: RepoId) -> Result<Arc<WorktreeFiles>, GitError> {
        self.walks.walk(&self.handle(repo)?, Spare::Take)
    }

    pub(crate) fn walked_status(
        &self,
        handle: &RepoHandle,
    ) -> Result<git_engine::RepoStatus, GitError> {
        match self.walks.walk(handle, Spare::Leave) {
            Err(GitError::Unavailable(_)) => handle.status(),
            result => result.map(|files| files.state.status),
        }
    }
}

#[cfg(all(test, not(feature = "loopback")))]
mod tests {
    use super::*;

    #[test]
    fn review_failed_open_releases_its_own_reservation() {
        let fixture = test_fixtures::linear(1).unwrap();
        let state = AppState::new();
        let repo = state.open_repository(fixture.path()).unwrap().repo;
        let began = state.closes_so_far();
        let handle = state.handle(repo).unwrap();
        assert!(state.close_repository(repo));
        assert!(
            state
                .open_with(
                    handle,
                    fixture.path(),
                    None,
                    crate::Steps::new(),
                    began,
                    true
                )
                .is_err()
        );
        assert!(state.list().is_empty());
        assert!(state.walks.by_root.lock().is_empty());
    }

    #[test]
    fn review_failed_open_cannot_retire_a_reopened_root() {
        let fixture = test_fixtures::linear(1).unwrap();
        let handle = RepoHandle::open(fixture.path()).unwrap();
        let walks = Walks::default();
        let old = walks.start(&handle).unwrap();
        walks.forget(handle.root());
        let new = walks.start(&handle).unwrap();
        let held = new.pending.as_ref().unwrap().clone();
        new.registered();
        drop(old);
        assert!(Arc::ptr_eq(&walks.by_root.lock()[handle.root()], &held));
        assert!(held.done.wait().is_some());
    }

    #[test]
    fn review_fresh_status_supersedes_the_open_file_list() {
        let fixture = test_fixtures::linear(1).unwrap();
        let state = AppState::new();
        let repo = state.open_repository(fixture.path()).unwrap().repo;
        let first = state.walks.by_root.lock().values().next().unwrap().clone();
        assert_eq!(
            first.done.wait().as_ref().unwrap().state.status.untracked,
            0
        );
        fixture.write_file("new.txt", "now").unwrap();
        assert_eq!(state.working_state(repo).unwrap().status.untracked, 1);
        let fresh = state.walks.by_root.lock().values().next().unwrap().clone();
        let list = state.worktree_files(repo, Default::default()).unwrap();
        assert_eq!(list.state.status.untracked, 1);
        assert!(Arc::ptr_eq(&list, fresh.done.wait().as_ref().unwrap()));
        assert_eq!(
            state
                .worktree_files(repo, Default::default())
                .unwrap()
                .state
                .status
                .untracked,
            1
        );
    }

    #[test]
    fn abandoning_a_leader_releases_joiners_and_allows_a_retry() {
        let walks = Walks::default();
        let path = std::path::Path::new("repo");
        let leader = walks.reserve(path, Spare::Make);
        let Reservation::Join(joined) = walks.reserve(path, Spare::Take) else {
            panic!("a pending list should share the open walk");
        };
        drop(leader);
        assert!(matches!(joined.done.get(), Some(None)));
        assert!(matches!(
            walks.reserve(path, Spare::Take),
            Reservation::Lead(_)
        ));
    }

    #[test]
    fn a_list_joining_an_open_uses_its_spare_exactly_once() {
        let fixture = test_fixtures::linear(2).unwrap();
        let handle = RepoHandle::open(fixture.path()).unwrap();
        let walks = Walks::default();
        let Reservation::Lead(leader) = walks.reserve(handle.root(), Spare::Make) else {
            panic!("expected a new walk");
        };
        let Reservation::Join(joined) = walks.reserve(handle.root(), Spare::Take) else {
            panic!("expected a shared walk");
        };
        let first = leader.read(&handle).unwrap();
        assert!(Arc::ptr_eq(
            &first,
            joined.done.get().unwrap().as_ref().unwrap()
        ));
        fixture.write_file("more.txt", "another change").unwrap();
        let next = walks.walk(&handle, Spare::Take).unwrap();
        assert_ne!(first.state.status, next.state.status);
    }

    #[test]
    fn ten_closes_release_open_walks_and_their_file_lists() {
        let fixture = test_fixtures::linear(2).unwrap();
        let state = AppState::new();
        let maps = &state.walks.by_root;
        let mut jobs = Vec::new();
        for i in 0..10 {
            fixture.write_file("new.txt", &i.to_string()).unwrap();
            let repo = state.open_repository(fixture.path()).unwrap().repo;
            jobs.extend(maps.lock().values().map(Arc::downgrade));
            if i % 2 == 0 {
                state.working_state(repo).unwrap();
            }
            assert!(state.close_repository(repo));
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while jobs.iter().any(|job| job.strong_count() > 0) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(jobs.len(), 10);
        assert!(jobs.iter().all(|job| job.strong_count() == 0));
        assert!(maps.lock().is_empty());
    }
}
