use crate::{GitError, RepoHandle, Result};

impl RepoHandle {
    /// Without moving HEAD: the user stays on their branch, not in detached HEAD.
    pub fn rollback_to(&self, rev: &str, paths: &[String]) -> Result<()> {
        if rev.trim().is_empty() {
            return Err(GitError::InvalidState("no revision given".to_owned()));
        }

        let source = format!("--source={rev}");
        let everything = [".".to_owned()];
        let paths = if paths.is_empty() {
            &everything[..]
        } else {
            paths
        };
        self.write_git_paths(&["restore", source.as_str()], paths)
    }

    /// Refuses when a rollback of `paths` to `rev` would take edits that status does not
    /// list; returns the ones it leaves. Git leaves a skip-worktree file alone unless `rev`
    /// has another version of it.
    pub fn refuse_hidden_rollback(&self, rev: &str, paths: &[String]) -> Result<Vec<String>> {
        let edits = self.hidden_edits(paths)?;
        if edits.is_empty() {
            return Ok(Vec::new());
        }
        let tree = self.tree_of(self.resolve_commit(rev)?)?;
        let (mut lost, mut left) = (Vec::new(), Vec::new());
        for edit in edits {
            let there = tree
                .lookup_entry_by_path(&edit.path)
                .map_err(|err| GitError::Internal(format!("cannot look up {}: {err}", edit.path)))?
                .map(|entry| entry.object_id());
            let overwritten = match there {
                Some(id) => id != edit.now && !(edit.skipped && id == edit.staged),
                None => !edit.skipped,
            };
            if overwritten {
                lost.push(edit);
            } else {
                left.push(edit.path);
            }
        }
        refuse_losing(&lost)?;
        Ok(left)
    }

    /// For what overwrites every file of `paths` (empty: all) with the version git knows.
    /// `skipped`: skip-worktree files too, which most commands leave alone.
    pub fn refuse_hidden_edits(&self, paths: &[String], skipped: bool) -> Result<()> {
        let mut edits = self.hidden_edits(paths)?;
        edits.retain(|edit| skipped || !edit.skipped);
        refuse_losing(&edits)
    }

    /// Refuses when a file of `paths` with a hidden edit is another one in `rev` than in the
    /// index: git writes that version, or deletes the file, and goes by its size and time.
    pub(crate) fn refuse_hidden_unlike(&self, rev: &str, paths: &[String]) -> Result<()> {
        let edits = self.hidden_edits(paths)?;
        if edits.is_empty() {
            return Ok(());
        }
        let tree = self.tree_of(self.resolve_commit(rev)?)?;
        let mut lost = Vec::new();
        for edit in edits {
            let there = tree
                .lookup_entry_by_path(&edit.path)
                .map_err(|err| GitError::Internal(format!("cannot look up {}: {err}", edit.path)))?
                .map(|entry| (entry.object_id(), entry.mode()));
            let kept =
                |(id, mode)| (id == edit.staged && Some(mode) == edit.mode) || id == edit.now;
            if !there.is_some_and(kept) {
                lost.push(edit);
            }
        }
        refuse_losing(&lost)
    }

