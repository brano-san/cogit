use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitRequest {
    pub message: String,
    pub amend: bool,
    pub no_verify: bool,
    #[serde(default)]
    pub strip_comments: bool,
    #[serde(default)]
    pub signoff: bool,
    /// Empty means everything staged; a list narrows the commit to those paths (T6.8).
    #[serde(default)]
    pub only: Vec<String>,
}

impl RepoHandle {
    pub fn commit(&self, request: &CommitRequest) -> Result<String> {
        let message = if request.strip_comments {
            let prefix = self.comment_prefix();
            request
                .message
                .split_inclusive('\n')
                .filter(|line| !line.starts_with(&prefix))
                .collect()
        } else {
            match self.message_seed()? {
                Some(template) => {
                    without_template_hints(&request.message, &template, &self.comment_prefix())
                }
                None => request.message.clone(),
            }
        };
        if message.trim().is_empty() {
            return Err(GitError::InvalidState(
                "a commit message cannot be empty".to_owned(),
            ));
        }

        // Cogit runs it after the commit, in a queue turn of its own (`maintain_after_commit`).
        let mut args = vec!["-c", "maintenance.auto=false", "commit"];
        if request.amend {
            args.push("--amend");
        }
        if request.no_verify {
            args.push("--no-verify");
        }
        if request.signoff {
            args.push("--signoff");
        }
        // `-m` takes the next argument verbatim, so a message starting with `--` is safe.
        args.push("-m");
        args.push(&message);
        if request.only.is_empty() {
            self.run_git(&args)?;
        } else if self.merge_head().is_some() {
            return Err(GitError::InvalidState(
                "a merge is committed whole: tick every file, or unstage what should stay out"
                    .to_owned(),
            ));
        } else {
            self.commit_from_index(&args, &request.only)?;
        }
        // Through gix: `rev-parse HEAD` was a second process (R-313).
        let oid = self
            .repo
            .head_id()
            .map_err(|err| GitError::Internal(format!("cannot read the new HEAD: {err}")))?
            .to_string();
        if request.no_verify {
            self.record_bypass(&oid, &message);
        }
        Ok(oid)
    }

    /// `commit --only` takes the named paths from the working tree, so a file staged in
    /// part (Stage lines, an edit after `add`) went in with its unstaged edits. The commit
    /// is built in a scratch index instead: HEAD, plus what the real index holds at those
    /// paths. The real index then already matches the new HEAD there and stays untouched.
    fn commit_from_index(&self, commit: &[&str], paths: &[String]) -> Result<()> {
        let scratch = Scratch::beside_index(self, "only");
        let base: &[&str] = if matches!(self.head()?, crate::Head::Unborn { .. }) {
            &["read-tree", "--empty"]
        } else {
            &["read-tree", "HEAD"]
        };
        self.run_git_indexed(&scratch.0, base, None)?;
        let entries = self.index_entries_of(&self.with_rename_sources(paths)?)?;
        self.run_git_indexed(
            &scratch.0,
            &["update-index", "-z", "--index-info"],
            Some(&entries),
        )?;
        self.run_git_indexed(&scratch.0, commit, None).map(drop)
    }

    /// `update-index --index-info` input: each path cleared, then given every entry the
    /// real index has for it — conflict stages too, so git refuses those as it would.
    fn index_entries_of(&self, paths: &[String]) -> Result<Vec<u8>> {
        let null = self.repo.object_hash().null().to_string();
        let mut entries = Vec::new();
        for path in paths {
            entries.extend_from_slice(format!("0 {null}\t{path}\0").as_bytes());
        }
        for batch in crate::runner::command_line_batches(paths) {
            let mut args = vec!["ls-files", "--stage", "-z", "--"];
            args.extend(batch.iter().map(String::as_str));
            entries.extend(self.run_git_bytes_literal(&args)?);
        }
        Ok(entries)
    }
}

/// An index file of Cogit's own next to the repository's, removed when dropped.
pub(crate) struct Scratch(pub(crate) std::path::PathBuf);

impl Scratch {
    pub(crate) fn beside_index(handle: &RepoHandle, name: &str) -> Self {
        static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let file = format!("cogit-{name}-index-{}-{run}", std::process::id());
        Self(handle.repo.index_path().with_file_name(file))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `message` without the hint lines of `template`: its lines that start with the comment
/// prefix, as `git commit` strips them after the editor. Only those — `-m` keeps every
/// other line, and `#123 fix the parser` is a subject, not a comment.
fn without_template_hints(message: &str, template: &str, prefix: &str) -> String {
    let hints: std::collections::HashSet<&str> = template
        .lines()
        .map(str::trim_end)
        .filter(|line| line.starts_with(prefix))
        .collect();
    if hints.is_empty() {
        return message.to_owned();
    }
    message
        .split_inclusive('\n')
        .filter(|line| !hints.contains(line.trim_end()))
        .collect()
}

impl RepoHandle {
    /// `core.commentString` (git 2.45) or `core.commentChar`. `auto` picks a character per
    /// message, which a template written beforehand cannot know, so it reads as `#`.
    fn comment_prefix(&self) -> String {
        let config = self.repo.config_snapshot();
        let value = config
            .string("core.commentString")
            .or_else(|| config.string("core.commentChar"))
            .map(|value| value.to_string());
        match value {
            Some(text) if !text.is_empty() && text != "auto" => text,
            _ => "#".to_owned(),
        }
    }

    /// `commit.template` as text, or `None` when it is unset or points nowhere.
    pub fn commit_template(&self) -> Result<Option<String>> {
        let Some(path) = self.pathname_setting("commit.template") else {
            return Ok(None);
        };
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root().join(path)
        };
        Ok(std::fs::read_to_string(resolved).ok())
    }

    pub fn message_seed(&self) -> Result<Option<String>> {
        let read = |name: &str| std::fs::read_to_string(self.git_dir().join(name)).ok();
        // A conflicted `merge --squash` writes both: the message in SQUASH_MSG, only the
        // conflict hints in MERGE_MSG. `git commit` puts them in this order.
        let prepared = match (read("SQUASH_MSG"), read("MERGE_MSG")) {
            (Some(squash), Some(merge)) => Some(format!("{squash}{merge}")),
            (squash, merge) => merge.or(squash),
        };
        match prepared {
            Some(text) => Ok(Some(text)),
            None => self.commit_template(),
        }
    }
}

impl RepoHandle {
    /// The newest commits reachable from HEAD, for picking an earlier message from; empty
    /// before the first commit.
    pub fn recent_commits(&self, limit: usize) -> Result<Vec<crate::CommitDetails>> {
        if matches!(self.head()?, crate::Head::Unborn { .. }) {
            return Ok(Vec::new());
        }
        let head = self
            .repo
            .head_id()
            .map_err(|err| GitError::Internal(format!("cannot read HEAD: {err}")))?;
        let mailmap = self.mailmap();
        let notes = self.notes_trees();
        head.ancestors()
            .all()
            .map_err(|err| GitError::Internal(format!("cannot walk the history: {err}")))?
            .take(limit)
            .map(|step| {
                let info = step
                    .map_err(|err| GitError::Internal(format!("cannot walk the history: {err}")))?;
                self.commit_details_using(&info.id.to_string(), &mailmap, &notes)
            })
            .collect()
    }
}
