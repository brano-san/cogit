use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StashEntry {
    pub index: u32,
    pub oid: String,
    pub message: String,
    #[specta(type = specta_typescript::Number)]
    pub timestamp: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StashOptions {
    pub message: String,
    pub include_untracked: bool,
    pub keep_index: bool,
}

/// The three things `git stash` puts away, each readable without touching the working tree.
/// A stash is a commit: `^1` is HEAD at the time, `^2` the index, `^3` the untracked files.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StashContents {
    pub worktree: Vec<crate::FileEntry>,
    pub index: Vec<crate::FileEntry>,
    pub untracked: Vec<crate::FileEntry>,
    /// Revisions the caller hands back to `diff_file` as `CommitVsCommit`.
    pub base: String,
    pub worktree_rev: String,
    pub index_rev: String,
    pub untracked_rev: Option<String>,
}

/// Where the changes a checkout carried over ended up (item 46 of 25.09).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AutostashOutcome {
    /// Back in the working tree, and no stash is left of them.
    Restored,
    /// Also in `stash@{0}`: asked to keep it, or `clean` is false and the apply conflicted
    /// or was refused.
    Kept { clean: bool },
}

/// Where the copies Undo puts back are kept: out of `refs/stash`, so the user's list, its
/// numbers and `git stash pop` never meet them (R-514).
pub const BACKUP_REFS: &str = "refs/cogit/backup/";

pub(crate) fn gone() -> GitError {
    GitError::InvalidState("the stash list changed; that stash is no longer there".to_owned())
}

impl RepoHandle {
    /// `stash_paths` whose stash is kept as a backup for Undo instead of listed.
    pub fn backup_paths(&self, paths: &[String], message: &str) -> Result<Option<String>> {
        self.plan_backup(crate::backup::BackupTarget::Discard(paths))?;
        let paths = self.with_unstaged_rename_sources(paths)?;
        if !crate::runner::fits_command_line(&paths) {
            return Err(GitError::InvalidState(format!(
                "{} paths are too many to stash at once",
                paths.len()
            )));
        }
        let paths = self.stashable(&paths)?;
        if paths.is_empty() {
            return Ok(None);
        }
        self.private_stash(message, true, &paths)
    }

    pub(crate) fn snapshot_reset(&self, message: &str) -> Result<Option<String>> {
        let unmerged = self.unmerged_paths()?;
        self.refuse_conflicts_without_head(&unmerged)?;
        let args = ["stash", "create", message];
        let output = if unmerged.is_empty() {
            self.run_git_reading(&args)?
        } else {
            let scratch = self.index_beside_conflict(&unmerged)?;
            self.read_indexed(&scratch.0, &args)?
        };
        let oid = output.stdout.trim();
        if oid.is_empty() {
            return Ok(None);
        }
        self.pin_for_undo(oid)?;
        Ok(Some(oid.to_owned()))
    }

    /// The stash takes a conflicted file as a change to HEAD, and misses one HEAD lacks.
    fn refuse_conflicts_without_head(&self, unmerged: &[String]) -> Result<()> {
        for path in unmerged {
            if self.blob_at("HEAD", path)?.is_none() {
                return Err(GitError::InvalidState(format!(
                    "Save {path} outside the repository or stage its resolution first. The conflict has no version in HEAD."
                )));
            }
        }
        Ok(())
    }

    /// The tracked changes, kept as a backup for Undo instead of listed.
    pub fn backup_before_reset(&self, message: &str) -> Result<Option<String>> {
        self.private_stash(message, false, &[])
    }

    /// `stash push` writes HEAD's version over hidden edits and does not save them: over those
    /// of staged files always, over any behind assume-unchanged when it takes the whole tree.
    fn refuse_stash_over_hidden(&self, untracked: bool, paths: &[String]) -> Result<()> {
        self.refuse_hidden_unlike("HEAD", paths)?;
        if !paths.is_empty() {
            return Ok(());
        }
        match self.refuse_hidden_edits(&[], false) {
            Err(refusal) if untracked || self.has_stashable_changes()? => Err(refusal),
            _ => Ok(()),
        }
    }

