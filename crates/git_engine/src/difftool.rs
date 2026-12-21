//! `git difftool` on one file, started and left running (F-944).

use crate::runner::{not_started, redact_command};
use crate::{DiffSpec, GitError, RepoHandle, Result};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A tool that cannot start (unknown name, program not found) fails within this (git's
/// shell scripts take 1-2 s on Windows); one still running past it is taken as open.
const EARLY_FAILURE: Duration = Duration::from_secs(3);

const OWN_TOOL: &str = "cogit";

#[test]
fn incomplete_difftool_stderr_is_a_failed_journal_entry() {
    use std::sync::{Arc, Mutex};
    let fixture = test_fixtures::linear(1).unwrap();
    let records = Arc::new(Mutex::new(Vec::new()));
    let sink = records.clone();
    let repo = RepoHandle::open(fixture.path())
        .unwrap()
        .with_journal(Arc::new(move |record| sink.lock().unwrap().push(record)));
    crate::children::FAIL_PIPE.set(Some(true));
    let Err(GitError::Command(error)) =
        repo.launch_difftool(&DiffSpec::WorkTreeVsIndex, "file0.txt", None, Some("true"))
    else {
        panic!("missing incomplete difftool failure")
    };
    let records = records.lock().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id, error.id);
    assert_eq!(error.exit_code, Some(0));
    assert_eq!(records[0].severity, crate::Severity::Failure);
    assert_eq!(records[0].summary, error.summary);
    assert!(error.summary.contains("Incomplete stderr"));
    assert!(error.stderr.contains("Incomplete stderr"));
}

const CONSOLE_TOOLS: &[&str] = &["vimdiff", "nvimdiff", "emerge"];

pub const NO_TOOL: &str = "No external diff tool is configured. Set a program in Preferences ▸ Diff & Merge ▸ Diff Tool, or name one for Git: git config --global diff.tool <tool> (meld, kdiff3, vscode, bc, winmerge…).";

/// `diff.tool`, else `merge.tool`, as `git difftool` falls back; the last value wins.
#[must_use]
pub fn diff_tool_from_listing(listing: &str) -> Option<String> {
    let (mut diff, mut merge) = (None, None);
    for entry in listing.split('\0') {
        let Some((key, value)) = entry.split_once('\n') else {
            continue;
        };
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            "diff.tool" => diff = Some(value.to_owned()).filter(|v| !v.is_empty()),
            "merge.tool" => merge = Some(value.to_owned()).filter(|v| !v.is_empty()),
            _ => {}
        }
    }
    diff.or(merge)
}

fn console_tool(tool: &str) -> bool {
    let tool = tool.to_ascii_lowercase();
    CONSOLE_TOOLS.iter().any(|name| tool.starts_with(name))
}

/// `custom` is a `difftool.<tool>.cmd` replacing `tool`. The tool is always named: left to
/// itself, git replaces one it does not know with vimdiff, which hangs unseen without a console.
#[must_use]
pub fn difftool_args(
    tool: &str,
    revisions: &[String],
    cached: bool,
    path: &str,
    old_path: Option<&str>,
    custom: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    if let Some(cmd) = custom {
        args.extend([
            "-c".to_owned(),
            format!("difftool.{OWN_TOOL}.cmd={cmd}"),
            "-c".to_owned(),
            format!("difftool.{OWN_TOOL}.trustExitCode=false"),
        ]);
    }
    let tool = if custom.is_some() { OWN_TOOL } else { tool };
    args.extend([
        "difftool".to_owned(),
        "--no-prompt".to_owned(),
        format!("--tool={tool}"),
    ]);
    if cached {
        args.push("--cached".to_owned());
    }
    let renamed = old_path.filter(|old| *old != path);
    if renamed.is_some() {
        args.push("-M".to_owned());
    }
    args.extend(revisions.iter().cloned());
    args.push("--".to_owned());
    args.extend(renamed.map(str::to_owned));
    args.push(path.to_owned());
    args
}

impl RepoHandle {
    pub fn diff_tool_name(&self) -> Result<Option<String>> {
        let listing = self.read_git(&["config", "--list", "-z"])?;
        Ok(diff_tool_from_listing(&listing))
    }

