use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TodoAction {
    Pick,
    Reword,
    Edit,
    Squash,
    Fixup,
    Drop,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TodoEntry {
    pub oid: String,
    pub action: TodoAction,
    pub message: Option<String>,
}

impl TodoAction {
    /// `reword` renders as `pick`: the message arrives by `exec`, so no editor opens.
    fn verb(self) -> &'static str {
        match self {
            Self::Pick | Self::Reword => "pick",
            Self::Edit => "edit",
            Self::Squash => "squash",
            Self::Fixup => "fixup",
            Self::Drop => "drop",
        }
    }
}

const ROOT: &str = "--root";

/// Whoever continues the rebase runs it, a terminal with the user's own config included.
/// A commit that changes nothing stays one: git refuses to amend it otherwise.
const EXEC_AMEND: &str = "exec git -c i18n.commitEncoding=UTF-8 commit --amend --allow-empty";

fn author_identity(name: &str, email: &str) -> Result<String> {
    let (name, email) = (name.trim(), email.trim());
    let unsafe_char = |c: char| matches!(c, '<' | '>' | '\n' | '\r');
    if name.is_empty()
        || email.is_empty()
        || name.contains(unsafe_char)
        || email.contains(unsafe_char)
    {
        return Err(GitError::InvalidState(
            "an author needs a name and an email without angle brackets".to_owned(),
        ));
    }
    Ok(format!("{name} <{email}>"))
}

pub(crate) fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// One todo line carries one argument. A message of several lines goes through `printf
/// %b` with its line breaks written as `\n`, so no break reaches the todo itself.
fn message_argument(message: &str) -> String {
    if !message.contains(['\n', '\r']) {
        return shell_quote(message);
    }
    let escaped = message
        .replace('\\', "\\\\")
        .replace('\r', "")
        .replace('\n', "\\n");
    format!("\"$(printf '%b' {})\"", shell_quote(&escaped))
}

#[must_use]
pub fn render_todo(plan: &[TodoEntry]) -> String {
    render(plan, false)
}

/// A `break` after every applied commit, so a check command can run between steps.
/// `drop` applies nothing and `edit` already stops, so neither gets one (Git >= 2.20).
#[must_use]
pub fn render_todo_paused(plan: &[TodoEntry]) -> String {
    render(plan, true)
}

fn render(plan: &[TodoEntry], paused: bool) -> String {
    let mut out = String::new();
    for entry in plan {
        out.push_str(entry.action.verb());
        out.push(' ');
        out.push_str(&entry.oid);
        out.push('\n');

        let rewrites = matches!(entry.action, TodoAction::Reword | TodoAction::Squash);
        if let Some(message) = entry.message.as_deref().filter(|_| rewrites) {
            // No --no-verify: a native reword runs pre-commit and commit-msg, and so does this.
            out.push_str(EXEC_AMEND);
            out.push_str(" -m ");
            out.push_str(&message_argument(message));
            out.push('\n');
        }

        let stops_already = matches!(entry.action, TodoAction::Edit | TodoAction::Drop);
        if paused && !stops_already {
            out.push_str("break\n");
        }
    }
    out
}

impl RepoHandle {
    /// The plan Git itself would offer: every commit after `base`, oldest first, picked.
    pub fn rebase_todo(&self, base: &str) -> Result<Vec<TodoEntry>> {
        let range = if base == ROOT {
            "HEAD".to_owned()
        } else {
            format!("{base}..HEAD")
        };
        // What git lists itself: no merge commits, parents before children.
        let listing = self.read_git(&[
            "log",
            "--no-show-signature",
            "--encoding=UTF-8",
            "--reverse",
            "--no-merges",
            "--topo-order",
            "--format=%H%x1f%s",
            &range,
        ])?;

        Ok(listing
            .lines()
            .filter_map(|line| line.split_once('\u{1f}'))
            .map(|(oid, subject)| TodoEntry {
                oid: oid.to_owned(),
                action: TodoAction::Pick,
                message: Some(subject.to_owned()),
            })
            .collect())
    }

    /// Runs `git rebase -i` with the plan already written, so nothing prompts.
    pub fn interactive_rebase(&self, base: &str, plan: &[TodoEntry]) -> Result<()> {
        self.run_rebase(base, plan, false)
    }

    /// Stops after every commit so the user can run a check before going on.
    pub fn interactive_rebase_paused(&self, base: &str, plan: &[TodoEntry]) -> Result<()> {
        self.run_rebase(base, plan, true)
    }

