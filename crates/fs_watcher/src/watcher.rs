use crate::{
    ChangeKind, DEBOUNCE_MS, RepoChanged, WatchError, classify_git_path, is_excluded,
    is_nested_git_noise,
};
use notify::event::{AccessKind, AccessMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Our own writes arrive one debounce after the command finished, so the window has to
/// outlive it (doc/12-risks.md, R-25).
pub const DEFAULT_QUIET: Duration = Duration::from_millis(DEBOUNCE_MS * 4);

/// The quiet window of one repository. Kept by whoever watches it rather than by one
/// watcher: switched away from and back to during a long mutation, the repository gets a
/// new watcher, which must still know a git process of ours is writing.
#[derive(Debug, Clone, Default)]
pub struct Silence {
    quiet_until: Arc<Mutex<Option<Instant>>>,
    held: Arc<AtomicUsize>,
}

impl Silence {
    /// Only ever extends: a second mutation must not cut the first one's window short.
    pub fn quiet_for(&self, duration: Duration) {
        extend(&self.quiet_until, duration);
    }

    /// Quiet for as long as the guard lives, then for the debounce that trails the last
    /// write (R-445). A timer alone closed in the middle of a long git process.
    #[must_use]
    pub fn hold(&self) -> QuietHold {
        self.held.fetch_add(1, Ordering::SeqCst);
        QuietHold {
            held: Arc::clone(&self.held),
            quiet_until: Arc::clone(&self.quiet_until),
        }
    }

    /// Whether a quiet window is open right now.
    #[must_use]
    pub fn is_quiet(&self) -> bool {
        quiet(&self.held, &self.quiet_until)
    }
}

pub struct RepoWatcher {
    paused: Arc<AtomicBool>,
    silence: Silence,
    /// Cleared when the watched folder is removed or moved, or can no longer be read: notify
    /// drops its watch then and says nothing more.
    alive: Arc<AtomicBool>,
    /// Why the working tree is not watched, when the watch of the root was refused.
    degraded: Option<String>,
    /// Dropping the watcher closes the channel, which ends the debounce thread.
    _watcher: RecommendedWatcher,
}

impl RepoWatcher {
    /// `common_dir` is where refs and config live: `git_dir` itself, except in a linked
    /// worktree.
    pub fn start(
        root: &Path,
        git_dir: &Path,
        common_dir: &Path,
        on_change: impl Fn(RepoChanged) + Send + 'static,
    ) -> Result<Self, WatchError> {
        Self::start_silenced(
            root,
            git_dir,
            common_dir,
            Silence::default(),
            |_| false,
            on_change,
        )
    }

    /// `start` sharing a quiet window its owner keeps (see [`Silence`]). `ignored` says of a
    /// path relative to `root` that a change there shows nowhere: build output (INV-06).
    pub fn start_silenced(
        root: &Path,
        git_dir: &Path,
        common_dir: &Path,
        silence: Silence,
        ignored: impl Fn(&Path) -> bool + Send + 'static,
        on_change: impl Fn(RepoChanged) + Send + 'static,
    ) -> Result<Self, WatchError> {
        Self::start_with(
            root,
            git_dir,
            common_dir,
            silence,
            ignored,
            on_change,
            |watcher, root| watch(watcher, root, RecursiveMode::Recursive),
        )
    }

    fn start_with(
        root: &Path,
        git_dir: &Path,
        common_dir: &Path,
        silence: Silence,
        ignored: impl Fn(&Path) -> bool + Send + 'static,
        on_change: impl Fn(RepoChanged) + Send + 'static,
        watch_root: impl FnOnce(&mut RecommendedWatcher, &Path) -> Result<(), WatchError>,
    ) -> Result<Self, WatchError> {
        let paused = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let canonical_git_dir = canonical_watch_path(git_dir);
        let route = Route {
            root: root.to_path_buf(),
            git_dir: git_dir.to_path_buf(),
            common_dir: common_dir.to_path_buf(),
            paused: Arc::clone(&paused),
            silence: silence.clone(),
            ignored: Box::new(ignored),
            alive: Arc::clone(&alive),
            canonical_root: canonical_watch_path(root),
            canonical_common_dir: if common_dir == git_dir {
                canonical_git_dir.clone()
            } else {
                canonical_watch_path(common_dir)
            },
            canonical_git_dir,
        };

        let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
        // Not through symlinks: a link to `$HOME` or a data set would be walked as part of
        // the tree and eat the inotify budget (W-05).
        let mut debouncer = RecommendedWatcher::new(
            move |event| enqueue(&tx, event),
            watch_config(cfg!(target_os = "linux")),
        )
        .map_err(|source| WatchError::Start {
            path: root.display().to_string(),
            source,
        })?;
        // The INV-06 noise is filtered when routing, not by narrowing the watch.
        //
        // A root that cannot be watched (the inotify limit, a folder nobody may read) must
        // not take the git directory down with it: refs, HEAD and the index are still heard.
        let watched_root = route.watched_root();
        let git_dir = route.canonical_git_dir.as_deref().unwrap_or(git_dir);
        let common_dir = route.canonical_common_dir.as_deref().unwrap_or(common_dir);
        let degraded = watch_root(&mut debouncer, watched_root).err().map(|error| {
            tracing::warn!(%error, root = %root.display(), "the working tree is not watched");
            error.to_string()
        });
        // Inside the root the recursive watch already hears the git directory; a submodule's
        // and a linked worktree's are elsewhere. A watch of its own inside the root would
        // hold a folder open there, and Windows refuses to rename or move a folder with a
        // handle open anywhere below it (R-438). Without the root watch they are needed.
        let outside = |path: &Path| degraded.is_some() || !path.starts_with(watched_root);
        let extra_git = outside(git_dir).then_some(git_dir);
        let extra_common = (common_dir != git_dir && outside(common_dir)).then_some(common_dir);
        if let Some(git_dir) = extra_git {
            watch(&mut debouncer, git_dir, RecursiveMode::NonRecursive)?;
        }
        if let Some(common_dir) = extra_common {
            // packed-refs and config sit at the top of the common directory.
            watch(&mut debouncer, common_dir, RecursiveMode::NonRecursive)?;
        }
        for name in crate::WATCHED_GIT_PATHS.iter().copied().chain(["hooks"]) {
            let shared = extra_common.filter(|_| matches!(name, "refs" | "info" | "hooks"));
            for dir in extra_git.into_iter().chain(shared) {
                let path = dir.join(name);
                let present = if name == "hooks" {
                    path.is_dir()
                } else {
                    path.exists()
                };
                if present {
                    watch(&mut debouncer, &path, RecursiveMode::Recursive)?;
                }
            }
        }

        std::thread::Builder::new()
            .name("fs-watcher-debounce".into())
            .spawn(move || {
                debounce(&rx, &route, Duration::from_millis(DEBOUNCE_MS), &on_change);
            })
            .map_err(|error| WatchError::Start {
                path: root.display().to_string(),
                source: notify::Error::io(error),
            })?;

        Ok(Self {
            paused,
            silence,
            alive,
            degraded,
            _watcher: debouncer,
        })
    }

    /// The reason the working tree is not watched; only the git directory is.
    #[must_use]
    pub fn degraded(&self) -> Option<&str> {
        self.degraded.as_deref()
    }

    pub fn quiet_for(&self, duration: Duration) {
        self.silence.quiet_for(duration);
    }

    #[must_use]
    pub fn hold(&self) -> QuietHold {
        self.silence.hold()
    }

    /// `false` once the folder was removed, moved away or lost; the repository has to be watched anew.
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    /// Whether a quiet window is open right now.
    #[must_use]
    pub fn is_quiet(&self) -> bool {
        self.silence.is_quiet()
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }
}

impl std::fmt::Debug for RepoWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RepoWatcher")
            .field("paused", &self.paused.load(Ordering::Relaxed))
            .finish()
    }
}

