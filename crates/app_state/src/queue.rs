//! One lane per repository, in the order the user asked.
//!
//! Two pushes at once are two `git push` processes fighting over the same ref lock, and
//! a commit racing a stage is two processes fighting over `index.lock`. Nothing here
//! throttles or drops: a click that arrived third runs third (P1.3).
//!
//! Reads do not come through here. They are allowed to overlap, and the ones the user has
//! outrun are cancelled instead — that is what `Cancellations` is for.

use crate::{AppEvent, RepoId};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio::sync::oneshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OperationKind {
    Fetch,
    Pull,
    Push,
    Commit,
    Checkout,
    Branch,
    Merge,
    Rebase,
    Stage,
    Discard,
    Stash,
    Tag,
    Worktree,
    Submodule,
    Undo,
    /// In a lane of its own: the repository does not exist until it ends.
    Clone,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OperationPhase {
    Queued,
    Running,
    Done,
}

/// What the toolbar and the queue indicator are told, at every phase.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub id: u32,
    /// `None` for work that belongs to no repository in particular.
    pub repo: Option<RepoId>,
    pub kind: OperationKind,
    pub label: String,
    pub phase: OperationPhase,
    /// Only ever `Some` once the phase is `Done`.
    pub success: Option<bool>,
    /// `cancel_network` can stop it while it runs: what registered a stop, whatever its kind.
    pub cancellable: bool,
}

/// A background fetch holds the lane like any operation and counts for the session end and
/// `until_idle`, but the footer hears of it only once someone waits behind it (R-946). A
/// close is heard of when it has to wait itself.
#[derive(Debug)]
struct Turn {
    operation: Operation,
    background: bool,
    announced: bool,
}

impl Turn {
    fn user(operation: Operation) -> Self {
        Self {
            operation,
            background: false,
            announced: true,
        }
    }

    fn shown(&self) -> Option<&Operation> {
        self.announced.then_some(&self.operation)
    }
}

#[derive(Debug, Default)]
struct Lane {
    running: Option<Turn>,
    waiting: VecDeque<(Turn, oneshot::Sender<()>)>,
}

impl Lane {
    fn turns(&self) -> impl Iterator<Item = &Turn> {
        self.running
            .iter()
            .chain(self.waiting.iter().map(|(turn, _)| turn))
    }

    /// The background fetch running here, made visible: it is in the way now.
    fn announce_background(&mut self) -> Option<Operation> {
        let running = self.running.as_mut()?;
        if running.announced || self.waiting.iter().all(|(turn, _)| !turn.announced) {
            return None;
        }
        running.announced = true;
        Some(running.operation.clone())
    }
}

/// Keyed by `OpenRepo::lane`: a linked worktree or a submodule writes into the files of
/// the repository it belongs to, so it waits in that repository's lane (CC-007).
#[derive(Debug, Default)]
pub struct Queue {
    lanes: Mutex<HashMap<PathBuf, Lane>>,
    next_id: AtomicU32,
    exit: std::sync::atomic::AtomicU8,
    /// A lane emptied; whoever waits for the whole queue looks again.
    emptied: tokio::sync::Notify,
}

impl Queue {
    /// Takes a place in the repository's lane and says whether the turn is now; also the
    /// background fetch it now waits behind, to announce.
    ///
    /// Sync, under one lock, at the first poll of the command: its place is fixed then and
    /// kept to the end. Tauri spawns each async command on the multi-threaded runtime, so
    /// two calls sent without awaiting the first may reach this in either order (R-513);
    /// clicks, each awaited, run in the order they landed.
    fn admit(
        &self,
        lane: &Path,
        repo: Option<RepoId>,
        kind: OperationKind,
        label: String,
        cancellable: bool,
        events: &tokio::sync::broadcast::Sender<AppEvent>,
    ) -> (Operation, Option<oneshot::Receiver<()>>) {
        let mut lanes = self.lanes.lock();
        let lane = lanes.entry(lane.to_path_buf()).or_default();
        let mut operation = Operation {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            repo,
            kind,
            label,
            phase: OperationPhase::Queued,
            success: None,
            cancellable,
        };

        if lane.running.is_none() {
            operation.phase = OperationPhase::Running;
            lane.running = Some(Turn::user(operation.clone()));
            return (operation, None);
        }

        let (wake, wait) = oneshot::channel();
        lane.waiting
            .push_back((Turn::user(operation.clone()), wake));
        if let Some(blocker) = lane.announce_background() {
            let _ = events.send(AppEvent::Operation(blocker));
        }
        (operation, Some(wait))
    }