    /// Files edited behind assume-unchanged or skip-worktree. Neither status nor a stash
    /// sees them.
    fn hidden_edits(&self, paths: &[String]) -> Result<Vec<HiddenEdit>> {
        use gix::index::entry::Flags;
        let index = self.current_index()?;
        let within = crate::undo_paths::within(paths);
        let listed = self.tracks_present_files();
        let (mut edits, mut links) = (Vec::new(), Vec::new());
        for entry in index.entries() {
            let skipped = !listed && entry.flags.contains(Flags::SKIP_WORKTREE);
            if !skipped && !entry.flags.contains(Flags::ASSUME_VALID) {
                continue;
            }
            if !within(entry.path(&index)) {
                continue;
            }
            let path = std::str::from_utf8(entry.path(&index))
                .map_err(|_| crate::worktree::unsupported_path())?;
            let Ok(on_disk) = self.root().join(path).symlink_metadata() else {
                continue;
            };
            let mut edit = HiddenEdit {
                path: path.to_owned(),
                skipped,
                mode: entry.mode.to_tree_entry_mode(),
                staged: entry.id,
                now: entry.id,
            };
            if on_disk.is_symlink() {
                edit.now = self.link_id(path)?;
                if edit.now != edit.staged {
                    links.push(edit);
                }
            } else if on_disk.is_file() {
                edits.push(edit);
            }
        }
        // Through the clean filters, as git compares them.
        let names: Vec<String> = edits.iter().map(|edit| edit.path.clone()).collect();
        let hashes = self.hash_files(&["hash-object", "--"], &names)?;
        for (edit, hash) in edits.iter_mut().zip(hashes) {
            edit.now = gix::ObjectId::from_hex(hash.as_bytes())
                .map_err(|err| GitError::Internal(format!("git gave an id {hash}: {err}")))?;
        }
        edits.retain(|edit| edit.now != edit.staged);
        // The filters make LF of a CRLF the index has too, which status leaves alone.
        let names: Vec<String> = edits.iter().map(|edit| edit.path.clone()).collect();
        let raw = self.hash_files(&["hash-object", "--no-filters", "--"], &names)?;
        let mut raw = raw.into_iter();
        edits.retain(|edit| raw.next() != Some(edit.staged.to_string()));
        edits.append(&mut links);
        Ok(edits)
    }

    /// Splits `rev` in two. History from `rev` on is rewritten, so the caller warns first.
    pub fn split_off(
        &self,
        rev: &str,
        paths: &[String],
        message: &str,
        split_first: bool,
    ) -> Result<()> {
        let target = self.rev_parse(rev)?;
        let parent = self.only_parent(&target)?;
        let branch = self.current_branch()?;
        if !self.is_merged_into_head(&target)? {
            return Err(GitError::InvalidState(format!(
                "{rev} is not on the checked-out branch"
            )));
        }
        self.check_clean()?;
        self.check_subset(&target, paths)?;

        let original = self.rev_parse("HEAD")?;
        self.guard_split_tree(&parent)?;
        self.guard_split_tree(&target)?;
        if original != target {
            self.guard_split_replay(&target, &original, &[])?;
        }
        self.write_git(&["update-ref", "ORIG_HEAD", &original])?;
        let tips = self.local_branch_tips()?;

        self.write_git(&["checkout", "--no-overwrite-ignore", "--detach", &parent])?;
        match self.rewrite(&target, &parent, paths, message, split_first, &branch) {
            Ok(()) => Ok(()),
            Err(err) => {
                self.recover(&branch, &original, &tips);
                Err(err)
            }
        }
    }

    fn rewrite(
        &self,
        target: &str,
        parent: &str,
        paths: &[String],
        message: &str,
        split_first: bool,
        branch: &str,
    ) -> Result<()> {
        if split_first {
            self.materialise(target, paths)?;
            self.commit_with(&["-m", message])?;
            self.reset_tree_to(target)?;
            self.commit_with(&["-C", target])?;
        } else {
            self.reset_tree_to(target)?;
            self.materialise(parent, paths)?;
            self.commit_with(&["-C", target])?;
            self.reset_tree_to(target)?;
            self.commit_with(&["-m", message])?;
        }

        let tip = self.rev_parse("HEAD")?;
        // Without --rebase-merges every merge after `target` comes back flattened.
        self.write_git(&["rebase", "--rebase-merges", "--onto", &tip, target, branch])
    }

    fn guard_split_tree(&self, rev: &str) -> Result<()> {
        self.plan_backup(crate::backup::BackupTarget::Split(rev))
            .map(drop)
    }

    fn reset_tree_to(&self, rev: &str) -> Result<()> {
        self.guard_split_tree(rev)?;
        self.write_git(&["read-tree", "-u", "--reset", rev])
    }

