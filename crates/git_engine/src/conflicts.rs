use crate::{GitError, RepoHandle, Result};
use gix::index::entry::Stage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ConflictSide {
    Base,
    Ours,
    Theirs,
}

/// Any side can be missing: a file added on one side has no base.
#[derive(Debug, Clone, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConflictSides {
    pub base: Option<Vec<u8>>,
    pub ours: Option<Vec<u8>>,
    pub theirs: Option<Vec<u8>>,
    #[serde(skip)]
    pub kind: EntryKind,
    #[serde(skip)]
    pub stages: ConflictStages,
}

/// What the sides are: a link or a submodule is taken whole, whatever its bytes look like.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    #[default]
    Regular,
    Symlink,
    Submodule,
}

/// The object ids (hex) of a path's index stages: what a resolution was made from.
/// Named rather than a tuple: positional optional strings reorder silently across IPC.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConflictStages {
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
}

/// Named rather than a tuple: positional optional strings reorder silently across IPC.
#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConflictText {
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    /// A side is binary or not UTF-8: it is taken whole, never merged or edited as text.
    pub binary: bool,
    /// Past the solver limit: no side is sent, and none is merged here.
    pub too_large: bool,
    /// Ours or theirs lacks the file (deleted there); the text of a side is `None` for that
    /// and for every side of a file that is too large.
    pub missing_ours: bool,
    pub missing_theirs: bool,
    /// The index entries the sides were read from; a resolution names them back.
    pub stages: ConflictStages,
    pub kind: EntryKind,
}

impl ConflictSides {
    /// Merging and editing work on text; a byte they cannot hold would be written back as
    /// a replacement character and staged.
    #[must_use]
    pub fn is_text(&self) -> bool {
        self.kind == EntryKind::Regular
            && [&self.base, &self.ours, &self.theirs]
                .into_iter()
                .flatten()
                .all(|side| is_text(side))
    }

    /// Lossy on purpose: a conflict the user cannot see is worse than one rendered oddly.
    pub fn to_text(&self) -> ConflictText {
        let text = |side: &Option<Vec<u8>>| {
            side.as_ref()
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        };
        ConflictText {
            base: text(&self.base),
            ours: text(&self.ours),
            theirs: text(&self.theirs),
            binary: !self.is_text(),
            too_large: false,
            missing_ours: self.ours.is_none(),
            missing_theirs: self.theirs.is_none(),
            stages: self.stages.clone(),
            kind: self.kind,
        }
    }
}

/// The merge view joins its lines with LF and ends on a newline. The file keeps what our
/// side has instead: its dominant line ending, and no final newline where it had none.
fn shaped_like(text: &str, like: &[u8]) -> String {
    let crlf = like.windows(2).filter(|pair| *pair == b"\r\n").count();
    let lf = like.iter().filter(|&&byte| byte == b'\n').count() - crlf;
    let mut out = text.replace("\r\n", "\n");
    if !like.is_empty() && !like.ends_with(b"\n") && out.ends_with('\n') {
        out.pop();
    }
    if crlf > lf {
        out = out.replace('\n', "\r\n");
    }
    out
}

/// Git's binary rule — a NUL in the first 8000 bytes — and valid UTF-8.
fn is_text(bytes: &[u8]) -> bool {
    !bytes.iter().take(8000).any(|&byte| byte == 0) && std::str::from_utf8(bytes).is_ok()
}

impl ConflictSide {
    fn stage(self) -> Stage {
        match self {
            Self::Base => Stage::Base,
            Self::Ours => Stage::Ours,
            Self::Theirs => Stage::Theirs,
        }
    }
}

fn path_stages<'a>(index: &'a gix::index::State, path: &str) -> [Option<&'a gix::index::Entry>; 4] {
    let mut stages = [None; 4];
    let backing = index.path_backing();
    for entry in index.entries() {
        if entry.path_in(backing) == gix::bstr::BStr::new(path.as_bytes()) {
            stages[entry.stage() as usize] = Some(entry);
        }
    }
    stages
}

impl RepoHandle {
    pub fn conflicted_paths(&self) -> Result<Vec<String>> {
        Ok(self.worktree_files()?.state.conflicted)
    }

    /// The size of the largest side, from the object headers: no blob is read.
    pub fn largest_conflict_side(&self, path: &str) -> Result<u64> {
        if !self.conflicted_paths()?.iter().any(|p| p == path) {
            return Err(GitError::InvalidState(format!("{path} is not conflicted")));
        }
        let index = self.current_index()?;
        let mut largest = 0;
        for entry in path_stages(&index, path).into_iter().skip(1).flatten() {
            // A gitlink's commit is not in this store: it has no size to speak of.
            if let Ok(header) = self.repo.find_header(entry.id) {
                largest = largest.max(header.size());
            }
        }
        Ok(largest)
    }

