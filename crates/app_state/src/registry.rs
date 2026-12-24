//! The open repositories: opening, registering and closing them, and the submodules below.

use crate::{AppEvent, AppState, RepoId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

enum Scope {
    Listed,
    Registered,
}

impl Scope {
    fn includes(&self, open: &OpenRepo) -> bool {
        open.listed() || matches!(self, Self::Registered)
    }
}

const PARKED_REACHABLE: usize = 4;

#[derive(Debug, Default)]
pub(crate) struct CloseHistory {
    count: u64,
    opening: usize,
    last: HashMap<PathBuf, u64>,
}

pub(crate) struct Opening<'a> {
    history: &'a parking_lot::Mutex<CloseHistory>,
    since: u64,
    /// The user asked for it, which takes back a close still waiting; a re-read does not.
    asked: bool,
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let mut history = self.history.lock();
        history.opening -= 1;
        if history.opening == 0 {
            history.last.clear();
        }
    }
}

#[derive(Debug, Clone)]
pub struct OpenRepo {
    pub id: RepoId,
    pub root: PathBuf,
    pub display_name: String,
    /// The repository whose tree it was last opened from, a submodule's or a worktree's: it
    /// closes with that one (R-508). `None` for an entry of the Repositories panel.
    pub owner: Option<RepoId>,
    /// The queue lane its writes wait in: the common git directory at the top of its owners,
    /// so a linked worktree and a submodule wait beside the repository they belong to.
    pub lane: PathBuf,
    pub(crate) common_dir: PathBuf,
    /// The close count a close was asked at, while it waits for the lane.
    closing: Option<u64>,
}

impl OpenRepo {
    /// Whether the Repositories panel has it as an entry of its own. A submodule reached by
    /// double-clicking its node is there as a node of its parent (doc/12-risks.md, R-109);
    /// one whose close waits for the lane is off the list already.
    #[must_use]
    pub fn listed(&self) -> bool {
        self.owner.is_none() && self.closing.is_none()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    pub repo: RepoId,
    pub root: String,
    pub name: String,
    pub is_bare: bool,
    pub head: git_engine::Head,
    pub branches: Vec<git_engine::Branch>,
    pub tags: Vec<git_engine::Tag>,
    pub status: git_engine::RepoStatus,
    pub state: git_engine::RepoState,
    pub index_lock: Option<String>,
    /// `cogit.tagGroupSeparator`, `/` when unset; read on every open, so a refresh sees a change.
    pub tag_group_separator: String,
}

/// What a commit moves besides the counters: the refs and the operation state (R-316).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoRefs {
    pub head: git_engine::Head,
    pub branches: Vec<git_engine::Branch>,
    pub tags: Vec<git_engine::Tag>,
    pub state: git_engine::RepoState,
    pub index_lock: Option<String>,
}

/// One hit from a folder scan. Paths cross IPC as strings, like every other path.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScanHit {
    pub root: String,
    pub name: String,
    pub bare: bool,
    pub already_open: bool,
    #[specta(optional)]
    pub identity: Option<String>,
}

/// `repo` and those it was opened from, up to the entry of the list.
fn with_owners(repos: &HashMap<RepoId, OpenRepo>, repo: RepoId) -> impl Iterator<Item = &OpenRepo> {
    std::iter::successors(repos.get(&repo), |open| repos.get(&open.owner?))
}

impl AppState {
    /// Repositories already open are marked, so the dialog can grey them out instead of
    /// offering to open them twice.
    pub fn scan_for_repositories(
        &self,
        root: &Path,
        max_depth: usize,
        cancelled: impl Fn() -> bool + Sync,
        mut on_found: impl FnMut(ScanHit) -> bool + Send,
    ) -> Result<(), git_engine::GitError> {
        let mut hit = |found: git_engine::discover::Found| {
            on_found(ScanHit {
                root: git_engine::native_path(&found.path),
                name: found.name,
                bare: found.bare,
                identity: Some(crate::location::RepoLocation::lexical_key(&found.path)),
                already_open: self.find_by_root(&found.path).is_some(),
            })
        };
        if let Some(host) = crate::backend::host_of(root) {
            return self.find_repositories_through(&host, root, max_depth, &cancelled, &mut hit);
        }
        let options = git_engine::discover::ScanOptions { max_depth };
        git_engine::discover::scan_cancellable(root, &options, cancelled, hit);
        Ok(())
    }

    /// Blocking by design; the Tauri layer wraps it in `spawn_blocking`.
    pub fn open_repository(&self, path: &Path) -> Result<RepoSummary, git_engine::GitError> {
        self.open_repository_with_login(path, None)
    }

