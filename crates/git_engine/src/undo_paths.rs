//! Undo of Discard and Roll back by path: the files the operation wrote over go back from
//! its stash, and nothing else that stash recorded does.

use crate::{GitError, RepoHandle, Result};
use gix::index::entry::Flags;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;

/// As `entry_identity` writes a file that is not in conflict; `None` for a folder, and for a
/// submodule, which a stash does not hold.
fn file_at(tree: &gix::Tree<'_>, path: &str) -> Result<Option<String>> {
    Ok(tree
        .lookup_entry_by_path(path)
        .map_err(|err| GitError::Internal(format!("cannot look up {path}: {err}")))?
        .filter(|entry| !entry.mode().is_tree() && !entry.mode().is_commit())
        .map(|entry| {
            let mode = entry.mode().kind().as_octal_str();
            format!("0:{mode}:{};", entry.object_id())
        }))
}

/// Git records a file that a folder of new files replaced as if it were still there.
fn has_folder(tree: &gix::Tree<'_>, path: &str) -> Result<bool> {
    let entry = tree
        .lookup_entry_by_path(path)
        .map_err(|err| GitError::Internal(format!("cannot look up {path}: {err}")))?;
    Ok(entry.is_some_and(|entry| entry.mode().is_tree()))
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(at, _)| &path[..at])
}

/// Which paths an operation on `paths` covers; an empty list is the whole tree.
/// Bytes, for a name that is not UTF-8 matters only inside the scope.
pub(crate) fn within(paths: &[String]) -> impl Fn(&[u8]) -> bool {
    let scope: HashSet<&[u8]> = paths
        .iter()
        .map(|path| path.trim_end_matches('/').as_bytes())
        .collect();
    move |path| {
        let mut slashes = path.iter().enumerate().filter(|(_, byte)| **byte == b'/');
        scope.is_empty()
            || scope.contains(path)
            || slashes.any(|(at, _)| scope.contains(&path[..at]))
    }
}

fn on_disk(file: &Path) -> Result<Option<std::fs::Metadata>> {
    match file.symlink_metadata() {
        Ok(meta) => Ok(Some(meta)),
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(err) => Err(err.into()),
    }
}

impl RepoHandle {
    /// The files `stash` took out of `paths`. Its index side holds everything staged,
    /// whatever paths it was made of.
    pub fn files_in_stash(&self, stash: &str, paths: &[String]) -> Result<BTreeSet<String>> {
        let [base, index, worktree, untracked] = self.stash_trees(stash)?;
        let mut files = self.paths_between(&index, &worktree, |_| true)?;
        let new = self.paths_between(&self.repo.empty_tree(), &untracked, |_| true)?;
        for folder in new.iter().flat_map(|path| ancestors(path)) {
            if file_at(&worktree, folder)?.is_some() {
                files.insert(folder.to_owned());
            }
        }
        files.extend(new);
        files.extend(self.paths_between(&base, &index, within(paths))?);
        Ok(files)
    }

    /// The files of `paths` that a rollback to `rev` changes in a clean tree.
    pub fn files_unlike_head(&self, rev: &str, paths: &[String]) -> Result<BTreeSet<String>> {
        let head = self.tree_of(self.resolve_commit("HEAD")?)?;
        let target = self.tree_of(self.resolve_commit(rev)?)?;
        self.paths_between(&head, &target, within(paths))
    }

    fn paths_between(
        &self,
        before: &gix::Tree<'_>,
        after: &gix::Tree<'_>,
        within: impl Fn(&[u8]) -> bool,
    ) -> Result<BTreeSet<String>> {
        let mut files = BTreeSet::new();
        let mut unreadable = false;
        before
            .changes()
            .map_err(|err| GitError::Internal(format!("cannot start a tree diff: {err}")))?
            .options(|options| {
                options.track_path();
                options.track_rewrites(None);
            })
            .for_each_to_obtain_tree(after, |change| {
                let mode = change.entry_mode();
                if !mode.is_tree() && !mode.is_commit() && within(change.location()) {
                    match std::str::from_utf8(change.location()) {
                        Ok(path) => drop(files.insert(path.to_owned())),
                        Err(_) => unreadable = true,
                    }
                }
                Ok::<_, gix::Error>(std::ops::ControlFlow::Continue(()))
            })
            .map_err(|err| GitError::Internal(format!("cannot compare trees: {err}")))?;
        if unreadable {
            return Err(crate::worktree::unsupported_path());
        }
        Ok(files)
    }

