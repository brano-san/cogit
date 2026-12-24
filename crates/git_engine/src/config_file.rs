//! Repository ▸ Edit Git Config (doc/12-risks.md, R-155).

use crate::runner::bare_git;
use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Why git refused the text. `line` is 1-based, as git counts it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, specta::Type)]
#[error("{message}")]
#[serde(rename_all = "camelCase")]
pub struct ConfigProblem {
    pub line: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ConfigScope {
    Repository,
    User,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFile {
    pub path: String,
    /// Always `\n`; `crlf` says what to write back.
    pub text: String,
    pub crlf: bool,
    pub exists: bool,
}

impl RepoHandle {
    /// gix's common directory is what `rev-parse --git-path config` answers: both cover
    /// submodules and linked worktrees, and neither sees `GIT_COMMON_DIR` (`env_free`, and
    /// the runner clears it).
    #[must_use]
    pub fn config_path(&self) -> PathBuf {
        self.common_dir().join("config")
    }
}

/// Asked of git; a config with no entries lists nothing, and then git's rules apply.
pub fn user_config_path() -> Result<PathBuf> {
    // -z: otherwise git C-quotes a name with a non-ASCII letter or a backslash in it.
    let listing =
        crate::runner::bare_git_bytes(&["config", "--global", "--show-origin", "-z", "--list"])
            .map(|output| output.stdout)
            .unwrap_or_default();
    let path = origin_bytes(&listing)?.unwrap_or_else(|| {
        user_config_by_rules(&|name| std::env::var_os(name), &|path| path.is_file())
    });
    crate::runner::native_operand(&path)?;
    Ok(path)
}

/// From a `--show-origin -z --list`: the origin, NUL, the entry, NUL, and so on.
fn origin_bytes(listing: &[u8]) -> Result<Option<PathBuf>> {
    listing
        .split(|b| *b == 0)
        .step_by(2)
        .find_map(|field| field.strip_prefix(b"file:"))
        .filter(|path| !path.is_empty())
        .map(|path| {
            std::str::from_utf8(path).map(PathBuf::from).map_err(|_| {
                GitError::Unavailable("The global config path is not valid UTF-8.".into())
            })
        })
        .transpose()
}

pub fn user_config_by_rules<S: AsRef<std::ffi::OsStr> + Into<std::ffi::OsString>>(
    env: &dyn Fn(&str) -> Option<S>,
    exists: &dyn Fn(&Path) -> bool,
) -> PathBuf {
    if let Some(explicit) = env("GIT_CONFIG_GLOBAL").filter(|value| !value.as_ref().is_empty()) {
        return PathBuf::from(explicit.into());
    }
    let home = env("HOME")
        .or_else(|| env("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), |value| PathBuf::from(value.into()));
    let classic = home.join(".gitconfig");
    if exists(&classic) {
        return classic;
    }
    let xdg = env("XDG_CONFIG_HOME")
        .map_or_else(|| home.join(".config"), |value| PathBuf::from(value.into()))
        .join("git")
        .join("config");
    if exists(&xdg) { xdg } else { classic }
}

pub fn read_config(path: &Path) -> Result<ConfigFile> {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => Some(raw),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.into()),
    };
    let crlf = raw.as_deref().is_some_and(|text| text.contains("\r\n"));
    Ok(ConfigFile {
        path: crate::slash_path(path),
        text: raw.as_deref().unwrap_or_default().replace("\r\n", "\n"),
        crlf,
        exists: raw.is_some(),
    })
}

/// Written the way git writes it (R-483): into `config.lock`, taken exclusively, then
/// renamed over the file. A `git config` in the middle of its own write keeps its lock and
/// the save fails, instead of one of the two changes being lost. Checked in the lock, beside
/// the file, so a relative `[include]` resolves as it will for real. Like git, it writes
/// through a symbolic link (the lock lies beside the target) and keeps the file's mode.
/// `opened`: what `read_config` gave the editor; a file that says something else by now is
/// left alone.
pub fn save_config(path: &Path, text: &str, crlf: bool, opened: Option<&str>) -> Result<()> {
    let path = &crate::atomic_file::link_target(path);
    crate::runner::native_operand(path)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = if crlf {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text.to_owned()
    };
    let mut candidate = path.as_os_str().to_owned();
    candidate.push(".lock");
    let candidate = PathBuf::from(candidate);
    let operand = crate::runner::native_operand(&candidate)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    // Nobody else's to read until it has the mode of the file: a token may be in it.
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        let mode = std::fs::metadata(path).map(|meta| meta.permissions().mode() & 0o7777);
        if mode.is_ok() {
            options.mode(0o600);
        }
        mode.ok()
    };
    let lock = options.open(&candidate).map_err(|err| {
        GitError::Io(format!(
            "could not lock config file {}: {err}",
            path.display()
        ))
    })?;
    let write = |mut lock: std::fs::File| {
        if let Some(opened) = opened
            && read_config(path)?.text != opened.replace("\r\n", "\n")
        {
            return Err(crate::atomic_file::changed_on_disk(path));
        }
        std::io::Write::write_all(&mut lock, body.as_bytes())?;
        // A chmod after creating: the mode given to `open` is cut by the umask.
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::PermissionsExt as _;
            lock.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        drop(lock);
        let refusal = match bare_git(&["config", "--file", operand, "--list"]) {
            Ok(output) if output.exit_code == Some(0) => None,
            Ok(output) => Some(output.stderr),
            Err(err) => Some(err.to_string()),
        };
        if let Some(stderr) = refusal {
            return Err(GitError::ConfigInvalid(ConfigProblem {
                line: bad_line(&stderr),
                message: stderr
                    .trim()
                    .replace(&*candidate.to_string_lossy(), &path.to_string_lossy()),
            }));
        }
        Ok(rename_when_let_go(&candidate, path)?)
    };
    let saved = write(lock);
    if saved.is_err() {
        let _ = std::fs::remove_file(&candidate);
    }
    saved
}

/// A `git.exe` reading the file holds it without `FILE_SHARE_DELETE`, and Windows refuses
/// to replace it until it lets go; git's own `mingw_rename` waits that out too.
fn rename_when_let_go(from: &Path, to: &Path) -> std::io::Result<()> {
    const WAITS_MS: [u64; 7] = [10, 20, 50, 100, 200, 400, 800];
    let mut waits = WAITS_MS.iter();
    loop {
        let err = match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err) => err,
        };
        match waits.next() {
            Some(ms) if crate::atomic_file::is_held(&err) => {
                std::thread::sleep(std::time::Duration::from_millis(*ms))
            }
            _ => return Err(err),
        }
    }
}

