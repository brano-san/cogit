//! What the graph and Branches context menus run beyond the toolbar's operations.

use crate::{AppState, Recovery, RepoId, short};
use git_engine::{GitError, ResetMode};
use serde::{Deserialize, Serialize};

/// ORIG_HEAD against HEAD, for the confirmation before Undo Last Merge / Rebase / Reset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UndoRewrite {
    pub orig: String,
    pub head: String,
    /// Staged or unstaged changes in tracked files.
    pub dirty: bool,
    /// Other branches the last rebase moved with `rebase.updateRefs`; they go back too (R-948).
    pub stacked: Vec<String>,
}

impl AppState {
    /// A hard reset stashes the tracked changes it would destroy first, so Undo can bring
    /// them back; the commits it leaves behind stay reachable as lost commits.
    pub(crate) fn local_reset_to(
        &self,
        repo: RepoId,
        rev: &str,
        mode: ResetMode,
    ) -> Result<(), GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let (branch, before) = match handle.head()? {
            git_engine::Head::Branch { name, oid } => (Some(name), oid),
            git_engine::Head::Detached { oid } => (None, oid),
            git_engine::Head::Unborn { .. } => {
                return Err(GitError::InvalidState(
                    "there is no commit to reset yet".to_owned(),
                ));
            }
        };
        let from = format!(
            "{} from {}",
            branch.as_deref().unwrap_or("HEAD"),
            short(&before)
        );

