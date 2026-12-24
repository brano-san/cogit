use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Arc;

pub type CommandSink = Arc<dyn Fn(GitOutput) + Send + Sync>;

/// Per process, not per repository: the window is opened by id and does not care which
/// repository the run came from. Wrapping after four billion commands is not a scenario.
static NEXT_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

#[must_use]
pub fn next_output_id() -> u32 {
    NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Cleared, not overridden — `GIT_DIR` and friends override `current_dir`, and unset must
/// stay unset (doc/12-risks.md, R-22).
const INHERITED_GIT_VARS: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_INDEX_VERSION",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
    "GIT_NAMESPACE",
    "GIT_CEILING_DIRECTORIES",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
];

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GitOutput {
    /// Numbered so a window, a toast and a history row can all name the same run.
    pub id: u32,
    /// The repository root the command ran in. A record outlives the handle that made it.
    pub repo: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u32,
    /// What to call this in a title. Read off `command`, so the two cannot disagree.
    pub operation: String,
    pub severity: crate::outcome::Severity,
    /// One line over the output, never instead of it.
    pub summary: String,
    /// Unix epoch milliseconds. Not `DateTime`: the tree has no date crate, and the
    /// frontend formats every other timestamp from a number already.
    #[specta(type = specta_typescript::Number)]
    pub started_at_ms: u64,
    /// The command exited with 1 and left unmerged paths in the index: a stash, merge,
    /// rebase, cherry-pick, revert, pull or am that went as far as it could and handed the
    /// rest to the user. Set when the record is journaled, from the index.
    pub stopped_on_conflicts: bool,
    /// A failure that is an ordinary state, told as a warning; `summary` then explains it.
    /// Set when the record is journaled, from the repository's state as well as the output.
    pub expected: Option<crate::Expected>,
    /// A refusal the app turned into its own question (`branch -d` of an unmerged branch):
    /// journaled as git said it, but no error notice.
    pub answered: bool,
    /// How the credential step of a failed run ended, if git said (F-082).
    pub credential_trouble: Option<crate::CredentialTrouble>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutputUse {
    Status,
    Data,
}

impl GitOutput {
    #[must_use]
    pub fn record(
        repo: &Path,
        command: String,
        exit_code: Option<i32>,
        stdout: &str,
        stderr: &str,
        duration_ms: u32,
    ) -> Self {
        Self::record_with_errors(
            repo,
            command,
            exit_code,
            stdout,
            stderr,
            duration_ms,
            ("", OutputUse::Status),
        )
    }

    pub(crate) fn record_with_errors(
        repo: &Path,
        command: String,
        exit_code: Option<i32>,
        stdout: &str,
        stderr: &str,
        duration_ms: u32,
        (errors, usage): (&str, OutputUse),
    ) -> Self {
        let full_stdout = crate::output_text::capture(stdout);
        let mut full_stderr = crate::output_text::capture(stderr);
        full_stderr.push_str(&crate::output_text::redact_secrets(errors));
        let (short_out, short_err) =
            if exit_code == Some(0) && errors.is_empty() && usage == OutputUse::Status {
                (
                    crate::output_text::shortened(&full_stdout),
                    crate::output_text::shortened(&full_stderr),
                )
            } else {
                (None, None)
            };
        let stdout = short_out.as_deref().unwrap_or(&full_stdout);
        let stderr = short_err.as_deref().unwrap_or(&full_stderr);
        let (severity, summary) = if errors.is_empty() {
            let display = |s: &str| {
                s.contains(['\r', '\x1b'])
                    .then(|| crate::output_text::normalise(s))
            };
            let (shown_out, shown_err) = (display(stdout), display(stderr));
            let stderr = shown_err.as_deref().unwrap_or(stderr);
            (
                crate::outcome::severity_of(exit_code, stderr),
                crate::outcome::summarise(stderr, shown_out.as_deref().unwrap_or(stdout)),
            )
        } else {
            (
                if exit_code == Some(0) && usage == OutputUse::Status {
                    crate::Severity::Warning
                } else {
                    crate::Severity::Failure
                },
                crate::output_text::normalise(errors.trim()),
            )
        };
        let trimmed = stdout.len() != full_stdout.len() || stderr.len() != full_stderr.len();
        log_finish(
            &command,
            exit_code,
            duration_ms,
            &summary,
            (&full_stdout, &full_stderr),
            trimmed,
            severity,
        );
        Self {
            id: next_output_id(),
            repo: repo.display().to_string(),
            operation: crate::outcome::operation_label(&command),
            severity,
            summary,
            started_at_ms: started_at_ms(),
            command,
            exit_code,
            duration_ms,
            stopped_on_conflicts: false,
            expected: None,
            answered: false,
            credential_trouble: if exit_code == Some(0) {
                None
            } else {
                crate::credential_trouble(&format!(
                    "{full_stderr}
{full_stdout}"
                ))
            },
            stdout: short_out.unwrap_or(full_stdout),
            stderr: short_err.unwrap_or(full_stderr),
        }
    }

    /// `record` of a process that ran to its end.
    pub(crate) fn from_process(
        repo: &Path,
        command: String,
        output: &Output,
        started: std::time::Instant,
    ) -> Self {
        Self::record(
            repo,
            command,
            output.status.code(),
            &crate::output_text::decoded(&output.stdout),
            &crate::output_text::decoded(&output.stderr),
            elapsed_ms(started),
        )
    }
}

/// The log file keeps what the window cannot show, and it is written here rather than at
/// the call sites, so that no path can capture output and lose it. At `info`, the level
/// Preferences sets, a failure and output the window trims carry both streams whole.
fn log_finish(
    command: &str,
    exit_code: Option<i32>,
    duration_ms: u32,
    summary: &str,
    (stdout, stderr): (&str, &str),
    trimmed: bool,
    severity: crate::Severity,
) {
    if severity == crate::Severity::Failure {
        tracing::error!(%command, ?exit_code, duration_ms, %summary, %stdout, %stderr, "git failed");
    } else if severity == crate::Severity::Warning {
        tracing::warn!(%command, ?exit_code, duration_ms, %summary, %stdout, %stderr, "git finished with a warning");
    } else if trimmed {
        tracing::warn!(%command, ?exit_code, duration_ms, %stdout, %stderr, "git finished; the window shows only part of this");
    } else {
        tracing::info!(%command, ?exit_code, duration_ms, "git finished");
        tracing::debug!(%command, %stdout, %stderr, "git output");
    }
}

/// A file name the user picked is not a pattern: to git `[1]` is a character class, so
/// `test[1].txt` also meant `test1.txt`.
const LITERAL: &[(&str, &str)] = &[("GIT_LITERAL_PATHSPECS", "1")];

impl RepoHandle {
    pub fn run_git(&self, args: &[&str]) -> Result<GitOutput> {
        self.spawn(args, OutputUse::Data)
    }

    pub fn write_git(&self, args: &[&str]) -> Result<()> {
        self.spawn(args, OutputUse::Status).map(drop)
    }

    /// `GIT_OPTIONAL_LOCKS=0` keeps a background read off `index.lock`.
    pub fn run_git_reading(&self, args: &[&str]) -> Result<GitOutput> {
        self.spawn_with(args, OutputUse::Data, &[("GIT_OPTIONAL_LOCKS", "0")])
    }

    /// `run_git` for a command whose paths are ones the user picked (see `LITERAL`).
    pub(crate) fn write_git_literal(&self, args: &[&str]) -> Result<()> {
        self.spawn_with(args, OutputUse::Status, LITERAL).map(drop)
    }

    /// Standard output as bytes, for paths the user picked: a patch of a Latin-1 file must
    /// survive the round trip.
    pub(crate) fn run_git_bytes_literal(&self, args: &[&str]) -> Result<Vec<u8>> {
        self.read_bytes_with(args, LITERAL)
    }

    pub(crate) fn run_git_data_literal(&self, args: &[&str]) -> Result<GitOutput> {
        self.spawn_with(args, OutputUse::Data, LITERAL)
    }

    pub(crate) fn write_git_fed(&self, args: &[&str], input: &[u8]) -> Result<()> {
        self.spawn_fed(args, OutputUse::Status, &[], Some(input))
            .map(drop)
    }

    pub(crate) fn write_git_stoppable(&self, args: &[&str], input: Option<&[u8]>) -> Result<()> {
        let command = redact_command(args);
        let started = std::time::Instant::now();
        tracing::info!(command = %command, "running git");
        let mut process = self.git_process(false);
        process.args(args);
        let stop = self.stop.as_ref();
        let mut result = process_record(
            self.root(),
            self.journal(),
            &command,
            started,
            OutputUse::Status,
            crate::children::output_stoppable(&mut process, input, stop),
        )?;
        let stopped =
            result.exit_code != Some(0) && stop.is_some_and(crate::NetworkStop::is_stopped);
        if stopped {
            result.summary = "Canceled by the user".to_owned();
            result.severity = crate::Severity::Warning;
        }
        self.journal_entry_over(|| result.clone(), false);
        if result.exit_code == Some(0) {
            Ok(())
        } else if stopped {
            Err(GitError::Cancelled(command))
        } else {
            Err(result.into())
        }
    }

    pub(crate) fn base_git(&self, args: &[&str]) -> Command {
        let mut command = self.git_process(false);
        command.args(args);
        command
    }

    pub(crate) fn read_git(&self, args: &[&str]) -> Result<String> {
        self.read_git_with(args, &[])
    }

    /// `read_git` for paths the user picked.
    pub(crate) fn read_git_literal(&self, args: &[&str]) -> Result<String> {
        self.read_git_with(args, LITERAL)
    }

    pub(crate) fn read_git_with(&self, args: &[&str], env: &[(&str, &str)]) -> Result<String> {
        let stdout = self.read_bytes_with(args, env)?;
        Ok(String::from_utf8_lossy_owned(stdout))
    }

    pub(crate) fn read_paths(&self, args: &[&str]) -> Result<String> {
        String::from_utf8(self.read_bytes_with(args, &[])?)
            .map_err(|_| crate::worktree::unsupported_path())
    }

    pub(crate) fn read_literal_paths(&self, args: &[&str]) -> Result<String> {
        String::from_utf8(self.run_git_bytes_literal(args)?)
            .map_err(|_| crate::worktree::unsupported_path())
    }

    pub(crate) fn read_blame_output(&self, args: &[&str]) -> Result<String> {
        let bytes = self.read_bytes_with(args, &[])?;
        match String::from_utf8(bytes) {
            Ok(text) => Ok(text),
            Err(error) => {
                for line in error.as_bytes().split(|byte| *byte == b'\n') {
                    if [b"previous ".as_slice(), b"filename "]
                        .iter()
                        .any(|prefix| line.starts_with(prefix))
                        && std::str::from_utf8(line).is_err()
                    {
                        return Err(crate::worktree::unsupported_path());
                    }
                }
                Ok(String::from_utf8_lossy_owned(error.into_bytes()))
            }
        }
    }

    pub(crate) fn read_bytes_with(&self, args: &[&str], env: &[(&str, &str)]) -> Result<Vec<u8>> {
        self.read_bytes_fed(args, env, None)
    }

    /// `read_git` with `input` on stdin.
    pub(crate) fn read_git_fed(&self, args: &[&str], input: &[u8]) -> Result<String> {
        let stdout = self.read_bytes_fed(args, &[], Some(input))?;
        Ok(String::from_utf8_lossy_owned(stdout))
    }

    pub(crate) fn read_bytes_fed(
        &self,
        args: &[&str],
        env: &[(&str, &str)],
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>> {
        let command = redact_command(args);
        let started = std::time::Instant::now();
        let mut process = self.git_process(true);
        for (key, value) in env {
            process.env(key, value);
        }
        if args.first() == Some(&"config") && input.is_none() {
            let output = private_output(&mut process, args)?;
            return if output.status.success() {
                Ok(output.stdout)
            } else {
                Err(private_error(self.root(), args, &output, None))
            };
        }
        process.args(args);
        let output = self.raw_output(&mut process, args, input, started)?;
        let duration_ms = elapsed_ms(started);
        tracing::debug!(%command, bytes = output.stdout.len(), duration_ms, "git read");

        if output.status.success() {
            return Ok(output.stdout);
        }
        Err(self.failed(command, &output, started))
    }

    pub(crate) fn raw_output(
        &self,
        command: &mut Command,
        args: &[&str],
        input: Option<&[u8]>,
        started: std::time::Instant,
    ) -> Result<Output> {
        crate::children::output_stoppable(command, input, None)
            .map_err(|err| self.process_error(&redact_command(args), started, err))
    }

    /// The error names the record, so the journal must have it.
    fn process_error(
        &self,
        command: &str,
        started: std::time::Instant,
        err: std::io::Error,
    ) -> GitError {
        process_error(self.root(), self.journal(), command, started, err)
    }
    pub(crate) fn failed(
        &self,
        command: String,
        output: &Output,
        started: std::time::Instant,
    ) -> GitError {
        let result = GitOutput::from_process(self.root(), command, output, started);
        self.journal_entry_over(|| result.clone(), false);
        result.into()
    }

    pub(crate) fn journal_entry(&self, entry: GitOutput) {
        self.journal_entry_over(|| entry, false);
    }

    /// `conflicted_before`: the index held unmerged entries before the command ran, so
    /// they are not its stop. `stash apply` refuses over them with the same exit 1.
    fn journal_entry_over(&self, entry: impl FnOnce() -> GitOutput, conflicted_before: bool) {
        if let Some(sink) = self.journal() {
            let mut entry = entry();
            entry.stopped_on_conflicts = !conflicted_before && self.stopped_on_conflicts(&entry);
            if let Some((expected, summary)) = self.expected_failure(&entry) {
                entry.expected = Some(expected);
                entry.summary = summary;
            }
            sink(entry);
        }
    }

    /// For the handful of commands that need a variable `base_command` deliberately pins.
    /// `run_git` for a command whose refusal `asked` recognises as a question the caller
    /// puts to the user instead of an error.
    pub(crate) fn write_git_asking(
        &self,
        args: &[&str],
        asked: &dyn Fn(&str) -> bool,
    ) -> Result<()> {
        self.spawn_inner(
            redact_command(args),
            args,
            OutputUse::Status,
            &[],
            None,
            Some(asked),
        )
        .map(drop)
    }

    pub(crate) fn run_git_data_fed_with_env(
        &self,
        args: &[&str],
        env: &[(&str, &str)],
        input: &[u8],
    ) -> Result<GitOutput> {
        self.spawn_fed(args, OutputUse::Data, env, Some(input))
    }

    pub(crate) fn write_git_with_env(&self, args: &[&str], env: &[(&str, &str)]) -> Result<()> {
        self.spawn_with(args, OutputUse::Status, env).map(drop)
    }

    /// `args`, `--` and the paths. A list too long for a Windows command line goes through
    /// stdin instead, still as one command (R-191).
    ///
    /// The paths are file names the user picked, not patterns (see `LITERAL`).
    pub(crate) fn write_git_paths(&self, args: &[&str], paths: &[String]) -> Result<()> {
        let mut all = args.to_vec();
        if fits_command_line(paths) {
            all.push("--");
            all.extend(paths.iter().map(String::as_str));
            return self
                .spawn_fed(&all, OutputUse::Status, LITERAL, None)
                .map(drop);
        }
        all.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        self.spawn_fed(
            &all,
            OutputUse::Status,
            LITERAL,
            Some(paths.join("\0").as_bytes()),
        )
        .map(drop)
    }

    /// `args` against a scratch index rather than the repository's own. The journal line
    /// names it: a `git read-tree HEAD` copied from Output would wipe the user's staging.
    pub(crate) fn write_git_indexed(
        &self,
        index: &Path,
        args: &[&str],
        input: Option<&[u8]>,
    ) -> Result<()> {
        self.indexed(index, args, input, OutputUse::Status)
            .map(drop)
    }

    pub(crate) fn read_indexed(&self, index: &Path, args: &[&str]) -> Result<GitOutput> {
        self.indexed(index, args, None, OutputUse::Data)
    }

    fn indexed(
        &self,
        index: &Path,
        args: &[&str],
        input: Option<&[u8]>,
        usage: OutputUse,
    ) -> Result<GitOutput> {
        let index = native_operand(index)?;
        let command = format!(
            "GIT_INDEX_FILE={} {}",
            shell_word(index),
            redact_command(args)
        );
        let env = [("GIT_INDEX_FILE", index), LITERAL[0]];
        self.spawn_as(command, args, usage, &env, input)
    }

    fn spawn(&self, args: &[&str], usage: OutputUse) -> Result<GitOutput> {
        self.spawn_with(args, usage, &[])
    }

    fn spawn_with(
        &self,
        args: &[&str],
        usage: OutputUse,
        env: &[(&str, &str)],
    ) -> Result<GitOutput> {
        self.spawn_fed(args, usage, env, None)
    }

    fn spawn_fed(
        &self,
        args: &[&str],
        usage: OutputUse,
        env: &[(&str, &str)],
        input: Option<&[u8]>,
    ) -> Result<GitOutput> {
        self.spawn_as(redact_command(args), args, usage, env, input)
    }

    fn spawn_as(
        &self,
        command: String,
        args: &[&str],
        usage: OutputUse,
        env: &[(&str, &str)],
        input: Option<&[u8]>,
    ) -> Result<GitOutput> {
        self.spawn_inner(command, args, usage, env, input, None)
    }

    fn spawn_inner(
        &self,
        command: String,
        args: &[&str],
        usage: OutputUse,
        env: &[(&str, &str)],
        input: Option<&[u8]>,
        asked: Option<&dyn Fn(&str) -> bool>,
    ) -> Result<GitOutput> {
        let started = std::time::Instant::now();

        tracing::info!(command = %command, "running git");
        let conflicted_before =
            crate::outcome::may_stop_on_conflicts(&command) && self.has_unmerged_paths();
        let mut process = self.git_process(false);
        for (key, value) in env {
            process.env(key, value);
        }
        process.args(args);
        let output = match input {
            Some(bytes) => crate::children::output_fed(&mut process, bytes),
            None => crate::children::output(&mut process),
        };
        let mut result = process_record(
            self.root(),
            self.journal(),
            &command,
            started,
            usage,
            output,
        )?;
        result.answered =
            result.exit_code != Some(0) && asked.is_some_and(|asked| asked(&result.stderr));
        self.journal_entry_over(|| result.clone(), conflicted_before);
        if result.exit_code == Some(0) {
            return Ok(result);
        }
        Err(result.into())
    }
}

/// Windows caps a command line at 32 767 UTF-16 units; bytes overcount them, and the rest
/// is left for the executable and the options.
const PATHS_BUDGET: usize = 24_000;

pub(crate) fn fits_command_line(paths: &[String]) -> bool {
    paths.iter().map(|path| path.len() + 3).sum::<usize>() <= PATHS_BUDGET
}

/// For the few commands without `--pathspec-from-file`, such as `clean`.
pub(crate) fn command_line_batches(paths: &[String]) -> Vec<&[String]> {
    let mut batches = Vec::new();
    let (mut start, mut length) = (0, 0);
    for (index, path) in paths.iter().enumerate() {
        if index > start && length + path.len() + 3 > PATHS_BUDGET {
            batches.push(&paths[start..index]);
            (start, length) = (index, 0);
        }
        length += path.len() + 3;
    }
    if start < paths.len() {
        batches.push(&paths[start..]);
    }
    batches
}

/// Wall-clock start, for the history list. A clock that jumps backwards only misorders
/// a list; it must never stop a command from running, so a failure reads as zero.
fn started_at_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Milliseconds since `started`, saturating: the journal and the profiler store a `u32`.
pub(crate) fn elapsed_ms(started: std::time::Instant) -> u32 {
    u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX)
}

/// Without it every `git` call flashes a console window and pays for it (R-24).
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Preferences ▸ Git executable; until it is set, the `git` on PATH.
static GIT_PROGRAM: std::sync::RwLock<Option<std::path::PathBuf>> = std::sync::RwLock::new(None);

/// The git every command started from now on runs: at startup, and again when the user
/// points to one while Cogit is open (R-700). A command already running keeps its own.
pub fn use_git_program(program: std::path::PathBuf) {
    match GIT_PROGRAM.write() {
        Ok(mut held) => *held = Some(program),
        Err(poisoned) => *poisoned.into_inner() = Some(program),
    }
}

pub fn git_program() -> std::path::PathBuf {
    let held = GIT_PROGRAM.read().map_or_else(
        |poisoned| poisoned.into_inner().clone(),
        |held| held.clone(),
    );
    held.unwrap_or_else(crate::git_candidates::default_program)
}

/// Something learned from the git in use (its release, its bash), learned again once
/// another git is chosen: a `OnceLock` would keep the answer of the first one for good.
/// Only a success is kept; a failure is asked again next time, as before.
pub(crate) struct PerGit<T>(std::sync::Mutex<Option<(std::path::PathBuf, T)>>);

impl<T: Clone> PerGit<T> {
    pub(crate) const fn new() -> Self {
        Self(std::sync::Mutex::new(None))
    }

    pub(crate) fn get<E>(
        &self,
        learn: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.get_for(git_program(), learn)
    }

    fn get_for<E>(
        &self,
        program: std::path::PathBuf,
        learn: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        let mut held = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((known, value)) = held.as_ref()
            && *known == program
        {
            return Ok(value.clone());
        }
        let value = learn()?;
        *held = Some((program, value.clone()));
        Ok(value)
    }

    /// What `program` was found to be some other way: a probe that ran it already.
    pub(crate) fn remember(&self, program: std::path::PathBuf, value: T) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((program, value));
    }
}

