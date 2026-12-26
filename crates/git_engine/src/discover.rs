use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Directories that hold thousands of files and never the repository the user meant.
/// A backstop under `.gitignore`, for the folders nobody writes a rule about.
const SKIP: &[&str] = &[
    "node_modules",
    "target",
    ".git",
    ".svn",
    ".hg",
    "__pycache__",
    ".venv",
    "venv",
    ".gradle",
    ".cargo",
    ".rustup",
    "Library",
    "AppData",
    "$RECYCLE.BIN",
    "System Volume Information",
];

/// Top-level folders of a drive that hold the system and installed programs, never a
/// checkout: a scan of every drive would spend most of its time there. Each platform's
/// own: `C:dev` is where many keep their projects.
const SYSTEM: &[&str] = if cfg!(windows) {
    &[
        "Windows",
        "Program Files",
        "Program Files (x86)",
        "ProgramData",
        "Recovery",
        "PerfLogs",
        "$WinREAgent",
    ]
} else {
    &[
        "proc", "sys", "dev", "usr", "bin", "sbin", "lib", "boot", "System",
    ]
};

/// Only right under a drive's root: `src/windows` in a project is still walked.
pub fn is_system_folder(path: &Path) -> bool {
    path.parent()
        .is_some_and(|parent| parent.parent().is_none())
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                SYSTEM.iter().any(|skip| skip.eq_ignore_ascii_case(name))
                    || (name == "mnt" && in_wsl())
            })
}

fn in_wsl() -> bool {
    static WSL: OnceLock<bool> = OnceLock::new();
    *WSL.get_or_init(|| !cfg!(windows) && std::env::var_os("WSL_DISTRO_NAME").is_some())
}

/// What a drive is, as far as the search of every drive cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Remote,
    Optical,
    Other,
}

/// Local disks only: a share is walked over the network, and one mapped to WSL holds
/// every repository of C: again under `mnt/c`.
pub fn searched_drive(kind: DriveKind) -> bool {
    matches!(kind, DriveKind::Fixed | DriveKind::Removable)
}

/// Every drive to scan: the local lettered ones on Windows, `/` elsewhere.
pub fn drive_roots() -> Vec<PathBuf> {
    if cfg!(windows) {
        (b'A'..=b'Z')
            .map(|letter| PathBuf::from(format!("{}:\\", char::from(letter))))
            .filter(|root| searched_drive(drive_kind(root)) && root.is_dir())
            .collect()
    } else {
        vec![PathBuf::from("/")]
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn drive_kind(root: &Path) -> DriveKind {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::core::PCWSTR;
    let wide: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is NUL-terminated UTF-16 and outlives the call, which only reads it.
    let kind = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
    // DRIVE_REMOVABLE 2, DRIVE_FIXED 3, DRIVE_REMOTE 4, DRIVE_CDROM 5, DRIVE_RAMDISK 6.
    match kind {
        2 => DriveKind::Removable,
        3 | 6 => DriveKind::Fixed,
        4 => DriveKind::Remote,
        5 => DriveKind::Optical,
        _ => DriveKind::Other,
    }
}

#[cfg(not(windows))]
fn drive_kind(_root: &Path) -> DriveKind {
    DriveKind::Fixed
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub path: PathBuf,
    pub name: String,
    pub bare: bool,
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Levels below the scanned folder; the folder itself is depth 0.
    pub max_depth: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self { max_depth: 6 }
    }
}

/// Walks `root` in parallel and reports every repository it can reach. A repository is a
/// leaf: the walk does not enter one, so a checkout full of vendored clones stays cheap.
pub fn scan(root: &Path, options: &ScanOptions, mut on_found: impl FnMut(Found) + Send) {
    scan_until(root, options, |found| {
        on_found(found);
        true
    });
}

/// `scan` for a caller that may stop listening: once `on_found` says `false`, nothing more
/// is reported and the walk stops descending, so it does not hold the rayon pool.
pub fn scan_until(root: &Path, options: &ScanOptions, on_found: impl FnMut(Found) -> bool + Send) {
    scan_cancellable(root, options, || false, on_found);
}

/// `scan_until` that also ends as soon as `cancelled` says so, between two hits too.
pub fn scan_cancellable(
    root: &Path,
    options: &ScanOptions,
    cancelled: impl Fn() -> bool + Sync,
    on_found: impl FnMut(Found) -> bool + Send,
) {
    let sink = Sink {
        emit: Mutex::new(on_found),
        stopped: AtomicBool::new(false),
        cancelled,
    };
    match disk_pool() {
        Some(pool) => pool.install(|| walk(root, 0, options, &sink, &[])),
        None => walk(root, 0, options, &sink, &[]),
    }
}

/// Long scans of the disk (folders, loose objects) have a pool of their own: waiting for the
/// disk in the global one, they kept it from the short reads of the UI. `None` falls back to the global pool.
pub(crate) fn disk_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        // ponytail: I/O-bound, more threads than this buys nothing on a local disk.
        rayon::ThreadPoolBuilder::new()
            .num_threads(4)
            .thread_name(|i| format!("disk-scan-{i}"))
            .build()
            .inspect_err(|err| tracing::error!(error = ?err, context = "disk scan pool"))
            .ok()
    })
    .as_ref()
}