    /// The turn of a background fetch or a close, and the wait while the lane is someone
    /// else's.
    fn admit_background(
        &self,
        lane: &Path,
        repo: Option<RepoId>,
        closing: bool,
        events: &tokio::sync::broadcast::Sender<AppEvent>,
    ) -> (Operation, Option<oneshot::Receiver<()>>) {
        let mut lanes = self.lanes.lock();
        let lane = lanes.entry(lane.to_path_buf()).or_default();
        let mut turn = Turn {
            operation: Operation {
                id: self.next_id.fetch_add(1, Ordering::Relaxed),
                repo,
                kind: if closing {
                    OperationKind::Other
                } else {
                    OperationKind::Fetch
                },
                label: if closing {
                    "Closing repository"
                } else {
                    "Background fetch"
                }
                .to_owned(),
                phase: OperationPhase::Queued,
                success: None,
                // Stopped like any fetch (`cancel_network`): a hung remote no longer holds
                // the work queued behind it until `http.lowSpeedTime` (R-946).
                cancellable: !closing,
            },
            background: true,
            announced: false,
        };
        if lane.running.is_none() {
            turn.operation.phase = OperationPhase::Running;
            let operation = turn.operation.clone();
            lane.running = Some(turn);
            return (operation, None);
        }
        turn.announced = closing;
        let operation = turn.operation.clone();
        let (wake, wait) = oneshot::channel();
        lane.waiting.push_back((turn, wake));
        if let Some(blocker) = lane.announce_background() {
            let _ = events.send(AppEvent::Operation(blocker));
        }
        (operation, Some(wait))
    }

    /// The background fetch running in this lane, and whose it is.
    fn background_fetch(&self, lane: &Path) -> Option<(u32, RepoId)> {
        let lanes = self.lanes.lock();
        let running = lanes.get(lane)?.running.as_ref()?;
        let fetches = running.background && running.operation.kind == OperationKind::Fetch;
        Some((
            running.operation.id,
            running.operation.repo.filter(|_| fetches)?,
        ))
    }

    /// Hands the lane to whoever is next in it. Returns what the footer must hear of
    /// background fetches: the one that ended, the one that starts with work behind it.
    fn release(
        &self,
        key: &Path,
        id: u32,
        events: &tokio::sync::broadcast::Sender<AppEvent>,
    ) -> Vec<Operation> {
        let mut lanes = self.lanes.lock();
        let Some(lane) = lanes.get_mut(key) else {
            return Vec::new();
        };
        if lane
            .running
            .as_ref()
            .is_none_or(|turn| turn.operation.id != id)
        {
            lane.waiting.retain(|(turn, _)| turn.operation.id != id);
            return Vec::new();
        }
        let mut heard = Vec::new();
        if let Some(ended) = lane.running.take()
            && ended.background
            && (ended.announced || self.exit.load(Ordering::Relaxed) != 0)
        {
            let mut ended = ended.operation;
            ended.phase = OperationPhase::Done;
            ended.success = Some(true);
            heard.push(ended);
        }

        while let Some((mut next, wake)) = lane.waiting.pop_front() {
            next.operation.phase = OperationPhase::Running;
            lane.running = Some(next);
            if wake.send(()).is_ok() {
                if let Some(op) = lane.announce_background() {
                    let _ = events.send(AppEvent::Operation(op));
                }
                return heard;
            }
            // Its caller is gone — the command was dropped before its turn came.
            lane.running = None;
        }
        lanes.remove(key);
        drop(lanes);
        self.emptied.notify_waiters();
        heard
    }

