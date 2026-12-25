//! The journal of destructive operations and the undo it carries. The means of undoing
//! never leaves this side of the boundary: it can be as large as the change itself.

use crate::{AppState, RepoId};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;

/// What has to be put back to reverse one destructive operation (INV-12).
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Recovery {
    Gitlink {
        path: String,
        index: String,
        stages: String,
    },
    Stash {
        oid: String,
    },
    /// A stash taken off the list: undo lists it again at the place it had, and leaves the
    /// working tree alone.
    DroppedStash {
        entry: git_engine::StashEntry,
    },
    /// Files a discard or a rollback wrote over, each with what it left there: undo puts
    /// back these files alone, from the stash of the work or, had they none, from the index.
    /// Refused once one of them changed.
    Overwritten {
        stash: Option<String>,
        left: Vec<(String, String)>,
    },
    /// A conflict resolved over the working file: undo recreates the conflict where git
    /// can and writes the file back as it was, hand edits included.
    Resolution {
        path: String,
        kept: Option<String>,
        after: Option<String>,
        index: String,
        resolved: bool,
    },
    /// Files deleted to the bin or discarded before the first commit, each kept in the
    /// object store: undo writes them back over what is `left`, once that is unchanged.
    Discarded {
        kept: Vec<git_engine::KeptFile>,
        left: Vec<(String, Option<String>)>,
    },
    /// Files of a stash applied over clean paths: undo writes each one back as it was, or
    /// removes it where there was none, and puts the index of the paths back at `head`.
    StashPaths {
        head: String,
        kept: Vec<(String, Option<git_engine::KeptFile>)>,
        left: Vec<(String, Option<String>)>,
    },
    /// The branch was deleted: undo creates it again, tracking what it tracked.
    Branch {
        name: String,
        oid: String,
        upstream: Option<String>,
    },
    /// The branch still exists and was moved (merge, rebase, cherry-pick): undo moves it
    /// back.
    Moved {
        name: String,
        oid: String,
        /// Where the branch stood right after the operation; `None` while it waits for
        /// Continue. Undo refuses once the branch has moved on.
        after: Option<String>,
        /// The other local branches the operation moved (`rebase.updateRefs`, G-06).
        stacked: Vec<StackedMove>,
    },
    /// HEAD was reset from `oid`; `branch` is `None` when it was detached. A hard reset
    /// also keeps the stash of what it threw away, taken on `oid`.
    Reset {
        branch: Option<String>,
        oid: String,
        mode: git_engine::ResetMode,
        index_at: Option<String>,
        index: Option<String>,
        stash: Option<String>,
        /// Untracked files the reset overwrote, kept in the object store.
        kept: Vec<git_engine::KeptFile>,
        after: Option<String>,
    },
    Tag {
        name: String,
        oid: String,
    },
    /// A tag pointed elsewhere (`after`): undo points it back at the object it had.
    MovedTag {
        name: String,
        oid: String,
        after: String,
    },
    /// A Git-Flow Finish: the branch it deleted (name, tip, upstream), the branches it merged
    /// into and the tag it made. Undo refuses once any of them moved on.
    Finish {
        branch: Option<(String, String, Option<String>)>,
        moved: Vec<StackedMove>,
        tag: Option<(String, String)>,
    },
    /// The patch that was reversed. Undo applies it again, which puts back exactly the
    /// lines that went and leaves the rest of the file alone. `reverse`: the patch was
    /// applied forward (F-948), so undo takes it back out, of the index too when `index`.
    Patch {
        path: String,
        patch: String,
        reverse: bool,
        index: bool,
    },
    StashedHunks {
        stash: String,
        patch: String,
    },
    /// A worktree removed by force: undo adds it back where it was, on its branch or its
    /// commit, and applies the stash of its changes there, not in the owner's tree.
    /// `added`: an Undo has added it and stopped at the stash.
    Worktree {
        path: String,
        checkout: String,
        stash: String,
        added: bool,
    },
    /// The sparse checkout before a change: undo sets it back, or turns it off, and refuses
    /// while a file that would leave the working tree has local changes.
    Sparse {
        before: git_engine::SparseState,
    },
    /// Recorded for the journal, refused by undo: honesty beats a half-working restore.
    None,
}

/// A branch other than the checked-out one that moved with it. While the operation waits
/// for Continue every local branch is listed with `after: None`; settling keeps the moved.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StackedMove {
    pub name: String,
    pub oid: String,
    pub after: Option<String>,
}

/// Where HEAD, and for a rebase every local branch, stood before an operation.
pub(crate) struct Before {
    head: git_engine::Head,
    tips: Vec<(String, String)>,
}

impl Before {
    pub(crate) fn branch_moved(&self, handle: &git_engine::RepoHandle) -> bool {
        matches!((&self.head, handle.head()),
            (git_engine::Head::Branch { name, oid }, Ok(git_engine::Head::Branch { name: current, oid: tip }))
                if *name == current && *oid != tip)
    }

    /// Merges, picks and the graph's own rebase plans move only the checked-out branch;
    /// listing the others would blame them for moves made elsewhere while one waits.
    pub(crate) fn head(handle: &git_engine::RepoHandle) -> Result<Self, git_engine::GitError> {
        Ok(Self {
            head: handle.head()?,
            tips: Vec::new(),
        })
    }