/// One window per burst: the first event opens it, everything within `DEBOUNCE_MS` joins it.
///
/// Our own thin debounce because `notify-debouncer-mini` drops the event kind. notify asks
/// inotify for `IN_OPEN`, so every refresh reading `.git/HEAD` re-triggered itself forever
/// on Linux; only events that change something are kept.
///
/// The window closes at its deadline even when the channel still has a tail: `recv_timeout`
/// hands out a ready message before it looks at the clock. A long burst then yields a batch
/// every window instead of one at the very end.
fn debounce(
    rx: &mpsc::Receiver<notify::Result<Event>>,
    route: &Route,
    window: Duration,
    on_change: &impl Fn(RepoChanged),
) {
    while let Ok(first) = rx.recv() {
        let deadline = Instant::now() + window;
        let mut seen: Vec<(ChangeKind, PathBuf)> = Vec::new();
        let mut removed = false;
        let mut next = Some(first);
        while let Some(received) = next {
            removed |= matches!(&received, Ok(event) if matches!(event.kind, EventKind::Remove(_)));
            route.absorb(received, &mut seen);
            let left = deadline.saturating_duration_since(Instant::now());
            next = if left.is_zero() {
                None
            } else {
                rx.recv_timeout(left).ok()
            };
        }
        // Windows says nothing when it drops the watch of a folder that went away.
        if removed && route.alive.load(Ordering::Relaxed) && !route.watched_root().is_dir() {
            route.alive.store(false, Ordering::Relaxed);
            everything(&mut seen);
        }
        for (kind, path) in seen {
            // The first path per kind per batch: a refresh that feeds itself shows here.
            tracing::info!(?kind, path = %path.display(), "watched path changed");
            on_change(RepoChanged { kind });
        }
    }
}

