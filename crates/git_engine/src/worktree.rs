use crate::{ConflictKind, FileEntry, FileStatus, GitError, RepoHandle, Result};
use gix::status::index_worktree::{Item as WorktreeItem, RewriteSource};
use gix::status::plumbing::index_as_worktree::{Change as WorktreeChange, EntryStatus};
use gix::status::{Item, UntrackedFiles};
use serde::Deserialize;
use serde::Serialize;
use std::collections::{BTreeSet, HashSet};

/// The four Files-panel toggles that cost extra reading. The rest — untracked, rename
/// sources, directories, index and worktree side by side — are filters over what is already
/// in the list, so the panel applies them itself (doc/modules/M6-staging.md, T6.9).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct WorktreeView {
    pub unchanged: bool,
    pub ignored: bool,
    pub assume_unchanged: bool,
    pub skipped: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeFiles {
    pub staged: Vec<FileEntry>,
    /// Unstaged edits, untracked files and conflicts share one section, as in Git's own
    /// "Changes not staged for commit" plus "Untracked files".
    pub unstaged: Vec<FileEntry>,
    /// The counters and conflicted paths of the same walk, so one read feeds the list and
    /// the header (R-316).
    pub state: crate::WorkingState,
}

impl WorktreeFiles {
    #[must_use]
    pub fn change_counts(&self) -> (u32, u32) {
        let untracked = self
            .unstaged
            .iter()
            .filter(|file| file.status == FileStatus::Untracked)
            .count();
        let changed: std::collections::HashSet<&str> = self
            .staged
            .iter()
            .chain(&self.unstaged)
            .filter(|file| !matches!(file.status, FileStatus::Untracked | FileStatus::Ignored))
            .map(|file| file.path.as_str())
            .collect();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        (count(changed.len()), count(untracked))
    }
}

pub(crate) struct RawRename {
    pub old: gix::bstr::BString,
    pub path: gix::bstr::BString,
    mode: crate::FileMode,
}

impl RepoHandle {
    #[must_use]
    pub fn sparse_checkout(&self) -> bool {
        self.repo
            .config_snapshot()
            .boolean("core.sparseCheckout")
            .unwrap_or(false)
    }

    pub fn worktree_files(&self) -> Result<WorktreeFiles> {
        self.worktree_files_with(WorktreeView::default())
    }

    pub fn worktree_files_with(&self, view: WorktreeView) -> Result<WorktreeFiles> {
        crate::status::past_broken_submodules(self, |skip| self.files_with(view, skip))
    }