struct Sink<F, C> {
    emit: Mutex<F>,
    stopped: AtomicBool,
    cancelled: C,
}

impl<F, C: Fn() -> bool> Sink<F, C> {
    fn over(&self) -> bool {
        self.stopped.load(Ordering::Relaxed) || (self.cancelled)()
    }
}

fn walk<F: FnMut(Found) -> bool + Send, C: Fn() -> bool + Sync>(
    dir: &Path,
    depth: usize,
    options: &ScanOptions,
    sink: &Sink<F, C>,
    ignores: &[Arc<Gitignore>],
) {
    if depth > options.max_depth || sink.over() {
        return;
    }
    if let Some(found) = repository_at(dir) {
        if let Ok(mut emit) = sink.emit.lock()
            && !sink.over()
            && !emit(found)
        {
            sink.stopped.store(true, Ordering::Relaxed);
        }
        return;
    }

    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    // The rules of this directory apply to everything below it, so the chain grows as the
    // walk descends and the innermost file has the final say, exactly as git reads them.
    let chain: Vec<Arc<Gitignore>> = match gitignore_at(dir) {
        Some(local) => ignores.iter().cloned().chain([local]).collect(),
        None => ignores.to_vec(),
    };

    let children: Vec<PathBuf> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            // `file_type` comes free with the directory listing; `metadata` would be a
            // second syscall per entry, and a symlink could send the walk round a loop.
            entry.file_type().ok()?.is_dir().then(|| entry.path())
        })
        .filter(|path| !is_skipped(path) && !is_system_folder(path) && !is_ignored(path, &chain))
        .collect();

    children
        .par_iter()
        .for_each(|child| walk(child, depth + 1, options, sink, &chain));
}

/// A `.gitignore` that does not parse is no reason to abandon the scan.
fn gitignore_at(dir: &Path) -> Option<Arc<Gitignore>> {
    let file = dir.join(".gitignore");
    if !file.is_file() {
        return None;
    }
    let mut builder = GitignoreBuilder::new(dir);
    if let Some(error) = builder.add(&file) {
        tracing::debug!(?error, path = ?file, "a .gitignore was not usable for the scan");
        return None;
    }
    builder.build().ok().map(Arc::new)
}

/// Innermost first: the deepest file that says anything about this path decides.
fn is_ignored(path: &Path, chain: &[Arc<Gitignore>]) -> bool {
    for rules in chain.iter().rev() {
        match rules.matched(path, true) {
            ignore::Match::Ignore(_) => return true,
            ignore::Match::Whitelist(_) => return false,
            ignore::Match::None => (),
        }
    }
    false
}

fn is_skipped(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| SKIP.iter().any(|skip| skip.eq_ignore_ascii_case(name)))
}

/// A worktree or submodule keeps a `.git` **file**, so the kind is not checked.
fn repository_at(dir: &Path) -> Option<Found> {
    let bare = !dir.join(".git").exists() && is_bare(dir);
    if !bare && !dir.join(".git").exists() {
        return None;
    }
    Some(Found {
        path: dir.to_path_buf(),
        name: display_name(dir),
        bare,
    })
}

fn is_bare(dir: &Path) -> bool {
    dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

/// A drive root has no file name; showing an empty row would be worse than showing the path.
fn display_name(dir: &Path) -> String {
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.display().to_string())
}