/// `fatal: bad config line 3 in file …`
fn bad_line(stderr: &str) -> Option<u32> {
    let rest = &stderr[stderr.find("line ")? + "line ".len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

#[test]
fn the_origin_of_the_first_entry_is_the_file_git_reads() {
    let listing = b"file:C:/Users/ada/.gitconfig\0user.name\nAda\0file:C:/Users/ada/.gitconfig\0user.email\na@b\0";
    assert_eq!(
        origin_bytes(listing).ok().flatten(),
        Some(PathBuf::from("C:/Users/ada/.gitconfig"))
    );
    assert!(matches!(origin_bytes(b""), Ok(None)));
}

// Without -z git C-quotes the name: a Cyrillic user folder came back as
// "C:/Users/\320\230..." in quotes, and the User config editor opened no file at all.
#[test]
fn the_origin_is_taken_as_git_wrote_it_not_quoted() {
    let listing = "file:C:/Users/Иван/.gitconfig\0user.name\nИван\0";
    assert_eq!(
        origin_bytes(listing.as_bytes()).ok().flatten(),
        Some(PathBuf::from("C:/Users/Иван/.gitconfig"))
    );
}

#[test]
fn config_origin_validates_only_the_path() {
    assert!(origin_bytes(b"file:b\xff\0user.name\nAda\0").is_err());
    assert_eq!(
        origin_bytes(b"file:b\0user.name\n\xff\0").ok().flatten(),
        Some(PathBuf::from("b"))
    );
}
