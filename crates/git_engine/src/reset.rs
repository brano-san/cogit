use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};

/// The five modes of `git reset <commit>`: what happens to the index and the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
    Keep,
    Merge,
}

impl ResetMode {
    fn flag(self) -> &'static str {
        match self {
            Self::Soft => "--soft",
            Self::Mixed => "--mixed",
            Self::Hard => "--hard",
            Self::Keep => "--keep",
            Self::Merge => "--merge",
        }
    }
}

impl RepoHandle {
    pub(crate) fn index_tree_for_reset(&self) -> Result<String> {
        if self.current_index()?.entries().iter().any(|entry| {
            entry.stage_raw() != 0
                || entry
                    .flags
                    .contains(gix::index::entry::Flags::INTENT_TO_ADD)
        }) {
            return Err(GitError::InvalidState(
"Resolve conflicts and finish staging intent-to-add files before resetting the index.".into(),
));
        }
        Ok(self
            .run_git_reading(&["write-tree"])?
            .stdout
            .trim()
            .to_owned())
    }

    pub fn index_matches_tree(&self, tree: &str) -> bool {
        self.index_tree_for_reset().is_ok_and(|id| id == tree)
    }

    pub fn verify_reset_index(&self, revision: &str) -> Result<()> {
        let expected = self
            .tree_of(self.resolve_commit(revision)?)?
            .id()
            .to_string();
        if self.index_tree_for_reset()? != expected {
            return Err(GitError::InvalidState(
                "The index changed since the operation. Undo would overwrite staged changes."
                    .into(),
            ));
        }
        Ok(())
    }

    pub fn reset_target(&self, rev: &str) -> Result<String> {
        let rev = rev.trim();
        if rev.is_empty() || rev.starts_with('-') {
            return Err(GitError::InvalidState(format!("cannot reset to '{rev}'")));
        }
        let oid = match self.resolve_commit(rev) {
            Ok(oid) => oid.to_string(),
            Err(err) => {
                tracing::error!(error = ?err, rev, context = "resolving a reset target through Git");
                let target = format!("{rev}^{{commit}}");
                self.run_git_reading(&["rev-parse", "--verify", "--quiet", &target])?
                    .stdout
                    .trim()
                    .to_owned()
            }
        };
        Ok(oid)
    }

    pub fn reset(&self, rev: &str, mode: ResetMode) -> Result<()> {
        let oid = self.reset_target(rev)?;
        self.write_git(&["reset", mode.flag(), &oid])
    }

    /// Where a local branch is now, as a full hex oid.
    pub fn branch_tip(&self, name: &str) -> Result<String> {
        Ok(self
            .resolve_commit(&format!("refs/heads/{name}"))?
            .to_string())
    }

    /// Every local branch and its tip: with `rebase.updateRefs` a rebase moves any of them.
    pub fn local_branch_tips(&self) -> Result<Vec<(String, String)>> {
        let platform = self
            .repo
            .references()
            .map_err(|err| GitError::Internal(format!("cannot read references: {err}")))?;
        let local = platform
            .local_branches()
            .map_err(|err| GitError::Internal(format!("cannot list local branches: {err}")))?;
        Ok(local
            .filter_map(|reference| {
                let reference = reference
                    .inspect_err(
                        |err| tracing::warn!(error = ?err, "skipping an unreadable branch"),
                    )
                    .ok()?;
                let id = reference.try_id()?;
                Some((
                    reference.name().shorten().to_string(),
                    id.detach().to_string(),
                ))
            })
            .collect())
    }

    pub fn count_commits_between(&self, base: &str, tip: &str) -> Result<usize> {
        let out = self.run_git_reading(&["rev-list", "--count", &format!("{base}..{tip}")])?;
        Ok(out.stdout.trim().parse().unwrap_or(0))
    }

    /// Through `gix`: the graph menu asks on every right-click.
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool> {
        let ancestor = self.resolve_commit(ancestor)?;
        let descendant = self.resolve_commit(descendant)?;
        if ancestor == descendant {
            return Ok(true);
        }
        Ok(self.repo.is_ancestor(ancestor, descendant).unwrap_or(false))
    }

    pub fn files_between(&self, from: &str, to: &str) -> Result<Vec<crate::FileEntry>> {
        let before = self.tree_of(self.resolve_commit(from)?)?;
        let after = self.tree_of(self.resolve_commit(to)?)?;
        self.files_between_trees(&before, &after, crate::DEFAULT_SIMILARITY)
    }

    pub(crate) fn resolve_commit(&self, rev: &str) -> Result<gix::ObjectId> {
        let id = crate::repo::rev_id(&self.repo, rev)
            .map_err(|err| GitError::InvalidState(format!("cannot resolve {rev}: {err}")))?;
        let commit = id
            .object()
            .map_err(|err| GitError::Internal(format!("cannot read {rev}: {err}")))?
            .peel_to_commit()
            .map_err(|err| GitError::InvalidState(format!("{rev} is not a commit: {err}")))?;
        Ok(commit.id)
    }
}