/// `git --version` of the git in use: asked once per git, not on every About and start.
pub(crate) static GIT_VERSION: PerGit<String> = PerGit::new();

pub(crate) fn process_record(
    root: &Path,
    journal: Option<&CommandSink>,
    command: &str,
    started: std::time::Instant,
    usage: OutputUse,
    output: std::io::Result<Output>,
) -> Result<GitOutput> {
    match output {
        Ok(out) => Ok(GitOutput::from_process(
            root,
            command.to_owned(),
            &out,
            started,
        )),
        Err(err) => {
            let record = incomplete_record(root, command, started, err, usage)?;
            if record.severity == crate::Severity::Warning {
                return Ok(record);
            }
            if let Some(sink) = journal {
                sink(record.clone());
            }
            Err(record.into())
        }
    }
}

pub(crate) fn process_error(
    root: &Path,
    journal: Option<&CommandSink>,
    command: &str,
    started: std::time::Instant,
    err: std::io::Error,
) -> GitError {
    let record = match incomplete_record(root, command, started, err, OutputUse::Data) {
        Ok(record) => record,
        Err(err) => return err,
    };
    if let Some(sink) = journal {
        sink(record.clone());
    }
    record.into()
}

fn incomplete_record(
    root: &Path,
    command: &str,
    started: std::time::Instant,
    err: std::io::Error,
    usage: OutputUse,
) -> Result<GitOutput> {
    let Some(partial) = err
        .get_ref()
        .and_then(|e| e.downcast_ref::<crate::children::Incomplete>())
    else {
        return Err(not_started(err));
    };
    let record = GitOutput::record_with_errors(
        root,
        command.to_owned(),
        partial.output.status.code(),
        &crate::output_text::decode(&partial.output.stdout),
        &crate::output_text::decode(&partial.output.stderr),
        elapsed_ms(started),
        (&partial.message, usage),
    );
    Ok(record)
}

