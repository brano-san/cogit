//! The Files panel's context menus beyond staging (#40, #41).

use crate::{FileStatus, GitError, Head, RepoHandle, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum IndexFlag {
    AssumeUnchanged,
    SkipWorktree,
}

/// `None` where the file is absent; every side `None` when any of them is not text.
#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct IndexEditorSides {
    pub head: Option<String>,
    pub index: Option<String>,
    pub worktree: Option<String>,
    pub binary: bool,
    #[serde(default)]
    pub index_identity: Option<String>,
}

/// A file kept in the object store, and what else it takes to write it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct KeptFile {
    pub path: String,
    pub oid: String,
    pub kind: KeptKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum KeptKind {
    File,
    Executable,
    /// The object holds the link's target.
    Link,
}

impl KeptKind {
    fn of(meta: &std::fs::Metadata) -> Self {
        if meta.is_symlink() {
            return Self::Link;
        }
        #[cfg(unix)]
        if std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o100 != 0 {
            return Self::Executable;
        }
        Self::File
    }
}

/// As git sets the bit: executable by whoever may read the file.
#[cfg(unix)]
fn set_executable(file: &Path, on: bool) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = std::fs::metadata(file)?.permissions().mode();
    let wanted = if on {
        mode | ((mode & 0o444) >> 2)
    } else {
        mode & !0o111
    };
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(wanted))
}

#[cfg(unix)]
fn link(target: &Path, file: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, file)
}

#[cfg(windows)]
fn link(target: &Path, file: &Path) -> std::io::Result<()> {
    if file
        .parent()
        .is_some_and(|folder| folder.join(target).is_dir())
    {
        std::os::windows::fs::symlink_dir(target, file)
    } else {
        std::os::windows::fs::symlink_file(target, file)
    }
}

fn as_text(bytes: Option<Vec<u8>>) -> std::result::Result<Option<String>, ()> {
    match bytes {
        None => Ok(None),
        Some(bytes) if bytes.contains(&0) => Err(()),
        Some(bytes) => String::from_utf8(bytes).map(Some).map_err(drop),
    }
}

impl RepoHandle {
    /// `git rm --cached` keeps the files on disk, untracked; `git rm` deletes them too.
    pub fn remove_from_repository(&self, paths: &[String], delete_local: bool) -> Result<()> {
        crate::staging::require_paths(paths)?;
        let args: &[&str] = if delete_local {
            &["rm", "-r"]
        } else {
            &["rm", "--cached", "-r"]
        };
        self.write_git_paths(args, paths)
    }