    /// Everything in flight, running first: what a panel that just opened has missed.
    #[must_use]
    pub fn snapshot(&self) -> Vec<Operation> {
        let mut out: Vec<_> = self
            .lanes
            .lock()
            .values()
            .flat_map(Lane::turns)
            .filter_map(Turn::shown)
            .cloned()
            .collect();
        out.sort_by_key(|operation| operation.id);
        out
    }

    pub(crate) fn probing(&self, lane: &Path) -> bool {
        self.lanes.lock().get(lane).is_some_and(|lane| {
            lane.turns()
                .any(|turn| turn.background && turn.operation.repo.is_none())
        })
    }

    pub(crate) fn busy(&self, lane: &Path) -> bool {
        self.lanes.lock().contains_key(lane)
    }

    fn count(&self) -> usize {
        self.lanes
            .lock()
            .values()
            .map(|lane| usize::from(lane.running.is_some()) + lane.waiting.len())
            .sum()
    }
}

impl crate::AppState {
    /// Waits for this repository's lane, announcing itself at every phase.
    ///
    /// The permit must outlive the work: dropping it is what lets the next one start.
    pub async fn enqueue(&self, repo: RepoId, kind: OperationKind, label: &str) -> OperationPermit {
        self.enqueue_in(PathBuf::new(), Some(repo), kind, label, false)
            .await
    }

    /// `enqueue` for a command registered with `network_stop`: the footer offers Cancel.
    pub async fn enqueue_cancellable(
        &self,
        repo: RepoId,
        kind: OperationKind,
        label: &str,
    ) -> OperationPermit {
        self.enqueue_in(PathBuf::new(), Some(repo), kind, label, true)
            .await
    }

    /// `enqueue` for work that belongs to no open repository: a clone waits in the lane of
    /// the folder it goes to.
    pub async fn enqueue_detached(
        &self,
        lane: PathBuf,
        kind: OperationKind,
        label: &str,
    ) -> OperationPermit {
        self.enqueue_in(lane, None, kind, label, true).await
    }

    fn in_lane<T>(
        &self,
        repo: Option<RepoId>,
        detached: PathBuf,
        admit: impl FnOnce(&Path) -> T,
    ) -> (PathBuf, T) {
        let repos = self.repos.read();
        let lane = repo.map_or(detached, |id| {
            repos.get(&id).map_or_else(
                || PathBuf::from(format!("<closed {}>", id.0)),
                |open| open.lane.clone(),
            )
        });
        let turn = admit(&lane);
        (lane, turn)
    }

    async fn enqueue_in(
        &self,
        lane: PathBuf,
        repo: Option<RepoId>,
        kind: OperationKind,
        label: &str,
        cancellable: bool,
    ) -> OperationPermit {
        let (lane, (operation, wait)) = self.in_lane(repo, lane, |lane| {
            self.queue.admit(
                lane,
                repo,
                kind,
                label.to_owned(),
                cancellable,
                &self.events,
            )
        });
        self.emit(AppEvent::Operation(operation.clone()));

        let mut permit = OperationPermit {
            queue: self.queue.clone(),
            events: self.events.clone(),
            operation,
            lane,
            settled: false,
            row: None,
        };
        if let Some(wait) = wait {
            let _ = wait.await;
            permit.operation.phase = OperationPhase::Running;
            self.emit(AppEvent::Operation(permit.operation.clone()));
        }
        if let Some(id) = repo.filter(|id| self.is_remote(*id)) {
            self.forget_row(id);
            permit.row = Some((id, self.cached_rows.clone()));
        }
        permit
    }