    /// An `exec` stamps the author on, the way `reword` gets its message without an editor.
    pub fn edit_author(&self, rev: &str, name: &str, email: &str) -> Result<()> {
        let identity = author_identity(name, email)?;
        let target = self.resolve_commit(rev)?;
        let base = self.rewrite_base(target, rev)?;
        let plan = self.rebase_todo(&base)?;
        let wanted = target.to_string();

        let mut body = String::new();
        for entry in &plan {
            body.push_str(&format!("pick {}\n", entry.oid));
            if entry.oid == wanted {
                // Hooks judge a tree and a message, and neither changes here: a mechanical
                // rewrite, like Split-Off's commits (surgery.rs).
                body.push_str(EXEC_AMEND);
                body.push_str(" --no-edit --no-verify --author=");
                body.push_str(&shell_quote(&identity));
                body.push('\n');
            }
        }
        self.run_rebase_body(&base, &body)
    }

    fn rewrite_base(&self, target: gix::ObjectId, rev: &str) -> Result<String> {
        let has_parent = self
            .repo
            .find_commit(target)
            .map_err(|err| GitError::Internal(format!("cannot read {rev}: {err}")))?
            .parent_ids()
            .next()
            .is_some();
        let base = if has_parent {
            format!("{target}^")
        } else {
            ROOT.to_owned()
        };
        let range = if base == ROOT {
            "HEAD".to_owned()
        } else {
            format!("{base}..HEAD")
        };
        let merges = self.read_git(&["rev-list", "--merges", "--count", &range])?;
        if merges.trim() != "0" {
            return Err(GitError::InvalidState(
                "a merge commit comes after this one: rewriting under it would flatten the merge"
                    .to_owned(),
            ));
        }
        let wanted = target.to_string();
        if !self
            .rebase_todo(&base)?
            .iter()
            .any(|entry| entry.oid == wanted)
        {
            return Err(GitError::InvalidState(format!(
                "{wanted} is not on the checked-out branch"
            )));
        }
        Ok(base)
    }

    pub fn fixup_into(&self, rev: &str) -> Result<()> {
        match self.commit_fixup(rev)? {
            Some((target, base)) => self.fold_fixup(&target, &base),
            None => Ok(()),
        }
    }

    pub fn commit_fixup(&self, rev: &str) -> Result<Option<(String, String)>> {
        let target = self.resolve_commit(rev)?;
        // Mid-merge the fixup! commit became a merge commit that the rebase then flattened;
        // mid-rebase it landed inside the paused rebase.
        if self.state()?.is_interrupted_operation() {
            return Err(GitError::InvalidState(
                "finish or abort the operation in progress first".to_owned(),
            ));
        }
        let status = self.status()?;
        if status.staged == 0 {
            return Err(GitError::InvalidState(
                "stage the changes to fold into the commit first".to_owned(),
            ));
        }
        if status.unstaged > 0 {
            return Err(GitError::InvalidState(
                "stash or stage the other edits first: folding into an older commit rewrites the branch, which needs a clean working tree"
                    .to_owned(),
            ));
        }
        let head = self
            .repo
            .head_id()
            .map_err(|err| GitError::Internal(format!("cannot read HEAD: {err}")))?
            .detach();
        if head == target {
            self.write_git(&[
                "-c",
                "maintenance.auto=false",
                "commit",
                "--amend",
                "--no-edit",
            ])?;
            return Ok(None);
        }
        let base = self.rewrite_base(target, rev)?;
        let fixup = format!("--fixup={target}");
        self.write_git(&["-c", "maintenance.auto=false", "commit", &fixup])?;
        Ok(Some((target.to_string(), base)))
    }

    pub fn fold_fixup(&self, target: &str, base: &str) -> Result<()> {
        let wanted = self.resolve_commit(target)?.to_string();
        let mut plan = self.rebase_todo(base)?;
        let Some(mut folded) = plan.pop() else {
            return Err(GitError::InvalidState("the plan is empty".to_owned()));
        };
        folded.action = TodoAction::Fixup;
        folded.message = None;
        let Some(at) = plan.iter().position(|entry| entry.oid == wanted) else {
            return Err(GitError::InvalidState(format!(
                "{wanted} is not on the checked-out branch"
            )));
        };
        plan.insert(at + 1, folded);
        self.run_rebase(base, &plan, false)
    }

    fn run_rebase(&self, base: &str, plan: &[TodoEntry], paused: bool) -> Result<()> {
        if plan.is_empty() {
            return Err(GitError::InvalidState("the plan is empty".to_owned()));
        }
        // The todo below replaces git's own, so a commit made since the plan was read would
        // be dropped without a word.
        let listed = self.rebase_todo(base)?;
        let fresh: HashMap<&str, &str> = listed
            .iter()
            .map(|entry| {
                (
                    entry.oid.as_str(),
                    entry.message.as_deref().unwrap_or_default(),
                )
            })
            .collect();
        let planned: std::collections::HashSet<&str> =
            plan.iter().map(|entry| entry.oid.as_str()).collect();
        if fresh.len() != planned.len() || !fresh.keys().all(|oid| planned.contains(oid)) {
            return Err(GitError::InvalidState(
                "the branch moved since the plan was made; reopen the rebase".to_owned(),
            ));
        }
        let plan = self.settled_messages(plan, &fresh)?;
        let body = if paused {
            render_todo_paused(&plan)
        } else {
            render_todo(&plan)
        };
        self.run_rebase_body(base, &body)
    }