    /// HEAD at the time, the index, the working tree and the untracked files.
    fn stash_trees(&self, stash: &str) -> Result<[gix::Tree<'_>; 4]> {
        let commit = self.find_commit(stash)?;
        let parents: Vec<gix::ObjectId> = commit.parent_ids().map(|id| id.detach()).collect();
        let (Some(&base), Some(&index)) = (parents.first(), parents.get(1)) else {
            return Err(GitError::InvalidState(format!("{stash} is not a stash")));
        };
        Ok([
            self.tree_of(base)?,
            self.tree_of(index)?,
            self.tree_of(commit.id)?,
            match parents.get(2) {
                Some(&untracked) => self.tree_of(untracked)?,
                None => self.repo.empty_tree(),
            },
        ])
    }

    /// Each file with what the index and the disk hold there now.
    pub fn file_states(
        &self,
        paths: impl IntoIterator<Item = String>,
    ) -> Result<Vec<(String, String)>> {
        let paths: Vec<String> = paths.into_iter().collect();
        let index = self.current_index()?;
        let mut entries = index_identities(&index, &paths);
        paths
            .iter()
            .map(|path| {
                let staged = entries.remove(path.as_str()).unwrap_or_default();
                let state = format!("{staged} {}", self.disk_state(path)?);
                Ok((path.clone(), state))
            })
            .collect()
    }