        let target = handle.reset_target(rev)?;
        let git_engine::ResetBackup {
            index,
            kept,
            stash: stashed,
        } = handle.backup_reset(mode, &target)?;
        if let Err(err) = handle.reset(&target, mode) {
            let tip = crate::safety::tip_of(&handle, branch.as_deref());
            let unchanged = tip.as_deref() == Some(&before);
            if mode == ResetMode::Soft && unchanged {
                return Err(err);
            }
            let mut kept = kept;
            if unchanged {
                kept.retain(|file| {
                    let now = handle.file_hashes(std::slice::from_ref(&file.path));
                    !now.is_ok_and(|now| now == [Some(file.oid.clone())])
                });
            }
            let at_target = mode == ResetMode::Soft || handle.verify_reset_index(&target).is_ok();
            if unchanged && !at_target && kept.is_empty() && stashed.is_none() {
                if let Some(tree) = &index {
                    if handle.index_matches_tree(tree) {
                        self.unpin(&handle, repo, tree, None);
                        return Err(err);
                    }
                } else if handle.verify_reset_index(&before).is_ok() {
                    return Err(err);
                }
            }
            let note = crate::safety::reset_backups(index.as_deref(), stashed.as_deref(), &kept);
            let after = tip.filter(|s| at_target && (s == &target || s == &before));
            let restore_checkout = unchanged && target != before;
            self.record(
                repo,
                format!("Recover failed reset of {from}. {note}"),
                Recovery::Reset {
                    branch,
                    oid: before,
                    mode,
                    index,
                    stash: stashed,
                    kept,
                    after,
                    index_at: restore_checkout.then_some(target),
                },
            );
            return Err(crate::safety::with_recovery(err, &note));
        }
        let moved = before != target;
        let recovery = if moved || index.is_some() || stashed.is_some() || !kept.is_empty() {
            Recovery::Reset {
                after: Some(target),
                index_at: None,
                index,
                branch,
                oid: before,
                mode,
                stash: stashed,
                kept,
            }
        } else {
            Recovery::None
        };
        self.record(
            repo,
            format!("Reset {from} to {} ({})", short(rev), mode_name(mode)),
            recovery,
        );
        Ok(())
    }

    /// What Undo Last Merge / Rebase / Reset would go back to; `None` while `ORIG_HEAD` is missing.
    pub(crate) fn local_undo_rewrite_info(
        &self,
        repo: RepoId,
    ) -> Result<Option<UndoRewrite>, GitError> {
        let handle = self.handle(repo)?;
        let Some(orig) = handle.orig_head() else {
            return Ok(None);
        };
        let head = match handle.head()? {
            git_engine::Head::Branch { oid, .. } | git_engine::Head::Detached { oid } => oid,
            git_engine::Head::Unborn { .. } => return Ok(None),
        };
        let status = handle.status()?;
        let stacked = handle
            .stacked_by_last_rebase()?
            .into_iter()
            .map(|moved| moved.branch)
            .collect();
        Ok(Some(UndoRewrite {
            orig,
            head,
            dirty: status.staged > 0 || status.unstaged > 0 || status.conflicted > 0,
            stacked,
        }))
    }

    /// `reset --keep ORIG_HEAD`: like `--merge` it moves the branch back, and unlike it keeps
    /// staged changes too. Git refuses, changing nothing, when a file the move rewrites has
    /// local changes.
    pub(crate) fn local_undo_rewrite(&self, repo: RepoId) -> Result<(), GitError> {
        let info = self.undo_rewrite_info(repo)?.ok_or_else(|| {
            GitError::InvalidState(
                "there is no merge, rebase or reset to undo: ORIG_HEAD is missing".to_owned(),
            )
        })?;
        if info.orig == info.head {
            return Err(GitError::InvalidState(
                "ORIG_HEAD is where HEAD already is: there is nothing to undo".to_owned(),
            ));
        }
        // Read before the reset: it is the newest move of the current branch that names them.
        let stacked = self.handle(repo)?.stacked_by_last_rebase()?;
        self.reset_to(repo, "ORIG_HEAD", ResetMode::Keep)?;
        let handle = self.handle(repo)?;
        let mut left = Vec::new();
        for moved in stacked {
            if let Err(err) = handle.put_branch_back(&moved.branch, &moved.after, &moved.before) {
                tracing::warn!(branch = %moved.branch, error = %err, "a stacked branch stayed");
                left.push(moved.branch);
            }
        }
        if left.is_empty() {
            Ok(())
        } else {
            Err(GitError::InvalidState(format!(
                "the current branch went back, but {} moved since the rebase and stayed where it is",
                left.join(", ")
            )))
        }
    }

    pub(crate) fn local_is_ancestor(
        &self,
        repo: RepoId,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool, GitError> {
        self.handle(repo)?.is_ancestor(ancestor, descendant)
    }

    pub(crate) fn local_compare_files(
        &self,
        repo: RepoId,
        from: &str,
        to: &str,
    ) -> Result<Vec<git_engine::FileEntry>, GitError> {
        self.handle(repo)?.files_between(from, to)
    }

    pub(crate) fn local_tag_name_problem(
        &self,
        repo: RepoId,
        name: &str,
    ) -> Result<Option<String>, GitError> {
        self.handle(repo)?.tag_name_problem(name)
    }

    pub(crate) fn local_tag_message(
        &self,
        repo: RepoId,
        name: &str,
    ) -> Result<Option<String>, GitError> {
        self.handle(repo)?.tag_message(name)
    }

    pub(crate) fn local_rename_tag(
        &self,
        repo: RepoId,
        from: &str,
        to: &str,
    ) -> Result<(), GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.rename_tag(from, to)?;
        self.record(repo, format!("Rename tag {from} to {to}"), Recovery::None);
        Ok(())
    }

    pub(crate) fn local_branch_reflog(
        &self,
        repo: RepoId,
        branch: &str,
    ) -> Result<Vec<git_engine::ReflogEntry>, GitError> {
        self.handle(repo)?.reflog_for(branch, 500)
    }

    pub(crate) fn local_restore_branch(
        &self,
        repo: RepoId,
        branch: &str,
        oid: &str,
    ) -> Result<(), GitError> {
        self.put_branch(repo, branch, oid, "Restore")
    }

    pub(crate) fn local_move_branch(
        &self,
        repo: RepoId,
        branch: &str,
        oid: &str,
    ) -> Result<(), GitError> {
        self.put_branch(repo, branch, oid, "Move")
    }

    fn put_branch(
        &self,
        repo: RepoId,
        branch: &str,
        oid: &str,
        verb: &str,
    ) -> Result<(), GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let before = handle.restore_branch(branch, oid)?;
        self.record(
            repo,
            format!(
                "{verb} {branch} to {} (was at {})",
                short(oid),
                short(&before)
            ),
            crate::safety::moved(&handle, branch.to_owned(), before, true),
        );
        Ok(())
    }

    pub(crate) fn local_noted_commits(&self, repo: RepoId) -> Result<Vec<String>, GitError> {
        Ok(self.handle(repo)?.noted_commits())
    }

    pub(crate) fn local_commit_notes(
        &self,
        repo: RepoId,
        rev: &str,
    ) -> Result<Vec<git_engine::CommitNote>, GitError> {
        self.handle(repo)?.commit_notes(rev)
    }

    pub(crate) fn local_set_note(
        &self,
        repo: RepoId,
        rev: &str,
        text: &str,
    ) -> Result<(), GitError> {
        self.handle(repo)?.set_note(rev, text)
    }

    pub(crate) fn local_rename_stash(
        &self,
        repo: RepoId,
        oid: &str,
        message: &str,
    ) -> Result<(), GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.rename_stash(oid, message)
    }

    pub(crate) fn local_edit_author(
        &self,
        repo: RepoId,
        rev: &str,
        name: &str,
        email: &str,
    ) -> Result<(), GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let before = handle.head()?;
        handle.edit_author(rev, name, email)?;
        let (was, recovery) = match before {
            git_engine::Head::Branch { name, oid } => (
                format!(" ({name} was at {})", short(&oid)),
                crate::safety::moved(&handle, name, oid, true),
            ),
            git_engine::Head::Detached { oid } => {
                (format!(" (HEAD was at {})", short(&oid)), Recovery::None)
            }
            git_engine::Head::Unborn { .. } => (String::new(), Recovery::None),
        };
        self.record(
            repo,
            format!("Edit the author of {}{was}", short(rev)),
            recovery,
        );
        Ok(())
    }
}

fn mode_name(mode: ResetMode) -> &'static str {
    match mode {
        ResetMode::Soft => "soft",
        ResetMode::Mixed => "mixed",
        ResetMode::Hard => "hard",
        ResetMode::Keep => "keep",
        ResetMode::Merge => "merge",
    }
}