    /// `git mv` when tracked, a move on disk otherwise; never over an existing file.
    pub fn move_path(&self, from: &str, to: &str) -> Result<()> {
        if from == to {
            return Ok(());
        }
        let (source, target) = (self.root().join(from), self.root().join(to));
        // On a case-insensitive file system another case of the name is the file itself.
        let recase = same_file(&source, &target);
        if !recase && std::fs::symlink_metadata(&target).is_ok() {
            return Err(GitError::InvalidState(format!("{to} already exists")));
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if self.tracks(from)? {
            // Without `core.ignorecase` git sees the file itself as the destination.
            let args: &[&str] = if recase {
                &["mv", "-f", "--", from, to]
            } else {
                &["mv", "--", from, to]
            };
            return self.write_git(args);
        }
        if recase {
            // Through a name of its own: a file system may keep the old case on a rename
            // to the same file.
            let step = target.with_file_name(format!(".cogit-rename-{}", std::process::id()));
            std::fs::rename(&source, &step)?;
            std::fs::rename(&step, &target)?;
        } else {
            std::fs::rename(&source, &target)?;
        }
        Ok(())
    }

    pub fn set_index_flag(&self, paths: &[String], flag: IndexFlag, on: bool) -> Result<()> {
        crate::staging::require_paths(paths)?;
        let option = match (flag, on) {
            (IndexFlag::AssumeUnchanged, true) => "--assume-unchanged",
            (IndexFlag::AssumeUnchanged, false) => "--no-assume-unchanged",
            (IndexFlag::SkipWorktree, true) => "--skip-worktree",
            (IndexFlag::SkipWorktree, false) => "--no-skip-worktree",
        };
        // `update-index` has no `--pathspec-from-file`.
        for batch in crate::runner::command_line_batches(paths) {
            let mut args = vec!["update-index", option, "--"];
            args.extend(batch.iter().map(String::as_str));
            self.write_git(&args)?;
        }
        Ok(())
    }

    fn editor_worktree(&self, path: &str) -> Result<Option<Vec<u8>>> {
        if !self.is_bare() {
            crate::atomic_file::editor_path(self.root(), path)?;
        }
        self.blob_on_disk(path)
    }

    pub fn index_editor_sides(&self, path: &str) -> Result<IndexEditorSides> {
        let head = match self.head()? {
            Head::Unborn { .. } => None,
            _ => self.blob_at("HEAD", path)?,
        };
        let identity = self.index_identity(path)?;
        let sides = (
            as_text(head),
            as_text(self.blob_in_index(path)?),
            as_text(self.editor_worktree(path)?),
        );
        if identity != self.index_identity(path)? {
            return Err(GitError::InvalidState(format!(
                "{path} changed while opening the Index Editor. Open it again."
            )));
        }
        match sides {
            (Ok(head), Ok(index), Ok(worktree)) => Ok(IndexEditorSides {
                head,
                index,
                worktree,
                binary: false,
                index_identity: Some(format!("{path}\0{identity}")),
            }),
            _ => Ok(IndexEditorSides {
                binary: true,
                ..IndexEditorSides::default()
            }),
        }
    }

    /// Each file as it is on disk, kept in the object store: what Delete throws away, for
    /// Undo to write back. Read whole, not through the journal's trimmed record.
    pub fn keep_files(&self, paths: &[String]) -> Result<Vec<KeptFile>> {
        let mut kept = Vec::with_capacity(paths.len());
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let kind = KeptKind::of(&self.root().join(path).symlink_metadata()?);
            let oid = if kind == KeptKind::Link {
                self.repo
                    .write_blob(self.link_target(path)?)
                    .map_err(|err| GitError::Internal(format!("cannot keep {path}: {err}")))?
                    .to_string()
            } else {
                files.push(path.clone());
                String::new()
            };
            kept.push(KeptFile {
                path: path.clone(),
                oid,
                kind,
            });
        }
        let hashes = self.hash_files(&["hash-object", "-w", "--no-filters", "--"], &files)?;
        let regular = kept.iter_mut().filter(|file| file.kind != KeptKind::Link);
        for (file, hash) in regular.zip(hashes) {
            file.oid = hash;
        }
        Ok(kept)
    }

    pub(crate) fn hash_files(&self, command: &[&str], paths: &[String]) -> Result<Vec<String>> {
        let mut hashes = Vec::with_capacity(paths.len());
        for batch in crate::runner::command_line_batches(paths) {
            let mut args = command.to_vec();
            args.extend(batch.iter().map(String::as_str));
            hashes.extend(self.read_git_literal(&args)?.lines().map(str::to_owned));
        }
        if hashes.len() != paths.len() {
            return Err(GitError::Internal(format!(
                "git hashed {} of {} files",
                hashes.len(),
                paths.len()
            )));
        }
        Ok(hashes)
    }

    /// `hash-object` would read the file the link leads to.
    fn link_target(&self, path: &str) -> Result<Vec<u8>> {
        let target = std::fs::read_link(self.root().join(path))?;
        Ok(target.into_os_string().into_encoded_bytes())
    }