    pub fn background_turn(&self, repo: RepoId) -> BackgroundTurn<'_> {
        self.blocking_turn(Some(repo), PathBuf::new(), false)
    }

    pub(crate) fn probe_turn(&self, root: &Path) -> (Option<RepoId>, BackgroundTurn<'_>) {
        loop {
            let since = self.next_repo_id.load(Ordering::Relaxed);
            if let Some(repo) = self.registered_root(root) {
                return (Some(repo), self.background_turn(repo));
            }
            let lane = crate::registry::probe_key(root);
            let repos = self.repos.read();
            if self.next_repo_id.load(Ordering::Relaxed) != since {
                continue;
            }
            let (operation, wait) = self
                .queue
                .admit_background(&lane, None, false, &self.events);
            drop(repos);
            if let Some(wait) = wait {
                let _ = wait.blocking_recv();
            }
            return (
                None,
                BackgroundTurn {
                    state: self,
                    lane,
                    operation: operation.id,
                },
            );
        }
    }

    pub(crate) fn blocking_turn(
        &self,
        repo: Option<RepoId>,
        detached: PathBuf,
        closing: bool,
    ) -> BackgroundTurn<'_> {
        let (lane, (mut operation, wait)) = self.in_lane(repo, detached, |lane| {
            self.queue
                .admit_background(lane, repo, closing, &self.events)
        });
        let id = operation.id;
        if let Some(wait) = wait {
            if closing {
                self.emit(AppEvent::Operation(operation.clone()));
            }
            let _ = wait.blocking_recv();
            if closing {
                operation.phase = OperationPhase::Running;
                self.emit(AppEvent::Operation(operation));
            }
        }
        BackgroundTurn {
            state: self,
            lane,
            operation: id,
        }
    }

    /// The background fetch `repo` would wait for, when it is for what closes: a hung
    /// remote kept the closed repository around for minutes. One for another repository of
    /// the lane goes on.
    pub(crate) fn stop_unwanted_fetch(&self, repo: RepoId) {
        let (_, fetch) = self.in_lane(Some(repo), PathBuf::new(), |lane| {
            self.queue.background_fetch(lane)
        });
        if let Some((operation, owner)) = fetch
            && self.is_closing(owner)
        {
            self.cancel_network(operation);
        }
    }

    /// Everything queued or running, for a panel that has just been opened again (P1.5).
    #[must_use]
    pub fn operations(&self) -> Vec<Operation> {
        self.queue.snapshot()
    }

    pub fn exit_operations(&self, active: bool, update: bool) -> Vec<Operation> {
        let lanes = self.queue.lanes.lock();
        let mask = if update { 2 } else { 1 };
        if !active {
            self.queue.exit.fetch_and(!mask, Ordering::Release);
            return Vec::new();
        }
        self.queue.exit.fetch_or(mask, Ordering::Release);
        let mut operations: Vec<_> = lanes
            .values()
            .flat_map(Lane::turns)
            .map(|turn| turn.operation.clone())
            .collect();
        operations.sort_by_key(|op| op.id);
        operations
    }

    pub(crate) fn exiting(&self) -> bool {
        self.queue.exit.load(Ordering::Acquire) != 0
    }

    #[must_use]
    pub fn session_end_blocker(&self) -> Option<String> {
        match self.queue.count() {
            0 => None,
            1 => Some("1 operation is still running".to_owned()),
            n => Some(format!("{n} operations are still running")),
        }
    }

    /// Once nothing is queued or running. Registered before each look, so a lane that
    /// empties between the look and the wait is not missed.
    pub async fn until_idle(&self) {
        loop {
            let mut emptied = std::pin::pin!(self.queue.emptied.notified());
            emptied.as_mut().enable();
            if self.queue.lanes.lock().is_empty() {
                return;
            }
            emptied.await;
        }
    }
}

/// Holds one repository's lane until the work is over.
#[derive(Debug)]
pub struct OperationPermit {
    queue: std::sync::Arc<Queue>,
    events: tokio::sync::broadcast::Sender<AppEvent>,
    operation: Operation,
    lane: PathBuf,
    settled: bool,
    row: Option<(
        RepoId,
        std::sync::Arc<parking_lot::RwLock<crate::rows::RowCache>>,
    )>,
}

impl OperationPermit {
    pub fn finish(mut self, success: bool) {
        self.settle(success);
    }

    #[must_use]
    pub fn id(&self) -> u32 {
        self.operation.id
    }