    /// A plain `git rebase` (also under pull and Split) honors `rebase.updateRefs`.
    pub(crate) fn pull(
        handle: &git_engine::RepoHandle,
        method: git_engine::PullMethod,
    ) -> Result<Self, git_engine::GitError> {
        match method {
            git_engine::PullMethod::Merge => Self::head(handle),
            git_engine::PullMethod::Rebase => Self::with_branches(handle),
        }
    }

    pub(crate) fn with_branches(
        handle: &git_engine::RepoHandle,
    ) -> Result<Self, git_engine::GitError> {
        let head = handle.head()?;
        let tips = if handle.updates_rebase_refs() {
            local_tips(handle).unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(Self { head, tips })
    }
}

fn local_tips(handle: &git_engine::RepoHandle) -> Option<Vec<(String, String)>> {
    handle
        .local_branch_tips()
        .inspect_err(|err| {
            tracing::error!(error = ?err, context = "branch tips unreadable; undo covers only the checked-out branch");
        })
        .ok()
}

/// The branches besides `current` that moved since `tips` were read; all of them, unsettled,
/// while the operation waits: a rebase moves the stacked ones only at its end.
fn stacked_since(
    handle: &git_engine::RepoHandle,
    current: &str,
    tips: Vec<(String, String)>,
    finished: bool,
) -> Vec<StackedMove> {
    let others = tips.into_iter().filter(|(name, _)| name != current);
    let mut stacked: Vec<_> = others
        .map(|(name, oid)| StackedMove {
            name,
            oid,
            after: None,
        })
        .collect();
    if finished {
        confirm_stacked(handle, &mut stacked);
    }
    stacked
}

fn confirm_stacked(handle: &git_engine::RepoHandle, stacked: &mut Vec<StackedMove>) {
    if stacked.is_empty() {
        return;
    }
    let moves = handle
        .stacked_by_last_rebase()
        .inspect_err(|err| tracing::error!(?err, "cannot verify secondary branch movements"))
        .unwrap_or_default();
    stacked.retain_mut(|moved| {
        moved.after = moves
            .iter()
            .find(|m| m.branch == moved.name && m.before == moved.oid)
            .map(|m| m.after.clone());
        moved.after.is_some()
    });
}

impl Recovery {
    pub(crate) fn deleted(kept: Vec<git_engine::KeptFile>) -> Self {
        Self::Discarded {
            left: kept.iter().map(|file| (file.path.clone(), None)).collect(),
            kept,
        }
    }

    /// Takes the files an Undo writes over as they are now; returns the ones that were not
    /// as the operation left them.
    fn reread(
        &mut self,
        handle: &git_engine::RepoHandle,
    ) -> Result<Vec<String>, git_engine::GitError> {
        fn take<T: PartialEq>(left: &mut [(String, T)], now: Vec<T>) -> Vec<String> {
            let mut changed = Vec::new();
            for ((path, was), now) in left.iter_mut().zip(now) {
                if *was != now {
                    changed.push(path.clone());
                    *was = now;
                }
            }
            changed
        }
        match self {
            Self::Overwritten { left, .. } => {
                let now = handle.file_states(left.iter().map(|(path, _)| path.clone()))?;
                Ok(take(
                    left,
                    now.into_iter().map(|(_, state)| state).collect(),
                ))
            }
            Self::Discarded { left, .. } | Self::StashPaths { left, .. } => {
                let paths: Vec<String> = left.iter().map(|(path, _)| path.clone()).collect();
                let now = handle.file_hashes(&paths)?;
                Ok(take(left, now))
            }
            _ => Ok(Vec::new()),
        }
    }

    /// The backups (`refs/cogit/backup`) this recovery puts back.
    fn backups(&self) -> Vec<&str> {
        match self {
            Self::Stash { oid } | Self::Worktree { stash: oid, .. } => vec![oid.as_str()],
            Self::Reset { stash, index, .. } => stash
                .iter()
                .chain(index.iter())
                .map(String::as_str)
                .collect(),
            Self::Overwritten { stash, .. } => stash.as_deref().into_iter().collect(),
            Self::DroppedStash { entry } => vec![entry.oid.as_str()],
            Self::Branch { oid, .. } | Self::Tag { oid, .. } | Self::MovedTag { oid, .. } => {
                vec![oid.as_str()]
            }
            Self::Finish { branch, .. } => branch.iter().map(|(_, oid, _)| oid.as_str()).collect(),
            _ => Vec::new(),
        }
    }

    fn kept_blobs(&self) -> Vec<&str> {
        match self {
            Self::Discarded { kept, .. } | Self::Reset { kept, .. } => {
                kept.iter().map(|file| file.oid.as_str()).collect()
            }
            Self::StashPaths { kept, .. } => {
                let files = kept.iter().filter_map(|(_, file)| file.as_ref());
                files.map(|file| file.oid.as_str()).collect()
            }
            Self::Resolution { kept, .. } => kept.as_deref().into_iter().collect(),
            _ => Vec::new(),
        }
    }

