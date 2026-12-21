//! Running a hook alone, with no commit behind it, and the user's own check command:
//! both through the shell Git for Windows ships (T10.3, T11.3).

use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

const SAMPLE_MESSAGE: &str = "feat: a sample message from a Cogit dry run\n";

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HookRun {
    pub name: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u32,
    /// Over the budget in doc/modules/M10-hooks.md, where a hook starts costing the commit.
    pub slow: bool,
}

#[test]
fn hook_warning_keeps_large_streams() {
    let f = test_fixtures::linear(1).unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let repo = RepoHandle::open(f.path())
        .unwrap()
        .with_journal(std::sync::Arc::new(move |r| send.send(r).unwrap()));
    let data = format!(
        "{}\u{20ac}middle{}",
        "a".repeat(1048511),
        "b".repeat(1200000)
    );
    std::fs::write(f.path().join("large"), &data).unwrap();
    repo.write_hook("pre-commit", "#!/bin/sh\ncat large\ncat large >&2\n")
        .unwrap();
    #[cfg(windows)]
    git_bash().unwrap();
    crate::children::FAIL_PIPE.set(Some(true));
    let run = repo.run_hook("pre-commit").unwrap();
    assert_eq!(run.exit_code, Some(0));
    let record = receive.try_recv().unwrap();
    assert_eq!(record.severity, crate::Severity::Warning);
    assert!(record.stdout == data);
    assert!(record.stderr.starts_with(&data));
    assert!(record.stderr.ends_with("Incomplete stderr: broken pipe"));
}

const SLOW_MS: u32 = 5_000;

struct Capture {
    file: tempfile::SpooledTempFile,
    error: Option<std::io::Error>,
}

impl Capture {
    fn new() -> Self {
        Self {
            file: tempfile::spooled_tempfile(crate::output_text::MAX_BYTES),
            error: None,
        }
    }

    fn push(&mut self, chunk: &[u8]) {
        use std::io::Write;
        if self.error.is_none() {
            self.error = self.file.write_all(chunk).err();
        }
    }

    fn finish(mut self, stream: &str, errors: &mut String) -> String {
        use std::io::{Read, Seek};
        let mut bytes = Vec::new();
        if let Some(err) = self.error {
            errors.push_str(&format!("\nIncomplete {stream}: {err}"));
        }
        if let Err(err) = self
            .file
            .rewind()
            .and_then(|()| self.file.read_to_end(&mut bytes))
        {
            errors.push_str(&format!("\nIncomplete {stream}: {err}"));
        }
        crate::output_text::decode(&bytes)
    }
}