    /// Files of `rev` (within `paths`, or all) that the index does not track but the disk
    /// holds, ignored ones too: what `reset --hard` or `restore` to `rev` would overwrite.
    pub fn untracked_in(&self, rev: &str, paths: &[String]) -> Result<Vec<String>> {
        // `-z`: without it a non-ASCII name comes back quoted and escaped.
        let mut found = std::collections::BTreeSet::new();
        let mut scan = |batch: &[String]| -> Result<()> {
            for cached in [true, false] {
                let mut args = vec![
                    "diff",
                    "--name-only",
                    "-z",
                    "--no-renames",
                    "--diff-filter=DT",
                ];
                if cached {
                    args.push("--cached");
                }
                args.extend([rev, "--"]);
                args.extend(batch.iter().map(String::as_str));
                let bytes = self.run_git_bytes_literal(&args)?;
                let names = std::str::from_utf8(&bytes).map_err(|_| GitError::InvalidState(
                    "A path that could be overwritten is not valid UTF-8. Move the file or rename it before continuing.".into()
                ))?;
                found.extend(names.split_terminator('\0').map(str::to_owned));
            }
            Ok(())
        };
        if paths.is_empty() {
            scan(paths)?;
        }
        for batch in crate::runner::command_line_batches(paths) {
            scan(batch)?;
        }
        let index = self.current_index()?;
        let mut seen = std::collections::HashSet::new();
        let mut collisions = std::collections::BTreeSet::new();
        for path in found {
            for end in path.match_indices('/').map(|(i, _)| i).chain([path.len()]) {
                let prefix = &path[..end];
                if seen.contains(prefix) {
                    continue;
                }
                let meta = match self.root().join(prefix).symlink_metadata() {
                    Ok(meta) => meta,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
                    Err(err) => return Err(err.into()),
                };
                if meta.is_dir() && end != path.len() {
                    seen.insert(prefix.to_owned());
                    continue;
                }
                if meta.is_dir() {
                    let others =
                        self.run_git_bytes_literal(&["ls-files", "--others", "-z", "--", prefix])?;
                    if others.is_empty()
                        && index
                            .prefixed_entries(format!("{prefix}/").as_str().into())
                            .is_some()
                    {
                        break;
                    }
                } else if index.entry_by_path(prefix.into()).is_some() {
                    break;
                }
                if !meta.is_file() {
                    return Err(GitError::InvalidState(format!(
                        "{prefix} blocks the checkout and cannot be backed up as a regular file"
                    )));
                }
                collisions.insert(prefix.to_owned());
                break;
            }
        }
        Ok(collisions.into_iter().collect())
    }

    /// What `keep_files` kept, written back — never over a file that is there again.
    pub fn write_back(&self, kept: &[KeptFile]) -> Result<()> {
        if let Some(file) = kept
            .iter()
            .find(|file| self.root().join(&file.path).symlink_metadata().is_ok())
        {
            return Err(GitError::InvalidState(format!(
                "{} is there again: Undo would write over it",
                file.path
            )));
        }
        self.write_kept(kept)
    }