    fn required_objects(&self) -> Vec<&str> {
        let mut objects = self.backups();
        objects.extend(self.kept_blobs());
        match self {
            Self::Moved { oid, stacked, .. } => {
                objects.push(oid);
                objects.extend(stacked.iter().map(|each| each.oid.as_str()));
            }
            Self::Reset { oid, .. } => objects.push(oid),
            Self::StashPaths { head, .. } => objects.push(head),
            Self::StashedHunks { stash, .. } => objects.push(stash),
            Self::Worktree { checkout, .. } => objects.push(checkout),
            Self::Finish { moved, .. } => {
                objects.extend(moved.iter().map(|each| each.oid.as_str()));
            }
            _ => {}
        }
        objects
    }
}

/// What the journal shows. The means of undoing stays in `Undoable`, on this side of
/// the boundary: it can be as large as the change itself and the panel never reads it.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SafetyEntry {
    pub id: u32,
    pub repo: RepoId,
    pub description: String,
    pub undoable: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Undoable {
    pub(crate) entry: SafetyEntry,
    recovery: Recovery,
    pending: Option<Pending>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pending {
    state: git_engine::RepoState,
    original: Option<String>,
    merge: Option<String>,
    rebase: Option<(String, String, String, std::time::SystemTime)>,
}

impl Pending {
    pub(crate) fn capture(handle: &git_engine::RepoHandle) -> Option<Self> {
        let state = handle.state().ok()?;
        let rebase = if state == git_engine::RepoState::Rebasing {
            Some(handle.rebase_identity()?)
        } else {
            None
        };
        state.is_interrupted_operation().then(|| Self {
            rebase,
            state,
            original: handle.orig_head(),
            merge: handle.merge_head().map(|id| id.to_string()),
        })
    }
}

impl AppState {
    pub(crate) fn maintenance_undo_blobs(
        &self,
        repos: &std::collections::HashSet<RepoId>,
    ) -> Vec<String> {
        self.safety
            .read()
            .iter()
            .filter(|held| repos.contains(&held.entry.repo))
            .flat_map(|held| {
                let mut objects = held.recovery.kept_blobs();
                if let Recovery::Reset {
                    index: Some(tree), ..
                } = &held.recovery
                {
                    objects.push(tree);
                }
                objects.into_iter().map(str::to_owned)
            })
            .collect()
    }

    pub(crate) fn expire_missing_undo(
        &self,
        repos: &std::collections::HashSet<RepoId>,
        root: &std::path::Path,
    ) {
        let Ok(handle) = git_engine::RepoHandle::open_exact(root) else {
            return;
        };
        for held in self
            .safety
            .write()
            .iter_mut()
            .filter(|held| repos.contains(&held.entry.repo) && held.entry.undoable)
        {
            if held
                .recovery
                .required_objects()
                .into_iter()
                .any(|oid| handle.maintenance_object_missing(oid))
            {
                held.entry.undoable = false;
                held.recovery = Recovery::None;
            }
        }
    }

    /// Lets go of a kept `oid` unless another entry of the journal (not `except`) still
    /// needs it, as two branches deleted at one commit do.
    pub(crate) fn unpin(
        &self,
        handle: &git_engine::RepoHandle,
        repo: RepoId,
        oid: &str,
        except: Option<u32>,
    ) {
        let store = |id| self.get(id).map(|open| open.common_dir);
        let mine = store(repo);
        let shared = self.safety.read().iter().any(|held| {
            Some(held.entry.id) != except
                && held.recovery.backups().contains(&oid)
                && (held.entry.repo == repo || mine.is_some() && store(held.entry.repo) == mine)
        });
        if !shared {
            handle.forget_backup(oid);
        }
    }

    /// Newest first, like the Output panel.
    #[must_use]
    pub fn safety_log(&self) -> Vec<SafetyEntry> {
        let mut log: Vec<SafetyEntry> = self
            .safety
            .read()
            .iter()
            .rev()
            .map(|held| held.entry.clone())
            .collect();
        log.extend(self.remote_safety_log());
        log
    }

    pub fn undo_last(&self, repo: RepoId) -> Result<SafetyEntry, git_engine::GitError> {
        let held = self
            .safety
            .read()
            .iter()
            .rev()
            .find(|held| held.entry.repo == repo && held.entry.undoable)
            .cloned();
        match (held, self.remote(repo)) {
            (Some(held), _) => self.reverse(repo, held),
            (None, Some(remote)) => self.undo_through(repo, &remote, None),
            (None, None) => Err(git_engine::GitError::InvalidState(
                "nothing to undo".to_owned(),
            )),
        }
    }

    /// Any entry, not only the newest: the recoveries are independent restores rather than
    /// a stack, so the order is the user's to choose (T5.7).
    pub fn undo_entry(&self, repo: RepoId, id: u32) -> Result<SafetyEntry, git_engine::GitError> {
        let held = self
            .safety
            .read()
            .iter()
            .find(|held| held.entry.id == id && held.entry.repo == repo && held.entry.undoable)
            .cloned();
        match (held, self.remote(repo)) {
            (Some(held), _) => self.reverse(repo, held),
            (None, Some(remote)) => self.undo_through(repo, &remote, Some(id)),
            (None, None) => Err(git_engine::GitError::InvalidState(format!(
                "no undoable entry {id} here"
            ))),
        }
    }

    fn reverse(&self, repo: RepoId, held: Undoable) -> Result<SafetyEntry, git_engine::GitError> {
        let _quiet = self.quiet(repo);
        let handle = self.handle(repo)?;
        match &held.recovery {
            Recovery::Stash { oid } => handle.stash_apply(oid)?,
            Recovery::DroppedStash { entry } => handle.restore_stash(entry)?,
            Recovery::Overwritten { stash, left } => {
                let saved = reset_backups(None, stash.as_deref(), &[]);
                let paths: Vec<String> = left.iter().map(|(path, _)| path.clone()).collect();
                self.write_files(&handle, &held, &saved, || {
                    handle.restore_files(stash.as_deref(), &paths)
                })?;
            }
            Recovery::Gitlink {
                path,
                index,
                stages,
            } => handle.restore_gitlink(path, index, stages)?,
            Recovery::Resolution {
                path,
                kept,
                after,
                index,
                resolved,
            } => {
                if handle.index_identity(path)? != *index
                    || handle.worktree_identity(path)? != *after
                {
                    return Err(git_engine::GitError::InvalidState(format!(
                        "{path} changed since the conflict was saved. Undo would overwrite later edits."
                    )));
                }
                handle.unresolve(path, kept.as_deref(), *resolved)?;
            }
            Recovery::Discarded { kept, left } => {
                let saved = reset_backups(None, None, kept);
                self.write_files(&handle, &held, &saved, || {
                    handle.write_back_over(kept, left)
                })?;
            }
            Recovery::StashPaths { head, kept, .. } => {
                let files: Vec<_> = kept.iter().filter_map(|(_, file)| file.clone()).collect();
                let saved = reset_backups(None, None, &files);
                self.write_files(&handle, &held, &saved, || {
                    handle.undo_stash_pick(head, kept)
                })?;
            }
            Recovery::Branch {
                name,
                oid,
                upstream,
            } => bring_branch_back(&handle, name, oid, upstream.as_deref())?,
            Recovery::Moved {
                name,
                oid,
                after,
                stacked,
            } => {
                wait_for_the_operation(&handle)?;
                let tip = tip_of(&handle, Some(name));
                let external = tip.as_deref().filter(|tip| {
                    after.is_none()
                        && held.pending.as_ref().is_some_and(|p| {
                            p.state == git_engine::RepoState::Merging
                                && p.merge
                                    .as_deref()
                                    .is_some_and(|other| handle.matches_merge(tip, oid, other))
                        })
                });
                ensure_unmoved(&handle, name, tip.as_deref(), after.as_deref().or(external))?;
                // Checked before anything moves: a refusal leaves every branch as it is.
                // Unsettled (`after: None`) are not known to have moved; deleted stay so.
                let mut others = Vec::new();
                for moved in stacked.iter().filter(|moved| moved.after.is_some()) {
                    if handle.worktree_holding(&moved.name)?.is_some()
                        || matches!(handle.head()?, git_engine::Head::Branch { name, .. } if name == moved.name)
                    {
                        return Err(git_engine::GitError::InvalidState(format!(
                            "{} is checked out. Switch away from it before undoing the rebase.",
                            moved.name
                        )));
                    }
                    let now = handle.branch_tip(&moved.name)?;
                    ensure_unmoved(&handle, &moved.name, Some(&now), moved.after.as_deref())?;
                    others.push((moved, now));
                }
                if let Some(tip) = tip.as_deref() {
                    handle.undo_branch_move(name, tip, oid)?;
                }
                let mut undone = Vec::new();
                let mut failed = None;
                for (moved, now) in others {
                    match handle.put_branch_back(&moved.name, &now, &moved.oid) {
                        Ok(()) => undone.push(StackedMove {
                            name: moved.name.clone(),
                            oid: now,
                            after: Some(moved.oid.clone()),
                        }),
                        Err(err) => failed = failed.or(Some(err)),
                    }
                }
                self.record_undone(repo, &handle, Some(name), tip, oid, undone);
                if let Some(err) = failed {
                    self.safety
                        .write()
                        .retain(|kept| kept.entry.id != held.entry.id);
                    return Err(err);
                }
            }
            Recovery::Reset {
                branch,
                oid,
                mode,
                index_at,
                index,
                stash,
                kept,
                after,
            } => {
                wait_for_the_operation(&handle)?;
                let tip = tip_of(&handle, branch.as_deref());
                ensure_unmoved(
                    &handle,
                    branch.as_deref().unwrap_or("HEAD"),
                    tip.as_deref(),
                    after.as_deref(),
                )?;
                let backups = reset_backups(index.as_deref(), stash.as_deref(), kept);
                undo_reset(
                    &handle,
                    branch.as_deref().zip(after.as_deref()),
                    oid,
                    *mode,
                    index_at.as_deref(),
                    index.is_some() || stash.is_some() || !kept.is_empty(),
                    tip.as_deref() == Some(oid),
                )
                .map_err(|err| with_recovery(err, &backups))?;
                let checkpoint = |remaining: Recovery, backups: &str| {
                    let description = format!("Finish restoring reset. {backups}");
                    self.keep_undoable(held.entry.id, remaining, Some(description));
                };
                if let Err(err) = (|| {
                    if let Some(tree) = index {
                        handle.write_git(&["read-tree", tree])?;
                    }
                    if let Some(saved) = stash {
                        handle.stash_apply(saved)?;
                    }
                    Ok::<(), git_engine::GitError>(())
                })() {
                    let mut remaining = held.recovery.clone();
                    if let Recovery::Reset {
                        after, index_at, ..
                    } = &mut remaining
                    {
                        *after = Some(oid.clone());
                        *index_at = None;
                    }
                    checkpoint(remaining, &backups);
                    return Err(with_recovery(err, &backups));
                }
                for (i, file) in kept.iter().enumerate() {
                    if let Err(err) = handle.write_back(std::slice::from_ref(file)) {
                        let backups = reset_backups(None, None, &kept[i..]);
                        checkpoint(Recovery::deleted(kept[i..].to_vec()), &backups);
                        for id in held.recovery.backups() {
                            self.unpin(&handle, repo, id, Some(held.entry.id));
                        }
                        return Err(with_recovery(err, &backups));
                    }
                }
                self.record_undone(repo, &handle, branch.as_deref(), tip, oid, Vec::new());
            }
            Recovery::Tag { name, oid } => handle.create_tag(&git_engine::TagRequest {
                name: name.clone(),
                target: Some(oid.clone()),
                message: None,
                force: false,
            })?,
            Recovery::MovedTag { name, oid, after } => {
                ensure_tag_unmoved(&handle, name, after)?;
                handle.write_git(&["update-ref", &format!("refs/tags/{name}"), oid, after])?;
            }
            Recovery::Finish { branch, moved, tag } => {
                let mut moved = moved.clone();
                if let Err(err) = undo_finish(&handle, branch.as_ref(), &mut moved, tag.as_ref()) {
                    let remaining = Recovery::Finish {
                        branch: branch.clone(),
                        moved,
                        tag: tag.clone(),
                    };
                    self.keep_undoable(held.entry.id, remaining, None);
                    return Err(err);
                }
            }
            Recovery::Patch {
                patch,
                reverse: false,
                ..
            } => {
                handle.apply_patch_to(patch, false, git_engine::PatchTarget::WorkTree)?;
            }
            Recovery::Patch {
                patch,
                reverse: true,
                index,
                ..
            } => handle.unapply_user_patch(patch, *index)?,
            Recovery::StashedHunks { stash, patch } => handle.unstash_hunks(stash, patch)?,
            Recovery::Worktree {
                path,
                checkout,
                stash,
                added,
            } => {
                let root = std::path::Path::new(path);
                let wanted = git_engine::worktree_path(root);
                let there = handle
                    .worktree_heads()?
                    .into_iter()
                    .find(|each| *added && each.path == wanted && !each.missing);
                if let Some(there) = there {
                    if there.branch.unwrap_or(there.head) != *checkout {
                        return Err(git_engine::GitError::InvalidState(format!(
                            "{path} is no longer on {checkout}, where the changes belong. Switch it back, then undo again."
                        )));
                    }
                } else {
                    handle.add_worktree(path, checkout, false)?;
                }
                let applied = git_engine::RepoHandle::open_exact(root)
                    .and_then(|worktree| worktree.stash_apply(stash));
                if applied.is_err() {
                    let remaining = Recovery::Worktree {
                        path: path.clone(),
                        checkout: checkout.clone(),
                        stash: stash.clone(),
                        added: true,
                    };
                    self.keep_undoable(held.entry.id, remaining, None);
                }
                applied?;
            }
            Recovery::Sparse { before } => {
                handle.sparse_apply(&git_engine::SparseChange::restoring(before))?;
            }
            Recovery::None => {
                return Err(git_engine::GitError::InvalidState(
                    "this operation cannot be undone".to_owned(),
                ));
            }
        }

        for oid in held.recovery.backups() {
            self.unpin(&handle, repo, oid, Some(held.entry.id));
        }
        self.safety
            .write()
            .retain(|kept| kept.entry.id != held.entry.id);
        if matches!(
            held.recovery,
            Recovery::Patch {
                reverse: true,
                index: false,
                ..
            }
        ) && let Err(err) = handle.write_git(&[
            "update-index",
            "-q",
            "--unmerged",
            "--ignore-submodules",
            "--refresh",
        ]) {
            tracing::error!(error = ?err, context = "refresh the index after undoing a worktree patch");
        }
        Ok(held.entry)
    }

    /// Refused while a file is not as the operation left it. What an Undo that stopped
    /// halfway wrote is no later edit, so the entry takes that: Undo can be repeated.
    fn write_files(
        &self,
        handle: &git_engine::RepoHandle,
        held: &Undoable,
        saved: &str,
        write: impl FnOnce() -> Result<(), git_engine::GitError>,
    ) -> Result<(), git_engine::GitError> {
        let mut remaining = held.recovery.clone();
        let changed = remaining.reread(handle)?;
        if !changed.is_empty() {
            let err = git_engine::GitError::InvalidState(format!(
                "{} changed since. Undo would overwrite later edits.",
                crate::named(&changed)
            ));
            return Err(with_recovery(err, saved));
        }
        write().map_err(|err| {
            if remaining.reread(handle).is_ok() {
                self.keep_undoable(held.entry.id, remaining, None);
            }
            with_recovery(err, saved)
        })
    }

    /// What is left to undo of an entry whose Undo stopped halfway.
    fn keep_undoable(&self, id: u32, remaining: Recovery, description: Option<String>) {
        let mut safety = self.safety.write();
        if let Some(item) = safety.iter_mut().find(|item| item.entry.id == id) {
            item.recovery = remaining;
            if let Some(description) = description {
                item.entry.description = description;
            }
        }
    }

    /// For a discard or a rollback, whatever came of it: by now `stash` holds the only copy
    /// of the work. `files` are the ones it could write over.
    pub(crate) fn record_overwritten(
        &self,
        repo: RepoId,
        handle: &git_engine::RepoHandle,
        description: String,
        stash: Option<String>,
        files: Result<std::collections::BTreeSet<String>, git_engine::GitError>,
    ) {
        let recovery = match (files.and_then(|files| handle.file_states(files)), stash) {
            (Ok(left), stash) => Recovery::Overwritten { stash, left },
            (Err(err), stash) => {
                tracing::error!(error = ?err, context = "cannot read what was overwritten; undo applies the whole stash");
                stash.map_or(Recovery::None, |oid| Recovery::Stash { oid })
            }
        };
        self.record(repo, description, recovery);
    }

    pub(crate) fn record(&self, repo: RepoId, description: String, recovery: Recovery) {
        let entry = SafetyEntry {
            id: self.next_entry_id.fetch_add(1, Ordering::Relaxed),
            repo,
            description,
            undoable: !matches!(recovery, Recovery::None),
        };
        tracing::info!(
            repo = repo.0,
            entry = %entry.description,
            undoable = entry.undoable,
            "destructive operation recorded"
        );
        // Checked under the journal's lock: close clears the journal after unregistering,
        // so an entry is either cleared by it or never pushed.
        let pending = if matches!(recovery, Recovery::Moved { after: None, .. }) {
            self.handle(repo)
                .ok()
                .and_then(|handle| Pending::capture(&handle))
        } else {
            None
        };
        let mut safety = self.safety.write();
        if self.repos.read().contains_key(&repo) {
            safety.push(Undoable {
                entry,
                recovery,
                pending,
            });
        } else {
            tracing::info!(
                repo = repo.0,
                "the repository closed meanwhile; not kept for Undo"
            );
        }
    }
}

fn bring_branch_back(
    handle: &git_engine::RepoHandle,
    name: &str,
    oid: &str,
    upstream: Option<&str>,
) -> Result<(), git_engine::GitError> {
    handle.create_branch(name, Some(oid), false)?;
    track_again(handle, name, upstream);
    Ok(())
}

/// `branch -d` took the config section; a remote branch gone since stays gone.
fn track_again(handle: &git_engine::RepoHandle, name: &str, upstream: Option<&str>) {
    if let Some(upstream) = upstream
        && let Err(err) = handle.set_upstream(name, Some(upstream))
    {
        tracing::warn!(error = ?err, branch = %name, "the branch is back without its upstream");
    }
}

fn ensure_tag_unmoved(
    handle: &git_engine::RepoHandle,
    name: &str,
    after: &str,
) -> Result<(), git_engine::GitError> {
    if handle.tag_target(name).as_deref() == Some(after) {
        return Ok(());
    }
    Err(git_engine::GitError::InvalidState(format!(
        "Tag {name} was moved or deleted since. Undo would discard that."
    )))
}

/// Everything is checked before anything moves. The checked-out branch goes first, for git
/// can still refuse it over local changes, and leaves `moved`; the rest go all at once. A
/// failure between the two leaves `moved` with what a repeated Undo has to do.
fn undo_finish(
    handle: &git_engine::RepoHandle,
    branch: Option<&(String, String, Option<String>)>,
    moved: &mut Vec<StackedMove>,
    tag: Option<&(String, String)>,
) -> Result<(), git_engine::GitError> {
    wait_for_the_operation(handle)?;
    let current = match handle.head()? {
        git_engine::Head::Branch { name, .. } => Some(name),
        _ => None,
    };
    let mut changes = Vec::new();
    for each in moved.iter() {
        let tip = tip_of(handle, Some(&each.name));
        ensure_unmoved(handle, &each.name, tip.as_deref(), each.after.as_deref())?;
        if current.as_ref() != Some(&each.name) && handle.worktree_holding(&each.name)?.is_some() {
            return Err(git_engine::GitError::InvalidState(format!(
                "{} is checked out in another working tree.",
                each.name
            )));
        }
        if current.as_ref() != Some(&each.name) {
            let from = each.after.as_deref().unwrap_or_default();
            changes.push(format!(
                "update refs/heads/{} {} {from}",
                each.name, each.oid
            ));
        }
    }
    if let Some((name, oid)) = tag {
        ensure_tag_unmoved(handle, name, oid)?;
        changes.push(format!("delete refs/tags/{name} {oid}"));
    }
    if let Some((name, oid, _)) = branch {
        if handle.branch_tip(name).is_ok() {
            return Err(git_engine::GitError::InvalidState(format!(
                "Branch {name} exists again. Rename it before undoing."
            )));
        }
        changes.push(format!("create refs/heads/{name} {oid}"));
    }
    handle.update_refs(&changes, true)?;
    if let Some(at) = moved
        .iter()
        .position(|each| current.as_ref() == Some(&each.name))
    {
        let from = moved[at].after.as_deref().unwrap_or_default();
        handle.undo_branch_move(&moved[at].name, from, &moved[at].oid)?;
        moved.remove(at);
    }
    handle.update_refs(&changes, false)?;
    if let Some((name, _, upstream)) = branch {
        track_again(handle, name, upstream.as_deref());
    }
    Ok(())
}

/// Git refuses to move a branch under a stopped merge or rebase and says nothing of what to
/// do; aborting on the user's behalf would throw away what they have resolved so far.
fn wait_for_the_operation(handle: &git_engine::RepoHandle) -> Result<(), git_engine::GitError> {
    if handle.state()?.is_interrupted_operation() {
        return Err(git_engine::GitError::InvalidState(
            "an operation is in progress: continue or abort it, then undo".to_owned(),
        ));
    }
    Ok(())
}

/// Soft and mixed never touched the files, so the same mode reverses them exactly; the
/// others go back through `keep`, which refuses rather than overwrites what changed since.
/// A hard reset's stash was taken on the old tip, so it goes back once HEAD is there.
fn undo_reset(
    handle: &git_engine::RepoHandle,
    branch: Option<(&str, &str)>,
    oid: &str,
    mode: git_engine::ResetMode,
    index_at: Option<&str>,
    saved: bool,
    same_tip: bool,
) -> Result<(), git_engine::GitError> {
    use git_engine::{Head, ResetMode};
    let on_it = match (handle.head()?, branch) {
        (Head::Branch { name, .. }, Some((branch, _))) => name == branch,
        (Head::Detached { .. }, None) => true,
        _ => false,
    };
    match (on_it, branch, saved) {
        (true, ..) => {}
        (false, Some((branch, after)), false) => {
            return handle.undo_branch_move(branch, after, oid);
        }
        (false, Some((branch, _)), true) => {
            return Err(git_engine::GitError::InvalidState(format!(
                "check out {branch} to undo its reset: the changes it saved belong there"
            )));
        }
        (false, None, _) => {
            return Err(git_engine::GitError::InvalidState(
                "HEAD is on a branch now; the reset of the detached HEAD cannot be undone here"
                    .to_owned(),
            ));
        }
    }
    let back = match mode {
        ResetMode::Soft | ResetMode::Mixed => mode,
        ResetMode::Hard | ResetMode::Keep | ResetMode::Merge => ResetMode::Keep,
    };
    if mode != ResetMode::Soft {
        handle.verify_reset_index(index_at.unwrap_or("HEAD"))?;
    }
    if let Some(target) = index_at {
        if back == ResetMode::Mixed {
            handle.write_git(&["read-tree", oid])?;
        } else {
            handle.write_git(&["read-tree", "-m", "-u", target, oid])?;
        }
    } else if !same_tip {
        handle.reset(oid, back)?;
    }
    Ok(())
}

/// Where the branch is now; HEAD's commit for `None`.
pub(crate) fn tip_of(handle: &git_engine::RepoHandle, branch: Option<&str>) -> Option<String> {
    match branch {
        Some(name) => handle.branch_tip(name).ok(),
        None => match handle.head() {
            Ok(git_engine::Head::Branch { oid, .. } | git_engine::Head::Detached { oid }) => {
                Some(oid)
            }
            _ => None,
        },
    }
}

/// A move or reset is reversed by putting the branch back, which also takes off whatever
/// was committed on it since: refused unless the branch is where the operation left it.
fn ensure_unmoved(
    handle: &git_engine::RepoHandle,
    label: &str,
    tip: Option<&str>,
    after: Option<&str>,
) -> Result<(), git_engine::GitError> {
    let (Some(tip), Some(after)) = (tip, after) else {
        return Err(git_engine::GitError::InvalidState(format!(
            "Cannot verify where {label} ended up. Undo would risk losing later commits."
        )));
    };
    if tip == after {
        return Ok(());
    }
    let why = if handle.is_ancestor(after, tip).unwrap_or(false) {
        let n = handle.count_commits_between(after, tip).unwrap_or(0);
        format!("{label} has {n} commit(s) made since; undo would take them off it")
    } else {
        format!("{label} moved since; undo would discard where it went")
    };
    Err(git_engine::GitError::InvalidState(why))
}

impl AppState {
    /// A finished merge or rebase commits outside the journal's sight: the entry waiting
    /// for it learns where the branch ended up.
    pub(crate) fn settle_moves(&self, repo: RepoId, pending: Option<Pending>, aborted: bool) {
        let Some(pending) = pending else {
            return;
        };
        let Ok(handle) = self.handle(repo) else {
            return;
        };
        // The branch has not reached its end while the operation waits (a rebase moves it
        // last); the entry keeps `after: None` until a commit or Continue finishes it.
        if handle
            .state()
            .ok()
            .is_none_or(|state| state.is_interrupted_operation())
        {
            return;
        }
        let waiting = {
            let journal = self.safety.read();
            let mut matching = journal
                .iter()
                .filter(|held| held.entry.repo == repo && held.pending.as_ref() == Some(&pending));
            let first = matching.next().cloned();
            if matching.next().is_some() {
                return;
            }
            first
        };
        let Some(mut updated) = waiting else {
            return;
        };
        updated.pending = None;
        if aborted {
            updated.entry.undoable = false;
            updated.recovery = Recovery::None;
        } else if let Recovery::Moved {
            name,
            after,
            stacked,
            oid,
        } = &mut updated.recovery
        {
            if pending
                .rebase
                .as_ref()
                .is_some_and(|(owner, original, onto, _)| {
                    *owner != format!("refs/heads/{name}")
                        || original != oid
                        || !handle.rebase_finished(name, oid, onto)
                })
                || !matches!(handle.head(),Ok(git_engine::Head::Branch{name:current,..}) if current==*name)
            {
                return;
            }
            *after = tip_of(&handle, Some(name));
            confirm_stacked(&handle, stacked);
            updated.entry.description.push_str(&also_moved(stacked));
        }
        let mut safety = self.safety.write();
        if let Some(waiting) = safety.iter_mut().find(|held| {
            held.entry.id == updated.entry.id
                && held.entry.undoable
                && held.pending.as_ref() == Some(&pending)
        }) {
            *waiting = updated;
        }
    }

    /// The undo is a move like any other, so it can be undone too.
    fn record_undone(
        &self,
        repo: RepoId,
        handle: &git_engine::RepoHandle,
        branch: Option<&str>,
        was: Option<String>,
        now: &str,
        stacked: Vec<StackedMove>,
    ) {
        let (Some(branch), Some(was)) = (branch, was) else {
            return;
        };
        if was == now && stacked.is_empty() {
            return;
        }
        self.record(
            repo,
            format!(
                "Undo: put {branch} back at {}{}",
                &now[..now.len().min(8)],
                also_moved(&stacked)
            ),
            Recovery::Moved {
                name: branch.to_owned(),
                oid: was,
                after: tip_of(handle, Some(branch)),
                stacked,
            },
        );
    }
}

/// The recovery of a branch that moved: `after` is read once the operation is over.
pub(crate) fn moved(
    handle: &git_engine::RepoHandle,
    name: String,
    oid: String,
    finished: bool,
) -> Recovery {
    let after = if finished {
        tip_of(handle, Some(&name))
    } else {
        None
    };
    Recovery::Moved {
        name,
        oid,
        after,
        stacked: Vec::new(),
    }
}

/// `moved` for the checked-out branch and every other one the operation took along.
pub(crate) fn moved_from(
    handle: &git_engine::RepoHandle,
    before: Before,
    finished: bool,
) -> Recovery {
    let git_engine::Head::Branch { name, oid } = before.head else {
        return Recovery::None;
    };
    let stacked = stacked_since(handle, &name, before.tips, finished);
    let after = finished.then(|| tip_of(handle, Some(&name))).flatten();
    Recovery::Moved {
        name,
        oid,
        after,
        stacked,
    }
}

pub(crate) fn also_moved_by(recovery: &Recovery) -> String {
    match recovery {
        Recovery::Moved { stacked, .. } => also_moved(stacked),
        _ => String::new(),
    }
}

/// `" (also moved a, b)"` for the journal line; empty when nothing else moved.
fn also_moved(stacked: &[StackedMove]) -> String {
    let names: Vec<&str> = stacked
        .iter()
        .filter(|moved| moved.after.is_some())
        .map(|moved| moved.name.as_str())
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!(" (also moved {})", names.join(", "))
    }
}

pub(crate) fn reset_backups(
    index: Option<&str>,
    stash: Option<&str>,
    kept: &[git_engine::KeptFile],
) -> String {
    let mut notes = Vec::new();
    if let Some(tree) = index {
        notes.push(format!("Saved index: {tree} (git read-tree {tree})."));
    }
    if let Some(id) = stash {
        notes.push(format!(
            "Saved changes: {id} (git stash apply --index {id})."
        ));
    }
    for file in kept {
        notes.push(format!("{}: git cat-file blob {}", file.path, file.oid));
    }
    notes.join(" ")
}

pub(crate) fn retain_blobs<'a>(
    handle: &git_engine::RepoHandle,
    files: impl IntoIterator<Item = (&'a str, &'a str)>,
    err: git_engine::GitError,
) -> git_engine::GitError {
    let mut notes = Vec::new();
    for (path, id) in files {
        if let Err(failure) = handle.pin_for_undo(id) {
            tracing::error!(?failure, path, id, "cannot retain recovery blob");
            notes.push(format!(
                "Could not pin {id}: {failure}. Extract it before garbage collection."
            ));
        }
        notes.push(format!("{path}: git cat-file blob {id}"));
    }
    with_recovery(err, &notes.join(" "))
}

