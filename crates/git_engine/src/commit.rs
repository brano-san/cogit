use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::ops::ControlFlow;

const SECONDS_PER_MINUTE: i32 = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Signature {
    pub name: String,
    pub email: String,
    #[specta(type = specta_typescript::Number)]
    pub timestamp: i64,
    pub tz_offset_minutes: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitDetails {
    pub oid: String,
    pub parents: Vec<String>,
    pub summary: String,
    pub body: String,
    pub author: Signature,
    pub committer: Signature,
    pub notes: Vec<crate::CommitNote>,
    /// `Key: value` lines closing the message, `Co-authored-by` and the like.
    pub trailers: Vec<Trailer>,
    /// Carries a `gpgsig` header; `commit_signature` says whether it verifies.
    pub signed: bool,
    /// The encoding the message was decoded from when it was not UTF-8.
    pub encoding: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Trailer {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SignatureCheck {
    /// `%G?`: G good, B bad, U good but untrusted, X/Y expired, R revoked, E cannot check.
    pub status: String,
    pub signer: String,
    pub key: String,
    /// What gpg or ssh-keygen said, unaltered.
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SignatureStatus {
    pub oid: String,
    pub status: String,
    pub signer: String,
}

fn carries_signature(decoded: &gix::objs::CommitRef<'_>) -> bool {
    decoded.extra_headers().find("gpgsig").is_some()
        || decoded.extra_headers().find("gpgsig-sha256").is_some()
}

/// The last paragraph, when every line in it is a trailer or continues one.
pub(crate) fn parse_trailers(body: &str) -> Vec<Trailer> {
    let Some(last) = body.trim_end().rsplit("\n\n").next() else {
        return Vec::new();
    };
    let mut trailers: Vec<Trailer> = Vec::new();
    for line in last.lines() {
        if line.starts_with([' ', '\t']) {
            match trailers.last_mut() {
                Some(trailer) => {
                    trailer.value.push(' ');
                    trailer.value.push_str(line.trim());
                    continue;
                }
                None => return Vec::new(),
            }
        }
        let Some((key, value)) = line.split_once(':') else {
            return Vec::new();
        };
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Vec::new();
        }
        trailers.push(Trailer {
            key: key.to_owned(),
            value: value.trim().to_owned(),
        });
    }
    trailers
}

/// The `encoding` header first. Without one git reads UTF-8, and so does this;
/// `i18n.commitEncoding` is for older commits whose bytes are not UTF-8.
pub(crate) fn decode_message(
    raw: &[u8],
    header: Option<&str>,
    configured: Option<&str>,
) -> (String, Option<String>) {
    use gix::filter::plumbing::encoding::{Encoding, convert};
    if header.is_none()
        && let Ok(text) = std::str::from_utf8(raw)
    {
        return (text.to_owned(), None);
    }
    let label = header.or(configured).map(|name| name.trim().as_bytes());
    if let Some(encoding) = label.and_then(Encoding::for_label)
        && encoding != Encoding::Utf8
    {
        match convert(raw, encoding, Encoding::Utf8) {
            Ok(bytes) => {
                if let Ok(text) = String::from_utf8(bytes) {
                    return (text, Some(encoding.name().to_owned()));
                }
            }
            Err(err) => tracing::error!(error = ?err, context = "commit message encoding"),
        }
    }
    let named = label
        .and_then(encoding_rs::Encoding::for_label)
        .filter(|encoding| *encoding != encoding_rs::UTF_8);
    let encoding = match (named, std::str::from_utf8(raw)) {
        (None, Ok(text)) => return (text.to_owned(), None),
        (Some(encoding), _) => encoding,
        (None, Err(_)) => encoding_rs::WINDOWS_1252,
    };
    let (text, _) = encoding.decode_without_bom_handling(raw);
    (text.into_owned(), Some(encoding.name().to_owned()))
}

/// Parted where git parts `%s` and `%b`: at the first blank line, `\r` and spaces counting as
/// nothing. The graph, the details and the rebase share it: they must not disagree on a commit.
pub(crate) fn split_subject(text: &str) -> (Cow<'_, str>, &str) {
    let mut rest = skip_blank_lines(text);
    let mut subject = Cow::Borrowed("");
    while let Some(line) = rest.split_inclusive('\n').next() {
        let shown = line.trim_ascii_end();
        if shown.is_empty() {
            break;
        }
        if subject.is_empty() {
            subject = Cow::Borrowed(shown);
        } else {
            let joined = subject.to_mut();
            joined.push(' ');
            joined.push_str(shown);
        }
        rest = &rest[line.len()..];
    }
    (subject, skip_blank_lines(rest))
}

fn skip_blank_lines(mut text: &str) -> &str {
    while let Some(line) = text.split_inclusive('\n').next()
        && line.trim_ascii().is_empty()
    {
        text = &text[line.len()..];
    }
    text
}

pub(crate) fn split_message(text: &str) -> (String, String) {
    let (subject, body) = split_subject(text);
    (subject.into_owned(), body.trim_end().replace("\r\n", "\n"))
}

fn split_summary(text: &str) -> String {
    split_subject(text).0.into_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    Untracked,
    Conflicted,
    /// Tracked and identical to the index; only listed when the panel asks for it.
    Unchanged,
    Ignored,
    AssumeUnchanged,
    Skipped,
    /// Skip-worktree under `core.sparseCheckout` and absent on disk: hidden, not deleted.
    Sparse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FileMode {
    Plain,
    Executable,
    Symlink,
    Submodule,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub old_path: Option<String>,
    pub status: FileStatus,
    /// What the entry is. A changed submodule is drawn with the repository icon
    /// (doc/12-risks.md, R-143).
    pub mode: FileMode,
    /// The new mode, only when it differs from the old one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub mode_change: Option<FileMode>,
    /// Percent, only for a rename or a copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub similarity: Option<u32>,
    /// Only on a worktree row of a submodule: what differs inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub submodule: Option<SubmoduleChange>,
    /// Only on a conflicted row: which sides touched the path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub conflict: Option<ConflictKind>,
}

/// Git's unmerged XY pairs: `UU`, `AA`, `DD`, `UD`, `DU`, `AU`, `UA`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ConflictKind {
    BothModified,
    BothAdded,
    BothDeleted,
    DeletedByThem,
    DeletedByUs,
    AddedByUs,
    AddedByThem,
}

/// What a submodule row stands for. `git add` records only the commit (`new_commits`);
/// `modified` and `untracked` are edits inside the submodule that no parent commit can hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SubmoduleChange {
    pub new_commits: bool,
    pub modified: bool,
    pub untracked: bool,
}

/// Git's own default: below this the two sides are an add and a delete, not a rename.
pub const DEFAULT_SIMILARITY: u32 = 50;

const RENAME_PAIRS: usize = 1000 * 1000;

pub(crate) fn mode_of_entry(mode: gix::object::tree::EntryMode) -> FileMode {
    if mode.is_link() {
        FileMode::Symlink
    } else if mode.is_commit() {
        FileMode::Submodule
    } else if mode.is_executable() {
        FileMode::Executable
    } else {
        FileMode::Plain
    }
}

impl RepoHandle {
    /// Author and committer as `.mailmap` names them, like `git log --use-mailmap`.
    pub fn commit_details(&self, rev: &str) -> Result<CommitDetails> {
        self.commit_details_with(rev, &self.mailmap())
    }

    /// For a loop over many commits: the mailmap is checked once, not per commit.
    pub(crate) fn commit_details_with(
        &self,
        rev: &str,
        mailmap: &crate::Mailmap,
    ) -> Result<CommitDetails> {
        self.commit_details_using(rev, mailmap, &self.notes_trees())
    }

    pub(crate) fn commit_details_using(
        &self,
        rev: &str,
        mailmap: &crate::Mailmap,
        notes: &[(String, gix::Tree<'_>)],
    ) -> Result<CommitDetails> {
        let commit = self.find_commit(rev)?;

        let decoded = commit
            .decode()
            .map_err(|err| GitError::Internal(format!("cannot read commit: {err}")))?;
        let signed = carries_signature(&decoded);
        let (text, encoding) = self.decoded_commit_message(decoded.message, decoded.encoding);
        let (summary, body) = split_message(&text);
        let author = decoded
            .author()
            .map_err(|err| GitError::Internal(format!("cannot read commit author: {err}")))?;
        let committer = decoded
            .committer()
            .map_err(|err| GitError::Internal(format!("cannot read committer: {err}")))?;

        Ok(CommitDetails {
            oid: commit.id().to_string(),
            parents: decoded.parents().map(|id| id.to_string()).collect(),
            trailers: parse_trailers(&body),
            summary,
            body,
            author: signature(author, mailmap),
            committer: signature(committer, mailmap),
            notes: self.notes_in_trees(notes, commit.id),
            signed,
            encoding,
        })
    }

    pub fn commit_messages(&self, oids: &[String]) -> Result<Vec<String>> {
        if oids.len() > 100 {
            return Err(GitError::InvalidState(
                "Read at most 100 messages at once.".into(),
            ));
        }
        let mut messages = Vec::with_capacity(oids.len());
        let mut bytes = 0;
        for oid in oids {
            let commit = self.find_commit(oid)?;
            let decoded = commit
                .decode()
                .map_err(|err| GitError::Internal(format!("cannot read commit: {err}")))?;
            decoded
                .author()
                .map_err(|err| GitError::Internal(format!("cannot read commit author: {err}")))?;
            decoded
                .committer()
                .map_err(|err| GitError::Internal(format!("cannot read committer: {err}")))?;
            let (text, _) = self.decoded_commit_message(decoded.message, decoded.encoding);
            let (mut summary, body) = split_message(&text);
            if !body.is_empty() {
                summary.push_str("\n\n");
                summary.push_str(&body);
            }
            bytes += summary.len();
            if bytes > 1024 * 1024 {
                break;
            }
            messages.push(summary);
        }
        Ok(messages)
    }

    pub(crate) fn commit_headline(
        &self,
        id: gix::ObjectId,
        mailmap: &crate::Mailmap,
    ) -> Result<(String, Signature)> {
        let commit = crate::lenient::find_commit(&self.repo, id)
            .map_err(|err| GitError::Internal(format!("cannot read commit {id}: {err}")))?;
        let decoded = commit
            .decode()
            .map_err(|err| GitError::Internal(format!("cannot read commit: {err}")))?;
        let (text, _) = self.decoded_commit_message(decoded.message, decoded.encoding);
        let summary = split_summary(&text);
        let author = decoded
            .author()
            .map_err(|err| GitError::Internal(format!("cannot read commit author: {err}")))?;
        Ok((summary, signature(author, mailmap)))
    }

    /// Verified by gpg or ssh-keygen as `gpg.format` says, through git's own `%G` fields.
    pub fn commit_signature(&self, rev: &str) -> Result<SignatureCheck> {
        let text = self.read_git(&[
            "log",
            "--no-show-signature",
            "--encoding=UTF-8",
            "-1",
            "--no-walk",
            "--format=%G?%x00%GS%x00%GK%x00%GG",
            rev,
            "--",
        ])?;
        let mut fields = text.splitn(4, '\0');
        let mut next = || fields.next().unwrap_or_default().trim().to_owned();
        Ok(SignatureCheck {
            status: self.status_of_signed(rev, next()),
            signer: next(),
            key: next(),
            raw: next(),
        })
    }

    pub fn commit_signatures(&self, oids: &[String]) -> Result<Vec<SignatureStatus>> {
        // A background read git would refuse: unknown, not one error per window of rows.
        if self.git_refuses() {
            return Ok(Vec::new());
        }
        // A commit without a signature header is "N" without asking git: most histories sign
        // nothing, and every window of the graph cost a process for that answer.
        let mut signed = Vec::new();
        let mut statuses = Vec::with_capacity(oids.len());
        for oid in oids {
            if oid.is_empty() || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                continue;
            }
            let Ok(commit) = self.find_commit(oid) else {
                continue;
            };
            let carries = commit
                .decode()
                .ok()
                .is_none_or(|decoded| carries_signature(&decoded));
            if carries {
                signed.push(oid.as_str());
            } else {
                statuses.push(SignatureStatus {
                    oid: oid.clone(),
                    status: "N".to_owned(),
                    signer: String::new(),
                });
            }
        }
        if signed.is_empty() {
            return Ok(statuses);
        }
        let mut args = vec![
            "log",
            "--no-show-signature",
            "--encoding=UTF-8",
            "--no-walk=unsorted",
            "--format=%H%x00%G?%x00%GS%x1e",
        ];
        args.extend(signed);
        args.push("--");
        let text = self.read_git(&args)?;
        statuses.extend(text.split('\x1e').filter_map(|record| {
            let mut fields = record.trim_start_matches('\n').splitn(3, '\0');
            let oid = fields.next().filter(|oid| !oid.is_empty())?.to_owned();
            let mut next = || fields.next().unwrap_or_default().trim().to_owned();
            let status = self.status_of_signed(&oid, next());
            Some(SignatureStatus {
                oid,
                status,
                signer: next(),
            })
        }));
        Ok(statuses)
    }

    fn status_of_signed(&self, rev: &str, status: String) -> String {
        let signed = status == "N"
            && self
                .find_commit(rev)
                .ok()
                .and_then(|commit| {
                    commit
                        .decode()
                        .ok()
                        .map(|decoded| carries_signature(&decoded))
                })
                .unwrap_or(false);
        if signed { "E".to_owned() } else { status }
    }

    pub fn commit_files(&self, rev: &str) -> Result<Vec<FileEntry>> {
        self.commit_files_with(rev, DEFAULT_SIMILARITY)
    }

    pub(crate) fn submodule_subject(&self, rev: &str) -> Option<String> {
        let commit = self.find_commit(rev).ok()?;
        let decoded = commit.decode().ok()?;
        decoded.author().ok()?;
        decoded.committer().ok()?;
        let (text, _) = self.decoded_commit_message(decoded.message, decoded.encoding);
        Some(split_summary(&text))
    }

    pub fn commit_message(&self, rev: &str) -> Result<String> {
        let commit = self.find_commit(rev)?;
        let decoded = commit
            .decode()
            .map_err(|err| GitError::Internal(format!("cannot read commit: {err}")))?;
        Ok(self
            .decoded_commit_message(decoded.message, decoded.encoding)
            .0)
    }

    pub(crate) fn decoded_commit_message(
        &self,
        raw: &[u8],
        header: Option<&gix::bstr::BStr>,
    ) -> (String, Option<String>) {
        if let Some(header) = header {
            return decode_message(raw, Some(&crate::search::lossy(header)), None);
        }
        decode_message(raw, None, self.commit_encoding())
    }

    /// `similarity` is the rename threshold in percent, as `git diff -M<n>%`.
    pub fn commit_files_with(&self, rev: &str, similarity: u32) -> Result<Vec<FileEntry>> {
        let (parent_tree, tree) = commit_trees(&self.repo, rev)?;
        self.files_between_trees(&parent_tree, &tree, similarity)
    }

    /// The same tree diff the commit view uses, reachable from anything holding two trees —
    /// a stash keeps three of them (T5.2).
    pub(crate) fn files_between_trees(
        &self,
        before: &gix::Tree<'_>,
        after: &gix::Tree<'_>,
        similarity: u32,
    ) -> Result<Vec<FileEntry>> {
        self.compared_trees(before, after, similarity)
            .map(|(files, _)| files)
    }

    pub fn commit_projection(
        &self,
        rev: &str,
    ) -> Result<(Vec<FileEntry>, Option<crate::RenameProjection>)> {
        let (before, after) = commit_trees(&self.repo, rev)?;
        let (files, exact) = self.compared_trees(&before, &after, DEFAULT_SIMILARITY)?;
        let projection = if exact {
            crate::RenameProjection::from_files(before.id, after.id, &files)
        } else {
            None
        };
        Ok((files, projection))
    }

    fn compared_trees(
        &self,
        before: &gix::Tree<'_>,
        after: &gix::Tree<'_>,
        similarity: u32,
    ) -> Result<(Vec<FileEntry>, bool)> {
        let (plain, _) = Self::tree_changes(before, after, None)?;
        let has_destinations = plain.iter().any(|file| file.status == FileStatus::Added);
        let has_sources = plain
            .iter()
            .any(|file| matches!(file.status, FileStatus::Deleted | FileStatus::Modified));
        let (mut files, exact) = if has_destinations && has_sources {
            Self::tree_changes(
                before,
                after,
                Some(gix::diff::Rewrites {
                    copies: Some(gix::diff::rewrites::Copies::default()),
                    percentage: Some(similarity as f32 / 100.0),
                    limit: RENAME_PAIRS,
                    track_empty: false,
                }),
            )?
        } else {
            (plain, has_destinations)
        };
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok((files, exact))
    }

    fn tree_changes(
        before: &gix::Tree<'_>,
        after: &gix::Tree<'_>,
        rewrites: Option<gix::diff::Rewrites>,
    ) -> Result<(Vec<FileEntry>, bool)> {
        let mut files = Vec::new();
        #[cfg(feature = "test-probes")]
        crate::probes::hit(crate::probes::Operation::Comparison);
        let mut exact = true;
        before
            .changes()
            .map_err(|err| GitError::Internal(format!("cannot start a tree diff: {err}")))?
            .options(|options| {
                options.track_path();
                options.track_rewrites(rewrites);
            })
            .for_each_to_obtain_tree(after, |change| {
                if let Some(entry) = to_entry(&change) {
                    exact = exact
                        && matches!(
                            change,
                            gix::object::tree::diff::Change::Rewrite {
                                source_id, id, copy: false, ..
                            } if source_id == id
                        );
                    files.push(entry);
                }
                Ok::<_, gix::Error>(ControlFlow::Continue(()))
            })
            .map_err(|err| GitError::Internal(format!("tree diff failed: {err}")))?;
        Ok((files, exact))
    }

    pub(crate) fn tree_of(&self, oid: gix::ObjectId) -> Result<gix::Tree<'_>> {
        self.repo
            .find_commit(oid)
            .map_err(|err| GitError::Internal(format!("cannot read commit {oid}: {err}")))?
            .tree()
            .map_err(|err| GitError::Internal(format!("cannot read tree of {oid}: {err}")))
    }

    pub(crate) fn find_commit(&self, rev: &str) -> Result<gix::Commit<'_>> {
        commit_at(&self.repo, rev)
    }
}

fn commit_at<'r>(repo: &'r gix::Repository, rev: &str) -> Result<gix::Commit<'r>> {
    let id = crate::repo::rev_id(repo, rev)
        .map_err(|err| GitError::InvalidState(format!("cannot resolve {rev}: {err}")))?;
    id.object()
        .map_err(|err| GitError::Internal(format!("cannot read {rev}: {err}")))?
        .try_into_commit()
        .map(crate::lenient::mended)
        .map_err(|err| GitError::InvalidState(format!("{rev} is not a commit: {err}")))
}

