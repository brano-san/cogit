//! Checkout, branches and tags; a deleted branch or tag is recorded for Undo (M5).

use crate::{AppState, Recovery, RepoId};

impl AppState {
    pub(crate) fn local_checkout(
        &self,
        repo: RepoId,
        target: &git_engine::CheckoutTarget,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.checkout(target)?;

        self.record(
            repo,
            format!("Check out {}", target.described()),
            Recovery::None,
        );
        Ok(())
    }

    pub(crate) fn local_create_branch(
        &self,
        repo: RepoId,
        name: &str,
        start: Option<&str>,
        switch: bool,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.create_branch(name, start, switch)
    }

    pub(crate) fn local_rename_branch(
        &self,
        repo: RepoId,
        from: &str,
        to: &str,
        force: bool,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.rename_branch(from, to, force)
    }

    pub(crate) fn local_set_upstream(
        &self,
        repo: RepoId,
        branch: &str,
        upstream: Option<&str>,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.set_upstream(branch, upstream)
    }

    /// Reaches the server, so it is tracked and journalled like any other network call,
    /// and `stop` can end it.
    pub(crate) fn local_delete_remote_branch(
        &self,
        repo: RepoId,
        remote: &str,
        branch: &str,
        stop: &git_engine::NetworkStop,
        sign_in: Option<&crate::SignIn>,
    ) -> Result<git_engine::RemoteDeletion, git_engine::GitError> {
        let _quiet = self.quiet_briefly(repo);
        let handle = self.handle(repo)?.with_stop(stop.clone());
        self.signed_in(sign_in, |credential| {
            handle.delete_remote_branch(remote, branch, credential)
        })
    }

    pub(crate) fn local_delete_branch(
        &self,
        repo: RepoId,
        name: &str,
        force: bool,
    ) -> Result<git_engine::BranchDeletion, git_engine::GitError> {
        self.remove_branch(repo, name, force, None, format!("Delete branch {name}"))
    }

    /// `title`: its line in the Undo journal. `tip`: kept unless the branch is still there,
    /// so a force delete judged on one commit never takes a newer one.
    pub(crate) fn remove_branch(
        &self,
        repo: RepoId,
        name: &str,
        force: bool,
        tip: Option<&str>,
        title: String,
    ) -> Result<git_engine::BranchDeletion, git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let deleted = handle
            .branches_without_divergence()?
            .into_iter()
            .find(|branch| branch.name == name);
        if tip.is_some_and(|tip| deleted.as_ref().is_none_or(|branch| branch.oid != tip)) {
            return Ok(git_engine::BranchDeletion::NotFullyMerged);
        }
        if let Some(branch) = &deleted {
            handle
                .pin_for_undo(&branch.oid)
                .map_err(|err| crate::backup_failed("deleting a branch", &err))?;
        }
        let unpin = || {
            if let Some(branch) = &deleted {
                self.unpin(&handle, repo, &branch.oid, None);
            }
        };
        if handle.delete_branch(name, force).inspect_err(|_| unpin())?
            == git_engine::BranchDeletion::NotFullyMerged
        {
            unpin();
            return Ok(git_engine::BranchDeletion::NotFullyMerged);
        }

        self.record(
            repo,
            title,
            deleted.map_or(Recovery::None, |branch| Recovery::Branch {
                name: name.to_owned(),
                oid: branch.oid,
                upstream: branch.upstream,
            }),
        );
        Ok(git_engine::BranchDeletion::Deleted)
    }

    pub(crate) fn local_create_tag(
        &self,
        repo: RepoId,
        request: &git_engine::TagRequest,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let name = request.name.trim();
        // The object of an annotated tag has a message and a signature of its own.
        let Some(oid) = handle.tag_target(name).filter(|_| request.force) else {
            return handle.create_tag(request);
        };
        handle
            .pin_for_undo(&oid)
            .map_err(|err| crate::backup_failed("moving a tag", &err))?;
        let created = handle.create_tag(request);
        match handle.tag_target(name) {
            Some(after) if created.is_ok() && after != oid => self.record(
                repo,
                format!("Move tag {name}"),
                Recovery::MovedTag {
                    name: name.to_owned(),
                    oid,
                    after,
                },
            ),
            _ => self.unpin(&handle, repo, &oid, None),
        }
        created
    }

    pub(crate) fn local_delete_remote_tag(
        &self,
        repo: RepoId,
        remote: &str,
        name: &str,
        stop: &git_engine::NetworkStop,
        sign_in: Option<&crate::SignIn>,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet_briefly(repo);
        let handle = self.handle(repo)?.with_stop(stop.clone());
        self.signed_in(sign_in, |credential| {
            handle.delete_remote_tag(remote, name, credential)
        })
    }

    pub(crate) fn local_delete_tag(
        &self,
        repo: RepoId,
        name: &str,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        let oid = handle.tag_target(name);
        if let Some(oid) = &oid {
            handle
                .pin_for_undo(oid)
                .map_err(|err| crate::backup_failed("deleting a tag", &err))?;
        }
        handle.delete_tag(name).inspect_err(|_| {
            if let Some(oid) = &oid {
                self.unpin(&handle, repo, oid, None);
            }
        })?;
        self.record(
            repo,
            format!("Delete tag {name}"),
            oid.map_or(Recovery::None, |oid| Recovery::Tag {
                name: name.to_owned(),
                oid,
            }),
        );
        Ok(())
    }
}
