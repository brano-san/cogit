use std::io::Write;
use std::path::{Path, PathBuf};

pub const LOG_SIZE_LIMIT: usize = 10 * 1024 * 1024;
pub const LOG_FILES_KEPT: usize = 10;

const COGIT_CRATES: &[&str] = &[
    "cogit",
    "cogit_lib",
    "git_engine",
    "diff_engine",
    "graph_engine",
    "fs_watcher",
    "app_state",
    "avatars",
];

const QUIET: &str = "gix=warn,notify=warn,tauri=info";

/// The profiling stream ignores the chosen level: its whole point is that a day of ordinary
/// use leaves a log worth reading back, whatever the user set.
const PROFILE: &str = "cogit::profile=info";
const LEVELS: &[&str] = &["error", "warn", "info", "debug", "trace"];

#[must_use]
pub fn start_label() -> String {
    // The pid: two instances started in one second must not share a name.
    format!(
        "{}_{}",
        jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H-%M-%S"),
        std::process::id()
    )
}

/// `cogit-<start>.log`, then `cogit-<start>.2.log` past the limit (doc/12-risks.md, R-159).
#[derive(Debug)]
pub struct SessionLog {
    dir: PathBuf,
    started: String,
    part: u32,
    file: std::fs::File,
    written: usize,
    limit: usize,
    keep: usize,
}

impl SessionLog {
    pub fn start(dir: &Path, started: &str) -> std::io::Result<Self> {
        Self::with_limits(dir, started, LOG_SIZE_LIMIT, LOG_FILES_KEPT)
    }

    pub fn with_limits(
        dir: &Path,
        started: &str,
        limit: usize,
        keep: usize,
    ) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let (part, file) = create_part(dir, started, 1)?;
        let log = Self {
            dir: dir.to_path_buf(),
            started: started.to_owned(),
            part,
            file,
            written: 0,
            limit,
            keep: keep.max(1),
        };
        log.prune();
        Ok(log)
    }

    #[must_use]
    pub fn path(&self) -> PathBuf {
        self.dir.join(file_name(&self.started, self.part))
    }

    fn roll(&mut self) -> std::io::Result<()> {
        self.file.flush()?;
        (self.part, self.file) = create_part(&self.dir, &self.started, self.part + 1)?;
        self.written = 0;
        self.prune();
        Ok(())
    }

    /// Oldest first by name; earlier versions' `cogit.log*` sort before everything.
    fn prune(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let current = self.path();
        let mut logs: Vec<(Option<(String, u32)>, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let order = if let Some(key) = parse_name(&name) {
                    Some(key)
                } else if name == "cogit.log" || name.starts_with("cogit.log.") {
                    None
                } else {
                    return None;
                };
                Some((order, entry.path()))
            })
            .collect();
        logs.sort();
        let excess = logs.len().saturating_sub(self.keep);
        for (_, path) in logs
            .into_iter()
            .filter(|(_, path)| *path != current)
            .take(excess)
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The first part from `part` on that does not exist yet. `create_new`: a file another
/// instance is writing is never opened, so never truncated.
fn create_part(dir: &Path, started: &str, mut part: u32) -> std::io::Result<(u32, std::fs::File)> {
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(file_name(started, part)))
        {
            Ok(file) => return Ok((part, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => part += 1,
            Err(err) => return Err(err),
        }
    }
}

fn file_name(started: &str, part: u32) -> String {
    if part <= 1 {
        format!("cogit-{started}.log")
    } else {
        format!("cogit-{started}.{part}.log")
    }
}

/// The part of the session `first` began that is being written now: past the size limit
/// the log goes on in `.2.log`, `.3.log` and so on beside it. `first` when it never rolled.
#[must_use]
pub fn latest_part(first: &Path) -> PathBuf {
    let Some((started, _)) = first
        .file_name()
        .and_then(|name| parse_name(&name.to_string_lossy()))
    else {
        return first.to_path_buf();
    };
    let Some(dir) = first.parent() else {
        return first.to_path_buf();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return first.to_path_buf();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let (session, part) = parse_name(&entry.file_name().to_string_lossy())?;
            (session == started).then(|| (part, entry.path()))
        })
        .max_by_key(|(part, _)| *part)
        .map_or_else(|| first.to_path_buf(), |(_, path)| path)
}

fn parse_name(name: &str) -> Option<(String, u32)> {
    let stem = name.strip_prefix("cogit-")?.strip_suffix(".log")?;
    match stem.split_once('.') {
        None => Some((stem.to_owned(), 1)),
        Some((started, part)) => Some((started.to_owned(), part.parse().ok()?)),
    }
}

impl Write for SessionLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.written > 0 && self.written + buf.len() > self.limit {
            self.roll()?;
        }
        let wrote = self.file.write(buf)?;
        self.written += wrote;
        Ok(wrote)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Applies to Cogit's crates only: `gix` at trace would bury the log.
#[must_use]
pub fn log_filter(level: Option<&str>) -> String {
    let chosen = level
        .filter(|value| LEVELS.contains(value))
        .unwrap_or("info");
    let mut parts: Vec<String> = COGIT_CRATES
        .iter()
        .map(|krate| format!("{krate}={chosen}"))
        .collect();
    parts.push(QUIET.to_owned());
    parts.push(PROFILE.to_owned());
    parts.join(",")
}

/// Read straight from the file the settings panel writes, before the webview exists.
#[must_use]
pub fn read_log_level(config_dir: &Path) -> Option<String> {
    let level = crate::settings::read_document(config_dir)
        .get("settings")?
        .get("logLevel")?
        .as_str()?
        .to_owned();
    LEVELS.contains(&level.as_str()).then_some(level)
}

/// Now, as `2026-12-18T10:00:00Z`.
#[must_use]
pub fn utc_now() -> String {
    jiff::Timestamp::now()
        .round(jiff::Unit::Second)
        .map_or_else(|_| String::new(), |at| at.to_string())
}

/// What panic.log keeps of one panic (R-1012).
#[derive(Debug)]
pub struct PanicContext<'a> {
    pub at: &'a str,
    pub version: &'a str,
    pub thread: &'a str,
    pub message: &'a str,
    pub backtrace: &'a str,
    /// Instruction pointer and the base of the module holding it, 0 when unknown.
    pub frames: &'a [(usize, usize)],
    /// Module bases and their files.
    pub modules: &'a [(usize, String)],
}

/// Release builds are stripped, so the backtrace names few frames; the offsets in a module
/// can still be looked up in the build's PDB or map.
#[must_use]
pub fn panic_report(panic: &PanicContext<'_>) -> String {
    use std::fmt::Write as _;
    let mut text = format!(
        "--- {} cogit {}, thread {}\n{}\n{}\nframes as module+offset:\n",
        panic.at, panic.version, panic.thread, panic.message, panic.backtrace
    );
    for (index, &(ip, base)) in panic.frames.iter().enumerate() {
        let module = panic
            .modules
            .iter()
            .find(|(known, _)| *known == base)
            .and_then(|(_, file)| file.rsplit(['\\', '/']).next());
        let _ = match (base, module) {
            (0, _) => writeln!(text, "{index:>4}: {ip:#x}"),
            (_, Some(name)) => writeln!(text, "{index:>4}: {name}+{:#x}", ip.wrapping_sub(base)),
            (_, None) => writeln!(text, "{index:>4}: {base:#x}+{:#x}", ip.wrapping_sub(base)),
        };
    }
    text
}