/// A git that does not start says which one: set in Preferences, it may not exist. One
/// that is not there at all is its own error, so the window can offer to find one.
pub(crate) fn not_started(err: std::io::Error) -> GitError {
    let said = format!("cannot run {}: {err}", git_program().display());
    if err.kind() == std::io::ErrorKind::NotFound {
        GitError::GitNotFound(said)
    } else {
        GitError::Io(said)
    }
}

/// What every `git` Cogit starts has, inside a repository or not.
pub(crate) fn git_command() -> Command {
    command_for(&git_program())
}

pub(crate) fn command_for(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.env("GIT_TERMINAL_PROMPT", "0");
    command.env("LC_ALL", "C");
    clear_inherited_git_vars(&mut command);
    command.env("GIT_DEFAULT_HASH", "sha1");
    command.env("GIT_DEFAULT_REF_FORMAT", "files");
    command
}

/// Also for what is not git but runs git: a hook, a check command (R-22).
pub(crate) fn clear_inherited_git_vars(command: &mut Command) {
    for variable in INHERITED_GIT_VARS {
        command.env_remove(variable);
    }
    // A portable build redirects the config folders for itself; git, ssh and the hooks
    // read the user's own.
    portable::restore_child_env(command);
}

impl RepoHandle {
    pub(crate) fn git_process(&self, reading: bool) -> Command {
        let mut command = base_command(self.root(), reading);
        if self.repo.workdir().is_none() {
            command.env("GIT_DIR", self.repo.git_dir());
        }
        command
    }
}