    fn private_stash(
        &self,
        message: &str,
        untracked: bool,
        paths: &[String],
    ) -> Result<Option<String>> {
        self.refuse_stash_over_hidden(untracked, paths)?;
        let outside = !paths.is_empty() && self.unhide_outside_sparse()?;
        let head = self.resolve_commit("HEAD")?;
        if self
            .repo
            .config_snapshot()
            .string("extensions.refStorage")
            .is_some_and(|format| !format.eq_ignore_ascii_case(b"files"))
        {
            return Err(GitError::InvalidState(
                "Private backups require file-based Git references.".into(),
            ));
        }
        let temp = tempfile::Builder::new()
            .prefix("cogit-stash-")
            .tempdir_in(self.git_dir())?;
        let dir = temp.path();
        std::fs::create_dir(dir.join("refs"))?;
        std::fs::create_dir(dir.join("info"))?;
        std::fs::write(dir.join("HEAD"), format!("{head}\n"))?;
        for name in [
            "info/exclude",
            "info/attributes",
            "info/sparse-checkout",
            "config.worktree",
        ] {
            let from = if name.starts_with("info/") && !name.ends_with("sparse-checkout") {
                self.common_dir()
            } else {
                self.git_dir()
            }
            .join(name);
            if from.try_exists()? {
                std::fs::copy(from, dir.join(name))?;
            }
        }
        // Where git-crypt looks for its keys: under the Git directory.
        let keys = self.common_dir().join("git-crypt/keys");
        if keys.try_exists()? {
            std::fs::create_dir_all(dir.join("git-crypt/keys"))?;
            for key in std::fs::read_dir(keys)? {
                let key = key?;
                std::fs::copy(key.path(), dir.join("git-crypt/keys").join(key.file_name()))?;
            }
        }
        let snapshot = self.repo.config_snapshot();
        let config = self.common_dir().join("config");
        if config.try_exists()? {
            let path = crate::native_path(&config)
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n");
            // Git reads these from the file itself, never from an included one, and an
            // extension only beside a version.
            let extensions = if snapshot.boolean("extensions.worktreeConfig") == Some(true) {
                "[core]\nrepositoryformatversion = 0\n[extensions]\nworktreeConfig = true\n"
            } else {
                ""
            };
            std::fs::write(
                dir.join("config"),
                format!("{extensions}[include]\npath = \"{path}\"\n"),
            )?;
        }
        let scratch = crate::commit_write::Scratch::beside_index(self, "private");
        let unmerged = self.unmerged_paths()?;
        if paths.is_empty() && !untracked {
            self.refuse_conflicts_without_head(&unmerged)?;
        }
        let mut index = self.repo.index_path();
        if !unmerged.is_empty() {
            std::fs::copy(&index, &scratch.0)?;
            self.write_git_indexed(
                &scratch.0,
                &[
                    "reset",
                    "-q",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                Some(unmerged.join("\0").as_bytes()),
            )?;
            index.clone_from(&scratch.0);
        }
        let mut args = vec!["stash", "push", "--message", message];
        if untracked {
            args.push("--include-untracked");
        }
        if !paths.is_empty() {
            args.push("--");
            args.extend(paths.iter().map(String::as_str));
        }
        let objects = self.common_dir().join("objects");
        let env = [
            ("GIT_DIR", dir),
            ("GIT_WORK_TREE", self.root()),
            ("GIT_OBJECT_DIRECTORY", objects.as_path()),
            ("GIT_INDEX_FILE", index.as_path()),
        ]
        .into_iter()
        .map(|(key, value)| {
            value.to_str().map(|v| (key, v)).ok_or_else(|| {
                GitError::InvalidState("Cannot create a private stash at a non-UTF-8 path.".into())
            })
        })
        .collect::<Result<Vec<_>>>()?;
        // Both would go into this directory and away with it: the objects Git LFS writes, and
        // the shared part of a split index the repository is left pointing at.
        let storage = snapshot
            .string("lfs.storage")
            .map_or_else(|| "lfs".to_owned(), |path| path.to_string());
        let storage = std::path::absolute(self.common_dir().join(storage))?;
        let mut settings = vec![
            ("lfs.storage".to_owned(), crate::native_path(&storage)),
            ("core.splitIndex".to_owned(), "false".to_owned()),
        ];
        if outside {
            settings.push(("core.sparseCheckout".to_owned(), "false".to_owned()));
        }
        let settings = crate::network::config_env(&settings);
        let mut env = env;
        env.push(("GIT_LITERAL_PATHSPECS", "1"));
        env.extend(
            settings
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str())),
        );
        let mut result = self.write_git_with_env(&args, &env);
        let reference = dir.join("refs/stash");
        let oid = match std::fs::read_to_string(reference) {
            Ok(oid) => oid.trim().to_owned(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return result.map(|_| None),
            Err(err) => {
                let kept = temp.keep();
                tracing::error!(?kept, ?err, "private stash retained");
                return Err(result
                    .err()
                    .unwrap_or_else(|| err.into())
                    .with_recovery(&format!(
                        "Private stash retained at {}.",
                        kept.join("refs/stash").display()
                    )));
            }
        };
        if result.is_err() && !paths.is_empty() && self.left_at_head(&index, paths) {
            if unmerged.is_empty() && self.holds_nothing(&oid)? {
                return Ok(None);
            }
            result = Ok(());
        }
        if let Err(err) = self.pin_for_undo(&oid) {
            let kept = temp.keep();
            tracing::error!(?kept, ?err, oid, "private stash retained");
            return Err(result.err().unwrap_or(err).with_recovery(&format!(
                "Private stash {oid} retained at {}.",
                kept.join("refs/stash").display()
            )));
        }
        let saved = result.and_then(|_| {
            if !unmerged.is_empty() && !paths.is_empty() {
                self.write_git_paths(&["reset", "-q"], paths)?;
            }
            Ok(())
        });
        if let Err(err) = saved {
            return Err(self.recover_private_stash(&oid, err));
        }
        Ok(Some(oid))
    }