/// As git sees it: a commit in `shallow` (sorted) still names a parent the clone was cut off
/// from. A parent missing for any other reason stays, and reading it fails.
pub(crate) fn first_parent(
    commit: &gix::Commit<'_>,
    shallow: &[gix::ObjectId],
) -> Option<gix::ObjectId> {
    let parent = commit.parent_ids().next()?.detach();
    shallow.binary_search(&commit.id).is_err().then_some(parent)
}

pub(crate) fn commit_trees<'r>(
    repo: &'r gix::Repository,
    rev: &str,
) -> Result<(gix::Tree<'r>, gix::Tree<'r>)> {
    let commit = commit_at(repo, rev)?;
    let tree = commit
        .tree()
        .map_err(|err| GitError::Internal(format!("cannot read commit tree: {err}")))?;

    let parent_tree = match first_parent(&commit, &crate::graph_walk::shallow_commits(repo)) {
        Some(id) => repo
            .find_commit(id)
            .map_err(|err| GitError::Internal(format!("cannot read parent commit: {err}")))?
            .tree()
            .map_err(|err| GitError::Internal(format!("cannot read parent tree: {err}")))?,
        None => repo.empty_tree(),
    };

    Ok((parent_tree, tree))
}

pub(crate) fn signature(sig: gix::actor::SignatureRef<'_>, mailmap: &crate::Mailmap) -> Signature {
    let time = sig.time().unwrap_or_default();
    let (mut name, mut email) = (sig.name.to_string(), sig.email.to_string());
    mailmap.apply(&mut name, &mut email);
    Signature {
        name,
        email,
        timestamp: time.seconds,
        tz_offset_minutes: time.offset / SECONDS_PER_MINUTE,
    }
}