    pub fn file_hashes(&self, paths: &[String]) -> Result<Vec<Option<String>>> {
        let mut found = Vec::with_capacity(paths.len());
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let meta = self.root().join(path).symlink_metadata();
            found.push(match meta {
                Ok(meta) if meta.is_symlink() => {
                    let kind = gix::objs::Kind::Blob;
                    let target = self.link_target(path)?;
                    let id = gix::objs::compute_hash(self.repo.object_hash(), kind, &target)
                        .map_err(|err| GitError::Internal(format!("cannot hash {path}: {err}")))?;
                    Some(id.to_string())
                }
                Ok(meta) if meta.is_file() => {
                    files.push(path.clone());
                    Some(String::new())
                }
                _ => None,
            });
        }
        let hashes = self.hash_files(&["hash-object", "--no-filters", "--"], &files)?;
        let regular = found.iter_mut().flatten().filter(|hash| hash.is_empty());
        for (slot, hash) in regular.zip(hashes) {
            *slot = hash;
        }
        Ok(found)
    }

    /// Over what is there: the caller has compared it with `left`, what the operation left.
    pub fn write_back_over(
        &self,
        kept: &[KeptFile],
        left: &[(String, Option<String>)],
    ) -> Result<()> {
        let is_folder = |file: &&KeptFile| {
            let meta = self.root().join(&file.path).symlink_metadata();
            meta.is_ok_and(|meta| meta.is_dir())
        };
        if let Some(file) = kept.iter().find(is_folder) {
            return Err(GitError::InvalidState(format!(
                "{} is a folder now. Move it before undoing.",
                file.path
            )));
        }
        self.write_kept(kept)?;
        // A discard before the first commit can restore the old path of a rename from
        // the index. Undo takes that restored copy away because the path was absent.
        if kept.len() < left.len() {
            let saved: std::collections::HashSet<&str> =
                kept.iter().map(|file| file.path.as_str()).collect();
            for (path, _) in left
                .iter()
                .filter(|(path, left)| left.is_some() && !saved.contains(path.as_str()))
            {
                std::fs::remove_file(self.root().join(path))?;
            }
        }
        Ok(())
    }

    pub(crate) fn write_kept(&self, kept: &[KeptFile]) -> Result<()> {
        for KeptFile { path, oid, kind } in kept {
            let id = gix::ObjectId::from_hex(oid.as_bytes())
                .map_err(|err| GitError::Internal(format!("bad kept object {oid}: {err}")))?;
            let bytes = self
                .repo
                .find_object(id)
                .map_err(|err| GitError::Internal(format!("cannot read the kept {path}: {err}")))?
                .detach()
                .data;
            let file = self.root().join(path);
            if let Some(folder) = file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            // Written through, a link would change the file it leads to.
            let there = file.symlink_metadata();
            if there.is_ok_and(|meta| meta.is_symlink() || *kind == KeptKind::Link) {
                std::fs::remove_file(&file)?;
            }
            if *kind == KeptKind::Link {
                let target = gix::path::from_byte_slice(&bytes)
                    .map_err(|err| GitError::InvalidState(format!("cannot link {path}: {err}")))?;
                link(target, &file)?;
                continue;
            }
            std::fs::write(&file, bytes)?;
            #[cfg(unix)]
            set_executable(&file, *kind == KeptKind::Executable)?;
        }
        Ok(())
    }

    /// Exactly `text`, no filters: the editor shows the index as it is. Mode is kept.
    pub fn write_index_text(&self, path: &str, text: &str) -> Result<()> {
        let hashed = self.run_git_data_fed_with_env(
            &["hash-object", "-w", "--no-filters", "--stdin"],
            &[],
            text.as_bytes(),
        )?;
        let oid = hashed.stdout.trim();
        let mode = self.index_mode(path).unwrap_or("100644");
        let entry = format!("{mode},{oid},{path}");
        self.write_git(&["update-index", "--add", "--cacheinfo", &entry])
    }

    fn update_editor_index(&self, path: &str, identity: &str, args: &[&str]) -> Result<()> {
        let index = self.repo.index_path();
        let lock = index.with_extension("lock");
        std::fs::File::create_new(&lock)?;
        let _lock = crate::commit_write::Scratch(lock);
        let scratch = crate::commit_write::Scratch::beside_index(self, "editor");
        let actual = if index.try_exists()? {
            let fresh = self
                .repo
                .open_index()
                .map_err(|err| GitError::InvalidState(format!("Cannot verify the index: {err}")))?;
            std::fs::copy(&index, &scratch.0)?;
            Self::entry_identity(&fresh, path)
        } else {
            String::new()
        };
        if actual != identity {
            return Err(GitError::InvalidState(format!(
                "{path} changed in the index. Reload the Index Editor before saving."
            )));
        }
        self.write_git_indexed(&scratch.0, args, None)?;
        std::fs::rename(&scratch.0, &index)?;
        Ok(())
    }

    pub fn save_editor_pair(
        &self,
        path: &str,
        index: Option<&str>,
        worktree: Option<&str>,
        expected: &IndexEditorSides,
    ) -> Result<()> {
        let changed = || {
            GitError::InvalidState(format!(
                "{path} changed since it was opened. Reload the Index Editor before saving."
            ))
        };
        let Some((opened, identity)) = expected
            .index_identity
            .as_deref()
            .and_then(|id| id.split_once('\0'))
        else {
            return Err(changed());
        };
        if opened != path {
            return Err(changed());
        }
        let verify_index = || -> Result<()> {
            if index.is_some()
                && (identity != self.index_identity(path)?
                    || self.blob_in_index(path)?.as_deref()
                        != expected.index.as_deref().map(str::as_bytes))
            {
                return Err(changed());
            }
            Ok(())
        };
        if expected.binary || self.is_bare() {
            return Err(changed());
        }
        let current = || -> Result<bool> {
            Ok(self.editor_worktree(path)?.as_deref()
                == expected.worktree.as_deref().map(str::as_bytes))
        };
        verify_index()?;
        let file = self.root().join(path);
        let prepared = if let Some(text) = worktree {
            if !current()? {
                return Err(changed());
            }
            Some(crate::atomic_file::Prepared::new(&file, text.as_bytes())?)
        } else {
            None
        };
        let previous = self.current_index()?;
        let old = previous.entry_by_path(path.into());
        let mode = old.map_or(0o100644, |entry| entry.mode.bits());
        let mut written = String::new();
        if let Some(text) = index {
            if previous.entries().iter().any(|entry| {
                entry.stage_raw() != 0
                    && entry.path(&previous) == gix::bstr::BStr::new(path.as_bytes())
            }) {
                return Err(GitError::InvalidState(
                    "Resolve the conflict before editing the index.".into(),
                ));
            }
            let hashed = self.run_git_data_fed_with_env(
                &["hash-object", "-w", "--no-filters", "--stdin"],
                &[],
                text.as_bytes(),
            )?;
            let oid = hashed.stdout.trim();
            written = format!("0:{mode:o}:{oid};");
            self.update_editor_index(
                path,
                identity,
                &[
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    &format!("{mode:o},{oid},{path}"),
                ],
            )?;
        }
        let Some(prepared) = prepared else {
            return Ok(());
        };
        let result = prepared
            .publish(&file, current)
            .and_then(|saved| if saved { Ok(()) } else { Err(changed()) });
        let Err(error) = result else { return Ok(()) };
        if index.is_some() {
            let restore = if let Some(entry) = old {
                let data = format!("{:o},{},{path}", entry.mode.bits(), entry.id);
                self.update_editor_index(
                    path,
                    &written,
                    &["update-index", "--add", "--cacheinfo", &data],
                )
            } else {
                self.update_editor_index(
                    path,
                    &written,
                    &["update-index", "--force-remove", "--", path],
                )
            };
            if let Err(rollback) = restore {
                let original = old.map_or_else(
                    || "absent".to_owned(),
                    |e| format!("{:o} {}", e.mode.bits(), e.id),
                );
                tracing::error!(?error, ?rollback, original, "partial Index Editor save");
                let summary = format!(
                    "Working tree save failed ({error}). The index may have changed. Original index entry for {path}: {original}."
                );
                return Err(match rollback {
                    GitError::Command(mut command) => {
                        command.summary = format!("{summary} {}", command.summary);
                        GitError::Command(command)
                    }
                    err => GitError::InvalidState(format!("{summary} {err}")),
                });
            }
            return Err(error);
        }
        Err(error)
    }

    pub fn write_worktree_text(&self, path: &str, text: &str) -> Result<()> {
        if self.is_bare() {
            return Err(GitError::InvalidState(
                "a bare repository has no working tree".to_owned(),
            ));
        }
        let file = self.root().join(path);
        let before = self.editor_worktree(path)?;
        if !crate::atomic_file::Prepared::new(&file, text.as_bytes())?
            .publish(&file, || Ok(self.editor_worktree(path)? == before))?
        {
            return Err(GitError::InvalidState(format!(
                "{path} changed on disk. Reload it before saving."
            )));
        }
        Ok(())
    }

    fn index_mode(&self, path: &str) -> Option<&'static str> {
        use gix::index::entry::Mode;
        let index = self.current_index().ok()?;
        let mode = index.entry_by_path(path.into())?.mode;
        Some(if mode == Mode::FILE_EXECUTABLE {
            "100755"
        } else if mode == Mode::SYMLINK {
            "120000"
        } else {
            "100644"
        })
    }

    fn blob_or_refuse(&self, rev: &str, path: &str) -> Result<Vec<u8>> {
        self.blob_at(rev, path)?
            .ok_or_else(|| GitError::InvalidState(format!("{path} is not in {rev}")))
    }

    pub fn save_blob(&self, rev: &str, path: &str, target: &Path) -> Result<()> {
        let bytes = self.blob_or_refuse(rev, path)?;
        std::fs::write(target, bytes)?;
        Ok(())
    }

    /// Under `dir/<commit>/<path>`; a commit's file never changes, so a copy is reused.
    pub fn export_read_only(&self, rev: &str, path: &str, dir: &Path) -> Result<PathBuf> {
        let commit = crate::repo::rev_id(&self.repo, rev)
            .map_err(|err| GitError::InvalidState(format!("cannot resolve {rev}: {err}")))?
            .to_string();
        let options = gix::validate::path::component::Options {
            protect_windows: cfg!(windows),
            protect_ntfs: cfg!(windows),
            protect_hfs: cfg!(target_os = "macos"),
        };
        // A tree is repository data: `..` or a device name must not pick where the copy lands.
        for part in path.split('/') {
            gix::validate::path::component(part.into(), None, options).map_err(|err| {
                GitError::InvalidState(format!("{path} is not a path inside the commit: {err}"))
            })?;
        }
        let target = dir.join("verified-v2").join(&commit).join(path);
        let bytes = self.blob_or_refuse(&commit, path)?;
        let parent = target
            .parent()
            .ok_or_else(|| GitError::InvalidState("Missing export folder".into()))?;
        std::fs::create_dir_all(parent)?;
        if !target.try_exists()? {
            let staged = crate::atomic_file::stage(&target, &bytes)?;
            match staged.persist_noclobber(&target) {
                Ok(file) => {
                    let mut permissions = file.metadata()?.permissions();
                    permissions.set_readonly(true);
                    file.set_permissions(permissions)?;
                }
                Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err.error.into()),
            }
        }
        let mut metadata = target.symlink_metadata()?;
        for ms in [5, 10, 20] {
            if metadata.permissions().readonly() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(ms));
            metadata = target.symlink_metadata()?;
        }
        if !metadata.is_file()
            || !metadata.permissions().readonly()
            || metadata.len() != bytes.len() as u64
            || std::fs::read(&target)? != bytes
        {
            return Err(GitError::InvalidState(format!(
                "Cannot verify the read-only copy at {}. Remove it and try again.",
                target.display()
            )));
        }
        Ok(target)
    }

    /// Cherry-picks (or with `reverse`, reverts) what `rev` did to one file, against its
    /// first parent. `--3way` falls back to a merge, leaving conflict markers when it must.
    pub fn apply_commit_file(
        &self,
        rev: &str,
        path: &str,
        old_path: Option<&str>,
        reverse: bool,
    ) -> Result<()> {
        let mut paths = Vec::with_capacity(2);
        if let Some(old) = old_path.filter(|old| *old != path) {
            paths.push(old);
        }
        paths.push(path);

        let patch = match self.first_parent(rev)? {
            // Plumbing, like the root case below: porcelain `git diff` follows the user's
            // diff.noprefix, color.ui and diff.external, and `git apply` cannot read that.
            Some(parent) => {
                let mut args = vec![
                    "diff-tree",
                    "-p",
                    "--binary",
                    "--full-index",
                    "-M",
                    &parent,
                    rev,
                    "--",
                ];
                args.extend(&paths);
                self.run_git_bytes_literal(&args)?
            }
            None => {
                let mut args = vec![
                    "diff-tree",
                    "-p",
                    "--binary",
                    "--full-index",
                    "--root",
                    "--no-commit-id",
                    "-M",
                    rev,
                    "--",
                ];
                args.extend(&paths);
                self.run_git_bytes_literal(&args)?
            }
        };
        if patch.iter().all(u8::is_ascii_whitespace) {
            return Err(GitError::InvalidState(format!(
                "{path} did not change in {rev}"
            )));
        }

        let mut args = vec!["apply", "--3way", "--whitespace=nowarn"];
        if reverse {
            args.push("--reverse");
        }
        args.push("-");
        self.write_git_fed(&args, &patch)
    }

    #[must_use]
    pub fn present_on_disk(&self, paths: &[String]) -> Vec<String> {
        paths
            .iter()
            .filter(|path| std::fs::symlink_metadata(self.root().join(path)).is_ok())
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct IgnoreRule {
    pub path: String,
    /// `None` when nothing ignores the path.
    pub source: Option<String>,
    pub line: Option<u32>,
    pub pattern: Option<String>,
}

/// `-v -n -z`: source, line, pattern, path, each ended by NUL; the first three empty
/// for a path no rule matches.
fn parse_check_ignore(output: &str) -> Vec<IgnoreRule> {
    let fields: Vec<&str> = output.split('\0').collect();
    fields
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| {
            let some = |text: &str| (!text.is_empty()).then(|| text.to_owned());
            IgnoreRule {
                source: some(chunk[0]),
                line: chunk[1].parse().ok(),
                pattern: some(chunk[2]),
                path: chunk[3].to_owned(),
            }
        })
        .collect()
}