    /// A stash of paths saves a file outside the sparse checkout and then refuses to clean it
    /// up, unless the flag is gone from the index and the checkout is not sparse.
    fn unhide_outside_sparse(&self) -> Result<bool> {
        let index = self.current_index()?;
        let mut names = Vec::new();
        for at in self.present_outside_sparse(&index) {
            names.extend_from_slice(index.entries()[at].path(&index));
            names.push(0);
        }
        if names.is_empty() {
            return Ok(false);
        }
        self.write_git_fed(
            &["update-index", "--no-skip-worktree", "-z", "--stdin"],
            &names,
        )?;
        Ok(true)
    }

    fn recover_private_stash(&self, oid: &str, err: GitError) -> GitError {
        match self.list_stash(oid) {
            Ok(()) => err.with_recovery(&format!("Changes saved in Stashes ({oid}).")),
            Err(list_error) => {
                tracing::error!(?list_error, oid, "private stash retained outside Stashes");
                err.with_recovery(&format!("Changes saved at {BACKUP_REFS}{oid}."))
            }
        }
    }

    /// Keeps `oid` reachable for `gc` until Undo is done with it: a dropped stash or a deleted
    /// branch or tag would otherwise be gone for good once its objects are pruned.
    pub fn pin_for_undo(&self, oid: &str) -> Result<()> {
        let id = gix::ObjectId::from_hex(oid.as_bytes())
            .map_err(|err| GitError::Internal(format!("git gave an id {oid}: {err}")))?;
        self.repo
            .reference(
                format!("{BACKUP_REFS}{oid}").as_str(),
                id,
                gix::refs::transaction::PreviousValue::Any,
                "cogit: kept for Undo",
            )
            .map_err(|err| GitError::Internal(format!("cannot keep {oid} for Undo: {err}")))?;
        Ok(())
    }

    /// Undo put it back, so nothing is left to keep it for; a failure only leaves it kept.
    pub fn forget_backup(&self, oid: &str) {
        let name = format!("{BACKUP_REFS}{oid}");
        let gone = self
            .repo
            .find_reference(name.as_str())
            .map_err(|err| err.to_string())
            .and_then(|reference| reference.delete().map_err(|err| err.to_string()));
        if let Err(err) = gone {
            tracing::warn!(error = %err, oid, "a backup for Undo stays kept");
        }
    }

    pub fn stash_paths(&self, paths: &[String], message: &str) -> Result<Option<String>> {
        let paths = self.with_unstaged_rename_sources(paths)?;
        // Git hands the list on to a `git clean` of its own, on a command line: past its
        // limit the stash is made and the files stay (R-191).
        if !crate::runner::fits_command_line(&paths) {
            return Err(GitError::InvalidState(format!(
                "{} paths are too many to stash at once",
                paths.len()
            )));
        }
        let paths = &self.stashable(&paths)?;
        if paths.is_empty() {
            return Ok(None);
        }
        self.refuse_stash_over_hidden(true, paths)?;
        let before = self.stash_top();

        let mut args = Vec::new();
        if self.unhide_outside_sparse()? {
            args.extend(["-c", "core.sparseCheckout=false"]);
        }
        args.extend(["stash", "push", "--include-untracked"]);
        if !message.trim().is_empty() {
            args.extend(["--message", message]);
        }
        let unmerged = self.unmerged_paths()?;
        if unmerged.is_empty() {
            let pushed = self.write_git_paths(&args, paths);
            self.accept_at_head(pushed, before.as_ref(), &self.repo.index_path(), paths)?;
        } else {
            self.push_beside_a_conflict(&args, &unmerged, paths)?;
            // What push does to the index at the paths, had it been let (R-441).
            self.write_git_paths(&["reset", "-q"], paths)?;
        }

        let after = self.stash_top();
        Ok(if after == before { None } else { after })
    }