    pub fn open_repository_with_login(
        &self,
        path: &Path,
        sign_in: Option<&crate::SignIn>,
    ) -> Result<RepoSummary, git_engine::GitError> {
        crate::location::RepoLocation::checked(path)
            .map_err(|reason| git_engine::GitError::InvalidState(reason.into()))?;
        if let Some(host) = crate::backend::host_of(path) {
            return self.open_on_with_login(&host, path, sign_in);
        }
        let began = self.closes_so_far();
        let mut watch = Steps::new();
        let handle = git_engine::RepoHandle::open(path)?;
        watch.done("open");
        self.open_with(handle, path, None, watch, began, true)
    }

    pub(crate) fn local_fetch_target(
        &self,
        repo: RepoId,
    ) -> Result<(Vec<String>, Option<String>), git_engine::GitError> {
        let handle = self.handle(repo)?;
        Ok((handle.remotes()?, handle.head_upstream()))
    }

    /// `open_repository` without the status, the registration and the watcher: after a
    /// commit only these moved, and the status is read by the refresh that follows.
    pub(crate) fn local_repo_refs(&self, repo: RepoId) -> Result<RepoRefs, git_engine::GitError> {
        let handle = self.handle(repo)?;
        Ok(RepoRefs {
            head: handle.head()?,
            branches: handle.branches()?,
            tags: handle.tags()?,
            state: handle.state()?,
            index_lock: handle.index_lock(),
        })
    }

    /// Opens a submodule from its node in the tree. `key` is the node's path from `owner`,
    /// the repository in the list — never from whichever submodule the panels show now.
    /// Already listed stays listed: asking for the same path by hand is a different request.
    pub fn open_submodule(
        &self,
        owner: RepoId,
        key: &str,
    ) -> Result<RepoSummary, git_engine::GitError> {
        if let Some(remote) = self.remote(owner) {
            let request = crate::backend::Request::OpenSubmodule {
                owner: remote.id(),
                key: key.to_owned(),
                compact: true,
            };
            return self.open_through(owner, &remote, &request);
        }
        let began = self.closes_so_far();
        let path = self.module_root(owner, key)?;
        let mut watch = Steps::new();
        let handle = git_engine::RepoHandle::open_exact(&path)?;
        watch.done("open");
        self.open_with(handle, &path, Some(owner), watch, began, false)
    }

    /// `open_repository` of one already open, by its id: listed or not stays as it was, so a
    /// re-read of a submodule or worktree on screen does not make it an entry (R-543).
    pub fn reread_repository(&self, repo: RepoId) -> Result<RepoSummary, git_engine::GitError> {
        self.refresh_repository(repo, false)
    }

    pub fn refresh_repository(
        &self,
        repo: RepoId,
        background: bool,
    ) -> Result<RepoSummary, git_engine::GitError> {
        if let Some(remote) = self.remote(repo) {
            return self.reread_through(repo, &remote, background);
        }
        let mut began = self.closes_so_far();
        began.asked = false;
        let open = self.get(repo).ok_or_else(|| crate::not_open(repo))?;
        let mut watch = Steps::new();
        let handle = git_engine::RepoHandle::open_root(&open.root)?;
        watch.done("open");
        let (git_dir, common_dir) = (
            handle.git_dir().to_path_buf(),
            handle.common_dir().to_path_buf(),
        );
        let summary = self.open_with(handle, &open.root, open.owner, watch, began, false)?;
        // A folder recreated under a shown repository left its watcher dead.
        self.start_watching(repo, &open.root, &git_dir, &common_dir);
        Ok(summary)
    }

    /// The one place a tree key becomes a directory, shared by listing and opening so the
    /// two can never disagree about where a node is (doc/12-risks.md, R-149).
    fn module_root(&self, owner: RepoId, key: &str) -> Result<PathBuf, git_engine::GitError> {
        Ok(self.handle(owner)?.root().join(key))
    }

    /// `began`: `closes_so_far` before the first read. `owner`: `None` for an entry of
    /// the list, else the repository whose tree it was opened from.
    pub(crate) fn open_with(
        &self,
        handle: git_engine::RepoHandle,
        path: &Path,
        owner: Option<RepoId>,
        mut watch: Steps,
        began: Opening<'_>,
        status_later: bool,
    ) -> Result<RepoSummary, git_engine::GitError> {
        // Timed step by step: the log of the three-monitor machine showed this command
        // taking 7.7 s on a repository with sixteen branches, and one number for the whole
        // thing does not say which read to go after (doc/12-risks.md, R-121).
        let root = handle.root().to_path_buf();
        let read = |watch: &mut Steps| {
            let head = handle.head()?;
            watch.done("head");
            let branches = handle.branches()?;
            watch.done("branches");
            let tags = handle.tags()?;
            watch.done("tags");
            Ok::<_, git_engine::GitError>((head, branches, tags))
        };
        let opening = status_later.then(|| self.walks.start(&handle)).flatten();
        let ((head, branches, tags), status) = if status_later {
            (read(&mut watch)?, git_engine::RepoStatus::default())
        } else {
            let beside = handle.clone();
            let (refs, status) = std::thread::scope(|scope| {
                let status = scope.spawn(move || self.walked_status(&beside));
                let refs = read(&mut watch);
                let status = status.join().unwrap_or_else(|_| {
                    Err(git_engine::GitError::Internal(
                        "the status read panicked".to_owned(),
                    ))
                });
                (refs, status)
            });
            let refs = refs?;
            let status = status?;
            watch.done("status");
            (refs, status)
        };
        let state = handle.state()?;
        watch.done("state");
        let index_lock = handle.index_lock();
        let tag_group_separator = handle.tag_group_separator();
        watch.report(path, branches.len());

        let name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );

        let common = handle.common_dir();
        let common = std::fs::canonicalize(common).unwrap_or_else(|_| common.to_path_buf());
        let Some(id) = self.publish(root.clone(), name.clone(), owner, common, began, None)? else {
            tracing::info!(root = %root.display(), "closed while it was opening; not registered");
            return Err(git_engine::GitError::InvalidState(format!(
                "{} was closed while it was opening",
                root.display()
            )));
        };
        if let Some(opening) = opening {
            opening.registered();
        }
        // No watcher here: `show_repository` starts it on its own call. A recursive watch of a
        // large tree takes seconds on Linux, and the open waited for it (R-785).

        Ok(RepoSummary {
            repo: id,
            root: git_engine::native_path(&root),
            name,
            is_bare: handle.is_bare(),
            head,
            branches,
            tags,
            status,
            state,
            index_lock,
            tag_group_separator,
        })
    }

    /// The submodules directly under `parent`, which is empty for the top level.
    ///
    /// Lazy on purpose: a repository with nine submodules, each with its own, costs one
    /// walk per level, and the tree only needs the level the user opened (problem 5).
    pub(crate) fn local_submodules_under(
        &self,
        repo: RepoId,
        parent: &str,
    ) -> Result<Vec<git_engine::Submodule>, git_engine::GitError> {
        if parent.is_empty() {
            return self.handle(repo)?.submodules();
        }
        git_engine::RepoHandle::open_exact(&self.module_root(repo, parent)?)?.submodules()
    }

    pub(crate) fn local_update_submodule(
        &self,
        repo: RepoId,
        path: &str,
        init: bool,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet_briefly(repo);
        self.handle(repo)?
            .signed_for_submodules(&[], self.stored())
            .update_submodule(path, init)
    }

    /// Closing froze the application with nothing in the log. Dropping a `RepoWatcher`
    /// joins the thread that delivers its events, and that was done **on the main thread
    /// and while holding the `watchers` lock** — so a delivery already in flight, which
    /// needs state this very call is holding, never finished (doc/12-risks.md, R-126).
    ///
    /// The watcher is now lifted out of the map, the guard is dropped, and only then is
    /// the watcher itself dropped. Every step says how long it took.
    ///
    /// Until the lane is free the close is only asked for: `false` when the repository was
    /// opened again meanwhile and stays.
    pub fn close_repository(&self, repo: RepoId) -> bool {
        self.ask_to_close(repo);
        self.stop_unwanted_fetch(repo);
        let _turn = self.blocking_turn(Some(repo), PathBuf::new(), true);
        self.close_family(repo, None)
    }

    fn ask_to_close(&self, repo: RepoId) {
        if let Some(open) = self.repos.write().get_mut(&repo) {
            let mut history = self.closes.lock();
            history.count += 1;
            open.closing = Some(history.count);
        }
    }

    /// It, or a repository it closes with, waits for the lane to close.
    pub(crate) fn is_closing(&self, repo: RepoId) -> bool {
        with_owners(&self.repos.read(), repo).any(|open| open.closing.is_some())
    }

    fn close_family(&self, repo: RepoId, owner: Option<RepoId>) -> bool {
        let mut watch = Steps::new();
        tracing::info!(repo = repo.0, "closing repository");

        // First, so that nothing begun from here on reaches the id, nor fills a cache
        // for it after it is cleared below.
        let Some(root) = self.unregister_if(repo, owner) else {
            return false;
        };
        self.forget_repo(repo, root, &mut watch);
        watch.report_close(repo.0);
        self.emit(AppEvent::RepoClosed { repo });

        // The one on screen goes too: the panels let go of it first (R-543).
        let opened_from: Vec<RepoId> = self
            .repos
            .read()
            .values()
            .filter(|open| open.owner == Some(repo))
            .map(|open| open.id)
            .collect();
        for inner in opened_from {
            self.close_family(inner, Some(repo));
        }
        true
    }

    /// Everything kept per repository besides its registration and its route goes here. The
    /// graph and what is reachable wait by folder for the next open.
    fn forget_repo(&self, repo: RepoId, root: PathBuf, watch: &mut Steps) {
        let projection = self
            .projection
            .lock()
            .entry
            .take_if(|(owner, _)| *owner == repo);
        drop(projection);
        self.handles.forget(repo);
        self.forget_row(repo);
        self.worktree_leftovers.lock().remove(&repo);
        self.safety.write().retain(|held| held.entry.repo != repo);
        watch.done("unregister");

        // A watcher an open was starting sees the repository gone and drops itself.
        let watcher = self.watchers.write().remove(&repo);
        self.forget_silence(repo);
        self.recently_shown.lock().retain(|id| *id != repo);
        watch.done("unhook-watcher");
        // Outside the lock, and said out loud: this is the join that used to hang.
        drop(watcher);
        watch.done("stop-watcher");

        self.newest_diff.write().remove(&repo);
        self.merges.lock().remove(&repo);
        let reachable = self.reachable.lock().remove(&repo);
        if self.find_by_root(&root).is_some() {
            self.forget_graph(repo);
        } else {
            if let Some(reachable) = reachable {
                self.park_reachable(root.clone(), reachable);
            }
            self.park_graph(repo, root);
        }
        watch.done("forget-state");
    }

    #[must_use]
    /// Listed in Repositories: a worktree or submodule open only in the panels is not.
    pub fn find_by_root(&self, root: &Path) -> Option<RepoId> {
        self.lookup_root(root, Scope::Listed, root_matcher(root))
    }

    pub(crate) fn registered_root(&self, root: &Path) -> Option<RepoId> {
        self.lookup_root(root, Scope::Registered, root_matcher(root))
    }

    fn lookup_root(
        &self,
        root: &Path,
        scope: Scope,
        matches: impl Fn(&Path) -> bool,
    ) -> Option<RepoId> {
        loop {
            let repos = self.repos.read();
            let listed = repos.values().filter(|r| scope.includes(r));
            if let Some(id) = exact_id(listed.clone(), root) {
                return Some(id);
            }
            let mut candidates = Vec::with_capacity(repos.len());
            candidates.extend(listed.map(|open| (open.id, open.root.clone())));
            drop(repos);
            let (id, path) = candidates.into_iter().find(|(_, path)| matches(path))?;
            if self
                .repos
                .read()
                .get(&id)
                .is_some_and(|open| scope.includes(open) && open.root == path)
            {
                return Some(id);
            }
        }
    }

    pub fn register(&self, root: PathBuf, display_name: String) -> RepoId {
        let id = RepoId(self.next_repo_id.fetch_add(1, Ordering::Relaxed));
        self.repos.write().insert(
            id,
            OpenRepo {
                id,
                lane: root.clone(),
                common_dir: root.clone(),
                closing: None,
                root,
                display_name,
                owner: None,
            },
        );
        self.emit(AppEvent::RepoOpened { repo: id });
        id
    }

    /// How many closes there have been; an open takes it before its first read.
    pub(crate) fn closes_so_far(&self) -> Opening<'_> {
        let mut history = self.closes.lock();
        history.opening += 1;
        Opening {
            history: &self.closes,
            since: history.count,
            asked: true,
        }
    }

    /// Looked up and registered under one lock, so two opens of one path at once end up
    /// with one id. Asking for a listed repository lists it; the reverse never unlists.
    /// `None` when `root` was closed after `began`: the open is older than the close.
    #[cfg(test)]
    fn find_or_register(
        &self,
        root: PathBuf,
        display_name: String,
        owner: Option<RepoId>,
        common_dir: PathBuf,
        began: Opening<'_>,
    ) -> Option<RepoId> {
        self.publish(root, display_name, owner, common_dir, began, None)
            .unwrap()
    }

    pub(crate) fn publish(
        &self,
        root: PathBuf,
        display_name: String,
        owner: Option<RepoId>,
        common_dir: PathBuf,
        began: Opening<'_>,
        remote: Option<crate::backend::Remote>,
    ) -> Result<Option<RepoId>, git_engine::GitError> {
        let probe = probe_key(&root);
        let (mut repos, existing) = loop {
            let repos = self.repos.read();
            let history = began.history.lock();
            let count = history.count;
            let closed: Vec<_> = history
                .last
                .iter()
                .filter(|(_, at)| **at > began.since)
                .map(|(root, _)| root.clone())
                .collect();
            drop(history);
            let size = repos.len();
            let exact = exact_id(repos.values(), &root);
            let candidates: Vec<_> = if exact.is_some() {
                Vec::new()
            } else {
                repos.values().map(|r| (r.id, r.root.clone())).collect()
            };
            drop(repos);
            let matches = root_matcher(&root);
            let existing = exact.or_else(|| {
                candidates
                    .iter()
                    .find(|(_, path)| matches(path))
                    .map(|(id, _)| *id)
            });
            let stale = closed.iter().any(|path| matches(path));
            let repos = self.repos.write();
            if repos.len() != size || began.history.lock().count != count {
                continue;
            }
            let closing = existing.and_then(|id| repos.get(&id)?.closing);
            if stale || closing.is_some_and(|asked| asked > began.since) {
                return Ok(None);
            }
            break (repos, existing);
        };
        if remote.as_ref().is_some_and(|route| !route.current_in(self)) {
            return Err(git_engine::GitError::Unavailable(
                "The connection changed while opening the repository. Open it again.".into(),
            ));
        }
        if existing.is_none() && self.queue.probing(&probe) {
            return Err(git_engine::GitError::InvalidState(
                "A background fetch is running. Try opening the repository again when it finishes."
                    .into(),
            ));
        }
        let store_lane = repos
            .values()
            .find(|r| r.common_dir == common_dir)
            .map(|r| r.lane.clone());
        let lane = if let Some(owner) = owner {
            let Some(parent) = repos.get(&owner) else {
                return Ok(None);
            };
            let lane = parent.lane.clone();
            if let Some(old) = &store_lane
                && *old != lane
            {
                if self.queue.busy(old) {
                    return Err(git_engine::GitError::InvalidState(
                        "The repository is busy. Try opening it again when the operation finishes."
                            .into(),
                    ));
                }
                for open in repos.values_mut().filter(|open| open.lane == *old) {
                    open.lane.clone_from(&lane);
                }
            }
            lane
        } else {
            store_lane.unwrap_or_else(|| common_dir.clone())
        };
        // Under the same entry the old owner stays: two worktrees opened from each other
        // would own each other, and no close would reach them. An entry of the list stays one,
        // unless the user has just closed it.
        let entry = |id| with_owners(&repos, id).last().map(|open| open.id);
        let moved = began.asked
            && existing.is_some_and(|id| {
                let listed = entry(id) == Some(id) && repos[&id].closing.is_none();
                owner.is_none_or(|owner| !listed && entry(id) != entry(owner))
            });
        if let Some(id) = existing
            && let Some(open) = repos.get_mut(&id)
        {
            if let Some(remote) = remote {
                let mut routes = self.remotes.write();
                if !routes.get(&id).is_some_and(|old| old.same_route(&remote)) {
                    routes.insert(id, remote);
                }
            }
            if moved {
                open.owner = owner;
            }
            if began.asked {
                open.closing = None;
            }
            open.common_dir = common_dir;
            open.lane = lane;
            return Ok(Some(open.id));
        }
        let id = RepoId(self.next_repo_id.fetch_add(1, Ordering::Relaxed));
        repos.insert(
            id,
            OpenRepo {
                id,
                root: root.clone(),
                display_name,
                owner,
                lane,
                common_dir,
                closing: None,
            },
        );
        if let Some(remote) = remote {
            self.remotes.write().insert(id, remote);
        }
        drop(repos);
        self.adopt_graph(&root, id);
        self.adopt_reachable(&root, id);
        self.emit(AppEvent::RepoOpened { repo: id });
        Ok(Some(id))
    }

    fn park_reachable(&self, root: PathBuf, reachable: git_engine::Reachable) {
        let previous = self.parked_key(&root);
        let mut parked = self.parked_reachable.lock();
        parked.retain(|(other, _)| other != &root && Some(other) != previous.as_ref());
        if parked.len() >= PARKED_REACHABLE {
            parked.remove(0);
        }
        parked.push((root, reachable));
    }

    fn parked_key(&self, root: &Path) -> Option<PathBuf> {
        let paths: Vec<_> = self
            .parked_reachable
            .lock()
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        let matches = root_matcher(root);
        paths.into_iter().rev().find(|path| matches(path))
    }

    fn adopt_reachable(&self, root: &Path, id: RepoId) {
        let Some(key) = self.parked_key(root) else {
            return;
        };
        let mut parked = self.parked_reachable.lock();
        let Some(at) = parked.iter().position(|(other, _)| *other == key) else {
            return;
        };
        let (_, reachable) = parked.remove(at);
        drop(parked);
        self.reachable.lock().insert(id, reachable);
    }

    /// The folder it was at; `None` when it is gone already or stays open.
    fn unregister_if(&self, id: RepoId, owner: Option<RepoId>) -> Option<PathBuf> {
        let (root, retired) = loop {
            let route = self.remote(id);
            let _lifecycle = route.as_ref().map(crate::backend::Remote::lifecycle);
            let (remote, retired, root) = {
                let mut repos = self.repos.write();
                let mut routes = self.remotes.write();
                match (route.as_ref(), routes.get(&id)) {
                    (None, None) => {}
                    (Some(before), Some(now)) if before.same_route(now) => {}
                    _ => continue,
                }
                let open = repos.get(&id)?;
                let kept = match owner {
                    Some(_) => open.owner != owner,
                    None => open.closing.is_none(),
                };
                if kept {
                    return None;
                }
                let root = open.root.clone();
                let retired = self.walks.forget(&root);
                let mut history = self.closes.lock();
                history.count += 1;
                // An open begun after the close was asked for is newer than it.
                let at = open.closing.unwrap_or(history.count);
                if history.opening != 0 {
                    history.last.insert(root.clone(), at);
                }
                repos.remove(&id);
                (routes.remove(&id), retired, root)
            };
            if let Some(remote) = remote {
                self.forget_remote(remote);
            }
            break (root, retired);
        };
        drop(retired);
        Some(root)
    }

    #[must_use]
    pub fn get(&self, id: RepoId) -> Option<OpenRepo> {
        self.repos.read().get(&id).cloned()
    }

    #[must_use]
    pub fn list(&self) -> Vec<OpenRepo> {
        let mut repos: Vec<OpenRepo> = self.repos.read().values().cloned().collect();
        repos.sort_by_key(|r| r.id);
        repos
    }
}