    pub fn conflict_sides(&self, path: &str) -> Result<ConflictSides> {
        if !self.conflicted_paths()?.iter().any(|p| p == path) {
            return Err(GitError::InvalidState(format!("{path} is not conflicted")));
        }
        let index = self.current_index()?;
        let stages = path_stages(&index, path);
        let mut sides = ConflictSides::default();
        for (slot, oid, stage) in [
            (&mut sides.base, &mut sides.stages.base, Stage::Base),
            (&mut sides.ours, &mut sides.stages.ours, Stage::Ours),
            (&mut sides.theirs, &mut sides.stages.theirs, Stage::Theirs),
        ] {
            if let Some(entry) = stages[stage as usize] {
                let (bytes, kind) = self.stage_entry(path, entry)?;
                *oid = Some(entry.id.to_string());
                *slot = Some(bytes);
                if kind != EntryKind::Regular {
                    sides.kind = kind;
                }
            }
        }
        Ok(sides)
    }

    /// Refuses a resolution made from stages the path no longer has: the conflict was
    /// redone (another rebase step) since the solver was opened.
    fn check_stages(&self, path: &str, expected: Option<&ConflictStages>) -> Result<()> {
        match expected {
            Some(expected) if *expected != self.conflict_stages(path)? => Err(
                GitError::InvalidState(format!("{path} changed since it was opened: reload it")),
            ),
            _ => Ok(()),
        }
    }

    pub fn resolve_gitlink(
        &self,
        path: &str,
        side: Option<ConflictSide>,
        expected: Option<&ConflictStages>,
    ) -> Result<Option<(String, String)>> {
        let Some((lines, target)) = self.gitlink_recovery(path, side)? else {
            return Ok(None);
        };
        self.check_stages(path, expected)?;
        if side == Some(ConflictSide::Base) && target.is_none() {
            return Err(GitError::InvalidState(format!("{path} has no Base side")));
        }
        let index = self.stage_gitlink(path, target)?;
        Ok(Some((lines, index)))
    }

    fn gitlink_recovery(
        &self,
        path: &str,
        side: Option<ConflictSide>,
    ) -> Result<Option<(String, Option<gix::ObjectId>)>> {
        let index = self.current_index()?;
        let stages = path_stages(&index, path);
        if !stages[1..]
            .iter()
            .flatten()
            .any(|entry| entry.mode.is_submodule())
        {
            return Ok(None);
        }
        let null = gix::ObjectId::null(self.repo.object_hash());
        let mut lines = format!("0 {null}\t{path}\0");
        for entry in stages[1..].iter().flatten() {
            if !entry.mode.is_submodule() {
                return Err(GitError::InvalidState(format!(
                    "Resolve the file type conflict at {path} in Git first."
                )));
            }
            lines.push_str(&format!(
                "160000 {} {}\t{path}\0",
                entry.id,
                entry.stage_raw()
            ));
        }
        let target = match side {
            Some(side) => stages[side.stage() as usize].map(|entry| entry.id),
            None => {
                let root = self.root().join(path);
                if root.try_exists()? {
                    Some(Self::open_exact(&root)?.resolve_commit("HEAD")?)
                } else {
                    None
                }
            }
        };
        Ok(Some((lines, target)))
    }

    fn stage_gitlink(&self, path: &str, target: Option<gix::ObjectId>) -> Result<String> {
        if let Some(oid) = target {
            // `add` would stage the submodule's current HEAD, not the side's commit.
            self.write_git_literal(&[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{oid},{path}"),
            ])?;
            Ok(format!("0:160000:{oid};"))
        } else {
            self.write_git_literal(&["update-index", "--force-remove", "--", path])?;
            Ok(String::new())
        }
    }

    pub fn restore_gitlink(&self, path: &str, index: &str, stages: &str) -> Result<()> {
        if self.index_identity(path)? != index {
            return Err(GitError::InvalidState(format!(
                "{path} changed since the submodule was resolved."
            )));
        }
        self.write_git_fed(&["update-index", "-z", "--index-info"], stages.as_bytes())
    }