    fn settle(&mut self, success: bool) {
        if self.settled {
            return;
        }
        self.settled = true;
        if let Some((id, rows)) = self.row.take() {
            rows.write().forget(id);
        }
        self.operation.phase = OperationPhase::Done;
        self.operation.success = Some(success);
        // Released first: whoever hears `Done` asks the queue what is left, and the
        // session-end reason was kept for an operation already over (R-168).
        let heard = self
            .queue
            .release(&self.lane, self.operation.id, &self.events);
        let _ = self
            .events
            .send(AppEvent::Operation(self.operation.clone()));
        for operation in heard {
            let _ = self.events.send(AppEvent::Operation(operation));
        }
    }
}

impl Drop for OperationPermit {
    /// A command that returned early, or panicked, must not wedge the lane shut.
    fn drop(&mut self) {
        self.settle(false);
    }
}

#[derive(Debug)]
pub struct BackgroundTurn<'a> {
    state: &'a crate::AppState,
    lane: PathBuf,
    /// What `cancel_network` knows the fetch by.
    pub(crate) operation: u32,
}

impl Drop for BackgroundTurn<'_> {
    fn drop(&mut self) {
        for operation in self
            .state
            .queue
            .release(&self.lane, self.operation, &self.state.events)
        {
            self.state.emit(AppEvent::Operation(operation));
        }
    }
}

impl OperationKind {
    /// What the toolbar calls it while it runs.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Fetch => "Fetching",
            Self::Pull => "Pulling",
            Self::Push => "Pushing",
            Self::Commit => "Committing",
            Self::Checkout => "Checking out",
            Self::Branch => "Updating branches",
            Self::Merge => "Merging",
            Self::Rebase => "Rebasing",
            Self::Stage => "Staging",
            Self::Discard => "Discarding",
            Self::Stash => "Stashing",
            Self::Tag => "Tagging",
            Self::Worktree => "Updating worktrees",
            Self::Submodule => "Updating submodules",
            Self::Undo => "Undoing",
            Self::Clone => "Cloning",
            Self::Other => "Working",
        }
    }
}

#[test]
fn background_announcement_precedes_immediate_completion() {
    let state = crate::AppState::new();
    let id = state.register("root".into(), "fixture".into());
    let mut heard = state.subscribe();
    let turn = state.background_turn(id);
    let _admitted = state.queue.admit(
        &turn.lane,
        Some(id),
        OperationKind::Stage,
        "Stage".into(),
        false,
        &state.events,
    );
    drop(turn);
    assert!(
        matches!(heard.try_recv(), Ok(AppEvent::Operation(op)) if op.phase == OperationPhase::Running)
    );
}

#[test]
fn exit_also_waits_for_a_probe_without_a_registered_id() {
    let state = crate::AppState::new();
    let turn = state.blocking_turn(None, "module".into(), false);
    assert!(state.operations().is_empty());
    assert_eq!(state.exit_operations(true, false)[0].id, turn.operation);
    drop(turn);
    assert!(state.exit_operations(true, false).is_empty());
}

#[test]
fn first_publication_cannot_pass_a_detached_probe() {
    let f = test_fixtures::with_submodule().unwrap();
    let state = crate::AppState::new();
    let parent = state.open_repository(f.path()).unwrap().repo;
    let root = f.path().join("vendor/lib");
    let (_, probe) = state.probe_turn(&root.join("."));
    assert!(matches!(
        state.open_submodule(parent, "vendor/lib"),
        Err(git_engine::GitError::InvalidState(_))
    ));
    assert!(state.registered_root(&root).is_none());
    drop(probe);
    let child = state.open_submodule(parent, "vendor/lib").unwrap().repo;
    assert_eq!(
        state.get(parent).unwrap().lane,
        state.get(child).unwrap().lane
    );
}

#[cfg(test)]
#[tokio::test]
async fn detached_clone_does_not_count_as_a_module_probe() {
    let f = test_fixtures::linear(1).unwrap();
    let state = std::sync::Arc::new(crate::AppState::new());
    let _turn = state
        .enqueue_detached(
            crate::registry::probe_key(f.path()),
            OperationKind::Clone,
            "Clone",
        )
        .await;
    assert!(state.open_repository(f.path()).is_ok());
}