fn base_command(root: &Path, reading: bool) -> Command {
    let mut command = git_command();
    command.current_dir(root);
    // `--continue` opens an editor, and with no terminal it hangs forever (R-26).
    command.env("GIT_EDITOR", "true");
    command.env("GIT_SEQUENCE_EDITOR", "true");
    if reading {
        command.env("GIT_OPTIONAL_LOCKS", "0");
    } else {
        // git only records this setting: it takes the text as it comes, and ours is UTF-8.
        command.args(["-c", "i18n.commitEncoding=UTF-8"]);
    }
    command
}

const HIDDEN: &str = "<redacted>";

/// This string reaches the journal, the log file and the error dialog (INV-05). An argument
/// with whitespace or a quote is written in single quotes as sh reads them, so the line
/// can be pasted into a terminal and `outcome` can tell where each argument ends.
pub fn redact_command(args: &[&str]) -> String {
    format!("git {}", redact_words(args))
}

/// `redact_command` without the `git` in front: the line of any program, such as a user
/// command (F-954), whose words may carry a URL with a password.
pub fn redact_words(args: &[&str]) -> String {
    let parts: Vec<String> = redacted_args(args)
        .map(|shown| shell_word(&shown))
        .collect();
    parts.join(" ")
}

fn config_position(args: &[&str]) -> Option<usize> {
    let mut words = args.iter().copied().enumerate();
    while let Some((at, word)) = words.next() {
        match word {
            "config" => return Some(at),
            "-c" | "-C" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env" => {
                words.next();
            }
            "--" => break,
            _ if word.starts_with('-') => {}
            _ if at == 0 && Path::new(word).file_stem()?.eq_ignore_ascii_case("git") => {}
            _ => break,
        }
    }
    None
}

