use crate::{GitError, RepoHandle, Result};
use gix::ObjectId;

impl RepoHandle {
    /// HEAD already contains `rev`. Through `gix`: asked on every selection change (R-210).
    pub fn is_merged_into_head(&self, rev: &str) -> Result<bool> {
        let target = self.resolve_commit(rev)?;
        let Ok(head) = self.repo.head_id() else {
            return Ok(false);
        };
        let head = head.detach();
        if head == target {
            return Ok(true);
        }
        if let Some(reached) = self.reaches_in_process(head, target) {
            return Ok(reached);
        }
        Ok(self.descends(head, target))
    }

    /// Whether `commit` has `ancestor` behind it, or is the same.
    pub(crate) fn descends(&self, commit: ObjectId, ancestor: ObjectId) -> bool {
        commit == ancestor
            || self.repo.is_ancestor(ancestor, commit).unwrap_or_else(|_| {
                self.merge_bases_by_git(ancestor, commit)
                    .is_ok_and(|bases| bases.contains(&ancestor))
            })
    }

    /// For where gix gives up, as it does on a commit with an odd committer line. Out of the
    /// journal: the user asked for no command here.
    pub(crate) fn merge_bases_by_git(
        &self,
        one: ObjectId,
        other: ObjectId,
    ) -> Result<Vec<ObjectId>> {
        let mut command = self.git_process(true);
        // Prints both commits, then `^<base>` each; `merge-base` fails when there is none.
        command.args(["rev-parse", &format!("{one}...{other}")]);
        let output = crate::children::output(&mut command).map_err(crate::runner::not_started)?;
        if !output.status.success() {
            return Err(GitError::Internal(format!(
                "cannot find the merge base: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| ObjectId::from_hex(line.strip_prefix('^')?.as_bytes()).ok())
            .collect())
    }

    /// Merged into HEAD (also by squash or rebase, F-949), upstream deleted on the remote;
    /// not HEAD's nor another worktree's branch, which `git branch -d` would refuse (R-211).
    pub fn merged_gone_branches(
        &self,
        cache: &mut crate::MergeCache,
    ) -> Result<Vec<crate::BranchMerge>> {
        let Ok(head) = self.repo.head_id() else {
            return Ok(Vec::new());
        };
        let branches = self.branches_without_divergence()?;
        let remote: std::collections::HashSet<&str> = branches
            .iter()
            .filter(|branch| branch.kind == crate::BranchKind::Remote)
            .map(|branch| branch.name.as_str())
            .collect();

        let gone: Vec<(&str, gix::ObjectId)> = branches
            .iter()
            .filter(|branch| branch.kind == crate::BranchKind::Local && !branch.is_head)
            .filter(|branch| {
                branch
                    .upstream
                    .as_deref()
                    .is_some_and(|upstream| !remote.contains(upstream))
            })
            // A local upstream was never on the remote to be deleted there.
            .filter(|branch| {
                !<&gix::refs::FullNameRef>::try_from(branch.full_name.as_str())
                    .is_ok_and(|full| self.tracks_local(full))
            })
            .filter_map(|branch| {
                let tip = gix::ObjectId::from_hex(branch.oid.as_bytes()).ok()?;
                Some((branch.name.as_str(), tip))
            })
            .collect();
        if gone.is_empty() {
            return Ok(Vec::new());
        }
        let tips: Vec<gix::ObjectId> = gone.iter().map(|(_, tip)| *tip).collect();
        let kinds =
            self.merge_kinds(head.detach(), &tips, crate::MERGE_SCAN_CAP, cache, &|| {
                false
            })?;
        let mut merged: Vec<crate::BranchMerge> = gone
            .into_iter()
            .zip(kinds)
            .filter_map(|((name, tip), kind)| {
                let kind = kind.filter(|kind| kind.is_merged())?;
                Some(crate::BranchMerge {
                    name: name.to_owned(),
                    oid: tip.to_string(),
                    kind,
                })
            })
            .collect();
        if merged.is_empty() {
            return Ok(merged);
        }

        let held: Vec<String> = self
            .worktree_heads()?
            .into_iter()
            .filter_map(|entry| entry.branch)
            .collect();
        merged.retain(|branch| !held.contains(&branch.name));
        Ok(merged)
    }
}
