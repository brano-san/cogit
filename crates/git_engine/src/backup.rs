use crate::{GitError, RepoHandle, ResetMode, Result};

#[derive(Debug, Default)]
pub struct ResetBackup {
    pub index: Option<String>,
    pub kept: Vec<(String, String)>,
    pub stash: Option<String>,
}

pub(crate) enum BackupTarget<'a> {
    Reset(ResetMode, &'a str),
    Discard(&'a [String]),
    Split(&'a str),
}

impl RepoHandle {
    pub fn backup_reset(&self, mode: ResetMode, target: &str) -> Result<ResetBackup> {
        self.plan_backup(BackupTarget::Reset(mode, target))
    }

    pub(crate) fn plan_backup(&self, operation: BackupTarget<'_>) -> Result<ResetBackup> {
        let mut backup = ResetBackup::default();
        if matches!(operation, BackupTarget::Reset(ResetMode::Soft, _)) {
            return Ok(backup);
        }
        let index = self.current_index()?;
        for entry in index.entries() {
            if entry
                .flags
                .contains(gix::index::entry::Flags::INTENT_TO_ADD)
            {
                return Err(GitError::InvalidState(format!(
                    "Finish staging {} before this operation. Undo cannot preserve intent-to-add.",
                    entry.path(&index)
                )));
            }
        }
        match operation {
            BackupTarget::Discard(paths) => {
                for path in self.unmerged_paths()? {
                    if paths.iter().any(|p| {
                        p == &path || path.starts_with(&format!("{}/", p.trim_end_matches('/')))
                    }) {
                        return Err(GitError::InvalidState(format!(
                            "Resolve {path} before discarding it. A stash cannot preserve its conflict stages."
                        )));
                    }
                }
            }
            BackupTarget::Split(rev) => {
                if let Some(path) = self.untracked_in(rev, &[])?.first() {
                    return Err(GitError::InvalidState(format!(
                        "Splitting would overwrite {path}. Move it out of the working tree first."
                    )));
                }
            }
            BackupTarget::Reset(ResetMode::Mixed | ResetMode::Keep, _) => {
                let tree = self.index_tree_for_reset()?;
                let head = self.tree_of(self.resolve_commit("HEAD")?)?.id().detach();
                if !gix::ObjectId::from_hex(tree.as_bytes()).is_ok_and(|id| id == head) {
                    self.pin_for_undo(&tree)?;
                    backup.index = Some(tree);
                }
            }
            BackupTarget::Reset(mode, target) => {
                let status = self.status()?;
                let staged = status.staged > 0 || status.conflicted > 0;
                if mode == ResetMode::Merge && status.unstaged > 0 && staged {
                    return Err(GitError::InvalidState(
                        "Save your unstaged changes before resetting with Merge alongside staged changes or conflicts.".into()
                    ));
                }
                if mode == ResetMode::Hard {
                    self.refuse_hidden_edits(&[], false)?;
                    let collisions = self.untracked_in(target, &[])?;
                    let blobs = self.keep_files(&collisions)?;
                    backup.kept = collisions.into_iter().zip(blobs).collect();
                }
                if staged || (mode == ResetMode::Hard && status.unstaged > 0) {
                    backup.stash =
                        self.snapshot_reset(&format!("cogit: before reset to {target}"))?;
                }
            }
        }
        Ok(backup)
    }

    pub(crate) fn guard_split_replay(
        &self,
        target: &str,
        head: &str,
        split_trees: &[gix::ObjectId],
    ) -> Result<()> {
        let others = self.run_git_bytes_literal(&["ls-files", "--others", "--directory", "-z"])?;
        if others.is_empty() {
            return Ok(());
        }
        let ignore_case = self.repo.config_snapshot().boolean("core.ignoreCase") == Some(true);
        let key = |path: &[u8]| {
            if ignore_case {
                path.to_ascii_lowercase()
            } else {
                path.to_vec()
            }
        };
        let mut paths = std::collections::HashSet::<Vec<u8>>::new();
        let mut prefixes = std::collections::HashSet::new();
        let mut collect = |before: &gix::Tree<'_>, after: &gix::Tree<'_>| -> Result<()> {
            before
                .changes()
                .map_err(|err| GitError::Internal(format!("Cannot start a tree diff: {err}")))?
                .options(|options| {
                    options.track_path();
                    options.track_rewrites(None);
                })
                .for_each_to_obtain_tree(after, |change| {
                    if !change.entry_mode().is_tree() {
                        let path: &[u8] = change.location();
                        if paths.insert(key(path)) {
                            for (i, &byte) in path.iter().enumerate() {
                                if byte == b'/' {
                                    prefixes.insert(key(&path[..i]));
                                }
                            }
                        }
                    }
                    Ok::<_, gix::Error>(std::ops::ControlFlow::Continue(()))
                })
                .map_err(|err| GitError::Internal(format!("Cannot compare split trees: {err}")))?;
            Ok(())
        };
        let target = self.find_commit(target)?;
        let walk = self
            .repo
            .rev_walk([self.resolve_commit(head)?])
            .with_hidden(target.parent_ids().map(|id| id.detach()))
            .all()
            .map_err(|err| GitError::Internal(format!("Cannot walk split history: {err}")))?;
        for step in walk {
            let info = step
                .map_err(|err| GitError::Internal(format!("Cannot read split history: {err}")))?;
            let tree = self.tree_of(info.id)?;
            if info.parent_ids.is_empty() {
                collect(&self.repo.empty_tree(), &tree)?;
            }
            for parent in info.parent_ids {
                collect(&self.tree_of(parent)?, &tree)?;
            }
        }
        if !split_trees.is_empty() {
            let original = self.tree_of(target.id)?;
            for &id in split_trees {
                if id != original.id().detach() {
                    let part = self.repo.find_tree(id).map_err(|err| {
                        GitError::Internal(format!("Cannot read split tree: {err}"))
                    })?;
                    collect(&original, &part)?;
                }
            }
        }
        for entry in others.split(|&byte| byte == 0).filter(|e| !e.is_empty()) {
            let name = key(entry.strip_suffix(b"/").unwrap_or(entry));
            let clashes = |path: &[u8]| {
                let name = key(path);
                paths.contains(&name)
                    || prefixes.contains(&name)
                    || name
                        .iter()
                        .enumerate()
                        .any(|(i, b)| *b == b'/' && paths.contains(&name[..i]))
            };
            let blocked = if entry.ends_with(b"/")
                && prefixes.contains(&name)
                && !paths.contains(&name)
            {
                let dir = std::str::from_utf8(entry).map_err(|_| {
                    GitError::InvalidState("Cannot check a directory with a non-UTF-8 name.".into())
                })?;
                self.run_git_bytes_literal(&["ls-files", "--others", "-z", "--", dir])?
                    .split(|b| *b == 0)
                    .any(clashes)
            } else {
                clashes(&name)
            };
            if blocked {
                return Err(GitError::InvalidState(format!(
                    "Splitting would overwrite {}. Move it out of the working tree first.",
                    gix::bstr::BStr::new(entry)
                )));
            }
        }
        Ok(())
    }
}