fn enqueue(tx: &mpsc::Sender<notify::Result<Event>>, event: notify::Result<Event>) {
    if let Ok(event) = &event
        && !changes_something(&event.kind)
        && !event.need_rescan()
    {
        return;
    }
    let _ = tx.send(event);
}

/// Opens and reads are not changes; a finished write is.
fn changes_something(kind: &EventKind) -> bool {
    match kind {
        EventKind::Access(access) => *access == AccessKind::Close(AccessMode::Write),
        _ => true,
    }
}

/// See [`RepoWatcher::hold`].
#[derive(Debug)]
pub struct QuietHold {
    held: Arc<AtomicUsize>,
    quiet_until: Arc<Mutex<Option<Instant>>>,
}

impl Drop for QuietHold {
    fn drop(&mut self) {
        extend(&self.quiet_until, DEFAULT_QUIET);
        self.held.fetch_sub(1, Ordering::SeqCst);
    }
}

fn extend(quiet_until: &Mutex<Option<Instant>>, duration: Duration) {
    let until = Instant::now() + duration;
    if let Ok(mut slot) = quiet_until.lock()
        && slot.is_none_or(|current| current < until)
    {
        *slot = Some(until);
    }
}

fn quiet(held: &AtomicUsize, quiet_until: &Mutex<Option<Instant>>) -> bool {
    held.load(Ordering::SeqCst) > 0
        || quiet_until
            .lock()
            .ok()
            .and_then(|slot| *slot)
            .is_some_and(|until| Instant::now() < until)
}

struct Route {
    root: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
    paused: Arc<AtomicBool>,
    silence: Silence,
    ignored: Box<dyn Fn(&Path) -> bool + Send>,
    alive: Arc<AtomicBool>,
    canonical_root: Option<PathBuf>,
    canonical_git_dir: Option<PathBuf>,
    canonical_common_dir: Option<PathBuf>,
}

impl Route {
    fn watched_root(&self) -> &Path {
        self.canonical_root.as_deref().unwrap_or(&self.root)
    }

    fn is_quiet(&self) -> bool {
        self.silence.is_quiet()
    }

