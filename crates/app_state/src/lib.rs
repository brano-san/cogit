mod agent_events;
mod agent_lines;
mod agent_log;
mod agent_wire;
mod ai_commit;
mod avatars;
mod backend;
mod bisect;
mod checkup;
mod ci_status;
mod cloning;
mod credentials;
pub mod desktop;
mod diffing;
pub mod environment;
pub mod external;
mod file_actions;
mod flow;
mod graph_cache;
mod graph_layout;
pub mod graph_overlay;
pub mod graph_wire;
mod handles;
mod hex;
mod hooking;
mod host_keys;
mod host_memory;
mod hosting_accounts;
pub mod investigation;
pub mod legacy_dirs;
pub mod licences;
pub mod logging;
pub mod merge_tool;
mod merges;
mod network;
mod network_dialogs;
mod password_store;
mod patches;
mod presets;
mod queue;
mod reads;
mod ref_batch;
mod ref_ops;
mod remote_ops;
mod remotes;
pub mod repo_rows;
mod reviewing;
mod rewrite;
mod routes;
mod safety;
pub mod settings;
mod solver;
mod sparse;
mod splitting;
mod ssh_transport;
mod stashing;
mod streams;
pub mod taskbar;
pub mod terminal;
mod topology;
pub mod user_commands;
mod walks;
mod watching;
mod worktrees;

mod branches;
mod config;
mod conflicts;
mod history;
mod journal;
pub mod location;
mod registry;
mod rows;
mod staging;

pub use agent_events::forward_agent_events;
pub use agent_log::install_agent_logging;
pub use ai_commit::{
    AiCommitError, AiKeyInput, AiKeyState, AiMessage, AiMessageRequest, staged_of,
};
pub use ai_message::{AiConfig, AiProvider};
pub use avatars::{Author, AvatarRow, Avatars};
pub use backend::{BackendState, Host, provide_agent_binary, serve_agent};
pub use ci_status::{CiBatch, CiTarget};
pub use credentials::{
    CredentialStore, KnownCredential, SecretError, SignIn, SshKeys, SshRepositoryKey,
    credential_host, credential_target, host_input, private_keys, ssh_host, ssh_keys,
};
pub use diffing::{DiffPreview, FileContent, ImageSides};
pub use graph_cache::{GraphProgress, GraphReport, GraphWindow};
pub use host_keys::HostKeyAsk;
pub use hosting::{CiCheck, CiState, CiStatus};
pub use hosting::{HostingAccount, HostingMatch, HostingProvider};
pub use hosting_accounts::{HostingAccounts, HostingError, NewHostingAccount, hosting_proxy};
pub use journal::{CommandNotice, CommandRow, command_log_text, command_rows, is_warning, record};
pub use merges::wait_for_merge_cache_writes;
pub type NetworkRun<'a> = network::NetworkRun;
pub use password_store::{StoreError, StoreState};
pub use patches::read_patch_file;
pub use presets::PresetStatus;
pub use queue::{BackgroundTurn, Operation, OperationKind, OperationPhase, Queue};
pub type OperationPermit<'a> = queue::OperationPermit;
pub use reads::{Cancel, ReadRun};
pub use ref_batch::{
    FailedDeletion, RefDeletion, RefDeletionKind, RefDeletionReport, SkippedDeletion,
    split_deletable,
};
pub use ref_ops::UndoRewrite;
pub use registry::{OpenRepo, RepoRefs, RepoSummary, ScanHit};
pub use reviewing::{LineCounts, ReviewPath};
pub use rows::RepoOverview;
pub use safety::{Recovery, SafetyEntry};
pub use solver::{MAX_SOLVER_BYTES, MergeToolOutcome, SolverData};
pub use splitting::{SplitBlock, SplitFile, SplitPart, SplitPreview};
pub use worktrees::{WorktreeScanChunk, WorktreeScanStage};

use journal::JOURNAL_CAPACITY;
use parking_lot::RwLock;
use registry::Steps;
use rows::RowCache;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use tokio::sync::broadcast;

const EVENT_CHANNEL_CAPACITY: usize = 4096;