    /// Brings just `paths` to their state in `rev`, deleting the ones absent from it.
    fn materialise(&self, rev: &str, paths: &[String]) -> Result<()> {
        // A few hundred paths outgrow a Windows command line (R-191): `ls-tree` has no
        // `--pathspec-from-file`, so it goes in batches; the writes read them from stdin.
        let mut present = Vec::new();
        for batch in crate::runner::command_line_batches(paths) {
            // `-z`: without it a non-ASCII name comes back quoted and escaped.
            let mut listing = vec!["ls-tree", "-r", "-z", "--name-only", rev, "--"];
            listing.extend(batch.iter().map(String::as_str));
            // Parsed, so read in full and unaltered; the names are the user's, not patterns.
            present.extend(nul_separated(&self.read_literal_paths(&listing)?));
        }

        if !present.is_empty() {
            self.write_git_paths(&["checkout", rev], &present)?;
        }

        let kept: std::collections::HashSet<&String> = present.iter().collect();
        let removed: Vec<String> = paths
            .iter()
            .filter(|p| !kept.contains(p))
            .cloned()
            .collect();
        if !removed.is_empty() {
            self.write_git_paths(&["rm", "-f", "--ignore-unmatch"], &removed)?;
        }
        Ok(())
    }

    /// `--no-verify`: hooks belong to the user's own commits, not to a mechanical rewrite.
    fn commit_with(&self, extra: &[&str]) -> Result<()> {
        let mut args = vec!["commit", "--no-verify"];
        args.extend(extra);
        self.write_git(&args)
    }

    /// A failed rewrite must not leave the user detached in the middle of a rebase.
    /// The steps land in the journal either way; a failed one is also logged, since the
    /// user may be left detached. `rebase --abort` only for a rebase that was started: with
    /// none it fails, and its error would stand beside the real one.
    fn recover(&self, branch: &str, original: &str, tips: &[(String, String)]) {
        if matches!(self.state(), Ok(crate::RepoState::Rebasing)) {
            let _ = self.write_git(&["rebase", "--abort"]);
        }
        if self.branch_tip(branch).as_deref().ok() != Some(original)
            || self.guard_split_tree(original).is_err()
        {
            tracing::error!(
                branch,
                original,
                "cannot safely restore the working tree after split"
            );
            return;
        }
        for step in [
            ["checkout", "--force", branch],
            ["reset", "--hard", original],
        ] {
            if let Err(error) = self.write_git(&step) {
                tracing::error!(
                    ?error,
                    context = "putting the branch back after a failed split"
                );
            }
        }
        self.put_back_stacked(branch, tips);
    }

    /// `rebase.updateRefs` moves the branches stacked on the rewritten commits too.
    fn put_back_stacked(&self, branch: &str, tips: &[(String, String)]) {
        let proof = self
            .stacked_by_last_rebase()
            .inspect_err(|err| tracing::error!(?err, "cannot verify split branch updates"))
            .unwrap_or_default();
        for (name, was) in tips.iter().filter(|(name, _)| name != branch) {
            let Some(moved) = proof
                .iter()
                .find(|m| m.branch == *name && m.before == *was)
                .map(|m| m.after.as_str())
            else {
                continue;
            };
            let full = format!("refs/heads/{name}");
            if let Err(error) = self.write_git(&["update-ref", &full, was, moved]) {
                tracing::error!(
                    ?error,
                    context = "putting a stacked branch back after a failed split"
                );
            }
        }
    }

    fn rev_parse(&self, rev: &str) -> Result<String> {
        match self.resolve_commit(rev) {
            Ok(oid) => return Ok(oid.to_string()),
            Err(err) => {
                tracing::error!(error = ?err, rev, context = "resolving a surgery target through Git");
            }
        }
        Ok(self
            .run_git_reading(&["rev-parse", "--verify", &format!("{rev}^{{commit}}")])?
            .stdout
            .trim()
            .to_owned())
    }