/// Times the reads that make up one `open_repository` and writes them as one line.
pub(crate) struct Steps {
    started: std::time::Instant,
    last: std::time::Instant,
    parts: Vec<(&'static str, u128)>,
}

impl Steps {
    pub(crate) fn new() -> Self {
        let now = std::time::Instant::now();
        Self {
            started: now,
            last: now,
            parts: Vec::new(),
        }
    }

    pub(crate) fn done(&mut self, what: &'static str) {
        let now = std::time::Instant::now();
        self.parts
            .push((what, now.duration_since(self.last).as_millis()));
        self.last = now;
    }

    fn report_close(&self, repo: u32) {
        let breakdown: Vec<String> = self
            .parts
            .iter()
            .map(|(what, ms)| format!("{what}={ms}ms"))
            .collect();
        tracing::info!(
            repo,
            total_ms = self.started.elapsed().as_millis(),
            steps = %breakdown.join(" "),
            "repository closed"
        );
    }

    fn report(&self, path: &Path, branches: usize) {
        let total = self.started.elapsed().as_millis();
        let breakdown: Vec<String> = self
            .parts
            .iter()
            .map(|(what, ms)| format!("{what}={ms}ms"))
            .collect();
        tracing::info!(
            path = %path.display(),
            location = ?crate::location::RepoLocation::of(path),
            branches,
            total_ms = total,
            steps = %breakdown.join(" "),
            "repository read"
        );
    }
}

fn exact_id<'a>(mut repos: impl Iterator<Item = &'a OpenRepo>, root: &Path) -> Option<RepoId> {
    repos
        .find(|open| open.root.as_os_str() == root.as_os_str())
        .map(|open| open.id)
}