    /// `stash push` refuses while any index entry is unmerged ("needs merge"), whatever the
    /// paths: it rewrites the index. It runs on a scratch copy then, those entries reset to
    /// HEAD; the conflicted files go into the stash as changes to them.
    fn push_beside_a_conflict(
        &self,
        push: &[&str],
        unmerged: &[String],
        paths: &[String],
    ) -> Result<()> {
        const FROM_STDIN: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];
        let before = self.stash_top();
        let scratch = self.index_beside_conflict(unmerged)?;
        let pushed = self.write_git_indexed(
            &scratch.0,
            &[push, &FROM_STDIN[..]].concat(),
            Some(paths.join("\0").as_bytes()),
        );
        self.accept_at_head(pushed, before.as_ref(), &scratch.0, paths)
    }

    /// `stash push` of paths adds them, then reverses their diff to HEAD. With none left — only
    /// the line endings differ, or the file is as in HEAD and the index is not — the stash is
    /// made, nothing remains to be done, and Git still fails: "No valid patches in input".
    fn accept_at_head(
        &self,
        pushed: Result<()>,
        before: Option<&String>,
        index: &std::path::Path,
        paths: &[String],
    ) -> Result<()> {
        pushed.or_else(|err| {
            if self.stash_top().as_ref() != before && self.left_at_head(index, paths) {
                Ok(())
            } else {
                Err(err)
            }
        })
    }

    fn left_at_head(&self, index: &std::path::Path, paths: &[String]) -> bool {
        let mut args = vec!["status", "--porcelain", "-z", "--untracked-files=all", "--"];
        args.extend(paths.iter().map(String::as_str));
        match self.read_indexed(index, &args) {
            Ok(status) => status.stdout.is_empty(),
            Err(err) => {
                tracing::error!(error = ?err, context = "cannot tell what a failed stash left");
                false
            }
        }
    }

    /// Whether `stash` holds the tree it was made on: no edit, staged side or untracked file.
    fn holds_nothing(&self, stash: &str) -> Result<bool> {
        let commit = self.find_commit(stash)?;
        let parents: Vec<gix::ObjectId> = commit.parent_ids().map(|id| id.detach()).collect();
        let [base, index] = parents[..] else {
            return Ok(false);
        };
        let base = self.tree_of(base)?.id;
        Ok(self.tree_of(commit.id)?.id == base && self.tree_of(index)?.id == base)
    }

    fn index_beside_conflict(&self, unmerged: &[String]) -> Result<crate::commit_write::Scratch> {
        let scratch = crate::commit_write::Scratch::beside_index(self, "stash");
        std::fs::copy(self.repo.index_path(), &scratch.0)
            .map_err(|err| GitError::Io(format!("cannot copy the index: {err}")))?;
        let reset = [
            "reset",
            "-q",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ];
        self.write_git_indexed(&scratch.0, &reset, Some(unmerged.join("\0").as_bytes()))?;
        Ok(scratch)
    }

    /// Those of `paths` a stash of paths can take. `stash push` hands them to a `git add` of
    /// its own, which refuses one in neither the index nor the folder — a staged deletion —
    /// after the stash is made, and leaves the edits where they were (R-486).
    pub fn stashable(&self, paths: &[String]) -> Result<Vec<String>> {
        let mut index = None;
        let mut kept = Vec::with_capacity(paths.len());
        for path in paths {
            if std::fs::symlink_metadata(self.root().join(path)).is_ok() {
                kept.push(path.clone());
                continue;
            }
            if index.is_none() {
                index =
                    Some(self.repo.index_or_empty().map_err(|err| {
                        GitError::Internal(format!("cannot read the index: {err}"))
                    })?);
            }
            let name = path.trim_end_matches('/');
            let tracked = index.as_ref().is_some_and(|index| {
                index.entry_by_path(name.into()).is_some()
                    || index
                        .prefixed_entries(format!("{name}/").as_str().into())
                        .is_some()
            });
            if tracked {
                kept.push(path.clone());
            }
        }
        Ok(kept)
    }

    /// Whether a finished command stopped halfway on conflicts: it is one of those that do,
    /// exited 1, and the index now holds unmerged entries. Read from the index, not the
    /// output, so a localized git or a reworded message cannot change the answer.
    pub(crate) fn stopped_on_conflicts(&self, entry: &crate::GitOutput) -> bool {
        crate::outcome::stops_on_conflicts(&entry.command, entry.exit_code)
            && self.has_unmerged_paths()
    }

    pub(crate) fn has_unmerged_paths(&self) -> bool {
        self.unmerged_paths().is_ok_and(|paths| !paths.is_empty())
    }

    /// Read by `gix`, which costs no process: the common case has none.
    pub(crate) fn unmerged_paths(&self) -> Result<Vec<String>> {
        let index = self.current_index()?;
        let mut paths: Vec<String> = index
            .entries()
            .iter()
            .filter(|entry| entry.stage_raw() != 0)
            .map(|entry| entry.path(&index).to_string())
            .collect();
        paths.dedup();
        Ok(paths)
    }

    /// Those of `paths` whose staged side `stash` recorded: its index commit (`^2`) differs
    /// from HEAD at the time (`^1`) there.
    pub fn staged_in_stash(&self, stash: &str, paths: &[String]) -> Result<Vec<String>> {
        let commit = self.find_commit(stash)?;
        let parents: Vec<gix::ObjectId> = commit.parent_ids().map(|id| id.detach()).collect();
        let (Some(&base), Some(&index)) = (parents.first(), parents.get(1)) else {
            return Err(GitError::InvalidState(format!("{stash} is not a stash")));
        };
        let (base, index) = (self.tree_of(base)?, self.tree_of(index)?);
        if base.id() == index.id() {
            return Ok(Vec::new());
        }
        let entry = |tree: &gix::Tree<'_>, path: &str| {
            #[cfg(test)]
            LOOKUPS.set(LOOKUPS.get() + 1);
            tree.lookup_entry_by_path(path)
                .map_err(|err| GitError::Internal(format!("cannot look up {path}: {err}")))
                .map(|entry| entry.map(|entry| (entry.mode(), entry.object_id())))
        };
        let mut staged = Vec::new();
        for path in paths {
            if entry(&base, path)? != entry(&index, path)? {
                staged.push(path.clone());
            }
        }
        Ok(staged)
    }

    /// Puts the staged side `stash` recorded for `paths` back into the index and the
    /// working tree, a deletion included.
    pub fn restore_staged_from(&self, stash: &str, paths: &[String]) -> Result<()> {
        let source = format!("--source={stash}^2");
        self.write_git_paths(&["restore", &source, "--staged", "--worktree"], paths)
    }

    /// A stash that leaves the working tree as it is: `stash create` builds the commit
    /// without touching a file, `stash store` lists it. Untracked files are not in it —
    /// `stash create` has no `--include-untracked` (R-212).
    pub fn stash_keeping_worktree(&self, message: &str) -> Result<()> {
        let created = self.run_git_reading(&["stash", "create", message])?;
        let oid = created.stdout.trim();
        if oid.is_empty() {
            return Err(GitError::InvalidState(
                "there is nothing to stash".to_owned(),
            ));
        }
        // Unnamed, it is listed as `stash push` lists one: by the subject `create` wrote.
        let message = if message.is_empty() {
            self.find_commit(oid)?
                .message()
                .map_err(|err| GitError::Internal(format!("cannot read {oid}: {err}")))?
                .summary()
                .to_string()
        } else {
            message.to_owned()
        };
        self.write_git(&["stash", "store", "--message", &message, oid])
    }

    /// Without `--index` only after a refusal that changed nothing: an attempt that stopped
    /// on a conflict has written its markers, and a retry could only report "needs merge"
    /// in place of git's account of the conflict (INV-05).
    pub fn stash_apply(&self, oid: &str) -> Result<()> {
        let Err(first) = self.write_git(&["stash", "apply", "--index", oid]) else {
            return Ok(());
        };
        let conflicted = self.conflicted_paths().map_or_else(
            |err| {
                tracing::error!(error = ?err, context = "cannot tell whether stash apply left a conflict");
                true
            },
            |paths| !paths.is_empty(),
        );
        if conflicted {
            return Err(first);
        }
        self.write_git(&["stash", "apply", oid])
    }

    /// Whether `--include-untracked` has anything to take. Without one it only makes `stash`
    /// start two more processes of its own and record an empty third parent (R-315).
    fn has_untracked(&self) -> Result<bool> {
        let iter = self
            .status_platform()?
            .untracked_files(gix::status::UntrackedFiles::Collapsed)
            .into_index_worktree_iter(Vec::<gix::bstr::BString>::new())
            .map_err(|err| GitError::Internal(format!("cannot read status: {err}")))?;
        for item in iter {
            let item = item.map_err(|err| GitError::Internal(format!("status failed: {err}")))?;
            if let gix::status::index_worktree::Item::DirectoryContents { entry, .. } = item
                && entry.status == gix::dir::entry::Status::Untracked
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Through `gix`: a spawned `rev-parse` costs tens of milliseconds (R-24).
    pub(crate) fn stash_top(&self) -> Option<String> {
        self.repo
            .find_reference("refs/stash")
            .ok()?
            .peel_to_id()
            .ok()
            .map(|id| id.detach().to_string())
    }
}

impl RepoHandle {
    /// Newest first, matching `stash@{0}`. The stash reflog is the list (R-196).
    pub fn stashes(&self) -> Result<Vec<StashEntry>> {
        Ok(self
            .reflog_of("refs/stash", usize::MAX)?
            .into_iter()
            .map(|line| StashEntry {
                index: u32::try_from(line.position).unwrap_or(u32::MAX),
                oid: line.oid.to_string(),
                message: line.message,
                timestamp: line.author_time,
            })
            .collect())
    }

    pub fn stash_push(&self, options: &StashOptions) -> Result<()> {
        match self.stash_push_if_any(options)? {
            Some(_) => Ok(()),
            None => Err(GitError::InvalidState(
                "there is nothing to stash".to_owned(),
            )),
        }
    }

    /// The new stash's oid, or `None` when git found nothing it stashes — a moved
    /// submodule shows as a change and still leaves nothing to save.
    pub fn stash_push_if_any(&self, options: &StashOptions) -> Result<Option<String>> {
        let untracked = options.include_untracked && self.has_untracked()?;
        self.refuse_stash_over_hidden(untracked, &[])?;
        let mut args = vec!["stash", "push"];
        if untracked {
            args.push("--include-untracked");
        }
        if options.keep_index {
            args.push("--keep-index");
        }
        if !options.message.trim().is_empty() {
            args.push("--message");
            args.push(&options.message);
        }

        let before = self.stash_top();
        self.write_git(&args)?;
        let after = self.stash_top();
        Ok(if after == before { None } else { after })
    }

    /// `pop` drops the entry only after it applied cleanly: git keeps it on a conflict.
    /// `restore_index` puts the staged side back staged, where git can (`--index`).
    pub fn stash_apply_index(&self, oid: &str, pop: bool, restore_index: bool) -> Result<()> {
        if pop {
            return self.stash_pop(oid, restore_index).map(drop);
        }
        self.stash_by_oid(oid)?;
        self.apply_listed_stash(oid, restore_index)
    }

    pub fn stash_pop(&self, oid: &str, restore_index: bool) -> Result<StashEntry> {
        Self::unique_stash(&self.stashes()?, oid)?;
        self.apply_listed_stash(oid, restore_index)?;
        self.stash_drop(oid)
    }

    fn apply_listed_stash(&self, oid: &str, restore_index: bool) -> Result<()> {
        let mut args = vec!["stash", "apply"];
        if restore_index {
            args.push("--index");
        }
        args.push(oid);
        self.write_git(&args)
    }

    /// Stash, check out, apply the stash — what `--autostash` does for rebase and pull — in
    /// one call, so the lane runs it as one operation (R-521). The stash is kept out of the
    /// list while it runs (`refs/cogit/backup`, R-514), so nothing the user sees there shifts
    /// or can be taken by mistake. A refused checkout puts the changes back as they were and
    /// returns the refusal. After the checkout the stash is applied; it joins the list when
    /// it has to stay: the apply did not go cleanly, or `drop_after_clean` is off (R-563).
    pub fn switch_with_autostash(
        &self,
        target: &crate::CheckoutTarget,
        message: &str,
        drop_after_clean: bool,
    ) -> Result<AutostashOutcome> {
        let Some(oid) = self.private_stash(message, self.has_untracked()?, &[])? else {
            return self.checkout(target).map(|()| AutostashOutcome::Restored);
        };
        if let Err(refused) = self.checkout(target) {
            // The tree is back at the commit the stash was taken on, so `--index` applies.
            match self.write_git(&["stash", "apply", "--index", &oid]) {
                Ok(_) => self.forget_backup(&oid),
                Err(err) => {
                    tracing::error!(error = ?err, stash = %oid, context = "autostash: the changes stay in the stash after a refused checkout");
                    return Err(self.recover_private_stash(&oid, refused));
                }
            }
            return Err(refused);
        }
        // A conflict, or files git will not overwrite, is git's own account in the journal;
        // the checkout went through all the same.
        let clean = self.write_git(&["stash", "apply", &oid]).is_ok();
        if clean && drop_after_clean {
            self.forget_backup(&oid);
            return Ok(AutostashOutcome::Restored);
        }
        self.list_stash(&oid)
            .map_err(|err| err.with_recovery(&format!("Changes saved at {BACKUP_REFS}{oid}.")))?;
        Ok(AutostashOutcome::Kept { clean })
    }

    pub fn cherry_pick_with_autostash(&self, commits: &[String]) -> Result<()> {
        if commits.is_empty()
            || self.state()?.is_interrupted_operation()
            || !self.has_tracked_changes()?
        {
            return self.cherry_pick(commits);
        }
        let Some(oid) = self.private_stash("cogit: autostash before cherry-pick", false, &[])?
        else {
            return self.cherry_pick(commits);
        };
        let picked = self.cherry_pick(commits);
        if picked.is_err()
            && !self
                .state()
                .is_ok_and(|state| !state.is_interrupted_operation())
        {
            return picked.map_err(|err| self.recover_private_stash(&oid, err));
        }
        let restored = self.write_git(&["stash", "apply", "--index", &oid]);
        if let Err(err) = restored {
            return Err(self.recover_private_stash(&oid, picked.err().unwrap_or(err)));
        }
        self.forget_backup(&oid);
        picked
    }

    /// A stash kept in `refs/cogit/backup` goes on top of the list, under its own message.
    fn list_stash(&self, oid: &str) -> Result<()> {
        let message = self
            .find_commit(oid)
            .and_then(|commit| {
                commit
                    .message()
                    .map(|message| message.summary().to_string())
                    .map_err(|err| GitError::Internal(format!("cannot read {oid}: {err}")))
            })
            .unwrap_or_else(|err| {
                tracing::error!(error = ?err, stash = %oid, context = "autostash: listed without its message");
                "cogit: autostash".to_owned()
            });
        self.write_git(&["stash", "store", "--message", &message, oid])?;
        self.forget_backup(oid);
        Ok(())
    }

    /// `stash@{n}` is a position that shifts when another stash is made; the oid is not.
    pub(crate) fn stash_by_oid(&self, oid: &str) -> Result<StashEntry> {
        self.stashes()?
            .into_iter()
            .find(|entry| entry.oid == oid)
            .ok_or_else(gone)
    }
    /// Reads a stash through `gix`: applying it to look at it would be the one thing the
    /// user did not ask for (T5.2).
    pub fn stash_contents(&self, index: u32) -> Result<StashContents> {
        // `stash@{n}` rather than `stash list`: the reflog selector resolves inside gix, so
        // looking at a stash costs no process at all.
        let selector = format!("stash@{{{index}}}");
        let id = crate::repo::rev_id(&self.repo, selector.as_str())
            .map_err(|_| GitError::InvalidState(format!("no {selector}")))?;
        let stash = self
            .repo
            .find_commit(id.detach())
            .map_err(|err| GitError::Internal(format!("cannot read {selector}: {err}")))?;

        let parents: Vec<gix::ObjectId> = stash.parent_ids().map(|id| id.detach()).collect();
        let base = *parents
            .first()
            .ok_or_else(|| GitError::InvalidState("a stash without a parent".to_owned()))?;
        let index_rev = *parents.get(1).unwrap_or(&base);
        let untracked_rev = parents.get(2).copied();

        let base_tree = self.tree_of(base)?;
        let worktree = self.files_between_trees(
            &base_tree,
            &self.tree_of(stash.id().detach())?,
            crate::DEFAULT_SIMILARITY,
        )?;
        let staged = self.files_between_trees(
            &base_tree,
            &self.tree_of(index_rev)?,
            crate::DEFAULT_SIMILARITY,
        )?;
        let untracked = match untracked_rev {
            // Against the empty tree: every file in that commit is new by construction.
            Some(oid) => self.files_between_trees(
                &self.repo.empty_tree(),
                &self.tree_of(oid)?,
                crate::DEFAULT_SIMILARITY,
            )?,
            None => Vec::new(),
        };

        Ok(StashContents {
            worktree,
            index: staged,
            untracked,
            base: base.to_string(),
            worktree_rev: stash.id().to_string(),
            index_rev: index_rev.to_string(),
            untracked_rev: untracked_rev.map(|oid| oid.to_string()),
        })
    }
}

#[cfg(test)]
thread_local! {
    static LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn int_autostash_continues_and_restores() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["branch", "topic"]).unwrap();
    f.write_file("file0.txt", "stage\n").unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    f.write_file("file0.txt", "work\n").unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let repo = RepoHandle::open(f.path())
        .unwrap()
        .with_journal(std::sync::Arc::new(move |out| send.send(out).unwrap()));
    crate::children::fail_pipe_for(&["stash", "push", "--message"], false);
    let target = crate::CheckoutTarget::Branch {
        name: "topic".into(),
    };
    assert_eq!(
        repo.switch_with_autostash(&target, "before switch", true)
            .unwrap(),
        AutostashOutcome::Restored
    );
    assert_eq!(
        f.git(&["branch", "--show-current"]).unwrap().trim(),
        "topic"
    );
    assert!(repo.stashes().unwrap().is_empty());
    let record = receive
        .try_iter()
        .find(|e| e.command.contains("stash push"))
        .unwrap();
    assert_eq!(record.severity, crate::Severity::Warning);
    assert!(record.stderr.contains("Incomplete stdout"));
    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "work\n"
    );
}