pub(crate) struct Finished {
    pub(crate) errors: String,
    /// `None` when the user stopped it: a verdict of "interrupted", not of failure.
    pub(crate) exit_code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

pub(crate) fn run_stoppable(
    command: &mut std::process::Command,
    stop: Option<&crate::NetworkStop>,
) -> std::io::Result<Finished> {
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = crate::children::spawn(command)?;
    if let Some(stop) = stop {
        stop.hold(child.target.clone());
    }
    let (mut stdout, mut stderr) = (Capture::new(), Capture::new());
    let mut status = crate::children::collect(child, |is_stderr, chunk| {
        if is_stderr { &mut stderr } else { &mut stdout }.push(chunk);
    })?;
    let stdout = stdout.finish("stdout", &mut status.errors);
    let stderr = stderr.finish("stderr", &mut status.errors);
    Ok(Finished {
        exit_code: if status.errors.is_empty() && stop.is_some_and(crate::NetworkStop::is_stopped) {
            None
        } else {
            status.status.code()
        },
        stdout,
        stderr,
        errors: status.errors,
    })
}

impl RepoHandle {
    /// Runs `command` until it ends or this handle's `stop` is asked to end it.
    fn run_stoppable(&self, command: &mut std::process::Command) -> std::io::Result<Finished> {
        run_stoppable(command, self.stop.as_ref())
    }
}

impl RepoHandle {
    /// Runs the hook and nothing else: no commit, no checkout, no index change.
    pub fn run_hook(&self, name: &str) -> Result<HookRun> {
        let path = self.hook_path(name, true)?;
        if !path.is_file() {
            return Err(GitError::InvalidState(format!(
                "{name} is not enabled in the active hooks directory"
            )));
        }

        // One file per run: two dry runs at once must not delete each other's message.
        static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let scratch = self
            .git_dir()
            .join(format!("COGIT_HOOK_MSG-{}-{run}", std::process::id()));
        let args = sample_args(name, &scratch)?;

        let started = std::time::Instant::now();
        let output = hook_command(&path, self.root(), &args).and_then(|mut command| {
            self.run_stoppable(&mut command)
                .map(|result| (command, result))
        });
        let duration_ms = crate::runner::elapsed_ms(started);
        let _ = std::fs::remove_file(&scratch);
        let (command, output) = output?;
        if !output.errors.is_empty() {
            let words: Vec<_> = std::iter::once(command.get_program())
                .chain(command.get_args())
                .map(|word| word.to_string_lossy())
                .collect();
            let words: Vec<_> = words.iter().map(AsRef::as_ref).collect();
            let record = crate::GitOutput::record_with_errors(
                self.root(),
                crate::runner::redact_words(&words),
                output.exit_code,
                &output.stdout,
                &output.stderr,
                duration_ms,
                (&output.errors, crate::runner::OutputUse::Status),
            );
            self.journal_entry(record.clone());
            if record.exit_code != Some(0) {
                return Err(record.into());
            }
        }

        let run = HookRun {
            name: name.to_owned(),
            exit_code: output.exit_code,
            stdout: crate::output_text::shown(&output.stdout),
            stderr: crate::output_text::shown(&output.stderr) + &output.errors,
            duration_ms,
            slow: duration_ms > SLOW_MS,
        };
        tracing::info!(hook = name, exit = ?run.exit_code, duration_ms, "hook dry run");
        Ok(run)
    }
}

fn sample_args(name: &str, scratch: &Path) -> Result<Vec<String>> {
    let message_file = || -> Result<Vec<String>> {
        std::fs::write(scratch, SAMPLE_MESSAGE)?;
        Ok(vec![scratch.to_string_lossy().into_owned()])
    };

    Ok(match name {
        "commit-msg" | "applypatch-msg" | "p4-changelist" | "p4-prepare-changelist" => {
            message_file()?
        }
        "reference-transaction" => vec!["prepared".to_owned()],
        "prepare-commit-msg" => {
            let mut args = message_file()?;
            args.push("message".to_owned());
            args
        }
        "pre-push" => vec!["origin".to_owned(), "origin".to_owned()],
        "post-checkout" => vec!["HEAD".to_owned(), "HEAD".to_owned(), "1".to_owned()],
        "post-merge" => vec!["0".to_owned()],
        _ => Vec::new(),
    })
}

/// Git for Windows ships bash, and a hook's `#!` line only means something to its exec.
/// Executed rather than handed to bash as a script, which would ignore that line.
#[cfg(windows)]
fn hook_command(
    path: &Path,
    root: &Path,
    args: &[String],
) -> std::io::Result<std::process::Command> {
    let mut command = bash(root)?;
    command.args(["-c", r#""$0" "$@""#]);
    command.arg(path);
    command.args(args);
    Ok(command)
}

/// Git's bash, in the repository, with no console window and no password prompt.
#[cfg(windows)]
fn bash(root: &Path) -> std::io::Result<std::process::Command> {
    use std::os::windows::process::CommandExt as _;
    let mut command = std::process::Command::new(git_bash()?);
    command.creation_flags(crate::runner::CREATE_NO_WINDOW);
    command.current_dir(root);
    command.env("GIT_TERMINAL_PROMPT", "0");
    crate::runner::clear_inherited_git_vars(&mut command);
    Ok(command)
}

/// The bash beside the git that runs everything else. Not `bash` by name: Windows looks in
/// System32 before PATH, and Git for Windows puts only `Git\cmd` on PATH, so the name finds
/// WSL's bash (System32 or WindowsApps) or nothing.
#[cfg(windows)]
fn git_bash() -> std::io::Result<std::path::PathBuf> {
    static FOUND: crate::runner::PerGit<std::path::PathBuf> = crate::runner::PerGit::new();
    FOUND.get(|| {
        let exec_path = crate::runner::bare_git(&["--exec-path"])
            .map_err(|err| std::io::Error::other(err.to_string()))?
            .stdout;
        bash_near(Path::new(exec_path.trim())).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("no bash.exe of Git for Windows above {}", exec_path.trim()),
            )
        })
    })
}

/// `<Git>/mingw64/libexec/git-core` (or `mingw32`, `clangarm64`) → `<Git>/bin/bash.exe`.
#[cfg(windows)]
fn bash_near(exec_path: &Path) -> Option<std::path::PathBuf> {
    exec_path
        .ancestors()
        .skip(1)
        .take(4)
        .flat_map(|dir| {
            [
                dir.join("bin").join("bash.exe"),
                dir.join("usr").join("bin").join("bash.exe"),
            ]
        })
        .find(|candidate| candidate.is_file())
}

#[cfg(not(windows))]
fn hook_command(
    path: &Path,
    root: &Path,
    args: &[String],
) -> std::io::Result<std::process::Command> {
    let mut command = std::process::Command::new(path);
    command.args(args);
    command.current_dir(root);
    command.env("GIT_TERMINAL_PROMPT", "0");
    crate::runner::clear_inherited_git_vars(&mut command);
    Ok(command)
}
