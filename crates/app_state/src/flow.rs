//! Git Flow over the engine's flow commands, with Undo for a finished branch (M8).

use crate::{AppState, Recovery, RepoId, safety::StackedMove};

impl AppState {
    pub(crate) fn local_flow_status(
        &self,
        repo: RepoId,
    ) -> Result<git_engine::FlowStatus, git_engine::GitError> {
        self.handle(repo)?.flow_status()
    }

    pub(crate) fn local_flow_init(
        &self,
        repo: RepoId,
        config: &git_engine::FlowConfig,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.flow_init(config)
    }

    pub(crate) fn local_flow_start(
        &self,
        repo: RepoId,
        kind: git_engine::FlowKind,
        name: &str,
    ) -> Result<String, git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.flow_start(kind, name)
    }

    /// Destructive: the branch is deleted once it is folded back. Undo restores it and takes
    /// back the merges and the tag, also those of a Finish that stopped halfway.
    pub(crate) fn local_flow_finish(
        &self,
        repo: RepoId,
        kind: git_engine::FlowKind,
        name: &str,
        tag: Option<&str>,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let status = handle.flow_status()?;
        let config = status.config;
        let full = match kind {
            git_engine::FlowKind::Feature => format!("{}{name}", config.feature),
            git_engine::FlowKind::Release => format!("{}{name}", config.release),
            git_engine::FlowKind::Hotfix => format!("{}{name}", config.hotfix),
        };
        // From the branch list, as `delete_branch` does: `rev-parse <name>` would prefer a
        // tag of the same name.
        let finished = handle
            .branches_without_divergence()?
            .into_iter()
            .find(|branch| branch.name == full);
        let tips: Vec<(String, String)> = [config.develop, config.main]
            .into_iter()
            .filter_map(|name| handle.branch_tip(&name).ok().map(|oid| (name, oid)))
            .collect();
        let new_tag = tag.filter(|tag| handle.tag_target(tag).is_none());

        // Once Undo takes the merge back, nothing else holds the branch's commits.
        if let Some(branch) = &finished {
            handle
                .pin_for_undo(&branch.oid)
                .map_err(|err| crate::backup_failed("finishing a branch", &err))?;
        }

        let result = handle.flow_finish(kind, name, tag);
        let branch = finished.and_then(|branch| {
            if handle.branch_tip(&branch.name).is_err() {
                return Some((branch.name, branch.oid, branch.upstream));
            }
            self.unpin(&handle, repo, &branch.oid, None);
            None
        });

        let moved: Vec<StackedMove> = tips
            .into_iter()
            .map(|(name, oid)| StackedMove {
                after: handle.branch_tip(&name).ok(),
                name,
                oid,
            })
            .filter(|moved| moved.after.as_ref() != Some(&moved.oid))
            .collect();
        if result.is_err() && moved.is_empty() {
            return result;
        }
        let recovery = Recovery::Finish {
            branch,
            moved,
            tag: new_tag.and_then(|tag| Some((tag.to_owned(), handle.tag_target(tag)?))),
        };
        self.record(repo, format!("Finish {full}"), recovery);
        result
    }
}