    /// The editor hands every row back the subject `rebase_todo` gave it, listed again in
    /// `subjects`. A message the user left alone is not a new one: rewriting a squash with it
    /// would throw away the message git combined. A new subject on its own replaces the
    /// subject and keeps the body under it; with a line break after it, it is the whole
    /// message (Edit Message), and the body goes.
    fn settled_messages(
        &self,
        plan: &[TodoEntry],
        subjects: &HashMap<&str, &str>,
    ) -> Result<Vec<TodoEntry>> {
        plan.iter()
            .map(|entry| {
                let Some(asked) = entry.message.as_deref() else {
                    return Ok(entry.clone());
                };
                if !matches!(entry.action, TodoAction::Reword | TodoAction::Squash) {
                    return Ok(entry.clone());
                }
                let whole = entry.action == TodoAction::Reword && asked.contains('\n');
                let untouched = subjects
                    .get(entry.oid.as_str())
                    .is_some_and(|subject| subject.trim() == asked.trim());
                let message = if whole {
                    Some(asked.to_owned())
                } else if untouched {
                    None
                } else if entry.action == TodoAction::Reword {
                    let current = self.commit_message(&entry.oid)?;
                    let (_, body) = crate::commit::split_message(&current);
                    Some(format!("{}\n\n{body}", asked.trim()).trim_end().to_owned())
                } else {
                    Some(asked.to_owned())
                };
                Ok(TodoEntry {
                    message,
                    ..entry.clone()
                })
            })
            .collect()
    }

    fn run_rebase_body(&self, base: &str, body: &str) -> Result<()> {
        self.run_rebase_with_todo(&["rebase", "-i", base], body)
    }

    pub(crate) fn replay_split(
        &self,
        base: &str,
        onto: &str,
        descendants: &[String],
    ) -> Result<()> {
        let body: String = descendants
            .iter()
            .map(|oid| format!("pick {oid}\n"))
            .collect();
        self.run_rebase_with_todo(
            &[
                "rebase",
                "-i",
                "--no-rebase-merges",
                "--no-update-refs",
                "--no-autostash",
                "--reapply-cherry-picks",
                "--keep-empty",
                "--empty=keep",
                "--onto",
                onto,
                base,
            ],
            &body,
        )
    }

    pub(crate) fn require_clean_for_rebase(&self) -> Result<()> {
        let status = self.status()?;
        if status.staged > 0 || status.unstaged > 0 {
            return Err(GitError::InvalidState(
                "commit or stash your changes first: a rebase needs a clean working tree"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    fn run_rebase_with_todo(&self, args: &[&str], body: &str) -> Result<()> {
        self.require_clean_for_rebase()?;
        let (_todo, editor) = sequence_editor(self.git_dir(), body)?;

        let head = match self.repo.head_id() {
            Ok(head) => head.to_string(),
            // Keep Git's diagnostic on an unreadable HEAD.
            Err(err) => {
                tracing::error!(error = ?err, context = "reading HEAD for an interactive rebase");
                self.run_git_reading(&["rev-parse", "HEAD"])?
                    .stdout
                    .trim()
                    .to_owned()
            }
        };
        self.write_git(&["update-ref", "ORIG_HEAD", &head])?;

        // Git runs the sequence editor through a shell with the todo path appended, so
        // copying our file over it is all the "editing" that is needed.
        self.write_git_with_env(args, &[("GIT_SEQUENCE_EDITOR", &editor)])
    }
}

pub(crate) fn sequence_editor(
    dir: &std::path::Path,
    body: &str,
) -> Result<(tempfile::TempPath, String)> {
    use std::io::Write as _;
    let mut file = tempfile::Builder::new()
        .prefix("cogit-rebase-todo-")
        .tempfile_in(dir)?;
    file.write_all(body.as_bytes())?;
    let path = file.into_temp_path();
    let text = path.to_str().ok_or_else(|| {
        GitError::InvalidState("The sequence editor path is not valid Unicode".into())
    })?;
    #[cfg(windows)]
    let text = &text.replace('\\', "/");
    let editor = format!("cp {}", shell_quote(text));
    Ok((path, editor))
}

#[test]
fn live_plans_are_private_and_quoted() {
    let dir = tempfile::Builder::new().prefix("a b'").tempdir().unwrap();
    let (a, editor) = sequence_editor(dir.path(), "one").unwrap();
    let (b, _) = sequence_editor(dir.path(), "two").unwrap();
    assert_ne!(a.as_os_str(), b.as_os_str());
    assert!(editor.starts_with("cp '"));
    drop(a);
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "two");
    drop(b);
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}