pub(crate) fn redacted_args<'a>(args: &'a [&str]) -> impl Iterator<Item = String> + 'a {
    let config = config_position(args);
    args.iter().enumerate().map(move |(at, arg)| {
        if config.is_some_and(|pos| at > pos + 1) {
            let key = args[at - 1];
            if is_http_key(key) && is_header_key(key) {
                return HIDDEN.to_owned();
            }
            if is_proxy_key(key) {
                return redact_proxy(arg);
            }
        }
        redact_arg(arg)
    })
}

fn is_http_key(key: &str) -> bool {
    key.get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http."))
}

fn ends_with_key(key: &str, suffix: &str) -> bool {
    key.get(key.len().saturating_sub(suffix.len())..)
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
}

fn is_header_key(key: &str) -> bool {
    ends_with_key(key, ".extraheader")
}

/// `http.proxy`, `http.<url>.proxy`, `remote.<name>.proxy`: its value may carry a password
/// with no scheme in front, `user:secret@host:port` (F-942).
fn is_proxy_key(key: &str) -> bool {
    (is_http_key(key)
        || key
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("remote.")))
        && ends_with_key(key, ".proxy")
}

/// git reads a proxy without a scheme as `http://`.
fn redact_proxy(value: &str) -> String {
    if value.contains("://") {
        return redact_url(value);
    }
    crate::output_text::redact_authority("http", value, HIDDEN).unwrap_or_else(|| value.to_owned())
}