impl RepoHandle {
    /// Appends to `.gitignore`, skipping patterns it already contains. The file is read as
    /// bytes and only ever added to: one in another encoding keeps every line it had.
    pub fn add_to_gitignore(&self, paths: &[String]) -> Result<()> {
        self.append_ignore(&self.root().join(".gitignore"), paths)
    }

    /// `.git/info/exclude`: ignored in this clone only, never committed.
    pub fn add_to_exclude(&self, paths: &[String]) -> Result<()> {
        let file = self.repo.common_dir().join("info").join("exclude");
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        self.append_ignore(&file, paths)
    }

    /// Which rule ignores each path, as `git check-ignore -v` names it.
    pub fn ignore_rules(&self, paths: &[String]) -> Result<Vec<IgnoreRule>> {
        let args = ["check-ignore", "-v", "-n", "-z", "--stdin"];
        let mut command = self.base_git(&args);
        let mut input = Vec::new();
        for path in paths {
            input.extend_from_slice(path.as_bytes());
            input.push(0);
        }
        let started = std::time::Instant::now();
        let output = self.raw_output(&mut command, &args, Some(&input), started)?;
        // 1 is "nothing ignored", not a failure.
        if !matches!(output.status.code(), Some(0 | 1)) {
            let shown = crate::redact_command(&args);
            return Err(self.failed(shown, &output, started));
        }
        Ok(parse_check_ignore(&String::from_utf8_lossy(&output.stdout)))
    }

