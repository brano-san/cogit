//! The open repositories: opening, registering and closing them, and the submodules below.

use crate::{AppEvent, AppState, RepoId};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

const PARKED_REACHABLE: usize = 4;

#[derive(Debug, Default)]
pub(crate) struct CloseHistory {
    count: u64,
    opening: usize,
    last: std::collections::HashMap<PathBuf, u64>,
}

pub(crate) struct Opening<'a> {
    history: &'a parking_lot::Mutex<CloseHistory>,
    since: u64,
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
    /// Whether it appears in the Repositories panel as an entry of its own. A submodule
    /// reached by double-clicking its node is open and workable but not listed: it is
    /// already on screen, as a node of its parent (doc/12-risks.md, R-109).
    pub listed: bool,
    /// The repository whose tree it was opened from, a submodule's or a worktree's; one
    /// that is not listed closes with it (R-508).
    pub owner: Option<RepoId>,
    /// The queue lane its writes wait in: the common git directory at the top of its owners,
    /// so a linked worktree and a submodule wait beside the repository they belong to.
    pub lane: PathBuf,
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
                root: git_engine::slash_path(&found.path),
                name: found.name,
                bare: found.bare,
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
        let began = self.closes_so_far();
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
                let status =
                    scope.spawn(move || self.walked_at(&beside).map(|files| files.state.status));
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
        let Some(id) = self.find_or_register(root.clone(), name.clone(), owner, common, began)
        else {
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
            root: git_engine::slash_path(&root),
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
    pub fn close_repository(&self, repo: RepoId) -> bool {
        let mut watch = Steps::new();
        tracing::info!(repo = repo.0, "closing repository");

        // First, so that nothing begun from here on reaches the id, nor fills a cache
        // for it after it is cleared below.
        let root = self.get(repo).map(|open| open.root);
        let removed = self.unregister(repo);
        self.forget_remote(repo);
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
        match root {
            Some(root) if self.find_by_root(&root).is_some() => self.forget_graph(repo),
            Some(root) => {
                if let Some(reachable) = reachable {
                    self.park_reachable(root.clone(), reachable);
                }
                self.park_graph(repo, root);
            }
            None => self.forget_graph(repo),
        }
        watch.done("forget-state");
        watch.report_close(repo.0, removed);

        // Not one with work in its lane: its push or commit must not lose its registration.
        // The one on screen goes too: the panels let go of it first (R-543).
        let busy = self.queue.busy_repos();
        let opened_from: Vec<RepoId> = self
            .repos
            .read()
            .values()
            .filter(|open| !open.listed && open.owner == Some(repo))
            .map(|open| open.id)
            .filter(|id| !busy.contains(id))
            .collect();
        for inner in opened_from {
            self.close_repository(inner);
        }
        removed
    }

    /// A repository closed meanwhile keeps a lane of its own, by its id.
    pub(crate) fn lane_of(&self, repo: RepoId) -> PathBuf {
        self.repos.read().get(&repo).map_or_else(
            || PathBuf::from(format!("<closed {}>", repo.0)),
            |open| open.lane.clone(),
        )
    }

    #[must_use]
    /// Listed in Repositories: a worktree or submodule open only in the panels is not.
    pub fn find_by_root(&self, root: &Path) -> Option<RepoId> {
        self.lookup_root(root, root_matcher(root))
    }

    fn lookup_root(&self, root: &Path, matches: impl Fn(&Path) -> bool) -> Option<RepoId> {
        loop {
            let repos = self.repos.read();
            let listed = repos.values().filter(|r| r.listed);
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
                .is_some_and(|open| open.listed && open.root == path)
            {
                return Some(id);
            }
        }
    }

    pub fn register(&self, root: PathBuf, display_name: String) -> RepoId {
        self.register_as(root, display_name, true)
    }

    fn register_as(&self, root: PathBuf, display_name: String, listed: bool) -> RepoId {
        let id = RepoId(self.next_repo_id.fetch_add(1, Ordering::Relaxed));
        self.repos.write().insert(
            id,
            OpenRepo {
                id,
                lane: root.clone(),
                root,
                display_name,
                listed,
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
        }
    }

    /// Looked up and registered under one lock, so two opens of one path at once end up
    /// with one id. Asking for a listed repository lists it; the reverse never unlists.
    /// `None` when `root` was closed after `began`: the open is older than the close.
    pub(crate) fn register_remote(
        &self,
        root: PathBuf,
        display_name: String,
        owner: Option<RepoId>,
        lane: PathBuf,
        began: Opening<'_>,
    ) -> Option<RepoId> {
        self.find_or_register(root, display_name, owner, lane, began)
    }

    fn find_or_register(
        &self,
        root: PathBuf,
        display_name: String,
        owner: Option<RepoId>,
        common_dir: PathBuf,
        began: Opening<'_>,
    ) -> Option<RepoId> {
        let listed = owner.is_none();
        let mut repos = self.repos.write();
        let lane = owner
            .and_then(|owner| repos.get(&owner))
            .map_or(common_dir, |owner| owner.lane.clone());
        if let Some(id) = exact_id(repos.values(), &root).or_else(|| {
            let matches = root_matcher(&root);
            repos
                .values()
                .find(|open| matches(&open.root))
                .map(|open| open.id)
        }) && let Some(open) = repos.get_mut(&id)
        {
            open.listed |= listed;
            return Some(open.id);
        }
        if began
            .history
            .lock()
            .last
            .iter()
            .any(|(closed, &at)| at > began.since && same_root(closed, &root))
        {
            return None;
        }
        let id = RepoId(self.next_repo_id.fetch_add(1, Ordering::Relaxed));
        repos.insert(
            id,
            OpenRepo {
                id,
                root: root.clone(),
                display_name,
                listed,
                owner,
                lane,
            },
        );
        drop(repos);
        self.adopt_graph(&root, id);
        self.adopt_reachable(&root, id);
        self.emit(AppEvent::RepoOpened { repo: id });
        Some(id)
    }

    fn park_reachable(&self, root: PathBuf, reachable: git_engine::Reachable) {
        let mut parked = self.parked_reachable.lock();
        parked.retain(|(other, _)| !same_root(other, &root));
        if parked.len() >= PARKED_REACHABLE {
            parked.remove(0);
        }
        parked.push((root, reachable));
    }

    fn adopt_reachable(&self, root: &Path, id: RepoId) {
        let mut parked = self.parked_reachable.lock();
        let Some(at) = parked.iter().position(|(other, _)| same_root(other, root)) else {
            return;
        };
        let (_, reachable) = parked.remove(at);
        drop(parked);
        self.reachable.lock().insert(id, reachable);
    }

    pub fn unregister(&self, id: RepoId) -> bool {
        let removed = {
            let mut repos = self.repos.write();
            let gone = repos.remove(&id);
            if let Some(gone) = gone {
                self.walks.forget(&gone.root);
                let mut history = self.closes.lock();
                history.count += 1;
                let at = history.count;
                if history.opening != 0 {
                    history.last.insert(gone.root, at);
                }
                true
            } else {
                false
            }
        };
        self.handles.forget(id);
        self.forget_row(id);
        self.worktree_leftovers.lock().remove(&id);
        if removed {
            self.emit(AppEvent::RepoClosed { repo: id });
        }
        removed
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

    fn report_close(&self, repo: u32, removed: bool) {
        let breakdown: Vec<String> = self
            .parts
            .iter()
            .map(|(what, ms)| format!("{what}={ms}ms"))
            .collect();
        tracing::info!(
            repo,
            removed,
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

pub(crate) fn same_root(a: &Path, b: &Path) -> bool {
    root_matcher(b)(a)
}

fn root_matcher(root: &Path) -> impl Fn(&Path) -> bool + '_ {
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

fn root_key(path: &Path) -> PathBuf {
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
    fn review_alias_lookup_allows_a_close_and_rechecks_registration() {
        let state = AppState::new();
        let fixture = test_fixtures::linear(1).unwrap();
        let root = fixture.path();
        let alias = root.join(".git").join("..");
        let id = state.register(root.to_owned(), "repo".into());
        let result = state.lookup_root(&alias, |path| {
            assert!(
                state
                    .repos
                    .try_write_for(std::time::Duration::from_millis(250))
                    .is_some()
            );
            assert!(state.unregister(id));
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

    // Close does not wait for the lane, so a reset still running when the repository was
    // closed recorded its Undo afterwards — for an id nothing would ever clear again.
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
        assert!(state.unregister(id));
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
            assert!(state.unregister(id));
        }
        assert!(state.closes.lock().last.is_empty());
        let first = state.closes_so_far();
        let other = state.closes_so_far();
        let path = PathBuf::from("/other");
        let id = state.register(path.clone(), "other".into());
        assert!(state.unregister(id));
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
        assert!(!state.unregister(RepoId(999)));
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