fn to_entry(change: &gix::object::tree::diff::Change<'_, '_, '_>) -> Option<FileEntry> {
    use gix::object::tree::diff::Change;

    let (path, old_path, status, mode, mode_change, similarity) = match change {
        Change::Addition {
            location,
            entry_mode,
            ..
        } => {
            if entry_mode.is_tree() {
                return None;
            }
            (
                location,
                None,
                FileStatus::Added,
                mode_of_entry(*entry_mode),
                None,
                None,
            )
        }
        Change::Deletion {
            location,
            entry_mode,
            ..
        } => {
            if entry_mode.is_tree() {
                return None;
            }
            (
                location,
                None,
                FileStatus::Deleted,
                mode_of_entry(*entry_mode),
                None,
                None,
            )
        }
        Change::Modification {
            location,
            entry_mode,
            previous_entry_mode,
            ..
        } => {
            if entry_mode.is_tree() {
                return None;
            }
            let changed = (entry_mode.kind() != previous_entry_mode.kind())
                .then(|| mode_of_entry(*entry_mode));
            (
                location,
                None,
                FileStatus::Modified,
                mode_of_entry(*entry_mode),
                changed,
                None,
            )
        }
        Change::Rewrite {
            location,
            source_location,
            source_entry_mode,
            entry_mode,
            copy,
            similarity,
            ..
        } => {
            let percent = similarity.map_or(100, |score| u32::from(score.percentage()));
            let changed =
                (entry_mode.kind() != source_entry_mode.kind()).then(|| mode_of_entry(*entry_mode));
            (
                location,
                Some(source_location.to_string()),
                if *copy {
                    FileStatus::Copied
                } else {
                    FileStatus::Renamed
                },
                mode_of_entry(*entry_mode),
                changed,
                Some(percent),
            )
        }
    };

    Some(FileEntry {
        path: path.to_string(),
        old_path,
        status,
        mode,
        mode_change,
        similarity,
        submodule: None,
        conflict: None,
    })
}