    fn only_parent(&self, target: &str) -> Result<String> {
        let line = self
            .run_git_reading(&["rev-list", "--parents", "-n", "1", target])?
            .stdout;
        let mut parts = line.split_whitespace().skip(1);
        let first = parts.next().ok_or_else(|| {
            GitError::InvalidState("a root commit cannot be split off".to_owned())
        })?;
        if parts.next().is_some() {
            return Err(GitError::InvalidState(
                "a merge commit cannot be split off".to_owned(),
            ));
        }
        Ok(first.to_owned())
    }

    fn current_branch(&self) -> Result<String> {
        match self.head()? {
            crate::Head::Branch { name, .. } => Ok(name),
            _ => Err(GitError::InvalidState(
                "splitting a commit needs a branch to move; HEAD is not on one".to_owned(),
            )),
        }
    }

    fn check_clean(&self) -> Result<()> {
        self.refuse_hidden_edits(&[], false)?;
        let status = self.status()?;
        if status.staged > 0 || status.unstaged > 0 {
            return Err(GitError::InvalidState(
                "commit or stash your changes first: splitting a commit rewrites the branch"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    /// The split has to leave something behind, or it is not a split.
    fn check_subset(&self, target: &str, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Err(GitError::InvalidState("no files chosen".to_owned()));
        }

        let touched = nul_separated(&self.read_paths(&[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            "-z",
            target,
        ])?);

        if let Some(stranger) = paths.iter().find(|path| !touched.contains(path)) {
            return Err(GitError::InvalidState(format!(
                "{stranger} is not one of the files this commit changed"
            )));
        }
        if paths.len() >= touched.len() {
            return Err(GitError::InvalidState(
                "leave at least one file in the original commit".to_owned(),
            ));
        }
        Ok(())
    }
}

struct HiddenEdit {
    path: String,
    skipped: bool,
    mode: Option<gix::objs::tree::EntryMode>,
    staged: gix::ObjectId,
    now: gix::ObjectId,
}

fn refuse_losing(edits: &[HiddenEdit]) -> Result<()> {
    if edits.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = edits.iter().map(|edit| edit.path.as_str()).collect();
    Err(GitError::InvalidState(format!(
        "This would overwrite edits hidden by assume-unchanged or skip-worktree in {}. Clear the flag, then commit or stash them.",
        names.join(", ")
    )))
}

pub(crate) fn nul_separated(listing: &str) -> Vec<String> {
    listing
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

impl RepoHandle {
    /// True when rewriting the commit will cost a force-push and divergence for others.
    pub fn is_published(&self, rev: &str) -> Result<bool> {
        if let Some(published) = self.published_in_process(rev) {
            return Ok(published);
        }
        Ok(!self.containing_remote_refs(rev)?.is_empty())
    }

    /// Every remote branch that already holds this commit, as `for-each-ref --contains`
    /// lists it, (full name, short name); in-process when it can be (published.rs), else
    /// by that very command.
    fn containing_remote_refs(&self, rev: &str) -> Result<Vec<(String, String)>> {
        if let Some(holding) = self.remote_refs_holding(rev) {
            return Ok(holding);
        }
        // Through gix: a commit this repository does not have is a refusal, not a failed
        // git command for the Errors window.
        let id = self.resolve_commit(rev)?;
        // A click on a commit asks twice (published, protected): one process, not two.
        let key = (
            self.common_dir().to_path_buf(),
            id,
            self.remote_refs_fingerprint(),
        );
        if let Some(known) = containing().iter().find(|(k, _)| *k == key) {
            return Ok(known.1.clone());
        }
        let oid = id.to_string();
        // Parsed in full: the journal's copy of a long listing is cut in the middle.
        let listed = self.read_git(&[
            "for-each-ref",
            "--format=%(refname) %(refname:short)",
            "--contains",
            &oid,
            "refs/remotes/",
        ])?;
        let holding: Vec<(String, String)> = listed
            .lines()
            .filter_map(|line| line.trim().split_once(' '))
            .map(|(full, short)| (full.to_owned(), short.to_owned()))
            .collect();
        let mut known = containing();
        if known.len() == CONTAINING_KEPT {
            known.pop_front();
        }
        known.push_back((key, holding.clone()));
        Ok(holding)
    }

    /// Every remote-tracking ref and the object it names, hashed: equal while no remote
    /// branch moved, came or went.
    fn remote_refs_fingerprint(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::hash::DefaultHasher::new();
        if let Ok(platform) = self.repo.references()
            && let Ok(remotes) = platform.remote_branches()
        {
            for reference in remotes.flatten() {
                reference.name().as_bstr().hash(&mut hasher);
                if let Some(id) = reference.try_id() {
                    id.detach().hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    }
}

/// The last answers of `for-each-ref --contains`, by repository, commit and the remote
/// refs it was asked under: the git process is the cost of selecting a commit in a
/// repository without a commit-graph, and the same commit is asked about twice per click.
type ContainingKey = (std::path::PathBuf, gix::ObjectId, u64);
type Containing = std::collections::VecDeque<(ContainingKey, Vec<(String, String)>)>;
static CONTAINING: std::sync::Mutex<Containing> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

fn containing() -> std::sync::MutexGuard<'static, Containing> {
    CONTAINING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
const CONTAINING_KEPT: usize = 32;

/// Shared branches, unless `cogit.protectedBranches` says otherwise. Rewriting a commit on
/// one of these costs everybody who has it a divergence, so surgery refuses rather than warns.
const PROTECTED: &[&str] = &["main", "master", "develop", "release/*"];

impl RepoHandle {
    /// The protected remote branches that already contain this commit, if any.
    pub fn protecting_refs(&self, rev: &str) -> Result<Vec<String>> {
        let Some(patterns) = self.protected_set() else {
            // Still resolve the revision: an unknown one is an error, not an empty list.
            self.resolve_commit(rev)?;
            return Ok(Vec::new());
        };

        let remotes = self.remotes()?;
        Ok(self
            .containing_remote_refs(rev)?
            .into_iter()
            .filter(|(full, _)| patterns.is_match(branch_of(full, &remotes)))
            .map(|(_, short)| short)
            .collect())
    }

    /// A pattern that does not parse is skipped, not fatal: the rest still protect.
    fn protected_set(&self) -> Option<globset::GlobSet> {
        let mut builder = globset::GlobSetBuilder::new();
        let mut any = false;
        for pattern in self.protected_patterns() {
            // `literal_separator`: `release/*` is one segment, as everywhere else in git.
            match globset::GlobBuilder::new(&pattern)
                .literal_separator(true)
                .build()
            {
                Ok(glob) => {
                    builder.add(glob);
                    any = true;
                }
                Err(error) => {
                    tracing::warn!(?error, %pattern, "a protected-branch pattern was ignored");
                }
            }
        }
        if any { builder.build().ok() } else { None }
    }

    fn protected_patterns(&self) -> Vec<String> {
        match self
            .repo
            .config_snapshot()
            .string("cogit.protectedBranches")
        {
            Some(value) => value
                .to_string()
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect(),
            None => PROTECTED.iter().map(|name| (*name).to_owned()).collect(),
        }
    }
}

/// `refs/remotes/origin/release/1.0` is matched as `release/1.0`. From the full name, not
/// the short one git prints: beside a tag `origin/main` that is `remotes/origin/main`. The
/// longest configured remote wins, since a remote's name may itself hold a slash.
pub(crate) fn branch_of<'a>(full: &'a str, remotes: &[String]) -> &'a str {
    let rest = full.strip_prefix("refs/remotes/").unwrap_or(full);
    remotes
        .iter()
        .filter_map(|remote| rest.strip_prefix(remote.as_str())?.strip_prefix('/'))
        .min_by_key(|branch| branch.len())
        .or_else(|| rest.split_once('/').map(|(_, branch)| branch))
        .unwrap_or(rest)
}