    fn append_ignore(&self, file: &std::path::Path, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Err(GitError::InvalidState("no paths to ignore".to_owned()));
        }

        let existing = match std::fs::read(file) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(err.into()),
        };
        let text = String::from_utf8_lossy(&existing);
        let known: std::collections::HashSet<&str> = text.lines().map(str::trim).collect();

        let mut added = String::new();
        for path in paths {
            if path.trim().is_empty() {
                continue;
            }
            let pattern = ignore_pattern(path);
            if known.contains(pattern.as_str()) || added.lines().any(|line| line == pattern) {
                continue;
            }
            added.push_str(&pattern);
            added.push('\n');
        }
        if added.is_empty() {
            return Ok(());
        }

        if !existing.is_empty() && !existing.ends_with(b"\n") {
            added.insert(0, '\n');
        }
        let mut out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)?;
        std::io::Write::write_all(&mut out, added.as_bytes())?;
        Ok(())
    }

    /// Only untracked paths: deleting a tracked one is `discard`, which keeps a stash.
    pub fn delete_untracked(&self, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Err(GitError::InvalidState("no paths to delete".to_owned()));
        }

        let untracked: std::collections::HashSet<String> = self
            .worktree_files()?
            .unstaged
            .into_iter()
            .filter(|entry| entry.status == FileStatus::Untracked)
            .map(|entry| entry.path)
            .collect();

        for path in paths {
            if !untracked.contains(path) {
                return Err(GitError::InvalidState(format!(
                    "{path} is tracked; use discard instead"
                )));
            }
        }

        for path in paths {
            std::fs::remove_file(self.root().join(path))?;
        }
        Ok(())
    }
}

