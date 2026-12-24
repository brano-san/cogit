//! Operations that rewrite history or replay commits, each recorded for Undo (M4, M12).

use crate::{AppState, Recovery, RepoId, backup_failed, named, short};

enum Replay {
    Pick { autostash: bool },
    Revert,
}

impl AppState {
    pub(crate) fn local_abort_operation(&self, repo: RepoId) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let pending = crate::safety::Pending::capture(&handle);
        handle.abort_operation()?;
        self.settle_moves(repo, pending, true);
        self.record(
            repo,
            "Abort the operation in progress".to_owned(),
            Recovery::None,
        );
        Ok(())
    }

    pub(crate) fn local_remove_index_lock(&self, repo: RepoId) -> Result<(), git_engine::GitError> {
        // Processes that cannot be listed may include git: the lock stays.
        let git_running = match sysinfo::System::new() {
            Ok(mut system) => {
                let count = system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
                lock_in_use(count, &system)
            }
            Err(err) => {
                tracing::error!(error = ?err, context = "list processes before removing index.lock");
                true
            }
        };
        self.handle(repo)?.remove_index_lock(git_running)
    }

    pub(crate) fn local_continue_operation(
        &self,
        repo: RepoId,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let pending = crate::safety::Pending::capture(&handle);
        handle.continue_operation()?;
        self.settle_moves(repo, pending, false);
        Ok(())
    }

    /// Stashes first when the tree is dirty: restoring a past version must not quietly
    /// overwrite work in progress (doc/modules/M12-commit-surgery.md).
    pub(crate) fn local_rollback_to(
        &self,
        repo: RepoId,
        rev: &str,
        paths: &[String],
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let label = if paths.is_empty() {
            "the working tree".to_owned()
        } else {
            named(paths)
        };
        let collide = handle.untracked_in(rev, paths)?;
        if !collide.is_empty() {
            return Err(git_engine::GitError::InvalidState(format!(
                "{} not tracked here, would be overwritten by {}: move or track it first",
                named(&collide),
                short(rev)
            )));
        }
        let hidden = handle.refuse_hidden_rollback(rev, paths)?;
        let mut files = handle.files_unlike_head(rev, paths)?;
        files.retain(|path| !hidden.contains(path));
        let message = format!("cogit: before rollback of {label}");
        // An empty selection is the whole tree: `backup_paths` reads it as "nothing".
        let stashed = if paths.is_empty() {
            handle.backup_before_reset(&message)
        } else {
            handle.backup_paths(paths, &message)
        }
        .map_err(|err| backup_failed("rolling back", &err))?;

        let rolled_back = handle.rollback_to(rev, paths);
        if rolled_back.is_err() && stashed.is_none() && files.is_empty() {
            return rolled_back;
        }
        let files = match &stashed {
            Some(oid) => handle.files_in_stash(oid, paths).map(|stashed| {
                files.extend(stashed);
                files
            }),
            None => Ok(files),
        };
        self.record_overwritten(
            repo,
            &handle,
            format!("Roll back {label} to {}", short(rev)),
            stashed,
            files,
        );
        rolled_back
    }

    /// Only the rows on screen: the whole history would be tens of thousands of tree
    /// comparisons for data nobody looks at (doc/modules/M13-commit-overlap.md).
    pub(crate) fn local_overlap_window(
        &self,
        repo: RepoId,
        base: &str,
        window: &[String],
    ) -> Result<Vec<git_engine::OverlapRow>, git_engine::GitError> {
        self.handle(repo)?.overlap_window(base, window)
    }

    pub(crate) fn local_rebase_progress(
        &self,
        repo: RepoId,
    ) -> Result<Option<git_engine::RebaseProgress>, git_engine::GitError> {
        self.handle(repo)?.rebase_progress()
    }

    /// The steps a running rebase has left, in a new order or with new verbs.
    pub(crate) fn local_edit_rebase_todo(
        &self,
        repo: RepoId,
        steps: &[git_engine::RebaseStep],
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.edit_rebase_todo(steps)
    }

    pub(crate) fn local_rebase_todo(
        &self,
        repo: RepoId,
        base: &str,
    ) -> Result<Vec<git_engine::TodoEntry>, git_engine::GitError> {
        self.handle(repo)?.rebase_todo(base)
    }

    pub(crate) fn local_interactive_rebase(
        &self,
        repo: RepoId,
        base: &str,
        plan: &[git_engine::TodoEntry],
        paused: bool,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let before = crate::safety::Before::head(&handle)?;
        let result = if paused {
            handle.interactive_rebase_paused(base, plan)
        } else {
            handle.interactive_rebase(base, plan)
        };
        self.record_move(
            repo,
            &handle,
            before,
            format!("Interactive rebase onto {}", short(base)),
            &result,
        );
        result
    }

    pub(crate) fn local_fixup_into(
        &self,
        repo: RepoId,
        rev: &str,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let head = handle.head()?;
        let Some((target, base)) = handle.commit_fixup(rev)? else {
            if let Some(after) = crate::safety::tip_of(&handle, None) {
                self.record_amend(repo, "Fix up", head, &after);
            }
            return Ok(());
        };
        let before = crate::safety::Before::head(&handle)?;
        let result = handle.fold_fixup(&target, &base);
        self.record_move(
            repo,
            &handle,
            before,
            format!("Fix up {} with the staged changes", short(rev)),
            &result,
        );
        result
    }

    /// The shared branches that already contain this commit; empty means safe to rewrite.
    pub(crate) fn local_protecting_refs(
        &self,
        repo: RepoId,
        rev: &str,
    ) -> Result<Vec<String>, git_engine::GitError> {
        self.handle(repo)?.protecting_refs(rev)
    }

    pub(crate) fn local_is_published(
        &self,
        repo: RepoId,
        rev: &str,
    ) -> Result<bool, git_engine::GitError> {
        self.handle(repo)?.is_published(rev)
    }

    pub(crate) fn local_unpushed(&self, repo: RepoId) -> Result<Vec<String>, git_engine::GitError> {
        self.handle(repo)?.unpushed()
    }

    pub(crate) fn local_is_merged_into_head(
        &self,
        repo: RepoId,
        rev: &str,
    ) -> Result<bool, git_engine::GitError> {
        self.handle(repo)?.is_merged_into_head(rev)
    }

    pub(crate) fn local_split_off(
        &self,
        repo: RepoId,
        rev: &str,
        paths: &[String],
        message: &str,
        split_first: bool,
    ) -> Result<(), git_engine::GitError> {
        let handle = self.handle(repo)?;
        let protecting = handle.protecting_refs(rev)?;
        if !protecting.is_empty() {
            return Err(git_engine::GitError::InvalidState(format!(
                "{} is on {} — splitting it would rewrite what others already have",
                short(rev),
                protecting.join(", ")
            )));
        }

        let _quiet = self.quiet(repo);
        let before = crate::safety::Before::with_branches(&handle)?;
        handle.split_off(rev, paths, message, split_first)?;

        let recovery = crate::safety::moved_from(&handle, before, true);
        self.record(
            repo,
            format!(
                "Split {} off {}{}",
                named(paths),
                short(rev),
                crate::safety::also_moved_by(&recovery)
            ),
            recovery,
        );
        Ok(())
    }

    pub(crate) fn local_merge(
        &self,
        repo: RepoId,
        autostash: bool,
        options: &git_engine::MergeOptions,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let before = crate::safety::Before::head(&handle)?;
        let result = handle.merge_configured(options, autostash);
        self.record_move(
            repo,
            &handle,
            before,
            format!("Merge {}", options.source),
            &result,
        );
        result
    }

    pub(crate) fn local_merge_octopus(
        &self,
        repo: RepoId,
        autostash: bool,
        options: &git_engine::OctopusOptions,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let before = crate::safety::Before::head(&handle)?;
        let result = handle.merge_octopus_configured(options, autostash);
        self.record_move(
            repo,
            &handle,
            before,
            format!("Merge {}", options.sources.join(", ")),
            &result,
        );
        result
    }

    pub(crate) fn local_rebase(
        &self,
        repo: RepoId,
        options: &git_engine::RebaseOptions,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let before = crate::safety::Before::with_branches(&handle)?;
        let result = handle.rebase(options);
        self.record_move(
            repo,
            &handle,
            before,
            format!("Rebase onto {}", options.onto),
            &result,
        );
        result
    }

    pub(crate) fn local_skip_operation(&self, repo: RepoId) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let pending = crate::safety::Pending::capture(&handle);
        handle.skip_operation()?;
        self.settle_moves(repo, pending, false);
        Ok(())
    }

    pub(crate) fn local_cherry_pick(
        &self,
        repo: RepoId,
        autostash: bool,
        commits: &[String],
    ) -> Result<(), git_engine::GitError> {
        self.replay(repo, commits, Replay::Pick { autostash })
    }

    pub(crate) fn local_revert(
        &self,
        repo: RepoId,
        commits: &[String],
    ) -> Result<(), git_engine::GitError> {
        self.replay(repo, commits, Replay::Revert)
    }

    fn replay(
        &self,
        repo: RepoId,
        commits: &[String],
        operation: Replay,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let before = crate::safety::Before::head(&handle)?;
        let (verb, result) = match operation {
            Replay::Pick { autostash: true } => {
                ("Cherry-pick", handle.cherry_pick_with_autostash(commits))
            }
            Replay::Pick { autostash: false } => ("Cherry-pick", handle.cherry_pick(commits)),
            Replay::Revert => ("Revert", handle.revert(commits)),
        };
        let what = format!("{verb} {} commit(s)", commits.len());
        let moved = result.is_ok()
            || (matches!(operation, Replay::Pick { autostash: true })
                && before.branch_moved(&handle));
        self.record_head_change(repo, &handle, before, what, moved);
        result
    }

    /// Recorded when the branch moved, and also when the operation stopped on a conflict:
    /// the user finishes that one later, by Continue or by a commit, and Undo must still
    /// know where the branch was before it began (INV-12).
    pub(crate) fn record_move<T>(
        &self,
        repo: RepoId,
        handle: &git_engine::RepoHandle,
        before: crate::safety::Before,
        what: String,
        result: &Result<T, git_engine::GitError>,
    ) {
        self.record_head_change(repo, handle, before, what, result.is_ok());
    }

    fn record_head_change(
        &self,
        repo: RepoId,
        handle: &git_engine::RepoHandle,
        before: crate::safety::Before,
        what: String,
        moved: bool,
    ) {
        // An `edit` stop is not an error, yet the branch has not reached its end either.
        let stopped = handle
            .state()
            .is_ok_and(|state| state.is_interrupted_operation());
        if !moved && !stopped {
            return;
        }
        let recovery = crate::safety::moved_from(handle, before, !stopped);
        let what = what + &crate::safety::also_moved_by(&recovery);
        self.record(repo, what, recovery);
    }
}

fn lock_in_use(count: usize, system: &sysinfo::System) -> bool {
    let pid = sysinfo::Pid::from_u32(std::process::id());
    if count == 0 || system.process(pid).is_none() {
        tracing::error!(count, ?pid, "incomplete process list; keeping index.lock");
        return true;
    }
    system.processes().values().any(|p| {
        let name = p.name().to_string_lossy().to_ascii_lowercase();
        name == "git" || name == "git.exe"
    })
}

#[test]
fn incomplete_scan_keeps_index_lock() {
    let empty = sysinfo::System::new().unwrap();
    assert!(lock_in_use(0, &empty));
    assert!(lock_in_use(1, &empty));
}