fn shell_word(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains(|c: char| c.is_whitespace() || matches!(c, '\'' | '"')) {
        return arg.to_owned();
    }
    format!("'{}'", arg.replace('\'', r"'\''"))
}

fn setting(arg: &str) -> Option<(&str, &str)> {
    let (first, _) = arg.split_once('=')?;
    let scoped = is_http_key(first) && first.contains("://");
    arg.match_indices('=')
        .take_while(|(at, _)| scoped || *at == first.len())
        .find_map(|(at, _)| {
            let key = &arg[..at];
            (is_header_key(key) || is_proxy_key(key)).then(|| (key, &arg[at + 1..]))
        })
}

pub fn redact_arg(arg: &str) -> String {
    // `http.extraHeader` and its URL-scoped form `http.<url>.extraHeader`.
    if let Some((key, value)) = setting(arg) {
        let value = if is_header_key(key)
            || value
                .match_indices('=')
                .any(|(at, _)| is_header_key(&value[..at]) || ends_with_key(&value[..at], ".proxy"))
        {
            HIDDEN.to_owned()
        } else {
            redact_proxy(value)
        };
        return format!("{}={value}", redact_url(key));
    }
    redact_url(arg)
}

/// A URL argument with its credentials hidden; a refspec also carries colons, but no `://`.
pub(crate) fn redact_url(arg: &str) -> String {
    arg.split_once("://")
        .and_then(|(scheme, rest)| {
            crate::output_text::redact_authority(scheme, rest, HIDDEN)
                .map(|safe| format!("{scheme}://{safe}"))
        })
        .unwrap_or_else(|| arg.to_owned())
}

/// Which `git` the writes actually go through. Run outside any repository, so it answers
/// before one is open and cannot fail on a broken working directory.
pub fn git_version() -> Result<String> {
    GIT_VERSION.get(|| Ok(bare_git(&["--version"])?.stdout.trim().to_owned()))
}

#[must_use]
pub fn gix_version() -> &'static str {
    let agent = gix::env::agent();
    agent.strip_prefix("oxide-").unwrap_or(agent)
}

pub(crate) fn native_operand(path: &Path) -> Result<&str> {
    path.to_str().ok_or_else(|| {
        GitError::Unavailable("Git cannot use this non-Unicode config or index path.".to_owned())
    })
}

/// What `git` said when it ran outside any repository.
pub(crate) struct BareOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub(crate) fn private_error(
    root: &Path,
    args: &[&str],
    output: &Output,
    message: Option<&str>,
) -> GitError {
    let command = redact_command(args);
    let stdout = crate::output_text::capture(&crate::output_text::decode(&output.stdout));
    let mut stderr = crate::output_text::capture(&crate::output_text::decode(&output.stderr));
    if let Some(message) = message {
        stderr.push_str(&crate::output_text::redact_secrets(message));
    }
    crate::GitCommandError {
        id: next_output_id(),
        repo: root.display().to_string(),
        operation: crate::outcome::operation_label(&command),
        command,
        exit_code: output.status.code(),
        summary: message.map_or_else(
            || crate::outcome::summarise(&stderr, &stdout),
            |s| s.trim().to_owned(),
        ),
        stdout,
        stderr,
        auth_required: None,
    }
    .into()
}

pub(crate) fn private_output(process: &mut Command, args: &[&str]) -> Result<Output> {
    crate::children::output(process.args(args)).map_err(|err| {
        if let Some(partial) = err
            .get_ref()
            .and_then(|e| e.downcast_ref::<crate::children::Incomplete>())
        {
            let root = process.get_current_dir().unwrap_or_else(|| Path::new(""));
            return private_error(root, args, &partial.output, Some(&partial.message));
        }
        not_started(err)
    })
}

pub(crate) fn bare_git_bytes(args: &[&str]) -> Result<std::process::Output> {
    let mut command = git_command();
    let output = private_output(&mut command, args)?;
    tracing::debug!(command = %redact_command(args), exit_code = ?output.status.code(), "git without a repository");
    Ok(output)
}