    fn difftool_revisions(&self, spec: &DiffSpec) -> Result<(Vec<String>, bool)> {
        Ok(match spec {
            DiffSpec::WorkTreeVsIndex => (Vec::new(), false),
            DiffSpec::IndexVsHead => (Vec::new(), true),
            DiffSpec::CommitVsWorkTree { oid } => (vec![oid.clone()], false),
            DiffSpec::CommitVsCommit { a, b } => (vec![a.clone(), b.clone()], false),
            DiffSpec::CommitVsParent { oid } => {
                let parent = match self.first_parent(oid)? {
                    Some(parent) => parent,
                    None => gix::ObjectId::empty_tree(self.repo.object_hash()).to_string(),
                };
                (vec![parent, oid.clone()], false)
            }
        })
    }

    /// Returns once the tool is up; git removes its temporary copies when the tool closes.
    pub fn launch_difftool(
        &self,
        spec: &DiffSpec,
        path: &str,
        old_path: Option<&str>,
        custom: Option<&str>,
    ) -> Result<()> {
        let tool = match custom {
            Some(_) => OWN_TOOL.to_owned(),
            None => match self.diff_tool_name()? {
                None => return Err(GitError::InvalidState(NO_TOOL.to_owned())),
                Some(tool) if console_tool(&tool) => {
                    return Err(GitError::InvalidState(format!(
                        "diff.tool `{tool}` runs in a terminal, which Cogit does not have. Set a program in Preferences ▸ Diff & Merge ▸ Diff Tool, or a windowed tool in diff.tool."
                    )));
                }
                Some(tool) => tool,
            },
        };
        let (revisions, cached) = self.difftool_revisions(spec)?;
        let args = difftool_args(&tool, &revisions, cached, path, old_path, custom);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let command = redact_command(&args);
        let started = Instant::now();
        let mut process = self.git_process(true);
        process
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        // Not tracked: the tool belongs to the user and outlives Cogit's exit.
        let (reader, writer) = std::io::pipe()?;
        process.stderr(writer);
        let (chunks, stream) = mpsc::sync_channel(8);
        crate::children::read_in_thread(reader, true, chunks)?;
        let (started_tx, started_rx) = mpsc::channel();
        let (exit, observed) = mpsc::channel();
        let (send, receive) = mpsc::channel();
        let logged = command.clone();
        crate::children::worker("difftool-wait", move || {
            let mut child = match process.spawn() {
                Ok(child) => child,
                Err(err) => {
                    let _ = started_tx.send(Err(err));
                    return;
                }
            };
            drop(process);
            let _ = started_tx.send(Ok(()));
            let mut said = Vec::new();
            let result = crate::children::drain(
                stream,
                || {
                    let status = child.try_wait()?;
                    if status.is_some() {
                        let _ = exit.send(());
                    }
                    Ok(status)
                },
                |_, bytes| said.extend_from_slice(bytes),
            );
            match &result {
                Ok(done) => {
                    tracing::info!(command=%logged,exit_code=?done.status.code(),errors=%done.errors,stderr=%crate::output_text::redact_secrets(&crate::output_text::decode(&said)),"external diff tool ended");
                }
                Err(err) => {
                    tracing::warn!(error=?err,"waiting for the diff tool failed");
                    if let Err(err) = child.wait() {
                        tracing::error!(error=?err,"cannot reap the diff tool");
                    }
                }
            }
            let _ = send.send((result, said));
        })?;
        started_rx
            .recv()
            .map_err(std::io::Error::other)?
            .map_err(not_started)?;
        tracing::info!(%command, "external diff tool started");
        if matches!(
            observed.recv_timeout(EARLY_FAILURE),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            return Ok(());
        }
        let (result, stderr) = receive.recv().map_err(std::io::Error::other)?;
        let output = result?.output(Vec::new(), stderr).map_err(|err| {
            crate::runner::process_error(self.root(), self.journal(), &command, started, err)
        })?;
        if output.status.success() {
            return Ok(());
        }
        Err(self.failed(command, &output, started))
    }
}