    /// One debounce window, one event per kind.
    ///
    /// A single `git commit` rewrites the index, moves HEAD and touches a dozen refs; a
    /// `checkout` rewrites half the working tree. Announcing each path separately made the
    /// panel re-read the repository once per file, which is where the flicker on
    /// `dtv_device` came from (problem 5). Noise is dropped as events arrive, so a window
    /// keeps at most one entry per kind, however large the burst.
    fn absorb(&self, received: notify::Result<Event>, seen: &mut Vec<(ChangeKind, PathBuf)>) {
        if !self.alive.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(event) = &received
            && matches!(
                event.kind,
                EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_))
            )
            && event.paths.iter().any(|path| {
                path == &self.root
                    || Some(path) == self.canonical_root.as_ref()
                    || path == &self.git_dir
                    || Some(path) == self.canonical_git_dir.as_ref()
            })
        {
            self.alive.store(false, Ordering::Relaxed);
            return everything(seen);
        }
        if let Err(error) = &received
            && ended_the_watch(error)
        {
            tracing::warn!(?error, "the file watcher stopped");
            self.alive.store(false, Ordering::Relaxed);
            return everything(seen);
        }
        // Judged when the event is taken off the channel, not when its window closes: a
        // stranger's write a moment before our own mutation must still get through.
        if self.paused.load(Ordering::Relaxed) || self.is_quiet() {
            return;
        }
        let event = match received {
            Ok(event) if event.need_rescan() => return everything(seen),
            Ok(event) if changes_something(&event.kind) => event,
            Ok(_) => return,
            // The OS queue overflowed (inotify says so with a flag, not an error): changes
            // were missed, and the panels are stale until the next event.
            Err(error) => {
                tracing::warn!(?error, "the file watcher lost events");
                return everything(seen);
            }
        };
        for path in event.paths {
            let Some((kind, requested_root, relative)) = self.classify(&path) else {
                continue;
            };
            // Asked only until the window has a change to report.
            if kind == ChangeKind::WorkingTree
                && !seen.iter().any(|(known, _)| *known == kind)
                && (self.ignored)(relative)
            {
                continue;
            }
            // The file is also a working-tree change; this says the authors have to be
            // read again as well.
            let mailmap = (kind == ChangeKind::WorkingTree && relative == Path::new(".mailmap"))
                .then_some(ChangeKind::Mailmap);
            for kind in std::iter::once(kind).chain(mailmap) {
                if !seen.iter().any(|(known, _)| *known == kind) {
                    seen.push((kind, requested_root.join(relative)));
                }
            }
        }
    }

    #[cfg(test)]
    fn coalesce(&self, paths: &[PathBuf]) -> Vec<RepoChanged> {
        let event = paths
            .iter()
            .fold(Event::new(EventKind::Any), |event, path| {
                event.add_path(path.clone())
            });
        let mut seen = Vec::new();
        self.absorb(Ok(event), &mut seen);
        seen.into_iter()
            .map(|(kind, _)| RepoChanged { kind })
            .collect()
    }

    fn classify<'a>(&'a self, path: &'a Path) -> Option<(ChangeKind, &'a Path, &'a Path)> {
        // The private directory first: in a linked worktree it lies inside the common one.
        let private = watch_relative(path, &self.git_dir, self.canonical_git_dir.as_deref());
        let shared = || {
            if self.git_dir.as_os_str() == self.common_dir.as_os_str()
                && self.canonical_git_dir == self.canonical_common_dir
            {
                return None;
            }
            watch_relative(path, &self.common_dir, self.canonical_common_dir.as_deref())
        };
        let relative = if let Some(inside) = private.or_else(shared) {
            // Component-wise, before any string is made: `objects` is most of the events.
            if inside.starts_with("objects") {
                return None;
            }
            let relative = to_slash(inside);
            // HEAD, the index and the operation markers at the top of the common folder
            // are the main worktree's, not this one's.
            if private.is_none() && !is_shared(&relative) {
                return None;
            }
            let requested_root = if private.is_some() {
                &self.git_dir
            } else {
                &self.common_dir
            };
            return classify_git_path(&relative)
                .map(|kind| (kind, requested_root.as_path(), inside));
        } else {
            watch_relative(path, &self.root, self.canonical_root.as_deref())?
        };

        if is_excluded(relative) || is_nested_git_noise(relative) {
            return None;
        }
        Some((ChangeKind::WorkingTree, &self.root, relative))
    }
}

#[cfg(unix)]
fn canonical_watch_path(path: &Path) -> Option<PathBuf> {
    path.canonicalize()
        .inspect_err(
            |error| tracing::warn!(%error, path = %path.display(), "could not resolve watch path"),
        )
        .ok()
        .filter(|resolved| resolved.as_path() != path)
}

#[cfg(not(unix))]
fn canonical_watch_path(_: &Path) -> Option<PathBuf> {
    None
}

fn watch_relative<'a>(
    path: &'a Path,
    requested: &Path,
    canonical: Option<&Path>,
) -> Option<&'a Path> {
    canonical
        .and_then(|root| path.strip_prefix(root).ok())
        .or_else(|| path.strip_prefix(requested).ok())
}

/// On Windows notify gives a folder up after an error the system reported for it: a network
/// drive gone, a read that could not be started again. Elsewhere one names a single folder.
fn ended_the_watch(error: &notify::Error) -> bool {
    cfg!(windows)
        && matches!(&error.kind, notify::ErrorKind::Io(source) if source.raw_os_error().is_some())
}

/// What every worktree of a repository shares, at the top of the common folder.
fn is_shared(relative: &str) -> bool {
    relative == "refs"
        || relative.starts_with("refs/")
        || relative == "packed-refs"
        || relative == "config"
        || relative == "shallow"
        || relative == "hooks"
        || relative.starts_with("hooks/")
        || relative.starts_with("info/")
        || relative.starts_with("logs/refs/stash")
}