    pub fn worktree_identity(&self, path: &str) -> Result<Option<String>> {
        let file = self.root().join(path);
        match file.symlink_metadata() {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.into()),
            Ok(meta) if meta.is_file() => Ok(Some(
                self.run_git_data_literal(&["hash-object", "--no-filters", "--", path])?
                    .stdout
                    .trim()
                    .to_owned(),
            )),
            Ok(meta) if meta.is_symlink() => {
                Ok(Some(format!("link:{:?}", std::fs::read_link(file)?)))
            }
            Ok(_) => Err(GitError::InvalidState(format!(
                "Cannot verify the type of {path} for Undo."
            ))),
        }
    }

    pub fn index_identity(&self, path: &str) -> Result<String> {
        let index = self.current_index()?;
        Ok(Self::entry_identity(&index, path))
    }

    pub(crate) fn entry_identity(index: &gix::index::State, path: &str) -> String {
        path_stages(index, path)
            .iter()
            .flatten()
            .map(|e| format!("{}:{:o}:{};", e.stage_raw(), e.mode.bits(), e.id))
            .collect()
    }

    pub fn conflict_stages(&self, path: &str) -> Result<ConflictStages> {
        let index = self.current_index()?;
        let stages = path_stages(&index, path);
        let oid = |stage: Stage| stages[stage as usize].map(|entry| entry.id.to_string());
        Ok(ConflictStages {
            base: oid(Stage::Base),
            ours: oid(Stage::Ours),
            theirs: oid(Stage::Theirs),
        })
    }

    /// Checked out by git, not written from the blob: the eol and smudge filters (LFS)
    /// apply to a stage as they do to any checkout. Ours or theirs missing is the side that
    /// deleted the file, and taking it deletes the file.
    pub fn resolve_with(
        &self,
        path: &str,
        side: ConflictSide,
        expected: Option<&ConflictStages>,
    ) -> Result<()> {
        if self.resolve_gitlink(path, Some(side), expected)?.is_some() {
            return Ok(());
        }
        self.check_stages(path, expected)?;
        let index = self.current_index()?;
        let entry = path_stages(&index, path)[side.stage() as usize];
        if entry.is_none() {
            if side == ConflictSide::Base || !self.conflicted_paths()?.iter().any(|p| p == path) {
                return Err(GitError::InvalidState(format!(
                    "{path} has no {side:?} side"
                )));
            }
            return self.write_git_literal(&["rm", "-q", "--", path]);
        }
        let stage = format!("--stage={}", side.stage() as u8);
        self.write_git_literal(&["checkout-index", "-f", &stage, "--", path])?;
        self.write_git_literal(&["add", "--", path])
    }

    /// Staged and checked out in one step, or `git merge --continue` refuses a file that
    /// looks done; the checkout applies the eol, encoding and smudge filters as to any file.
    pub fn resolve_with_text(
        &self,
        path: &str,
        text: &str,
        expected: Option<&ConflictStages>,
    ) -> Result<()> {
        let blob = self.conflict_blob(path, text, expected)?;
        let mode = self.conflict_mode(path)?;
        self.write_git_literal(&[
            "update-index",
            "--cacheinfo",
            &format!("{mode},{blob},{path}"),
        ])?;
        self.write_git_literal(&["checkout-index", "-f", "-u", "--", path])
    }

    /// The solver's Save: the working file gets the text, through the same filters a
    /// checkout applies, and the conflict stays in the index until Mark Resolved.
    pub fn save_conflict_text(
        &self,
        path: &str,
        text: &str,
        expected: Option<&ConflictStages>,
    ) -> Result<()> {
        let blob = self.conflict_blob(path, text, expected)?;
        let bytes = self.run_git_bytes_literal(&[
            "cat-file",
            "--filters",
            &format!("--path={path}"),
            &blob,
        ])?;
        std::fs::write(self.root().join(path), bytes)?;
        Ok(())
    }

    /// The text as a blob of the repository's form, after the checks both ways of writing it need.
    fn conflict_blob(
        &self,
        path: &str,
        text: &str,
        expected: Option<&ConflictStages>,
    ) -> Result<String> {
        self.check_stages(path, expected)?;
        let sides = self.conflict_sides(path)?;
        if sides.kind != EntryKind::Regular {
            return Err(GitError::InvalidState(format!(
                "{path} is a symbolic link or a submodule: take one side whole"
            )));
        }
        if !sides.is_text() {
            return Err(GitError::InvalidState(format!(
                "{path} is binary or not UTF-8: take one side whole"
            )));
        }
        let like = [&sides.ours, &sides.theirs, &sides.base]
            .into_iter()
            .find_map(Option::as_deref)
            .unwrap_or_default();
        let file = self.root().join(path);
        if crate::blobs::is_symlink(&file) {
            return Err(GitError::InvalidState(format!(
                "{path} is a symbolic link: take one side whole"
            )));
        }
        // Into the index first, as it is: the text is the repository's form already, and a
        // second pass through `add`'s clean filter (`working-tree-encoding`) would spoil it
        // after the file was overwritten. The checkout then writes the working form.
        let blob = self.run_git_data_fed_with_env(
            &["hash-object", "-w", "--no-filters", "--stdin"],
            &[],
            shaped_like(text, like).as_bytes(),
        )?;
        Ok(blob.stdout.trim().to_owned())
    }

    /// The mode of the first side that has an entry, as git prints it (`100755`).
    fn conflict_mode(&self, path: &str) -> Result<String> {
        let index = self.current_index()?;
        let stages = path_stages(&index, path);
        // Ours, then theirs, then base.
        [Stage::Ours, Stage::Unconflicted, Stage::Theirs, Stage::Base]
            .into_iter()
            .find_map(|stage| stages[stage as usize])
            .map(|entry| format!("{:o}", entry.mode.bits()))
            .ok_or_else(|| GitError::InvalidState(format!("{path} is not conflicted")))
    }

    /// The working file as it is, kept in the object store before a resolution writes over
    /// it: hand edits made in an editor are in it (INV-12). `None` when there is no file.
    pub fn keep_worktree_file(&self, path: &str) -> Result<Option<String>> {
        let file = self.root().join(path);
        if crate::blobs::is_symlink(&file) || !file.is_file() {
            return Ok(None);
        }
        let kept = self.run_git_data_literal(&["hash-object", "-w", "--no-filters", "--", path])?;
        Ok(Some(kept.stdout.trim().to_owned()))
    }

    /// A resolution undone: the conflict again where git still has its sides (resolve-undo),
    /// then the working file as it was kept.
    pub fn unresolve(&self, path: &str, kept: Option<&str>, resolved: bool) -> Result<()> {
        let Some(kept) = kept else {
            if resolved {
                return self.write_git_literal(&["checkout", "-m", "--", path]);
            }
            return match std::fs::remove_file(self.root().join(path)) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(err.into()),
            };
        };
        let id = gix::ObjectId::from_hex(kept.as_bytes())
            .map_err(|err| GitError::Internal(format!("bad kept object {kept}: {err}")))?;
        let bytes = self
            .repo
            .find_object(id)
            .map_err(|err| GitError::Internal(format!("cannot read the kept {path}: {err}")))?
            .detach()
            .data;
        if resolved && let Err(err) = self.write_git_literal(&["checkout", "-m", "--", path]) {
            tracing::warn!(error = ?err, path, "the conflict cannot be recreated");
            if self.blob_in_index(path)?.is_some() {
                return Err(err);
            }
        }
        let file = self.root().join(path);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        if crate::blobs::is_symlink(&file) {
            std::fs::remove_file(&file)?;
        }
        std::fs::write(file, bytes)?;
        Ok(())
    }

    fn stage_entry(&self, path: &str, entry: &gix::index::Entry) -> Result<(Vec<u8>, EntryKind)> {
        if entry.mode.is_submodule() {
            return Ok((entry.id.to_string().into_bytes(), EntryKind::Submodule));
        }
        let mut blob = self
            .repo
            .find_blob(entry.id)
            .map_err(|err| GitError::Internal(format!("cannot read {path}: {err}")))?;
        let kind = if entry.mode == gix::index::entry::Mode::SYMLINK {
            EntryKind::Symlink
        } else {
            EntryKind::Regular
        };
        Ok((blob.take_data(), kind))
    }
}

#[test]
fn mark_uses_captured_child_even_if_checkout_changes() {
    let f = test_fixtures::with_submodule().unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let path = "vendor/lib";
    let tip = f.git(&["-C", path, "rev-parse", "HEAD"]).unwrap();
    let input = format!(
        "0 {}\t{path}\0{}",
        "0".repeat(40),
        (1..=3)
            .map(|i| format!("160000 {} {i}\t{path}\0", i.to_string().repeat(40)))
            .collect::<String>()
    );
    repo.write_git_fed(&["update-index", "-z", "--index-info"], input.as_bytes())
        .unwrap();
    let before = f.git(&["ls-files", "-u"]).unwrap();
    let (stages, target) = repo.gitlink_recovery(path, None).unwrap().unwrap();
    f.git(&["-C", path, "checkout", "--detach", "HEAD~1"])
        .unwrap();
    let guard = repo.stage_gitlink(path, target).unwrap();
    assert_eq!(f.git(&["rev-parse", ":vendor/lib"]).unwrap(), tip);
    repo.restore_gitlink(path, &guard, &stages).unwrap();
    assert_eq!(f.git(&["ls-files", "-u"]).unwrap(), before);
}
