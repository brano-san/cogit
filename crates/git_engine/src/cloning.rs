//! Repository ▸ Clone… (F-575): what the server has, asked without writing anything, then
//! the clone itself through the system git.

use crate::network::{NetworkStop, SILENCE, Streamed};
use crate::pulse::STALL_LIMITS;
use crate::{CommandSink, Credential, GitError, GitOutput, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The branches a clone can check out, as `git ls-remote --symref` listed them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteBranches {
    /// What the server's HEAD names: the branch a clone checks out unless told otherwise.
    pub default_branch: Option<String>,
    pub branches: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CloneRequest {
    /// A URL, or the folder of a repository on this machine.
    pub source: String,
    /// A full path to a folder that is missing or empty.
    pub target: String,
    pub submodules: bool,
    /// Off: only the branch checked out is fetched (`--single-branch`).
    pub all_branches: bool,
    /// `None` checks out what the server's HEAD names.
    pub branch: Option<String>,
    /// Limit the history available from each fetched branch. No limit for `None`.
    pub depth: Option<u32>,
    /// A partial clone: files larger than this stay on the server. Git's own size
    /// spelling, whole number and `k`, `m` or `g` (`1m`); anything else is refused.
    pub skip_larger_than: Option<String>,
}

/// Git Credential Manager may open its window: the user asked for this. The terminal
/// prompt and any askpass stay off, as for every network git Cogit starts (F-082). The
/// credential goes in the environment config: it never reaches the command line.
fn login_command(source: &str, credential: Option<&Credential>) -> Command {
    let mut process = outside_any_repository();
    process.env_remove("GCM_INTERACTIVE");
    process.env("GIT_ASKPASS", "");
    if let Some(credential) = credential {
        process.envs(crate::credential_env(&[(
            source.to_owned(),
            credential.clone(),
        )]));
    }
    process
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CloneDestination {
    Missing,
    Empty,
    NotEmpty,
    File,
    Unreadable,
}

#[must_use]
pub fn clone_destination(path: &Path) -> CloneDestination {
    match std::fs::read_dir(path) {
        Ok(mut entries) => match entries.next() {
            None => CloneDestination::Empty,
            Some(_) => CloneDestination::NotEmpty,
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => CloneDestination::Missing,
        Err(_) if path.is_file() => CloneDestination::File,
        Err(err) => {
            tracing::error!(error = ?err, path = %path.display(), context = "reading a clone's destination");
            CloneDestination::Unreadable
        }
    }
}

/// Nothing is written anywhere; the credential helper may ask, the terminal never does.
pub fn remote_branches(
    source: &str,
    credential: Option<&Credential>,
    journal: Option<&CommandSink>,
) -> Result<RemoteBranches> {
    let source = source.trim();
    let (ssh, ssh_env) = crate::host_key::user_ssh(own_ssh_command());
    let mut args: Vec<&str> = STALL_LIMITS.to_vec();
    if let Some(ssh) = ssh {
        args.extend(["-c", ssh]);
    }
    args.extend([
        "ls-remote",
        "--symref",
        "--",
        source,
        "HEAD",
        "refs/heads/*",
    ]);

    let command = crate::redact_command(&args);
    let started = std::time::Instant::now();
    tracing::info!(%command, "running git");
    let mut process = login_command(source, credential);
    process.envs(ssh_env);
    process.args(&args);
    let output = crate::children::output(&mut process).map_err(|err| {
        crate::runner::process_error(
            Path::new(&crate::runner::redact_url(source)),
            journal,
            &command,
            started,
            err,
        )
    })?;
    if output.status.success() {
        tracing::info!(%command, elapsed_ms = crate::runner::elapsed_ms(started), "git finished");
        return Ok(listing(&String::from_utf8_lossy(&output.stdout)));
    }
    let record = GitOutput::from_process(
        Path::new(&crate::runner::redact_url(source)),
        command,
        &output,
        started,
    );
    if let Some(sink) = journal {
        sink(record.clone());
    }
    Err(record.into())
}

fn listing(text: &str) -> RemoteBranches {
    let mut found = RemoteBranches::default();
    for line in text.lines() {
        let Some((left, name)) = line.split_once('\t') else {
            continue;
        };
        if let Some(target) = left.strip_prefix("ref: ") {
            if name == "HEAD" {
                found.default_branch = target.strip_prefix("refs/heads/").map(str::to_owned);
            }
        } else if let Some(branch) = name.strip_prefix("refs/heads/") {
            found.branches.push(branch.to_owned());
        }
    }
    found
}

pub fn clone_repository(
    request: &CloneRequest,
    credential: Option<&Credential>,
    stop: &NetworkStop,
    journal: Option<&CommandSink>,
    on_line: impl FnMut(&str),
) -> Result<PathBuf> {
    let source = request.source.trim();
    let target = PathBuf::from(request.target.trim());
    if source.is_empty() {
        return Err(GitError::InvalidState(
            "a clone needs a repository to clone".to_owned(),
        ));
    }
    if !target.is_absolute() {
        return Err(GitError::InvalidState(format!(
            "a clone goes to a full path, not {}",
            target.display()
        )));
    }
    if let Some(depth) = request.depth
        && (depth == 0 || i32::try_from(depth).is_err())
    {
        return Err(GitError::InvalidState(
            "clone depth must be between 1 and 2147483647".to_owned(),
        ));
    }
    if let Some(limit) = request
        .skip_larger_than
        .as_deref()
        .filter(|limit| !valid_size_limit(limit))
    {
        return Err(GitError::InvalidState(format!(
            "the size limit of a partial clone is a whole number and k, m or g, not {limit}"
        )));
    }
    let before = clone_destination(&target);
    let (ssh, ssh_env) = crate::host_key::user_ssh(own_ssh_command());
    let mut args = clone_args(request, source, &target.to_string_lossy());
    if let Some(ssh) = ssh {
        args.splice(0..0, ["-c".to_owned(), ssh.to_owned()]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut process = login_command(source, credential);
    process.envs(ssh_env);
    process.args(&args);

    let started = std::cell::Cell::new(false);
    let to = Streamed {
        root: &target,
        stop: Some(stop),
        journal: &|entry: GitOutput| {
            started.set(entry.stderr.is_empty() || entry.stderr.starts_with("Cloning into "));
            if let Some(sink) = journal {
                sink(entry);
            }
        },
    };
    let result = to.run(process, &args, on_line, SILENCE);
    if started.get() && matches!(result, Err(GitError::Cancelled(_))) {
        remove_leftovers(&target, before);
    }
    result.map(|()| target)
}

/// `1m`, `512k`, `2g`: digits (no leading zero) and one unit letter, as `blob:limit` takes it.
fn valid_size_limit(limit: &str) -> bool {
    let Some((unit, digits)) = limit.char_indices().last().map(|(at, c)| (c, &limit[..at])) else {
        return false;
    };
    matches!(unit, 'k' | 'm' | 'g')
        && !digits.is_empty()
        && digits.len() <= 9
        && !digits.starts_with('0')
        && digits.bytes().all(|b| b.is_ascii_digit())
}

fn clone_args(request: &CloneRequest, source: &str, target: &str) -> Vec<String> {
    let mut args: Vec<String> = vec!["clone".to_owned(), "--progress".to_owned()];
    if !request.all_branches {
        args.push("--single-branch".to_owned());
    } else if request.depth.is_some() {
        args.push("--no-single-branch".to_owned());
    }
    if let Some(depth) = request.depth {
        args.push(format!("--depth={depth}"));
        // Git's local copy optimization ignores --depth for a plain folder path.
        if Path::new(source).is_absolute() {
            args.push("--no-local".to_owned());
        }
    }
    if let Some(branch) = request
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|branch| !branch.is_empty())
    {
        args.extend(["--branch".to_owned(), branch.to_owned()]);
    }
    if let Some(limit) = request.skip_larger_than.as_deref() {
        args.push(format!("--filter=blob:limit={limit}"));
    }
    args.extend(["--".to_owned(), source.to_owned(), target.to_owned()]);
    args
}

/// So that a repository around Cogit's own folder lends no config, and no `origin`.
fn outside_any_repository() -> Command {
    let mut process = crate::runner::git_command();
    process.current_dir(std::env::temp_dir());
    process
}

fn own_ssh_command() -> bool {
    std::env::var_os("GIT_SSH_COMMAND").is_some()
        || std::env::var_os("GIT_SSH").is_some()
        || crate::runner::bare_git(&["config", "--get", "core.sshCommand"])
            .is_ok_and(|out| out.exit_code == Some(0) && !out.stdout.trim().is_empty())
}

fn remove_leftovers(target: &Path, before: CloneDestination) {
    if !matches!(before, CloneDestination::Missing | CloneDestination::Empty) {
        return;
    }
    let cleanup = || -> std::io::Result<bool> {
        if !std::fs::symlink_metadata(target)?.is_dir() {
            return Ok(false);
        }
        let mut entries = std::fs::read_dir(target)?;
        if let Some(entry) = entries.next().transpose()? {
            if entry.file_name() != ".git"
                || !entry.file_type()?.is_dir()
                || entries.next().is_some()
                || entry.path().join("index").try_exists()?
            {
                return Ok(false);
            }
            std::fs::remove_dir_all(entry.path())?;
        }
        drop(entries);
        if before == CloneDestination::Missing {
            std::fs::remove_dir(target)?;
        }
        Ok(true)
    };
    match cleanup() {
        Ok(true) => {
            tracing::info!(target = %target.display(), "removed what a cancelled clone left")
        }
        Ok(false) => {
            tracing::warn!(target = %target.display(), "kept a cancelled clone with unexpected contents")
        }
        Err(err) => {
            tracing::error!(error = ?err, target = %target.display(), context = "removing what a cancelled clone left")
        }
    }
}

/// Hosts whose repositories live at `owner/name`: a bare link to one is a repository URL.
const FORGES: &[&str] = &["github.com", "gitlab.com", "bitbucket.org", "codeberg.org"];

/// A copied link to a repository, if that is all `text` holds; not any web address.
#[must_use]
pub fn repository_url_in(text: &str) -> Option<String> {
    let url = text.trim();
    if url.is_empty()
        || url.len() > 2048
        || url.starts_with('-')
        || url.chars().any(char::is_whitespace)
    {
        return None;
    }
    let lower = url.to_ascii_lowercase();
    let recognized = match lower.split_once("://") {
        Some(("ssh" | "git" | "git+ssh" | "ssh+git" | "file", rest)) => rest.len() > 1,
        Some(("http" | "https", rest)) => web_repository(rest),
        Some(_) => false,
        None => scp_like(&lower),
    };
    recognized.then(|| url.to_owned())
}

fn web_repository(rest: &str) -> bool {
    if rest.contains(['?', '#']) {
        return false;
    }
    let Some((authority, path)) = rest.split_once('/') else {
        return false;
    };
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host.split_once(':').map_or(host, |(host, _)| host);
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let Some(last) = segments.last() else {
        return false;
    };
    last.ends_with(".git")
        || segments.contains(&"_git")
        || (FORGES.contains(&host) && segments.len() == 2)
}

/// `git@host:owner/name.git`, the form SSH remotes are copied in. A drive letter is one
/// character and has no user, so `C:\work` is never taken for a host.
fn scp_like(text: &str) -> bool {
    let Some((left, path)) = text.split_once(':') else {
        return false;
    };
    let Some((user, host)) = left.split_once('@') else {
        return false;
    };
    !user.is_empty()
        && host.len() > 1
        && !left.contains(['/', '\\'])
        && !path.is_empty()
        && !path.starts_with('\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> CloneRequest {
        CloneRequest {
            source: "https://example.com/team/app.git".to_owned(),
            target: "D:/src/app".to_owned(),
            submodules: true,
            all_branches: true,
            branch: None,
            depth: None,
            skip_larger_than: None,
        }
    }

    fn args_of(request: &CloneRequest) -> Vec<String> {
        clone_args(request, &request.source, &request.target)
    }

    #[test]
    fn a_clone_leaves_the_submodules_for_later() {
        assert_eq!(
            args_of(&request()),
            [
                "clone",
                "--progress",
                "--",
                "https://example.com/team/app.git",
                "D:/src/app"
            ]
        );
    }

    #[test]
    fn one_branch_and_a_size_limit_reach_git_as_its_own_options() {
        let args = args_of(&CloneRequest {
            all_branches: false,
            branch: Some("release".to_owned()),
            skip_larger_than: Some("5m".to_owned()),
            ..request()
        });
        for wanted in ["--single-branch", "--filter=blob:limit=5m"] {
            assert!(args.iter().any(|arg| arg == wanted), "{wanted}: {args:?}");
        }
        let branch = args.iter().position(|arg| arg == "--branch").unwrap();
        assert_eq!(args[branch + 1], "release");
    }

    #[test]
    fn only_git_size_spellings_are_a_size_limit() {
        for good in ["1m", "512k", "2g", "100m"] {
            assert!(valid_size_limit(good), "{good}");
        }
        for bad in [
            "", "m", "0m", "01m", "1", "1.5m", "1mb", "-1m", "1m --x", "1M ",
        ] {
            assert!(!valid_size_limit(bad), "{bad}");
        }
    }

    #[test]
    fn a_login_reaches_git_through_the_environment_only() {
        let login = Credential {
            username: Some("ann".to_owned()),
            secret: "s3cret".to_owned(),
            key: None,
        };
        let process = login_command("https://example.com/team/app.git", Some(&login));
        let envs: Vec<(String, Option<String>)> = process
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        let get = |key: &str| {
            envs.iter()
                .find(|(k, _)| k == key)
                .and_then(|(_, v)| v.clone())
        };
        assert_eq!(get("GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
        assert_eq!(get("GIT_ASKPASS").as_deref(), Some(""));
        assert!(
            envs.iter()
                .any(|(k, v)| k == "GCM_INTERACTIVE" && v.is_none())
        );
        assert_eq!(
            get("GIT_CONFIG_KEY_1").as_deref(),
            Some("credential.https://example.com.helper")
        );
        assert_eq!(get("COGIT_CREDENTIAL_0_SECRET").as_deref(), Some("s3cret"));
        assert!(!format!("{login:?}").contains("s3cret"));
        assert!(
            process
                .get_args()
                .all(|arg| !arg.to_string_lossy().contains("s3cret"))
        );
    }

    #[test]
    fn the_listing_names_the_default_branch_and_every_head() {
        let found = listing(
            "ref: refs/heads/main\tHEAD\n\
             1111111111111111111111111111111111111111\tHEAD\n\
             1111111111111111111111111111111111111111\trefs/heads/feature/x\n\
             1111111111111111111111111111111111111111\trefs/heads/main\n\
             ref: refs/remotes/origin/main\trefs/remotes/origin/HEAD\n",
        );
        assert_eq!(found.default_branch.as_deref(), Some("main"));
        assert_eq!(found.branches, ["feature/x", "main"]);
    }
}
