use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};

/// What deleting a branch on the server came to (R-480).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteDeletion {
    Deleted,
    /// The server no longer had it; only the stale remote-tracking ref went.
    AlreadyGone,
}

/// What `git branch -d` came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum BranchDeletion {
    Deleted,
    /// Git kept the branch: its commits are not merged. Repeat with `force` to drop it.
    NotFullyMerged,
}

/// Git's refusal: "error: the branch 'x' is not fully merged".
fn is_not_fully_merged(stderr: &str) -> bool {
    stderr.contains("is not fully merged")
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CheckoutTarget {
    Branch {
        name: String,
    },
    Commit {
        oid: String,
    },
    /// A local branch made at `start` and checked out; `track` makes `start`, a remote
    /// branch, its upstream.
    NewBranch {
        name: String,
        start: String,
        track: bool,
    },
    /// An existing local branch moved forward to `to` and checked out; never back or
    /// sideways.
    FastForward {
        name: String,
        to: String,
    },
}

impl CheckoutTarget {
    /// What the safety journal says was checked out.
    #[must_use]
    pub fn described(&self) -> String {
        match self {
            Self::Branch { name } => name.clone(),
            Self::Commit { oid } => oid.clone(),
            Self::NewBranch { name, start, .. } => format!("new branch {name} at {start}"),
            Self::FastForward { name, to } => format!("{name}, fast-forwarded to {to}"),
        }
    }
}

impl RepoHandle {
    pub fn checkout(&self, target: &CheckoutTarget) -> Result<()> {
        match target {
            CheckoutTarget::Branch { name } => {
                let name = require_name(name)?;
                self.write_git(&["switch", "--", name])
            }
            // `--detach` is explicit: `switch` refuses a raw commit without it, and the
            // user asking for a commit is asking for a detached HEAD.
            CheckoutTarget::Commit { oid } => {
                let oid = require_name(oid)?;
                self.write_git(&["switch", "--detach", oid])
            }
            CheckoutTarget::NewBranch { name, start, track } => {
                let name = require_name(name)?;
                let start = require_name(start)?;
                // Explicit either way: `branch.autoSetupMerge` tracks a remote start unasked.
                let track = if *track { "--track" } else { "--no-track" };
                self.write_git(&["switch", track, "--create", name, start])
            }
            CheckoutTarget::FastForward { name, to } => self.fast_forward_to(name, to),
        }
    }

    /// `switch -C` resets the branch only after the working tree has switched, so a
    /// refusal moves nothing. It is given the commit, not the remote ref: a ref as the
    /// start point would set the upstream again.
    fn fast_forward_to(&self, name: &str, to: &str) -> Result<()> {
        let name = require_name(name)?;
        let to = self.resolve_commit(require_name(to)?)?.to_string();
        let branch = format!("refs/heads/{name}");
        if !self.is_ancestor(&branch, &to)? {
            return Err(GitError::InvalidState(format!(
                "{name} has commits that {} does not; it cannot fast-forward",
                to.get(..7).unwrap_or(&to)
            )));
        }
        self.write_git(&["switch", "-C", name, &to])
    }

    /// Puts an existing branch back at `oid`. The checked-out one goes through
    /// `reset --keep`, which refuses rather than overwrites local changes; any other is
    /// moved with `branch --force`.
    pub fn move_branch_back(&self, name: &str, oid: &str) -> Result<()> {
        let name = require_name(name)?;
        match self.head()? {
            crate::Head::Branch { name: current, .. } if current == name => {
                self.reset(oid, crate::ResetMode::Keep)
            }
            _ => self.write_git(&["branch", "--force", name, oid]),
        }
    }

    /// `refs/heads/<name>` from `from` to `to`, refused unless it is still at `from`: a
    /// branch moved since is left alone.
    pub fn put_branch_back(&self, name: &str, from: &str, to: &str) -> Result<()> {
        let name = require_name(name)?;
        let full = format!("refs/heads/{name}");
        self.write_git(&[
            "update-ref",
            "-m",
            "cogit: undo last rebase",
            &full,
            to,
            from,
        ])
    }

    /// Lines of `git update-ref --stdin`, all of them or none. `check` only asks git: a name
    /// that is taken, by a folder of branches too, or a moved ref.
    pub fn update_refs(&self, changes: &[String], check: bool) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let end = if check { "abort" } else { "commit" };
        let input = format!("start\n{}\nprepare\n{end}\n", changes.join("\n"));
        self.write_git_fed(
            &["update-ref", "-m", "cogit: undo", "--stdin"],
            input.as_bytes(),
        )
    }

    pub fn undo_branch_move(&self, name: &str, from: &str, to: &str) -> Result<()> {
        if matches!(self.head()?, crate::Head::Branch { name: current, .. } if current == name)
            && self.tree_of(self.resolve_commit(from)?)?.id()
                == self.tree_of(self.resolve_commit(to)?)?.id()
        {
            let full = format!("refs/heads/{name}");
            return self.write_git(&[
                "update-ref",
                "-m",
                "cogit: undo branch move",
                &full,
                to,
                from,
            ]);
        }
        if matches!(self.head()?, crate::Head::Branch { name: current, .. } if current == name) {
            self.verify_reset_index(from)?;
            return self.move_branch_back(name, to);
        }
        if self.worktree_holding(name)?.is_some() {
            return Err(GitError::InvalidState(format!(
                "{name} is checked out in another working tree."
            )));
        }
        self.put_branch_back(name, from, to)
    }

    /// Moves `name` back to a commit its reflog remembers; returns where it was.
    pub fn restore_branch(&self, name: &str, oid: &str) -> Result<String> {
        let before = self
            .resolve_commit(&format!("refs/heads/{name}"))?
            .to_string();
        self.move_branch_back(name, oid)?;
        Ok(before)
    }

    pub fn create_branch(&self, name: &str, start: Option<&str>, switch: bool) -> Result<()> {
        let name = require_name(name)?;
        let mut args = vec![if switch { "switch" } else { "branch" }];
        if switch {
            args.push("--create");
        }
        args.push(name);
        if let Some(start) = start {
            args.push(start);
        }
        self.write_git(&args)
    }

    /// `-d` refusing an unmerged branch is a question for the user, not a failure: it
    /// comes back as `NotFullyMerged`, and the run stays in the journal with git's words.
    pub fn delete_branch(&self, name: &str, force: bool) -> Result<BranchDeletion> {
        let name = require_name(name)?;
        let flag = if force { "-D" } else { "-d" };
        match self.write_git_asking(&["branch", flag, "--", name], &|stderr: &str| {
            !force && is_not_fully_merged(stderr)
        }) {
            Ok(_) => Ok(BranchDeletion::Deleted),
            Err(GitError::Command(err)) if !force && is_not_fully_merged(&err.stderr) => {
                Ok(BranchDeletion::NotFullyMerged)
            }
            Err(err) => Err(err),
        }
    }

    /// `git branch -m` moves HEAD with the branch, so a rename of the checked-out branch
    /// needs no extra step.
    pub fn rename_branch(&self, from: &str, to: &str, force: bool) -> Result<()> {
        let from = require_name(from)?;
        let to = require_name(to)?;
        let flag = if force { "-M" } else { "-m" };
        self.write_git(&["branch", flag, from, to])
    }

    /// `None` clears the tracking information rather than pointing it somewhere harmless.
    pub fn set_upstream(&self, branch: &str, upstream: Option<&str>) -> Result<()> {
        let branch = require_name(branch)?;
        match upstream {
            Some(upstream) => {
                let upstream = require_name(upstream)?;
                self.write_git(&["branch", "--set-upstream-to", upstream, branch])
            }
            None => self.write_git(&["branch", "--unset-upstream", branch]),
        }
    }

    /// `push --delete` rather than deleting the tracking ref: only the push reaches the
    /// server's hooks and permissions, and a local ref deletion would quietly lie. The
    /// server is asked first: a branch already gone is done, not a failure (R-480).
    pub fn delete_remote_branch(
        &self,
        remote: &str,
        branch: &str,
        credential: impl Fn(&str) -> Option<crate::Credential>,
    ) -> Result<RemoteDeletion> {
        let remote = require_name(remote)?;
        let branch = require_name(branch)?;
        // The panel shows `origin/topic`; the tracking ref under it is the one to map.
        let short = branch.strip_prefix(&format!("{remote}/")).unwrap_or(branch);
        let tracking = format!("refs/remotes/{remote}/{short}");
        // In full: beside a tag of the same name, `topic` alone matches more than one.
        let on_server = self
            .tracked_name(remote, &tracking)
            .unwrap_or_else(|| format!("refs/heads/{short}"));
        let (server, direction) = match self.push_url_apart(remote) {
            Some(url) => (url, gix::remote::Direction::Push),
            None => (remote.to_owned(), gix::remote::Direction::Fetch),
        };
        let auth = self.auth_env(remote, direction, &credential);
        let listed = self.run_streaming_read(&["ls-remote", &server, &on_server], &auth, |_| {})?;
        let there = listed.lines().any(|line| {
            line.split_once('\t')
                .is_some_and(|(_, name)| name == on_server)
        });
        if there {
            let auth = self.auth_env(remote, gix::remote::Direction::Push, &credential);
            self.run_streaming(&["push", "--delete", remote, &on_server], &auth, |_| {})?;
            return Ok(RemoteDeletion::Deleted);
        }
        if self.repo.find_reference(tracking.as_str()).is_ok() {
            self.write_git(&["update-ref", "-d", &tracking])?;
        }
        Ok(RemoteDeletion::AlreadyGone)
    }

    fn push_url_apart(&self, remote: &str) -> Option<String> {
        let found = self.repo.find_remote(remote).ok()?;
        let push = found.url(gix::remote::Direction::Push)?.to_bstring();
        let fetch = found.url(gix::remote::Direction::Fetch)?.to_bstring();
        (push != fetch).then(|| push.to_string())
    }

    /// The server's name for what `tracking` follows, by `remote`'s fetch refspecs.
    fn tracked_name(&self, remote: &str, tracking: &str) -> Option<String> {
        let name = gix::refs::FullName::try_from(tracking).ok()?;
        let (upstream, found) = self
            .repo
            .upstream_branch_and_remote_for_tracking_branch(name.as_ref())
            .ok()??;
        let same = found.name().is_some_and(|name| name.as_bstr() == remote);
        same.then(|| upstream.as_bstr().to_string())
    }
}