#[test]
fn int_unlistable_private_stash_names_exact_ref() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("file0.txt", "my work").unwrap();
    std::fs::write(f.git_dir().join("refs/stash.lock"), "busy").unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let oid = repo.backup_before_reset("snapshot").unwrap().unwrap();
    let err = repo.recover_private_stash(&oid, GitError::InvalidState("refused".into()));
    let saved = f
        .git(&["for-each-ref", "--format=%(refname)", "refs/cogit/backup"])
        .unwrap();
    assert!(saved.starts_with(BACKUP_REFS));
    assert!(err.to_string().contains(saved.trim()));
    assert_eq!(
        f.git(&["show", &format!("{}:file0.txt", saved.trim())])
            .unwrap(),
        "my work"
    );
}

#[test]
fn int_apply_is_not_replayed() {
    let f = test_fixtures::with_stashes(1).unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let repo = RepoHandle::open(f.path())
        .unwrap()
        .with_journal(std::sync::Arc::new(move |out| send.send(out).unwrap()));
    let oid = &repo.stashes().unwrap()[0].oid;
    crate::children::fail_pipe_for(&["stash", "apply", "--index"], true);
    repo.stash_apply(oid).unwrap();
    let record = receive.try_recv().unwrap();
    assert_eq!(record.severity, crate::Severity::Warning);
    assert!(record.stderr.contains("Incomplete stderr"));
    assert_eq!(receive.try_iter().count(), 0);
}