#[cfg(test)]
fn same_root(a: &Path, b: &Path) -> bool {
    root_matcher(b)(a)
}

pub(crate) fn root_matcher(root: &Path) -> impl Fn(&Path) -> bool + '_ {
    use crate::location::RepoLocation;
    use std::cell::LazyCell;
    let location = LazyCell::new(|| RepoLocation::of(root));
    let key = LazyCell::new(|| root_key(root));
    move |path| {
        if path.as_os_str() == root.as_os_str() {
            return true;
        }
        match (&RepoLocation::of(path), &*location) {
            (
                RepoLocation::Wsl { distro, path },
                RepoLocation::Wsl {
                    distro: other_distro,
                    path: other_path,
                },
            ) => distro.eq_ignore_ascii_case(other_distro) && path == other_path,
            (RepoLocation::Local, RepoLocation::Local) => path == root || root_key(path) == *key,
            (left, right) => left == right,
        }
    }
}

#[cfg(test)]
thread_local! {
    static RESOLUTION: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn probe_key(root: &Path) -> PathBuf {
    use crate::location::RepoLocation;
    match RepoLocation::of(root) {
        RepoLocation::Local => root_key(root),
        _ => RepoLocation::lexical_key(root).into(),
    }
}

fn root_key(path: &Path) -> PathBuf {
    #[cfg(test)]
    RESOLUTION.with_borrow(|hook| {
        if let Some(hook) = hook {
            hook();
        }
    });
    let mut path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if cfg!(windows) {
        if !path.as_os_str().is_ascii() {
            return PathBuf::from(path.to_string_lossy().to_lowercase());
        }
        path.as_mut_os_str().make_ascii_lowercase();
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety;

    #[test]
    fn recursive_close_rechecks_promoted_child() {
        let state = AppState::new();
        let f = test_fixtures::with_submodule().unwrap();
        let owner = state.open_repository(f.path()).unwrap().repo;
        let child = state.open_submodule(owner, "vendor/lib").unwrap().repo;
        let candidate = state.get(child).unwrap();
        assert_eq!(candidate.owner, Some(owner));
        assert_eq!(state.open_repository(&candidate.root).unwrap().repo, child);
        state.close_family(child, Some(owner));
        assert!(state.get(child).unwrap().listed());
    }

    #[test]
    fn registration_resolves_paths_outside_shared_locks() {
        let state = std::sync::Arc::new(AppState::new());
        let dir = tempfile::tempdir().unwrap();
        for n in 0..64 {
            state.register(dir.path().join(n.to_string()), "other".into());
        }
        let count = std::rc::Rc::new(std::cell::Cell::new(0));
        let blocked = count.clone();
        let other = state.clone();
        RESOLUTION.set(Some(Box::new(move || {
            if other.repos.try_read().is_none() || other.graph.try_read().is_none() {
                blocked.set(blocked.get() + 1);
            }
        })));
        let root = dir.path().join("new");
        state
            .find_or_register(
                root.clone(),
                "new".into(),
                None,
                root,
                state.closes_so_far(),
            )
            .unwrap();
        RESOLUTION.set(None);
        assert_eq!(count.get(), 0);
    }

    #[test]
    fn review_alias_lookup_allows_a_close_and_rechecks_registration() {
        let state = AppState::new();
        let fixture = test_fixtures::linear(1).unwrap();
        let root = fixture.path();
        let alias = root.join(".git").join("..");
        let id = state.register(root.to_owned(), "repo".into());
        let result = state.lookup_root(&alias, Scope::Listed, |path| {
            assert!(
                state
                    .repos
                    .try_write_for(std::time::Duration::from_millis(250))
                    .is_some()
            );
            assert!(state.close_repository(id));
            same_root(path, &alias)
        });
        assert_eq!(result, None);
    }

    #[test]
    fn a_lookup_resolves_local_aliases_after_an_unrelated_miss() {
        let state = AppState::new();
        let fixture = test_fixtures::linear(1).unwrap();
        let root = fixture.path();
        let alias = root.join(".git").join("..");
        state.register(root.join(".git"), "other".into());
        assert_eq!(state.find_by_root(&alias), None);
        let repo = state.register(root.to_owned(), "repo".into());
        assert_eq!(state.find_by_root(&alias), Some(repo));
        assert_eq!(state.find_by_root(root), Some(repo));
    }

    #[test]
    fn wsl_root_identity_ignores_distro_case_and_preserves_path_case() {
        let root = Path::new(r"\\wsl.localhost\Ubuntu\home\u\x");
        assert!(same_root(root, Path::new(r"\\wsl$\ubuntu\home\u\x")));
        assert!(!same_root(
            root,
            Path::new(r"\\wsl.localhost\Ubuntu\home\u\X")
        ));
    }

    #[test]
    fn ssh_root_identity_preserves_remote_case_and_normalizes_the_address() {
        let root = Path::new("ssh://me@build/home/me/Repo");
        assert!(same_root(root, Path::new("me@build:/home/me/Repo")));
        assert!(!same_root(root, Path::new("ssh://me@build/home/me/repo")));
        assert!(!same_root(
            root,
            Path::new("ssh://other@build/home/me/Repo")
        ));
    }

    #[test]
    fn a_repository_opened_again_counts_its_lost_commits_from_what_it_had() {
        let f = test_fixtures::linear(5).unwrap();
        let state = AppState::new();
        let first = state.open_repository(f.path()).unwrap().repo;
        state.local_lost_commits(first, 10).unwrap();
        state.close_repository(first);

        let again = state.open_repository(f.path()).unwrap().repo;

        assert!(state.reachable.lock().contains_key(&again));
    }

    #[test]
    fn a_closed_repository_leaves_nothing_in_the_maps() {
        let f = test_fixtures::with_worktree().unwrap();
        let state = AppState::new();
        let parent = state.open_repository(f.path()).unwrap().repo;
        let entries = state.worktrees(parent, false).unwrap();
        let linked = entries.iter().find(|entry| !entry.is_main).unwrap();
        let child = state.open_worktree(parent, &linked.path).unwrap().repo;
        for repo in [parent, child] {
            state.show_repository(Some(repo));
            state.newest_diff.write().insert(repo, 1);
            state.local_branch_merges(repo).unwrap();
            state.local_lost_commits(repo, 10).unwrap();
            state.local_commit_files(repo, "HEAD").unwrap();
            state.record(repo, "Hard reset".into(), safety::Recovery::None);
        }
        assert_eq!(state.overviews().len(), 1);

        assert!(state.close_repository(parent));

        assert!(state.repos.read().is_empty());
        assert!(state.remotes.read().is_empty());
        assert!(state.watchers.read().is_empty());
        assert!(state.silences.lock().is_empty());
        assert!(state.recently_shown.lock().is_empty());
        assert!(state.projection.lock().entry.is_none());
        assert!(state.safety.read().is_empty());
        assert!(state.newest_diff.read().is_empty());
        assert!(state.cached_rows.read().get(parent).is_none());
        assert!(state.reachable.lock().is_empty());
        assert!(state.merges.lock().is_empty());
        assert_eq!(state.handles.held(), 0);
        assert!(state.worktree_leftovers.lock().is_empty());
    }

    #[test]
    fn a_mutation_finishing_after_its_repository_closed_leaves_no_undo_entry() {
        let state = AppState::new();
        let id = state.register(PathBuf::from("/a"), "a".into());
        state.close_repository(id);

        state.record(id, "Hard reset".into(), safety::Recovery::None);

        assert!(state.safety_log().is_empty());
    }

    // A re-read of the open repository (open_repository by its root) running while it
    // closed registered it again under a new id, and the next list showed it open.
    #[test]
    fn an_open_begun_before_a_close_of_its_root_does_not_register_it_again() {
        let state = AppState::new();
        let root = PathBuf::from("/a");
        let id = state.register(root.clone(), "a".into());
        let began = state.closes_so_far();

        state.close_repository(id);

        assert_eq!(
            state.find_or_register(root.clone(), "a".into(), None, root.clone(), began),
            None
        );
        assert!(state.list().is_empty());
        let now = state.closes_so_far();
        assert!(
            state
                .find_or_register(root.clone(), "a".into(), None, root, now)
                .is_some()
        );
    }

    #[test]
    fn a_close_cancels_pending_wsl_alias_opens_but_preserves_linux_path_case() {
        let state = AppState::new();
        let first = PathBuf::from(r"\\wsl.localhost\Ubuntu\home\u\x");
        let alias = PathBuf::from(r"\\wsl.localhost\ubuntu\home\u\x");
        let distinct = PathBuf::from(r"\\wsl$\ubuntu\home\u\X");
        let id = state.register(first, "x".to_owned());
        assert_eq!(state.find_by_root(&alias), Some(id));
        let opening = state.closes_so_far();
        let other = state.closes_so_far();
        assert!(state.close_repository(id));
        assert!(
            state
                .find_or_register(alias.clone(), "x".into(), None, alias, opening)
                .is_none()
        );
        assert!(
            state
                .find_or_register(distinct.clone(), "X".into(), None, distinct, other)
                .is_some()
        );
        assert!(state.closes.lock().last.is_empty());
    }

    #[test]
    fn closed_roots_survive_only_while_an_open_can_race_them() {
        let state = AppState::new();
        for n in 0..10 {
            let id = state.register(PathBuf::from(format!("/r{n}")), n.to_string());
            assert!(state.close_repository(id));
        }
        assert!(state.closes.lock().last.is_empty());
        let first = state.closes_so_far();
        let other = state.closes_so_far();
        let path = PathBuf::from("/other");
        let id = state.register(path.clone(), "other".into());
        assert!(state.close_repository(id));
        drop(first);
        assert_eq!(state.closes.lock().last.len(), 1);
        assert!(
            state
                .find_or_register(path.clone(), "other".into(), None, path, other)
                .is_none()
        );
        assert!(state.closes.lock().last.is_empty());
    }

    #[test]
    fn a_close_of_another_root_does_not_stop_an_open() {
        let state = AppState::new();
        let other = state.register(PathBuf::from("/b"), "b".into());
        let began = state.closes_so_far();

        state.close_repository(other);

        assert!(
            state
                .find_or_register(
                    PathBuf::from("/a"),
                    "a".into(),
                    None,
                    PathBuf::from("/a"),
                    began
                )
                .is_some()
        );
    }

    #[test]
    fn registered_repositories_get_distinct_ids() {
        let state = AppState::new();
        let a = state.register(PathBuf::from("/a"), "a".into());
        let b = state.register(PathBuf::from("/b"), "b".into());
        assert_ne!(a, b);
        assert_eq!(state.list().len(), 2);
    }

    #[test]
    fn unregistering_an_unknown_repo_reports_false() {
        let state = AppState::new();
        assert!(!state.close_repository(RepoId(999)));
    }

    #[test]
    fn listing_is_ordered_by_id() {
        let state = AppState::new();
        state.register(PathBuf::from("/a"), "a".into());
        state.register(PathBuf::from("/b"), "b".into());
        let ids: Vec<u32> = state.list().iter().map(|r| r.id.0).collect();
        assert_eq!(ids, vec![1, 2]);
    }
}

#[test]
fn fetch_target_skips_ref_lists() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["remote", "add", "team/up", "https://example.org/repo"])
        .unwrap();
    let git_engine::Head::Branch { name, .. } = git_engine::RepoHandle::open(f.path())
        .unwrap()
        .head()
        .unwrap()
    else {
        panic!()
    };
    f.git(&["config", &format!("branch.{name}.remote"), "team/up"])
        .unwrap();
    f.git(&[
        "config",
        &format!("branch.{name}.merge"),
        "refs/heads/topic",
    ])
    .unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    use git_engine::probes::{
        Operation::{Branches, Tags},
        trace,
    };
    let (_, before) = trace(|| state.repo_refs(repo).unwrap());
    let ((names, upstream), events) = trace(|| state.fetch_target(repo).unwrap());
    assert_eq!(names, ["team/up"]);
    assert_eq!(upstream.as_deref(), Some("team/up/topic"));
    if !state.is_remote(repo) {
        assert_eq!(before, [Branches, Tags]);
        assert!(events.is_empty(), "{events:?}");
    }
}