    /// `skip_submodules` leaves a submodule's own status unread: the caller asks for it
    /// apart, in parallel (the Remove Worktree scan, R-675).
    pub(crate) fn files_with(
        &self,
        view: WorktreeView,
        skip_submodules: bool,
    ) -> Result<WorktreeFiles> {
        #[cfg(feature = "test-probes")]
        crate::probes::hit(crate::probes::Operation::Status);
        let mut files = WorktreeFiles::default();
        if self.repo.is_bare() {
            return Ok(files);
        }

        let mut platform = self
            .status_platform()?
            .untracked_files(UntrackedFiles::Files);
        if skip_submodules {
            platform = platform.index_worktree_submodules(gix::status::Submodule::Given {
                ignore: gix::submodule::config::Ignore::All,
                check_dirty: false,
            });
        }
        if view.ignored {
            platform = platform.index_worktree_options_mut(|options| {
                if let Some(walk) = options.dirwalk_options.as_mut() {
                    walk.set_emit_ignored(Some(gix::dir::walk::EmissionMode::Matching));
                }
            });
        }

        let iter = platform
            .into_iter(None::<gix::bstr::BString>)
            .map_err(|err| GitError::Internal(format!("cannot read status: {err}")))?;

        let mut dirty_submodules = 0;
        for item in iter {
            let item = item.map_err(|err| GitError::Internal(format!("status failed: {err}")))?;
            dirty_submodules += u32::from(changed_submodule(&item));
            if inert(&item) {
                continue;
            }
            match item {
                Item::TreeIndex(change) => files.staged.push(staged_entry(change)?),
                Item::IndexWorktree(WorktreeItem::Modification {
                    rela_path,
                    status,
                    entry: found,
                    ..
                }) => {
                    if let Some(file_status) = worktree_status(&status) {
                        let mut row =
                            entry_of(path_string(rela_path)?, file_status, mode_of(found.mode));
                        row.mode_change = executable_bit_change(&status, found.mode);
                        row.submodule = submodule_change(&status);
                        row.conflict = conflict_kind(&status);
                        files.unstaged.push(row);
                    }
                }
                Item::IndexWorktree(WorktreeItem::DirectoryContents { entry: found, .. }) => {
                    let status = match found.status {
                        gix::dir::entry::Status::Untracked => FileStatus::Untracked,
                        gix::dir::entry::Status::Ignored(_) if view.ignored => FileStatus::Ignored,
                        _ => continue,
                    };
                    files
                        .unstaged
                        .push(entry(path_string(found.rela_path)?, status));
                }
                Item::IndexWorktree(_) => {}
            }
        }

        // The dirwalk can also report the file a conflict left in the tree as untracked
        // (seen on Linux when one side deleted it); git lists only the conflict.
        let mut conflicted = BTreeSet::new();
        let mut deleted = false;
        let mut untracked = false;
        for file in &files.unstaged {
            match file.status {
                FileStatus::Conflicted => {
                    conflicted.insert(file.path.clone());
                }
                FileStatus::Deleted => deleted = true,
                FileStatus::Untracked => untracked = true,
                _ => {}
            }
        }
        if untracked && !conflicted.is_empty() {
            files.unstaged.retain(|file| {
                file.status != FileStatus::Untracked || !conflicted.contains(&file.path)
            });
            untracked = files
                .unstaged
                .iter()
                .any(|file| file.status == FileStatus::Untracked);
        }
        if deleted && untracked {
            let pairs = self
                .worktree_renames()
                .into_iter()
                .map(|pair| {
                    let mut row = entry_of(path_string(pair.path)?, FileStatus::Renamed, pair.mode);
                    row.old_path = Some(path_string(pair.old)?);
                    row.similarity = Some(100);
                    Ok(row)
                })
                .collect::<Result<Vec<_>>>()?;
            join_renames(&mut files.unstaged, pairs);
        }
        files.state = self.state_of(&files);
        files.state.status.dirty_submodules = dirty_submodules;

        if view.unchanged || view.assume_unchanged || view.skipped {
            self.add_index_entries(&mut files, view)?;
        }

        files.state.exact_paths = files
            .staged
            .iter()
            .chain(&files.unstaged)
            .flat_map(|file| std::iter::once(&file.path).chain(file.old_path.iter()))
            .filter(|name| name.contains('\u{fffd}'))
            .map(|name| name.as_bytes().to_vec())
            .collect();
        files.staged.sort_by(|a, b| a.path.cmp(&b.path));
        files.unstaged.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// What `working_state` counts, from rows already read; ignored rows are not changes.
    fn state_of(&self, files: &WorktreeFiles) -> crate::WorkingState {
        let mut state = crate::WorkingState {
            index_lock: self.index_lock(),
            ..Default::default()
        };
        state.status.staged = u32::try_from(files.staged.len()).unwrap_or(u32::MAX);
        for file in &files.unstaged {
            match file.status {
                FileStatus::Conflicted => {
                    state.status.conflicted += 1;
                    state.conflicted.push(file.path.clone());
                }
                FileStatus::Untracked => state.status.untracked += 1,
                FileStatus::Ignored => {}
                _ => state.status.unstaged += 1,
            }
        }
        state.conflicted.sort();
        state.conflicted.dedup();
        state
    }

    /// The quiet side of the index: files status never mentions because nothing happened to
    /// them, plus the two flags that deliberately silence a file.
    fn add_index_entries(&self, files: &mut WorktreeFiles, view: WorktreeView) -> Result<()> {
        let index = self.current_index()?;
        let sparse = self.sparse_checkout();

        let mentioned: HashSet<&str> = files
            .staged
            .iter()
            .chain(files.unstaged.iter())
            .flat_map(|file| std::iter::once(file.path.as_str()).chain(file.old_path.as_deref()))
            .collect();

        let mut quiet = Vec::new();
        for item in index.entries() {
            use gix::index::entry::Flags;
            let status = if item.flags.contains(Flags::SKIP_WORKTREE) {
                if !view.skipped {
                    continue;
                }
                FileStatus::Skipped
            } else if item.flags.contains(Flags::ASSUME_VALID) {
                if !view.assume_unchanged {
                    continue;
                }
                FileStatus::AssumeUnchanged
            } else {
                if !view.unchanged {
                    continue;
                }
                FileStatus::Unchanged
            };
            let path = std::str::from_utf8(item.path(&index)).map_err(|_| unsupported_path())?;
            if mentioned.contains(path) {
                continue;
            }
            let hidden = status == FileStatus::Skipped
                && sparse
                && std::fs::symlink_metadata(self.root().join(path)).is_err();
            let status = if hidden { FileStatus::Sparse } else { status };
            quiet.push(entry(path.to_owned(), status));
        }
        drop(mentioned);
        if files.unstaged.is_empty() {
            files.unstaged = quiet;
        } else {
            files.unstaged.append(&mut quiet);
        }
        Ok(())
    }

    /// Only needed when the normal walk found both sides of a possible rename. With
    /// rewrites enabled gix opens every untracked file, even when there are no deletions.
    pub(crate) fn worktree_renames(&self) -> Vec<RawRename> {
        match self.read_worktree_renames() {
            Ok(renames) => renames,
            Err(err) => {
                tracing::warn!(error = ?err, "cannot match worktree renames; showing the original changes");
                Vec::new()
            }
        }
    }

    fn read_worktree_renames(&self) -> Result<Vec<RawRename>> {
        let iter = self
            .status_platform()?
            .untracked_files(UntrackedFiles::Files)
            .index_worktree_submodules(None)
            .index_worktree_rewrites(gix::diff::Rewrites {
                percentage: None,
                track_empty: true,
                ..Default::default()
            })
            .into_index_worktree_iter(None::<gix::bstr::BString>)
            .map_err(|err| GitError::Internal(format!("cannot read worktree renames: {err}")))?;
        let mut renames = Vec::new();
        for item in iter {
            let item = item.map_err(|err| {
                GitError::Internal(format!("cannot match worktree renames: {err}"))
            })?;
            let WorktreeItem::Rewrite {
                source:
                    RewriteSource::RewriteFromIndex {
                        source_entry,
                        source_rela_path,
                        ..
                    },
                dirwalk_entry,
                copy: false,
                ..
            } = item
            else {
                continue;
            };
            let source: &gix::bstr::BStr = source_rela_path.as_ref();
            if !gix::path::from_bstr(source).is_ok_and(|path| missing_source(self.root(), &path)) {
                continue;
            }
            renames.push(RawRename {
                old: source_rela_path,
                path: dirwalk_entry.rela_path,
                mode: mode_of(source_entry.mode),
            });
        }
        Ok(renames)
    }
}

/// A restore to a nominally missing path can overwrite a directory or a parent symlink.
fn missing_source(root: &std::path::Path, path: &std::path::Path) -> bool {
    use std::io::ErrorKind::NotFound;
    std::fs::symlink_metadata(root.join(path)).is_err_and(|err| err.kind() == NotFound)
        && path
            .ancestors()
            .skip(1)
            .take_while(|parent| !parent.as_os_str().is_empty())
            .all(
                |parent| match std::fs::symlink_metadata(root.join(parent)) {
                    Ok(meta) => meta.is_dir(),
                    Err(err) => err.kind() == NotFound,
                },
            )
}

/// Apply only pairs whose two sides the status walk saw. Keep unrelated changes and
/// entries whose state changed between the two reads.
fn join_renames(rows: &mut Vec<FileEntry>, renames: Vec<FileEntry>) {
    if renames.is_empty() {
        return;
    }
    let deleted: HashSet<&str> = rows
        .iter()
        .filter(|file| file.status == FileStatus::Deleted)
        .map(|file| file.path.as_str())
        .collect();
    let untracked: HashSet<&str> = rows
        .iter()
        .filter(|file| file.status == FileStatus::Untracked)
        .map(|file| file.path.as_str())
        .collect();
    let paired: Vec<_> = renames
        .into_iter()
        .filter(|file| {
            untracked.contains(file.path.as_str())
                && file
                    .old_path
                    .as_deref()
                    .is_some_and(|old| deleted.contains(old))
        })
        .collect();
    let sources: HashSet<&str> = paired
        .iter()
        .filter_map(|file| file.old_path.as_deref())
        .collect();
    let destinations: HashSet<&str> = paired.iter().map(|file| file.path.as_str()).collect();
    rows.retain(|row| match row.status {
        FileStatus::Deleted => !sources.contains(row.path.as_str()),
        FileStatus::Untracked => !destinations.contains(row.path.as_str()),
        _ => true,
    });
    rows.extend(paired);
}

/// Moves the bytes when they are UTF-8; `to_string` would format them into a new buffer.
pub(crate) fn path_string(path: gix::bstr::BString) -> Result<String> {
    String::from_utf8(path.into()).map_err(|_| unsupported_path())
}

pub(crate) fn unsupported_path() -> GitError {
    GitError::Unavailable(
        "A file name is not valid UTF-8. Rename it in Git before acting on these files.".to_owned(),
    )
}

fn entry(path: String, status: FileStatus) -> FileEntry {
    entry_of(path, status, crate::FileMode::Plain)
}

fn entry_of(path: String, status: FileStatus, mode: crate::FileMode) -> FileEntry {
    FileEntry {
        path,
        old_path: None,
        status,
        mode,
        mode_change: None,
        similarity: None,
        submodule: None,
        conflict: None,
    }
}

/// The index keeps a raw mode: a gitlink is 0o160000, a symlink 0o120000 (R-143, R-180).
fn mode_of(mode: gix::index::entry::Mode) -> crate::FileMode {
    use gix::index::entry::Mode;
    if mode == Mode::COMMIT {
        crate::FileMode::Submodule
    } else if mode == Mode::SYMLINK {
        crate::FileMode::Symlink
    } else if mode == Mode::FILE_EXECUTABLE {
        crate::FileMode::Executable
    } else {
        crate::FileMode::Plain
    }
}

fn staged_entry(change: gix::diff::index::Change) -> Result<FileEntry> {
    use gix::diff::index::Change;
    Ok(match change {
        Change::Addition {
            location,
            entry_mode,
            ..
        } => entry_of(
            path_string(location.into_owned())?,
            FileStatus::Added,
            mode_of(entry_mode),
        ),
        Change::Deletion {
            location,
            entry_mode,
            ..
        } => entry_of(
            path_string(location.into_owned())?,
            FileStatus::Deleted,
            mode_of(entry_mode),
        ),
        Change::Modification {
            location,
            entry_mode,
            previous_entry_mode,
            ..
        } => FileEntry {
            mode_change: (entry_mode != previous_entry_mode).then(|| mode_of(entry_mode)),
            ..entry_of(
                path_string(location.into_owned())?,
                FileStatus::Modified,
                mode_of(entry_mode),
            )
        },
        Change::Rewrite {
            location,
            source_location,
            copy,
            entry_mode,
            ..
        } => FileEntry {
            path: path_string(location.into_owned())?,
            old_path: Some(path_string(source_location.into_owned())?),
            status: if copy {
                FileStatus::Copied
            } else {
                FileStatus::Renamed
            },
            mode: mode_of(entry_mode),
            mode_change: None,
            similarity: None,
            submodule: None,
            conflict: None,
        },
    })
}

/// The mode the file on disk has when only its executable bit differs from the index. A
/// type change (file to symlink) gets none: the `+x` button would stage a plain mode for it.
fn executable_bit_change(
    status: &EntryStatus<(), gix::submodule::Status>,
    indexed: gix::index::entry::Mode,
) -> Option<crate::FileMode> {
    match status {
        EntryStatus::Change(WorktreeChange::Modification {
            executable_bit_changed: true,
            ..
        }) => Some(if indexed == gix::index::entry::Mode::FILE_EXECUTABLE {
            crate::FileMode::Plain
        } else {
            crate::FileMode::Executable
        }),
        _ => None,
    }
}

pub(crate) fn worktree_status(
    status: &EntryStatus<(), gix::submodule::Status>,
) -> Option<FileStatus> {
    match status {
        EntryStatus::Conflict { .. } => Some(FileStatus::Conflicted),
        EntryStatus::Change(WorktreeChange::Removed) => Some(FileStatus::Deleted),
        EntryStatus::Change(_) => Some(FileStatus::Modified),
        // `git add -N`: git lists it as a new file not staged for commit.
        EntryStatus::IntentToAdd => Some(FileStatus::Added),
        EntryStatus::NeedsUpdate(_) => None,
    }
}

fn conflict_kind(status: &EntryStatus<(), gix::submodule::Status>) -> Option<ConflictKind> {
    use gix::status::plumbing::index_as_worktree::Conflict as C;
    let EntryStatus::Conflict { summary, .. } = status else {
        return None;
    };
    Some(match summary {
        C::BothModified => ConflictKind::BothModified,
        C::BothAdded => ConflictKind::BothAdded,
        C::BothDeleted => ConflictKind::BothDeleted,
        C::DeletedByThem => ConflictKind::DeletedByThem,
        C::DeletedByUs => ConflictKind::DeletedByUs,
        C::AddedByUs => ConflictKind::AddedByUs,
        C::AddedByThem => ConflictKind::AddedByThem,
    })
}

/// Nothing Files could do with it: a submodule whose recorded commit did not move (only
/// edits or new files inside, which belong to the submodule's own repository) and a
/// repository nested without a gitlink. SmartGit lists neither; the submodule tree and the
/// Repositories list show their state where they can be opened (doc/12-risks.md).
pub(crate) fn inert(item: &Item) -> bool {
    match item {
        Item::IndexWorktree(WorktreeItem::Modification {
            status: EntryStatus::Change(WorktreeChange::SubmoduleModification(inner)),
            ..
        }) => inner.checked_out_head_id == inner.index_id,
        Item::IndexWorktree(WorktreeItem::DirectoryContents { entry, .. }) => {
            entry.disk_kind == Some(gix::dir::entry::Kind::Repository)
        }
        _ => false,
    }
}

/// A submodule with edits or new files inside: `S<c><m><u>` with `<m>` or `<u>` set and a
/// worktree change in `git status`, which already left out what `submodule.<name>.ignore` and
/// `diff.ignoreSubmodules` ignore.
pub(crate) fn changed_submodule(item: &Item) -> bool {
    let Item::IndexWorktree(WorktreeItem::Modification { status, .. }) = item else {
        return false;
    };
    submodule_change(status).is_some_and(|change| change.modified || change.untracked)
}

fn submodule_change(
    status: &EntryStatus<(), gix::submodule::Status>,
) -> Option<crate::SubmoduleChange> {
    let EntryStatus::Change(WorktreeChange::SubmoduleModification(inner)) = status else {
        return None;
    };
    let mut change = crate::SubmoduleChange {
        new_commits: inner.checked_out_head_id != inner.index_id,
        ..Default::default()
    };
    for item in inner.changes.iter().flatten() {
        match item {
            Item::IndexWorktree(WorktreeItem::DirectoryContents { entry, .. }) => {
                change.untracked |= matches!(entry.status, gix::dir::entry::Status::Untracked);
            }
            _ => change.modified = true,
        }
    }
    Some(change)
}
