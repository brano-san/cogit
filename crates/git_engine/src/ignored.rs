//! Whether a change at a path can show in the panels: not when Git ignores the path and
//! tracks nothing there. Asked for every event of a build, so answers are kept per folder.

use crate::{GitError, RepoHandle, Result};
use gix::bstr::{BStr, ByteSlice};
use gix::index::entry::Mode;
use std::collections::HashSet;
use std::path::Path;

/// The ignore rules and the index as they were when this was made; the owner makes a new
/// one after either may have changed.
pub struct IgnoredPaths {
    repo: gix::Repository,
    index: gix::worktree::IndexPersistedOrInMemory,
    rules: gix::worktree::Stack,
    fold: bool,
    ignored: HashSet<String>,
    open: HashSet<String>,
}

impl std::fmt::Debug for IgnoredPaths {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IgnoredPaths")
            .field("ignored", &self.ignored.len())
            .finish_non_exhaustive()
    }
}

impl RepoHandle {
    pub fn ignored_paths(&self) -> Result<IgnoredPaths> {
        let index = self.current_index()?;
        let rules = self
            .repo
            .excludes(
                &index,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .map_err(|err| GitError::Io(format!("cannot read the ignore rules: {err}")))?
            .detach();
        let fold = self.repo.config_snapshot().boolean("core.ignoreCase") == Some(true);
        Ok(IgnoredPaths {
            repo: self.repo.clone(),
            index,
            rules,
            fold,
            ignored: HashSet::new(),
            open: HashSet::new(),
        })
    }
}

impl IgnoredPaths {
    /// `relative` to the root of the working tree. `false` whenever it cannot be told.
    pub fn covers(&mut self, relative: &Path) -> bool {
        let Some(path) = relative.to_str().filter(|path| !path.is_empty()) else {
            return false;
        };
        let path = path.replace('\\', "/");
        let mut inside = false;
        for (at, _) in path.match_indices('/') {
            let folder = &path[..at];
            if self.ignored.contains(folder) {
                return true;
            }
            if self.open.contains(folder) {
                continue;
            }
            // A submodule has rules of its own.
            if self.is_submodule(folder) {
                return false;
            }
            inside = inside || self.excluded(folder, true);
            if inside && !self.tracked_below(folder) {
                self.ignored.insert(folder.to_owned());
                return true;
            }
            if !inside {
                self.open.insert(folder.to_owned());
            }
        }
        if self.ignored.contains(&path) {
            return true;
        }
        // These change the rules, or what the panels show, even when ignored themselves.
        let name = path.rsplit('/').next().unwrap_or(&path);
        if !inside && (name.starts_with(".git") || name == ".mailmap") {
            return false;
        }
        let is_folder = std::fs::symlink_metadata(self.rules.base().join(&path))
            .is_ok_and(|found| found.is_dir());
        let covered = (inside || self.excluded(&path, is_folder))
            && !self.is_tracked(&path)
            && !self.tracked_below(&path);
        if covered {
            self.ignored.insert(path);
        }
        covered
    }

    fn excluded(&mut self, path: &str, is_folder: bool) -> bool {
        let mode = if is_folder { Mode::DIR } else { Mode::FILE };
        let path: &BStr = path.into();
        match self.rules.at_path(path, Some(mode), &self.repo.objects) {
            Ok(found) => found.is_excluded(),
            Err(err) => {
                tracing::warn!(error = %err, "cannot match a path against the ignore rules");
                false
            }
        }
    }

    fn is_submodule(&self, path: &str) -> bool {
        self.index
            .entry_by_path(path.into())
            .is_some_and(|entry| entry.mode == Mode::COMMIT)
    }

    fn is_tracked(&self, path: &str) -> bool {
        self.index.entry_by_path(path.into()).is_some()
            || (self.fold
                && self.index.entries().iter().any(|entry| {
                    entry
                        .path(&self.index)
                        .eq_ignore_ascii_case(path.as_bytes())
                }))
    }

    fn tracked_below(&self, folder: &str) -> bool {
        let prefix = format!("{folder}/");
        if self.fold {
            return self.index.entries().iter().any(|entry| {
                entry
                    .path(&self.index)
                    .get(..prefix.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()))
            });
        }
        self.index
            .prefixed_entries(prefix.as_bytes().as_bstr())
            .is_some_and(|entries| !entries.is_empty())
    }
}