    fn disk_state(&self, path: &str) -> Result<String> {
        let file = self.root().join(path);
        let Some(meta) = on_disk(&file)? else {
            return Ok("absent".to_owned());
        };
        if meta.is_symlink() {
            return Ok(format!("link {}", std::fs::read_link(&file)?.display()));
        }
        if meta.is_dir() {
            return Ok("folder".to_owned());
        }
        #[cfg(unix)]
        let executable = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o100 != 0;
        #[cfg(not(unix))]
        let executable = false;
        let hash = gix::objs::compute_stream_hash(
            self.repo.object_hash(),
            gix::objs::Kind::Blob,
            &mut std::fs::File::open(&file)?,
            meta.len(),
            &mut gix::progress::Discard,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .map_err(|err| GitError::Io(format!("cannot read {path}: {err}")))?;
        Ok(format!(
            "{hash}{}",
            if executable { " executable" } else { "" }
        ))
    }

    /// Puts `paths` back as `stash` recorded them, index side included. Without a stash
    /// they were as the index has them. Refused, before anything is written, when something
    /// else would have to go for a file to come back: git replaces it without a word.
    pub fn restore_files(&self, stash: Option<&str>, paths: &[String]) -> Result<()> {
        let trees = stash.map(|oid| self.stash_trees(oid)).transpose()?;
        let index = self.current_index()?;
        let entries = index_identities(&index, paths);
        // A sparse checkout had none of these on disk; the operation wrote them.
        let sparse = self.sparse_checkout();
        let outside: HashSet<&[u8]> = index
            .entries()
            .iter()
            .filter(|entry| sparse && entry.flags.contains(Flags::SKIP_WORKTREE))
            .map(|entry| -> &[u8] { entry.path(&index) })
            .collect();
        let (mut staged, mut tracked) = (Vec::new(), Vec::new());
        let (mut untracked, mut leaving) = (Vec::new(), HashSet::new());
        for path in paths {
            let outside = outside.contains(path.as_bytes());
            let now = entries.get(path.as_str()).map_or("", String::as_str);
            let Some([_, index, worktree, extra]) = &trees else {
                if now.is_empty() || outside {
                    leaving.insert(path.as_str());
                } else {
                    tracked.push(path.clone());
                }
                continue;
            };
            // The stash records HEAD for a conflicted file: its stages are still in the index.
            let conflicted = !now.is_empty() && !now.starts_with("0:");
            if !conflicted && file_at(index, path)?.unwrap_or_default() != now {
                staged.push(path.clone());
            }
            if file_at(extra, path)?.is_some() {
                untracked.push(path.clone());
                continue;
            }
            match file_at(worktree, path)? {
                Some(was) if !(outside && was == now) && !has_folder(extra, path)? => {
                    tracked.push(path.clone());
                }
                _ => {
                    leaving.insert(path.as_str());
                }
            }
        }
        for path in tracked.iter().chain(&untracked) {
            self.refuse_blocked(path, &leaving)?;
        }

        let source = |side: &str| stash.map(|oid| format!("--source={oid}{side}"));
        let restore = |side: &str, target: &[&str], paths: &[String]| {
            if paths.is_empty() {
                return Ok(());
            }
            let source = source(side);
            let mut args = vec!["restore"];
            args.extend(target);
            args.extend(source.as_deref());
            self.write_git_paths(&args, paths)
        };
        restore("^2", &["--staged"], &staged)?;
        for path in leaving {
            self.remove_with_empty_folders(path)?;
        }
        // Without it git finds no path that carries the skip-worktree flag.
        let worktree = ["--worktree", "--ignore-skip-worktree-bits"];
        restore("", &worktree, &tracked)?;
        restore("^3", &worktree, &untracked)
    }

    fn refuse_blocked(&self, path: &str, leaving: &HashSet<&str>) -> Result<()> {
        let blocked = |by: &str| {
            GitError::InvalidState(format!(
                "{by} is in the way of {path}. Move it before undoing."
            ))
        };
        for folder in ancestors(path) {
            match on_disk(&self.root().join(folder))? {
                None => return Ok(()),
                Some(meta) if meta.is_dir() || leaving.contains(folder) => {}
                Some(_) => return Err(blocked(folder)),
            }
        }
        let mut folders = Vec::new();
        if on_disk(&self.root().join(path))?.is_some_and(|meta| meta.is_dir()) {
            folders.push(path.to_owned());
        }
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(self.root().join(&folder))? {
                let entry = entry?;
                let inner = format!("{folder}/{}", entry.file_name().to_string_lossy());
                if entry.file_type()?.is_dir() {
                    folders.push(inner);
                } else if !leaving.contains(inner.as_str()) {
                    return Err(blocked(&inner));
                }
            }
        }
        Ok(())
    }

    /// As git leaves a deleted file: without the folders it was the last in.
    fn remove_with_empty_folders(&self, path: &str) -> Result<()> {
        let file = self.root().join(path);
        if on_disk(&file)?.is_none_or(|meta| meta.is_dir()) {
            return Ok(());
        }
        std::fs::remove_file(&file)?;
        for folder in file.ancestors().skip(1) {
            if folder == self.root() || std::fs::remove_dir(folder).is_err() {
                break;
            }
        }
        Ok(())
    }
}

/// `entry_identity` of many paths in one pass over the index.
fn index_identities<'a>(
    index: &gix::index::State,
    paths: &'a [String],
) -> HashMap<&'a str, String> {
    use std::fmt::Write as _;
    let wanted: HashMap<&[u8], &str> = paths.iter().map(|p| (p.as_bytes(), p.as_str())).collect();
    let mut found = HashMap::<&str, String>::new();
    for entry in index.entries() {
        let name: &[u8] = entry.path(index);
        if let Some(path) = wanted.get(name) {
            let (stage, mode) = (entry.stage_raw(), entry.mode.bits());
            let _ = write!(
                found.entry(path).or_default(),
                "{stage}:{mode:o}:{};",
                entry.id
            );
        }
    }
    found
}