#[cfg(test)]
mod message_tests {
    use super::*;

    #[test]
    fn trailers_are_the_last_paragraph_of_key_value_lines() {
        let body = "Why.\n\nCo-authored-by: Ann <a@x>\nSigned-off-by: Bo\n  continued";
        assert_eq!(
            parse_trailers(body),
            [
                Trailer {
                    key: "Co-authored-by".into(),
                    value: "Ann <a@x>".into()
                },
                Trailer {
                    key: "Signed-off-by".into(),
                    value: "Bo continued".into()
                },
            ]
        );
        assert!(parse_trailers("Just prose: here.\nand more").is_empty());
    }

    #[test]
    fn a_latin1_message_is_decoded_by_its_header() {
        let (text, encoding) = decode_message(b"caf\xe9", Some("ISO-8859-1"), None);
        assert_eq!(text, "caf\u{e9}");
        assert_eq!(encoding.as_deref(), Some("ISO-8859-1"));
        assert_eq!(decode_message(b"plain", None, None), ("plain".into(), None));
    }

    #[test]
    fn declared_commit_encodings_follow_git_mappings() {
        for (label, raw, expected) in [
            ("ISO-8859-1", b"\x80".as_slice(), "\u{80}"),
            ("Windows-1252", b"\x80", "€"),
            ("KOI8-R", b"\xf0\xd2\xc9\xd7\xc5\xd4", "Привет"),
            ("Shift_JIS", b"\x82\xa0\\", "あ¥"),
        ] {
            assert_eq!(decode_message(raw, Some(label), Some("UTF-8")).0, expected);
            assert_eq!(decode_message(raw, None, Some(label)).0, expected);
        }
    }

    #[test]
    fn invalid_utf8_without_a_header_falls_back_to_windows_1252() {
        let (text, encoding) = decode_message(b"\xe9t\xe9", None, None);
        assert_eq!(text, "\u{e9}t\u{e9}");
        assert!(encoding.is_some());
    }
}