/// The next event for a long-lived subscriber. One that fell behind skips what it missed
/// and carries on; only a closed bus ends it.
pub async fn next_event(events: &mut broadcast::Receiver<AppEvent>) -> Option<AppEvent> {
    loop {
        match events.recv().await {
            Ok(event) => return Some(event),
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                tracing::warn!(
                    missed,
                    "event subscriber fell behind; the missed events are skipped"
                );
            }
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

/// A call for a repository closed since, from a child window or the queue: a normal state,
/// not "not a Git repository" (BE-013).
fn not_open(repo: RepoId) -> git_engine::GitError {
    tracing::info!(repo = repo.0, "a call for a repository no longer open");
    git_engine::GitError::InvalidState(REPOSITORY_CLOSED.to_owned())
}

const REPOSITORY_CLOSED: &str = "This repository was closed in Cogit. Open it again to go on.";

/// By the text: an agent's answer carries nothing else.
#[must_use]
pub fn is_repository_closed(err: &git_engine::GitError) -> bool {
    matches!(err, git_engine::GitError::InvalidState(told) if told == REPOSITORY_CLOSED)
}

/// The confirmation promised Undo. Without the backup stash there is nothing to undo
/// with, so the destructive step is not taken at all (INV-12).
fn backup_failed(doing: &str, err: &git_engine::GitError) -> git_engine::GitError {
    tracing::error!(error = ?err, context = "backup stash before a destructive step");
    let context = format!(
        "Could not finish saving changes for Undo before {doing} them. Check the working tree and Stashes."
    );
    match err {
        git_engine::GitError::Command(command) => {
            operation_context(git_engine::GitError::Command(command.clone()), &context)
        }
        _ => git_engine::GitError::InvalidState(format!("{context} {err}")),
    }
}

fn operation_context(err: git_engine::GitError, context: &str) -> git_engine::GitError {
    match err {
        git_engine::GitError::Command(mut command) => {
            command.summary = format!("{context} {}", command.summary);
            git_engine::GitError::Command(command)
        }
        err => git_engine::GitError::InvalidState(format!("{context} {err}")),
    }
}

fn short(rev: &str) -> &str {
    &rev[..rev.len().min(7)]
}

/// For labels and stash messages: a message is on the command line too, so a thousand
/// names in it would cost the stash that Undo needs (R-191).
fn named(paths: &[String]) -> String {
    match paths {
        [_, _, _, _, ..] => format!("{}, {} and {} more", paths[0], paths[1], paths.len() - 2),
        _ => paths.join(", "),
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, specta::Type,
)]
pub struct RepoId(pub u32);

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "type", content = "payload")]
pub enum AppEvent {
    RepoOpened {
        repo: RepoId,
    },
    RepoClosed {
        repo: RepoId,
    },
    RepoChanged {
        repo: RepoId,
        kind: fs_watcher::ChangeKind,
    },
    /// The working tree could not be watched; only the git directory is. Sent once, when
    /// the repository's watcher starts.
    WatchLimited {
        repo: RepoId,
        error: String,
    },
    /// Queued, started or finished — the phase is inside.
    Operation(Operation),
    AvatarReady {
        email: String,
    },
    /// A git command finished. The payload says what happened, not what was printed:
    /// a record can be two megabytes and most of them are never looked at.
    CommandRecorded(CommandNotice),
    Backend {
        host: String,
        state: BackendState,
    },
    HostKeyAsked(HostKeyAsk),
    HostKeyWithdrawn {
        id: u32,
    },
}

/// What the layout hands `build_graph` as it walks; the webview never sees it (R-193).
#[derive(Debug, Clone)]
pub(crate) struct GraphChunk {
    pub(crate) commits: Vec<graph_cache::Node>,
    pub(crate) texts: Vec<git_engine::CommitText>,
    /// One per commit, in the same order: the node and every segment of its row. Cutting
    /// long links holds the last rows back, so a chunk can have fewer rows than commits.
    pub(crate) rows: Vec<graph_engine::GraphRow>,
    /// Folded merges whose count grew with this chunk.
    pub(crate) folds: Vec<graph_engine::Fold>,
    /// The Working Tree row of a merge in progress, in the chunk that laid it out.
    pub(crate) working_tree: Option<graph_engine::GraphRow>,
    pub(crate) is_last: bool,
}

pub const DEFAULT_CHUNK_SIZE: usize = 200;