#[cfg(unix)]
#[test]
fn int_private_stash_uses_literal_backslash_root() {
    let f = test_fixtures::linear(1).unwrap();
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join(r"a\b");
    for (dir, filter) in [(&root, "selected"), (&outer.path().join("a/b"), "sibling")] {
        f.git(&["clone", "--quiet", ".", dir.to_str().unwrap()])
            .unwrap();
        f.git_in(dir, &["config", "user.name", "Test"]).unwrap();
        f.git_in(dir, &["config", "user.email", "test@example.org"])
            .unwrap();
        f.git_in(
            dir,
            &[
                "config",
                "filter.local.clean",
                &format!("sed s/raw/{filter}/g"),
            ],
        )
        .unwrap();
        std::fs::write(dir.join(".gitattributes"), "file0.txt filter=local\n").unwrap();
        std::fs::write(dir.join("file0.txt"), "raw\n").unwrap();
    }
    let repo = RepoHandle::open(&root).unwrap();
    let oid = repo.backup_before_reset("snapshot").unwrap().unwrap();
    assert_eq!(
        f.git_in(&root, &["show", &format!("{oid}:file0.txt")])
            .unwrap()
            .trim(),
        "selected"
    );
}

#[test]
fn identical_stash_trees_skip_lookups() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("tracked", "before").unwrap();
    f.git(&["add", "tracked"]).unwrap();
    f.commit_staged(2, "tracked").unwrap();
    f.write_file("tracked", "after").unwrap();
    f.git(&["stash", "push"]).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    LOOKUPS.set(0);
    let paths = vec!["tracked".to_owned(); 100];
    assert!(
        repo.staged_in_stash("refs/stash", &paths)
            .unwrap()
            .is_empty()
    );
    assert_eq!(LOOKUPS.get(), 0);
}