/// Events were lost, so anything may have moved.
fn everything(seen: &mut Vec<(ChangeKind, PathBuf)>) {
    for kind in [
        ChangeKind::Head,
        ChangeKind::Index,
        ChangeKind::Refs,
        ChangeKind::WorkingTree,
        ChangeKind::Stash,
        ChangeKind::Config,
    ] {
        if !seen.iter().any(|(known, _)| *known == kind) {
            seen.push((kind, PathBuf::new()));
        }
    }
}

fn to_slash(path: &Path) -> Cow<'_, str> {
    let lossy = path.to_string_lossy();
    if lossy.contains('\\') {
        Cow::Owned(lossy.replace('\\', "/"))
    } else {
        lossy
    }
}

fn watch(
    debouncer: &mut RecommendedWatcher,
    path: &Path,
    mode: RecursiveMode,
) -> Result<(), WatchError> {
    debouncer
        .watch(path, mode)
        .map_err(|source| WatchError::Start {
            path: path.display().to_string(),
            source,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ChangeKind;

    fn route() -> Route {
        let root = PathBuf::from("C:/repo");
        Route {
            git_dir: root.join(".git"),
            common_dir: root.join(".git"),
            root,
            paused: Arc::new(AtomicBool::new(false)),
            silence: Silence::default(),
            ignored: Box::new(|_| false),
            alive: Arc::new(AtomicBool::new(true)),
            canonical_root: None,
            canonical_git_dir: None,
            canonical_common_dir: None,
        }
    }

    #[test]
    fn canonical_events_are_routed_through_each_requested_directory() {
        let mut route = route();
        route.git_dir = PathBuf::from("C:/metadata/private");
        route.common_dir = PathBuf::from("C:/metadata/shared");
        let root = PathBuf::from("C:/volumes/worktree");
        let common = PathBuf::from("C:/volumes/metadata");
        let private = common.join("worktrees/wt");
        route.canonical_root = Some(root.clone());
        route.canonical_git_dir = Some(private.clone());
        route.canonical_common_dir = Some(common.clone());

        let canonical = [
            root.join(".mailmap"),
            private.join("HEAD"),
            common.join("refs/heads/main"),
            common.join("index"),
            root.join("target/noise"),
            root.with_extension("other").join("out-of-tree"),
        ];
        let mut seen = Vec::new();
        for path in canonical {
            route.absorb(event(EventKind::Any, path), &mut seen);
        }

        assert_eq!(
            seen,
            [
                (ChangeKind::WorkingTree, route.root.join(".mailmap")),
                (ChangeKind::Mailmap, route.root.join(".mailmap")),
                (ChangeKind::Head, route.git_dir.join("HEAD")),
                (ChangeKind::Refs, route.common_dir.join("refs/heads/main")),
            ]
        );
    }

    #[test]
    fn a_burst_of_ref_writes_becomes_one_event() {
        let route = route();
        let burst: Vec<PathBuf> = (0..50)
            .map(|i| route.git_dir.join(format!("refs/heads/topic-{i}")))
            .collect();

        let batch = route.coalesce(&burst);

        assert_eq!(
            batch.len(),
            1,
            "one push must not redraw the tree fifty times"
        );
        assert_eq!(batch[0].kind, ChangeKind::Refs);
    }

    #[test]
    fn a_batch_still_carries_every_kind_it_saw() {
        let route = route();
        let paths = vec![
            route.git_dir.join("refs/heads/main"),
            route.git_dir.join("HEAD"),
            route.git_dir.join("index"),
            route.root.join("src/main.rs"),
            route.git_dir.join("refs/heads/other"),
        ];

        let batch = route.coalesce(&paths);
        let kinds: Vec<ChangeKind> = batch.iter().map(|change| change.kind).collect();

        assert_eq!(
            kinds.len(),
            4,
            "coalescing by kind, not by everything: {kinds:?}"
        );
        assert!(kinds.contains(&ChangeKind::Refs));
        assert!(kinds.contains(&ChangeKind::Head));
        assert!(kinds.contains(&ChangeKind::Index));
        assert!(kinds.contains(&ChangeKind::WorkingTree));
    }

    #[test]
    fn a_mailmap_at_the_root_is_a_working_tree_change_and_a_mailmap_one() {
        let route = route();

        let batch = route.coalesce(&[route.root.join(".mailmap")]);
        let kinds: Vec<ChangeKind> = batch.iter().map(|change| change.kind).collect();

        assert_eq!(kinds, [ChangeKind::WorkingTree, ChangeKind::Mailmap]);
    }

    #[test]
    fn a_mailmap_below_the_root_is_only_a_working_tree_change() {
        let route = route();

        let batch = route.coalesce(&[route.root.join("docs/.mailmap")]);
        let kinds: Vec<ChangeKind> = batch.iter().map(|change| change.kind).collect();

        assert_eq!(kinds, [ChangeKind::WorkingTree]);
    }

    #[test]
    fn the_order_a_batch_arrives_in_is_kept() {
        let route = route();
        let paths = vec![
            route.git_dir.join("index"),
            route.git_dir.join("HEAD"),
            route.git_dir.join("index"),
        ];

        let kinds: Vec<ChangeKind> = route.coalesce(&paths).iter().map(|c| c.kind).collect();

        assert_eq!(kinds, vec![ChangeKind::Index, ChangeKind::Head]);
    }

    #[test]
    fn noise_never_reaches_the_batch() {
        let route = route();
        let paths = vec![
            route.git_dir.join("objects/ab/cdef"),
            route.root.join("target/debug/cogit.exe"),
            route.root.join("node_modules/left-pad/index.js"),
        ];

        assert!(route.coalesce(&paths).is_empty());
    }

    #[test]
    fn an_ignored_path_is_noise_and_does_not_hide_the_change_beside_it() {
        let mut route = route();
        route.ignored = Box::new(|path| path.starts_with("build_release"));
        let output = route.root.join("build_release/bin/app");

        assert!(route.coalesce(std::slice::from_ref(&output)).is_empty());
        let kinds: Vec<ChangeKind> = route
            .coalesce(&[
                output,
                route.root.join("src/main.rs"),
                route.git_dir.join("index"),
            ])
            .iter()
            .map(|change| change.kind)
            .collect();
        assert_eq!(kinds, [ChangeKind::WorkingTree, ChangeKind::Index]);
    }

    #[test]
    fn a_refused_root_still_leaves_the_git_directory_watched() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git_dir = root.join(".git");
        std::fs::create_dir_all(git_dir.join("refs")).unwrap();
        std::fs::write(
            git_dir.join("HEAD"),
            "ref: refs/heads/main
",
        )
        .unwrap();
        let (tx, heard) = mpsc::channel();

        let watcher = RepoWatcher::start_with(
            root,
            &git_dir,
            &git_dir,
            Silence::default(),
            |_| false,
            move |change| {
                let _ = tx.send(change.kind);
            },
            |_, root| {
                Err(WatchError::Start {
                    path: root.display().to_string(),
                    source: notify::Error::new(notify::ErrorKind::MaxFilesWatch),
                })
            },
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        while heard.try_recv().is_ok() {}
        std::fs::write(
            git_dir.join("HEAD"),
            "ref: refs/heads/other
",
        )
        .unwrap();

        assert!(watcher.degraded().is_some());
        assert_eq!(
            heard.recv_timeout(Duration::from_secs(5)).ok(),
            Some(ChangeKind::Head)
        );
    }

    #[test]
    fn a_paused_watcher_produces_nothing() {
        let route = route();
        route.paused.store(true, Ordering::Relaxed);

        assert!(route.coalesce(&[route.git_dir.join("HEAD")]).is_empty());
    }

    #[test]
    fn a_removed_root_ends_the_watch_and_marks_everything() {
        let route = route();
        let mut seen = Vec::new();

        route.absorb(
            event(
                EventKind::Remove(notify::event::RemoveKind::Folder),
                route.root.clone(),
            ),
            &mut seen,
        );

        assert!(!route.alive.load(Ordering::Relaxed));
        assert!(!seen.is_empty());
    }

    #[test]
    fn a_removed_root_stops_reporting_changes_to_its_replacement() {
        let mut route = route();
        let canonical = PathBuf::from("C:/volumes/repo");
        route.canonical_git_dir = Some(canonical.join(".git"));
        route.canonical_root = Some(canonical.clone());
        let mut seen = Vec::new();
        route.absorb(
            event(
                EventKind::Remove(notify::event::RemoveKind::Folder),
                canonical.clone(),
            ),
            &mut seen,
        );
        assert!(!route.alive.load(Ordering::Relaxed));
        seen.clear();

        route.absorb(
            event(EventKind::Any, canonical.join(".git/HEAD")),
            &mut seen,
        );

        assert!(seen.is_empty(), "{seen:?}");
    }

    #[test]
    fn a_lost_queue_marks_everything_as_changed() {
        let route = route();
        let overflow = Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);

        for received in [Ok(overflow), Err(notify::Error::generic("lost"))] {
            let mut seen = Vec::new();
            route.absorb(received, &mut seen);
            let kinds: Vec<ChangeKind> = seen.iter().map(|(kind, _)| *kind).collect();
            for kind in [
                ChangeKind::Head,
                ChangeKind::Index,
                ChangeKind::Refs,
                ChangeKind::WorkingTree,
            ] {
                assert!(kinds.contains(&kind), "{kinds:?}");
            }
        }
    }

    #[test]
    fn a_lost_queue_is_silent_while_paused_or_quiet() {
        let route = route();
        route.paused.store(true, Ordering::Relaxed);
        let mut seen = Vec::new();
        route.absorb(Err(notify::Error::generic("lost")), &mut seen);
        assert!(seen.is_empty());

        route.paused.store(false, Ordering::Relaxed);
        route.silence.quiet_for(Duration::from_secs(60));
        route.absorb(Err(notify::Error::generic("lost")), &mut seen);
        assert!(seen.is_empty());
    }

    // notify drops the watch after such an error; the panels then heard nothing until the
    // repository was shown again, and F5 did not help.
    #[cfg(windows)]
    #[test]
    fn a_failed_directory_read_ends_the_watch_even_while_quiet() {
        const NETWORK_NAME_DELETED: i32 = 64;
        for quiet in [false, true] {
            let route = route();
            if quiet {
                route.silence.quiet_for(Duration::from_secs(60));
            }
            let mut seen = Vec::new();
            let error = std::io::Error::from_raw_os_error(NETWORK_NAME_DELETED);
            route.absorb(Err(notify::Error::io(error)), &mut seen);
            assert!(!route.alive.load(Ordering::Relaxed), "quiet={quiet}");
            assert!(!seen.is_empty());
        }
    }

    #[test]
    fn an_event_taken_before_the_quiet_window_opened_is_kept() {
        let route = route();
        let mut seen = Vec::new();
        route.absorb(event(EventKind::Any, route.root.join("a.rs")), &mut seen);

        route.silence.quiet_for(Duration::from_secs(60));
        route.absorb(event(EventKind::Any, route.git_dir.join("HEAD")), &mut seen);

        let kinds: Vec<ChangeKind> = seen.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, [ChangeKind::WorkingTree]);
    }

    // The main worktree's HEAD, index and merge state sit in the common folder a linked
    // worktree watches for packed-refs and config.
    #[test]
    fn a_linked_worktree_ignores_the_main_ones_head_and_index() {
        let common = PathBuf::from("C:/main/.git");
        let route = Route {
            root: PathBuf::from("C:/wt"),
            git_dir: common.join("worktrees/wt"),
            common_dir: common.clone(),
            paused: Arc::new(AtomicBool::new(false)),
            silence: Silence::default(),
            ignored: Box::new(|_| false),
            alive: Arc::new(AtomicBool::new(true)),
            canonical_root: None,
            canonical_git_dir: None,
            canonical_common_dir: None,
        };

        let main = [
            common.join("HEAD"),
            common.join("index"),
            common.join("MERGE_HEAD"),
        ];
        assert!(route.coalesce(&main).is_empty());
        let shared = route.coalesce(&[common.join("packed-refs")]);
        assert_eq!(shared[0].kind, ChangeKind::Refs);
        let own = route.coalesce(&[route.git_dir.join("HEAD")]);
        assert_eq!(own[0].kind, ChangeKind::Head);
    }

    fn event(kind: EventKind, path: PathBuf) -> notify::Result<Event> {
        Ok(Event::new(kind).add_path(path))
    }

    /// Runs `debounce` on a thread and reports each batch's kinds as it leaves.
    fn spawn_debounce(
        rx: mpsc::Receiver<notify::Result<Event>>,
    ) -> mpsc::Receiver<Vec<ChangeKind>> {
        spawn_debounce_in(rx, Duration::from_millis(DEBOUNCE_MS))
    }

    fn spawn_debounce_in(
        rx: mpsc::Receiver<notify::Result<Event>>,
        window: Duration,
    ) -> mpsc::Receiver<Vec<ChangeKind>> {
        let (out, batches) = mpsc::channel();
        std::thread::spawn(move || {
            let batch = Mutex::new(Vec::new());
            debounce(&rx, &route(), window, &|change: RepoChanged| {
                if let Ok(mut batch) = batch.lock() {
                    batch.push(change.kind);
                    let _ = out.send(batch.clone());
                }
            });
        });
        batches
    }

    #[test]
    fn read_traffic_never_queues_but_closed_writes_and_rescans_do() {
        let (tx, rx) = mpsc::channel();
        let read = EventKind::Access(AccessKind::Close(AccessMode::Read));
        for _ in 0..10_000 {
            enqueue(&tx, event(read, "file".into()));
        }
        enqueue(
            &tx,
            event(
                EventKind::Access(AccessKind::Close(AccessMode::Write)),
                "file".into(),
            ),
        );
        enqueue(
            &tx,
            Ok(Event::new(read).set_flag(notify::event::Flag::Rescan)),
        );
        enqueue(&tx, Err(notify::Error::generic("lost")));
        drop(tx);
        let queued: Vec<_> = rx.into_iter().collect();
        assert_eq!(queued.len(), 3);
        assert!(
            queued[0]
                .as_ref()
                .is_ok_and(|event| changes_something(&event.kind))
        );
        assert!(queued[1].as_ref().is_ok_and(Event::need_rescan));
        assert!(queued[2].is_err());
    }

    #[test]
    fn a_hundred_thousand_noise_events_do_not_hold_the_head_back() {
        let route = route();
        let (tx, rx) = mpsc::channel();
        let create = EventKind::Create(notify::event::CreateKind::File);
        for i in 0..100_000 {
            let path = route.root.join(format!("node_modules/pkg-{i}/index.js"));
            tx.send(event(create, path)).unwrap();
        }
        tx.send(event(EventKind::Any, route.git_dir.join("HEAD")))
            .unwrap();
        drop(tx);

        let batches = spawn_debounce(rx);

        let kinds = batches.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(kinds, [ChangeKind::Head]);
    }

    // `recv_timeout` hands out a ready message before it looks at the clock: with a channel
    // that never empties the old loop kept one window open to the very end. Two hundred
    // thousand events are queued up front and the window is a millisecond, so the burst has
    // to leave in many batches, each answering for the working tree once.
    #[test]
    fn a_window_closes_at_its_deadline_while_the_channel_never_empties() {
        let route = route();
        let (tx, rx) = mpsc::channel();
        for i in 0..200_000 {
            tx.send(event(
                EventKind::Any,
                route.root.join(format!("src/f{i}.rs")),
            ))
            .unwrap();
        }
        drop(tx);

        let batches = Mutex::new(0);
        debounce(
            &rx,
            &route,
            Duration::from_millis(1),
            &|change: RepoChanged| {
                if change.kind == ChangeKind::WorkingTree
                    && let Ok(mut batches) = batches.lock()
                {
                    *batches += 1;
                }
            },
        );

        let batches = *batches.lock().unwrap();
        assert!(
            batches >= 2,
            "{batches} batch for a burst that never paused"
        );
    }

    #[test]
    fn a_window_closes_at_its_deadline_while_events_keep_coming() {
        let route = route();
        let (tx, rx) = mpsc::channel();
        let batches = spawn_debounce(rx);
        let started = Instant::now();
        let mut seen = 0;
        while started.elapsed() < Duration::from_millis(600) {
            tx.send(event(EventKind::Any, route.root.join("src/main.rs")))
                .unwrap();
            std::thread::sleep(Duration::from_millis(10));
            seen += batches.try_iter().count();
        }

        assert!(seen >= 3, "{seen} batches in 600 ms of steady writes");
    }
}

fn watch_config(linux: bool) -> notify::Config {
    let config = notify::Config::default().with_follow_symlinks(false);
    if linux {
        let mask = config.event_kinds() - notify::EventKindMask::ACCESS_OPEN;
        config.with_event_kinds(mask)
    } else {
        config
    }
}

#[test]
fn linux_skips_open_and_keeps_close() {
    use notify::EventKindMask as Mask;
    let defaults = notify::Config::default().event_kinds();
    assert_eq!(watch_config(false).event_kinds(), defaults);
    assert_eq!(
        watch_config(true).event_kinds(),
        defaults - Mask::ACCESS_OPEN
    );
    assert!(
        watch_config(true)
            .event_kinds()
            .contains(Mask::ACCESS_CLOSE)
    );
}