fn require_name(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(GitError::InvalidState("an empty name".to_owned()));
    }
    Ok(trimmed)
}

const RESERVED: &[&str] = &["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// A path component Windows cannot create: a device name (with any extension), a reserved
/// character, or a trailing dot or space.
#[must_use]
pub fn windows_forbidden(component: &str) -> bool {
    if component.ends_with(['.', ' ']) && component != "." && component != ".." {
        return true;
    }
    if component
        .chars()
        .any(|c| (c as u32) < 0x20 || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\\'))
    {
        return true;
    }
    let stem = component
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        return true;
    }
    let bytes = stem.as_bytes();
    bytes.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && (b'1'..=b'9').contains(&bytes[3])
}

impl RepoHandle {
    /// Paths in `rev`'s tree a checkout on Windows fails on; empty on other systems.
    pub fn unportable_paths(&self, rev: &str) -> Result<Vec<String>> {
        if !cfg!(windows) {
            return Ok(Vec::new());
        }
        let listing = self.read_paths(&["ls-tree", "-r", "-z", "--name-only", rev, "--"])?;
        Ok(listing
            .split('\0')
            .filter(|path| path.split('/').any(windows_forbidden))
            .take(50)
            .map(str::to_owned)
            .collect())
    }
}

#[cfg(test)]
mod forbidden_tests {
    use super::windows_forbidden;

    #[test]
    fn windows_forbidden_names_are_caught() {
        for bad in [
            "CON", "con.txt", "aux", "COM1", "lpt9.log", "a:b", "what?", "dot.", "space ",
        ] {
            assert!(windows_forbidden(bad), "{bad}");
        }
        for good in ["console", "COM0", "COM10", "file.txt", ".gitignore", "NULL"] {
            assert!(!windows_forbidden(good), "{good}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_not_fully_merged;

    #[test]
    fn recognizes_the_unmerged_refusal_only() {
        assert!(is_not_fully_merged(
            "error: the branch 'dev' is not fully merged.
hint: run 'git branch -D dev'"
        ));
        assert!(!is_not_fully_merged("error: branch 'dev' not found."));
    }
}