/// `git` with no repository behind it: the version, the user's own config. Output is
/// parsed, so `LC_ALL=C`. The streams are never logged — this reads config files, and
/// config files hold tokens in `url.*` and `http.*` (doc/12-risks.md, R-155).
pub(crate) fn bare_git(args: &[&str]) -> Result<BareOutput> {
    let output = bare_git_bytes(args)?;
    Ok(BareOutput {
        exit_code: output.status.code(),
        stdout: crate::output_text::decode(&output.stdout),
        stderr: crate::output_text::decode(&output.stderr),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::{GitError, RepoHandle};
    use std::sync::{Arc, Mutex};

    #[test]
    #[cfg(windows)]
    fn native_operands_never_reach_a_replacement_sibling() {
        use std::os::windows::ffi::OsStringExt;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join(std::ffi::OsString::from_wide(&[0xdc00]));
        let sibling = temp.path().join("\u{fffd}.lock");
        std::fs::write(&sibling, "[core]\n").unwrap();
        assert!(super::native_operand(&path).is_err());
        assert!(crate::config_file::save_config(&path, "[invalid", false, None).is_err());
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(sibling).unwrap(), "[core]\n");
    }

    #[test]
    fn nul_path_lists_never_alias_a_literal_replacement_character() {
        let f = test_fixtures::linear(1).unwrap();
        let repo = RepoHandle::open(f.path()).unwrap();
        let oid = f.git(&["rev-parse", "HEAD:file0.txt"]).unwrap();
        let mut info = format!("100644 {}\tb", oid.trim()).into_bytes();
        info.extend_from_slice(b"\xff.txt\0");
        repo.read_git_fed(&["update-index", "-z", "--index-info"], &info)
            .unwrap();
        assert!(repo.read_paths(&["ls-files", "-z"]).is_err());
        let name = "b\u{fffd}.txt";
        for count in [1, 3000] {
            let valid = format!("100644 {}\t{name}\0", oid.trim());
            repo.read_git_fed(&["update-index", "-z", "--index-info"], valid.as_bytes())
                .unwrap();
            let paths = vec![name.to_owned(); count];
            assert_eq!(super::fits_command_line(&paths), count == 1);
            repo.unstage(&paths).unwrap();
            let listing = repo.read_bytes_with(&["ls-files", "-z"], &[]).unwrap();
            let names: Vec<_> = listing.split(|b| *b == 0).collect();
            assert!(names.contains(&b"b\xff.txt".as_slice()));
            assert!(!names.contains(&name.as_bytes()));
        }
    }

    // A failed read of bytes built its record, numbered it, and never journalled it: the
    // number in the error named a record the Output window did not have.
    #[test]
    fn a_failed_byte_read_is_in_the_journal_under_the_number_its_error_gives() {
        let f = test_fixtures::linear(1).unwrap();
        let ids: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&ids);
        let repo = RepoHandle::open(f.path()).unwrap().with_journal(Arc::new(
            move |out: crate::GitOutput| {
                sink.lock().unwrap().push(out.id);
            },
        ));

        let err = repo
            .run_git_bytes_literal(&["cat-file", "-p", "no-such-object"])
            .unwrap_err();

        let GitError::Command(failure) = err else {
            panic!("expected a command failure, got {err:?}");
        };
        assert!(
            ids.lock().unwrap().contains(&failure.id),
            "{:?}",
            ids.lock().unwrap()
        );
    }

    // The auto-maintenance release and the hook bash outlived a git chosen in Preferences.
    #[test]
    fn a_value_per_git_is_learned_again_for_another_git() {
        let cache = super::PerGit::<u32>::new();
        let mut asked = 0;
        let mut learn = |value: u32| {
            asked += 1;
            Ok::<_, ()>(value)
        };
        assert_eq!(cache.get_for("a".into(), || learn(1)), Ok(1));
        assert_eq!(cache.get_for("a".into(), || learn(9)), Ok(1));
        assert_eq!(cache.get_for("b".into(), || learn(2)), Ok(2));
        assert_eq!(asked, 2);
        assert_eq!(cache.get_for("b".into(), || Err::<u32, ()>(())), Ok(2));
        assert_eq!(cache.get_for("c".into(), || Err::<u32, ()>(())), Err(()));
        assert_eq!(cache.get_for("c".into(), || Ok::<_, ()>(3)), Ok(3));
    }
    #[test]
    fn incomplete_private_config_does_not_enter_the_journal() {
        let fixture = test_fixtures::linear(1).unwrap();
        let records = Arc::new(Mutex::new(Vec::new()));
        let log = records.clone();
        let repo = RepoHandle::open(fixture.path())
            .unwrap()
            .with_journal(Arc::new(move |entry| log.lock().unwrap().push(entry)));
        crate::children::FAIL_PIPE.set(Some(false));
        let Err(GitError::Command(error)) = repo.diff_tool_name() else {
            panic!("missing config read error")
        };
        assert!(error.summary.contains("Incomplete stdout"));
        assert!(records.lock().unwrap().is_empty());
    }

    #[test]
    fn incomplete_init_journals_the_completed_write_once() {
        let dir = tempfile::tempdir().unwrap();
        let records = Arc::new(Mutex::new(Vec::new()));
        let log = records.clone();
        let sink: crate::CommandSink = Arc::new(move |entry| log.lock().unwrap().push(entry));
        crate::children::FAIL_PIPE.set(Some(false));
        let result = crate::init_repository(dir.path(), Some(&sink));
        assert!(dir.path().join(".git").is_dir());
        assert_eq!(result.unwrap(), dir.path());
        let records = records.lock().unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].severity, crate::Severity::Warning);
        assert_eq!(records[0].exit_code, Some(0));
        assert!(records[0].summary.contains("Incomplete stdout"));
        assert!(records[0].stderr.contains("Incomplete stdout"));
        assert!(!records[0].stdout.is_empty());
    }

    #[test]
    fn incomplete_tool_warns_with_its_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let tool = crate::UserCommand {
            name: "Version",
            program: "git",
            args: &["--version".into()],
            cwd: dir.path(),
        };
        crate::children::FAIL_PIPE.set(Some(true));
        let record = tool
            .run_for_display(dir.path(), &crate::NetworkStop::default())
            .unwrap();
        assert_eq!(record.exit_code, Some(0));
        assert_eq!(record.severity, crate::Severity::Warning);
        assert!(record.stdout.contains("git version"));
        assert!(record.stderr.contains("Incomplete stderr"));
        assert!(record.summary.contains("Incomplete stderr"));
    }

    #[test]
    fn unqualified_git_requires_complete_output() {
        let f = test_fixtures::linear(2).unwrap();
        let repo = RepoHandle::open(f.path()).unwrap();
        crate::children::FAIL_PIPE.set(Some(false));
        assert!(matches!(
            repo.run_git(&["rev-list", "--count", "HEAD"]),
            Err(GitError::Command(_))
        ));
    }

    #[test]
    fn incomplete_writes_warn_but_reads_and_refusals_fail() {
        let f = test_fixtures::linear(1).unwrap();
        let records = Arc::new(Mutex::new(Vec::new()));
        let log = records.clone();
        let repo = RepoHandle::open(f.path())
            .unwrap()
            .with_journal(Arc::new(move |record| log.lock().unwrap().push(record)));
        crate::children::FAIL_PIPE.set(Some(true));
        repo.write_git(&["branch", "new"]).unwrap();
        let out = records.lock().unwrap()[0].clone();
        assert_eq!(out.severity, crate::Severity::Warning);
        assert!(out.stderr.contains("Incomplete stderr"));
        crate::children::FAIL_PIPE.set(Some(false));
        let Err(GitError::Command(err)) = repo.write_git(&["branch", "new"]) else {
            panic!()
        };
        assert_ne!(err.exit_code, Some(0));
        assert!(err.stderr.contains("already exists"));
        assert!(err.summary.contains("Incomplete stdout"));
        crate::children::FAIL_PIPE.set(Some(true));
        assert!(repo.index_tree_for_reset().is_err());
        crate::children::FAIL_PIPE.set(Some(false));
        assert!(repo.read_paths(&["ls-files", "-z"]).is_err());
        let entries = records.lock().unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].id, out.id);
        assert!(
            entries[1..]
                .iter()
                .all(|e| e.severity == crate::Severity::Failure)
        );
    }

    #[test]
    fn decorated_capture_keeps_controls_around_redacted_values() {
        let raw = "\x1b[34mfirst\x1b[0m\rAuthorization: Bearer synthetic\x1b[0m\nhtt\x1b[31mps://token@host/\x1b[0m";
        assert_eq!(
            crate::output_text::capture(raw),
            "\x1b[34mfirst\x1b[0m\rAuthorization: ***\x1b[0m\nhtt\x1b[31mps://***@host/\x1b[0m"
        );
    }

    #[test]
    fn incomplete_capture_preserves_controls_and_diagnostic() {
        let stdout =
            "\x1b[32mcolored\x1b[0m\rnext\n\x1b[31mAuthorization: Bearer synthetic\x1b[0m\n";
        let stderr = "first\rsecond\x1b]title";
        let completion = crate::children::Completion {
            status: std::process::ExitStatus::default(),
            errors: "\nIncomplete stderr: broken pipe".into(),
        };
        let record = super::process_record(
            std::path::Path::new("."),
            None,
            "git push",
            std::time::Instant::now(),
            super::OutputUse::Status,
            completion.output(stdout.as_bytes().to_vec(), stderr.as_bytes().to_vec()),
        )
        .unwrap();
        assert_eq!(
            record.stderr,
            format!("{stderr}\nIncomplete stderr: broken pipe")
        );
        assert!(record.stdout.starts_with("\x1b[32mcolored\x1b[0m\rnext\n"));
        assert!(!record.stdout.contains("synthetic"));
        assert!(record.stdout.contains("Authorization: ***"));
    }

    #[test]
    fn incomplete_output_keeps_both_large_streams() {
        let data = "original\rprogress\n".repeat(crate::output_text::MAX_LINES + 1);
        let err = format!("{data}Incomplete stderr: failure");
        let entry = crate::GitOutput::record_with_errors(
            std::path::Path::new("."),
            "git commit".into(),
            Some(0),
            &data,
            &data,
            0,
            ("Incomplete stderr: failure", super::OutputUse::Status),
        );
        assert_eq!(entry.severity, crate::Severity::Warning);
        assert!(entry.stdout == data);
        assert!(entry.stderr == err);
    }

    #[test]
    fn incomplete_success_keeps_the_failed_record() {
        let f = test_fixtures::linear(1).unwrap();
        let records = Arc::new(Mutex::new(Vec::new()));
        let log = records.clone();
        let repo = RepoHandle::open(f.path())
            .unwrap()
            .with_journal(Arc::new(move |record| log.lock().unwrap().push(record)));
        let failure = crate::children::Incomplete {
            output: std::process::Output {
                status: std::process::ExitStatus::default(),
                stdout: b"prefix".to_vec(),
                stderr: b"diagnostic".to_vec(),
            },
            message: "\nIncomplete stdout".into(),
        };
        let err = repo.process_error(
            "git diff",
            std::time::Instant::now(),
            std::io::Error::other(failure),
        );
        let GitError::Command(error) = err else {
            panic!("missing command error")
        };
        let records = records.lock().unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, error.id);
        assert_eq!(error.exit_code, Some(0));
        assert_eq!(error.stdout, "prefix");
        assert_eq!(error.stderr, "diagnostic\nIncomplete stdout");
        assert_eq!(records[0].severity, crate::Severity::Failure);
    }
}