/// The one path the user picked, as a `.gitignore` line: anchored to the top, so a file of
/// the same name in a folder stays visible, and with the characters git reads as a pattern
/// escaped, so `test[1].txt` is not a character class matching `test1.txt`.
fn ignore_pattern(path: &str) -> String {
    let mut pattern = String::from("/");
    for c in path.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '?') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    // Trailing spaces are dropped from a pattern unless escaped.
    let body = pattern.trim_end_matches(' ');
    let spaces = pattern.len() - body.len();
    let mut out = body.to_owned();
    for _ in 0..spaces {
        out.push_str("\\ ");
    }
    out
}

/** The same file under two names: by device and inode on Unix, by the canonical path
elsewhere, where the file system reports the name in its stored case. */
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }
}

#[cfg(test)]
mod ignore_rule_tests {
    use super::*;

    #[test]
    fn check_ignore_names_the_rule_or_nothing() {
        let out = ".gitignore\x003\x00*.log\x00a.log\x00\x00\x00\x00b.txt\x00";
        assert_eq!(
            parse_check_ignore(out),
            [
                IgnoreRule {
                    path: "a.log".into(),
                    source: Some(".gitignore".into()),
                    line: Some(3),
                    pattern: Some("*.log".into()),
                },
                IgnoreRule {
                    path: "b.txt".into(),
                    source: None,
                    line: None,
                    pattern: None,
                },
            ]
        );
    }
}