pub(crate) fn with_recovery(err: git_engine::GitError, note: &str) -> git_engine::GitError {
    if note.is_empty() {
        err
    } else {
        crate::operation_context(err, note)
    }
}

#[cfg(all(test, not(feature = "loopback")))]
#[test]
fn files_checkpoint_omits_applied_stash() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "lost", "tracked").unwrap();
    f.git(&["rm", "lost"]).unwrap();
    f.commit_staged(3, "deleted").unwrap();
    f.write_file("lost", "valuable").unwrap();
    f.write_file("file0.txt", "dirty").unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    state
        .reset_to(repo, "HEAD~1", git_engine::ResetMode::Hard)
        .unwrap();
    let id = state.safety_log()[0].id;
    let path = f.path().join("lost");
    let other = path.clone();
    state.tap_commands(Box::new(move |entry| {
        if entry.command.contains("stash apply --index") && entry.exit_code == Some(0) {
            std::fs::write(&other, "external").unwrap();
        }
    }));
    let err = state.undo_entry(repo, id).unwrap_err();
    for note in [err.to_string(), state.safety_log()[0].description.clone()] {
        assert!(note.contains("lost: git cat-file blob"), "{note}");
        assert!(!note.contains("stash apply"), "{note}");
    }
    std::fs::remove_file(&path).unwrap();
    f.write_file("file0.txt", "later").unwrap();
    state.clear_command_log();
    state.undo_entry(repo, id).unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "valuable");
    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "later"
    );
    assert!(
        !state
            .command_log()
            .iter()
            .any(|e| e.command.contains("stash apply"))
    );
}