/// What a batch diff came back with. A request the user has already moved on from stops
/// between files rather than finishing work nobody will look at.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DiffBatch {
    Ready {
        files: Vec<diff_engine::FileDiffEntry>,
    },
    /// A newer request for the same repository started while this one was running.
    Superseded,
}

#[derive(Default)]
struct GraphGeneration {
    id: u32,
    stop: Option<git_engine::NetworkStop>,
    wake: Option<agent::CallWake>,
}

impl GraphGeneration {
    fn replace(&mut self, id: u32, stop: Option<git_engine::NetworkStop>) {
        if id < self.id {
            return;
        }
        if let Some(previous) = &self.stop {
            previous.stop();
        }
        self.id = id;
        self.stop = stop;
        if let Some(wake) = self.wake.take() {
            wake.wake();
        }
    }

    fn current(&self, id: u32) -> bool {
        self.id == id
            && !self
                .stop
                .as_ref()
                .is_some_and(git_engine::NetworkStop::is_stopped)
    }
}

pub struct AppState {
    repos: RwLock<HashMap<RepoId, OpenRepo>>,
    next_repo_id: AtomicU32,
    /// Closes so far, and the count each root was closed at. Written under `repos`: an
    /// open begun before a close of its root must not register it again.
    closes: parking_lot::Mutex<registry::CloseHistory>,
    events: broadcast::Sender<AppEvent>,
    watchers: Arc<RwLock<HashMap<RepoId, fs_watcher::RepoWatcher>>>,
    /// The one repository a watcher is allowed for (R-351). Locked after `watchers`.
    shown: parking_lot::Mutex<Option<RepoId>>,
    recently_shown: parking_lot::Mutex<Vec<RepoId>>,
    /// Each repository's quiet window, outliving its watchers (see `fs_watcher::Silence`).
    silences: parking_lot::Mutex<HashMap<RepoId, fs_watcher::Silence>>,
    walks: walks::Walks,
    projection: parking_lot::Mutex<history::ProjectionCache>,
    journal: Arc<RwLock<std::collections::VecDeque<git_engine::GitOutput>>>,
    safety: RwLock<Vec<safety::Undoable>>,
    next_entry_id: AtomicU32,
    passwords: credentials::Passwords,
    pictures: RwLock<Option<Avatars>>,
    picture_changes: parking_lot::Mutex<()>,
    ci: parking_lot::Mutex<hosting::CiCache>,
    preset_dir: RwLock<Option<std::path::PathBuf>>,
    /// The newest diff batch asked for per repository. An older answer never displaces
    /// a newer one, so responses cannot arrive out of order.
    pub(crate) newest_diff: RwLock<HashMap<RepoId, u32>>,
    /// One tree row per repository, good until the watcher or one of our own mutations
    /// says otherwise (problem 5).
    cached_rows: Arc<RwLock<RowCache>>,
    rows_read: Arc<AtomicU32>,
    queue: Arc<Queue>,
    /// One graph is on screen at a time; a newer request makes the walk before it stop.
    graph_generation: parking_lot::Mutex<GraphGeneration>,
    graph: Arc<RwLock<graph_cache::GraphCache>>,
    topology: std::sync::OnceLock<topology::Store>,
    merge_store: std::sync::OnceLock<std::path::PathBuf>,
    reachable: parking_lot::Mutex<HashMap<RepoId, git_engine::Reachable>>,
    /// Merged-by-patch answers per repository (F-949); taken out while a scan runs.
    merges: parking_lot::Mutex<HashMap<RepoId, git_engine::MergeCache>>,
    /// The newest `branch_merges`; an older one stops when this moves on.
    merge_scan: AtomicU32,
    parked_reachable: parking_lot::Mutex<Vec<(std::path::PathBuf, git_engine::Reachable)>>,
    handles: handles::HandleCache,
    /// The fetch, pull or push running as each queue operation, for `cancel_network`.
    network_runs: Arc<parking_lot::Mutex<HashMap<u32, git_engine::NetworkStop>>>,
    /// The reads `cancel_read` can still stop.
    reads: reads::Cancellations,
    /// External merge tools running, one per conflicted file.
    merge_tools: merge_tool::MergeTools,
    agents: Arc<parking_lot::Mutex<HashMap<backend::Host, Arc<backend::Agent>>>>,
    agent_starts: parking_lot::Mutex<HashMap<backend::Host, Arc<parking_lot::Mutex<()>>>>,
    agent_failures: parking_lot::Mutex<HashMap<backend::Host, (std::time::Instant, String)>>,
    worktree_counts: parking_lot::Mutex<HashMap<String, worktrees::KeptCounts>>,
    worktree_leftovers: parking_lot::Mutex<
        HashMap<RepoId, git_engine::FailedWorktreeRemoval<desktop::DirectoryIdentity>>,
    >,
    hosts_used: parking_lot::Mutex<host_memory::HostMemory>,
    command_tap: Arc<std::sync::OnceLock<journal::CommandTap>>,
    window: std::sync::OnceLock<agent::Events>,
    remotes: Arc<RwLock<HashMap<RepoId, backend::Remote>>>,
    host_keys: Arc<host_keys::HostKeyDesk>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("repos", &self.repos)
            .finish_non_exhaustive()
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    #[must_use]
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let host_keys = Arc::new(host_keys::HostKeyDesk::new(events.clone()));
        Self {
            repos: RwLock::new(HashMap::new()),
            next_repo_id: AtomicU32::new(1),
            closes: parking_lot::Mutex::default(),
            events,
            watchers: Arc::new(RwLock::new(HashMap::new())),
            shown: parking_lot::Mutex::new(None),
            recently_shown: parking_lot::Mutex::new(Vec::new()),
            silences: parking_lot::Mutex::new(HashMap::new()),
            walks: walks::Walks::default(),
            projection: parking_lot::Mutex::default(),
            journal: Arc::new(RwLock::new(std::collections::VecDeque::with_capacity(
                JOURNAL_CAPACITY,
            ))),
            safety: RwLock::new(Vec::new()),
            next_entry_id: AtomicU32::new(1),
            passwords: Arc::default(),
            pictures: RwLock::new(None),
            picture_changes: parking_lot::Mutex::new(()),
            ci: parking_lot::Mutex::default(),
            preset_dir: RwLock::new(None),
            newest_diff: RwLock::new(HashMap::new()),
            cached_rows: Arc::new(RwLock::new(RowCache::default())),
            rows_read: Arc::new(AtomicU32::new(0)),
            queue: Arc::default(),
            graph_generation: parking_lot::Mutex::default(),
            graph: Arc::new(RwLock::new(graph_cache::GraphCache::default())),
            topology: std::sync::OnceLock::new(),
            merge_store: std::sync::OnceLock::new(),
            reachable: parking_lot::Mutex::new(HashMap::new()),
            merges: parking_lot::Mutex::new(HashMap::new()),
            merge_scan: AtomicU32::new(0),
            parked_reachable: parking_lot::Mutex::new(Vec::new()),
            handles: handles::HandleCache::default(),
            network_runs: Arc::default(),
            reads: reads::Cancellations::default(),
            merge_tools: merge_tool::MergeTools::default(),
            agents: Arc::default(),
            agent_starts: parking_lot::Mutex::new(HashMap::new()),
            agent_failures: parking_lot::Mutex::default(),
            worktree_counts: parking_lot::Mutex::new(HashMap::new()),
            worktree_leftovers: parking_lot::Mutex::new(HashMap::new()),
            hosts_used: parking_lot::Mutex::default(),
            command_tap: Arc::default(),
            window: std::sync::OnceLock::new(),
            remotes: Arc::new(RwLock::new(HashMap::new())),
            host_keys,
        }
    }

    /// Ticking a hundred tags is one request, and ticking again mid-walk retires the old
    /// one: its next chunk sees it is no longer current and the walk ends there.
    pub fn begin_graph(&self) -> u32 {
        let mut graph = self.graph_generation.lock();
        let id = graph.id + 1;
        graph.replace(id, None);
        id
    }

    pub(crate) fn adopt_graph_generation(&self, generation: u32, stop: &git_engine::NetworkStop) {
        self.graph_generation
            .lock()
            .replace(generation, Some(stop.clone()));
    }

    #[must_use]
    pub fn is_current_graph(&self, generation: u32) -> bool {
        self.graph_generation.lock().current(generation)
    }

    /// Turning avatars on is what creates the cache directory; `off` never gets here.
    pub fn enable_avatars(&self, dir: std::path::PathBuf) -> Result<(), ::avatars::CacheError> {
        let _change = self.picture_changes.lock();
        self.start_gravatar(dir)
    }

    fn start_gravatar(&self, dir: std::path::PathBuf) -> Result<(), ::avatars::CacheError> {
        self.start_avatars(
            dir,
            std::sync::Arc::new(::avatars::Gravatar::with_proxy(|| {
                settings::network_proxy(false)
            })),
        )
    }

    pub fn clear_avatar_cache(&self, dir: std::path::PathBuf) -> Result<(), git_engine::GitError> {
        let _change = self.picture_changes.lock();
        let old = self.pictures.write().take();
        let source = old.as_ref().map(Avatars::source);
        drop(old);
        let cleared = ::avatars::Cache::clear_files(&dir);
        if let Some(source) = source {
            self.start_avatars(dir, source)
                .map_err(|err| git_engine::GitError::Io(err.to_string()))?;
        }
        cleared.map_err(Into::into)
    }

    pub fn enable_avatars_with<S: ::avatars::Source>(
        &self,
        dir: std::path::PathBuf,
        source: std::sync::Arc<S>,
    ) -> Result<(), ::avatars::CacheError> {
        let _change = self.picture_changes.lock();
        self.start_avatars(dir, source)
    }

    fn start_avatars(
        &self,
        dir: std::path::PathBuf,
        source: std::sync::Arc<dyn ::avatars::Source>,
    ) -> Result<(), ::avatars::CacheError> {
        let service = Avatars::new(dir, source, self.events.clone())?;
        let old = self.pictures.write().replace(service);
        drop(old);
        Ok(())
    }

    /// Dropping the service waits for the downloads in flight, so it happens after the lock
    /// every avatar read takes is released, and never on an async worker (the command
    /// calls it through `blocking`).
    pub fn disable_avatars(&self) {
        let _change = self.picture_changes.lock();
        let old = self.pictures.write().take();
        drop(old);
    }

    /// The addresses on screen, for the download queue. Reads nothing.
    pub fn avatar_window(&self, emails: &[String]) {
        if let Some(service) = self.pictures.read().as_ref() {
            service.window(emails);
        }
    }

    /// The pictures these authors have, if any. The answer is immediate.
    #[must_use]
    pub fn avatars(&self, authors: &[Author]) -> Vec<AvatarRow> {
        match self.pictures.read().as_ref() {
            Some(service) => service.rows(authors),
            None => avatars::rows_without_pictures(authors),
        }
    }

    /// Tests only: waits for the queue to settle so an assertion is not a race.
    pub fn drain_avatars(&self) {
        if let Some(service) = self.pictures.read().as_ref() {
            service.drain();
        }
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.events.subscribe()
    }

    pub fn emit(&self, event: AppEvent) {
        let _ = self.events.send(event);
    }

    fn handle(&self, repo: RepoId) -> Result<git_engine::RepoHandle, git_engine::GitError> {
        Ok(self
            .unjournaled_handle(repo)?
            .with_journal(self.command_sink(repo)))
    }

    /// `handle` whose commands file nothing: a background read whose failure is not news.
    pub(crate) fn unjournaled_handle(
        &self,
        repo: RepoId,
    ) -> Result<git_engine::RepoHandle, git_engine::GitError> {
        let since = self.handles.begin();
        let root = self.root_of(repo)?;
        self.handles.handle(repo, &root, since)
    }

    /// How many times a command had to open its repository from disk.
    #[must_use]
    pub fn repositories_opened(&self) -> u32 {
        self.handles.opened()
    }

    /// Open repositories kept for the next command.
    #[must_use]
    pub fn repositories_held(&self) -> usize {
        self.handles.held()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscribers_receive_lifecycle_events() {
        let state = AppState::new();
        let mut rx = state.subscribe();
        let id = state.register(std::path::PathBuf::from("/a"), "a".into());
        match rx.try_recv() {
            Ok(AppEvent::RepoOpened { repo }) => assert_eq!(repo, id),
            other => panic!("expected RepoOpened, got {other:?}"),
        }
    }

    #[test]
    fn emitting_without_subscribers_is_not_an_error() {
        let state = AppState::new();
        state.emit(AppEvent::Operation(Operation {
            id: 1,
            repo: None,
            kind: OperationKind::Fetch,
            label: "fetch".into(),
            phase: OperationPhase::Running,
            success: None,
            cancellable: false,
        }));
    }
}
