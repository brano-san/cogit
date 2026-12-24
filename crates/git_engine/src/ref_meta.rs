//! What the Branches panel needs beyond the ref list: how tags group, how old each tip is.

use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};

const TAG_SEPARATOR_KEY: &str = "cogit.tagGroupSeparator";
const DEFAULT_TAG_SEPARATOR: &str = "/";

/// When a ref's tip was made, for sorting Branches by date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RefDate {
    pub full_name: String,
    /// Unix seconds: the tagger's for an annotated tag, the committer's otherwise.
    #[specta(type = specta_typescript::Number)]
    pub timestamp: i64,
}

/// A ref outside branches and tags: `refs/pull/1/head`, `refs/changes/…`, a tool's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OtherRef {
    pub full_name: String,
    pub oid: String,
}

/// Shown by their own groups.
const LISTED_ELSEWHERE: &[&str] = &["refs/heads/", "refs/remotes/", "refs/tags/", "refs/stash"];

const SPLIT_ELSEWHERE: [&str; 3] = ["heads", "remotes", "tags"];

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Namespace {
    Folder(String),
    Single(String),
}

/// Not under `refs/`: where the last reset, rebase or merge started from. `FETCH_HEAD` is a
/// list of lines, not a ref; `AUTO_MERGE` is a tree.
const PSEUDO_REFS: [&str; 5] = [
    "ORIG_HEAD",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "REBASE_HEAD",
];

impl RepoHandle {
    /// Peeled to commits; a ref to a tree or a blob has no history to show.
    pub fn other_refs(&self) -> Result<Vec<OtherRef>> {
        let platform = self
            .repo
            .references()
            .map_err(|err| GitError::Internal(format!("cannot read references: {err}")))?;
        let mut found = Vec::new();
        let mut keep = |mut reference: gix::Reference<'_>| {
            let full_name = reference.name().as_bstr().to_string();
            if LISTED_ELSEWHERE
                .iter()
                .any(|prefix| full_name.starts_with(prefix))
            {
                return;
            }
            if let Some(id) = self.peeled_commit(&mut reference) {
                found.push(OtherRef {
                    full_name,
                    oid: id.to_string(),
                });
            }
        };
        match self.other_namespaces() {
            Some(namespaces) => {
                for namespace in namespaces {
                    match namespace {
                        Namespace::Folder(prefix) => {
                            let refs = platform.prefixed(prefix.as_bytes()).map_err(|err| {
                                GitError::Internal(format!("cannot list references: {err}"))
                            })?;
                            refs.flatten().for_each(&mut keep);
                        }
                        Namespace::Single(name) => {
                            if let Ok(reference) = self.repo.find_reference(name.as_str()) {
                                keep(reference);
                            }
                        }
                    }
                }
            }
            None => {
                let refs = platform
                    .prefixed("refs/")
                    .map_err(|err| GitError::Internal(format!("cannot list references: {err}")))?;
                refs.flatten().for_each(&mut keep);
            }
        }
        found.sort_by(|a, b| a.full_name.cmp(&b.full_name));
        for name in PSEUDO_REFS {
            let Ok(mut reference) = self.repo.find_reference(name) else {
                continue;
            };
            if let Some(id) = self.peeled_commit(&mut reference) {
                found.push(OtherRef {
                    full_name: name.to_owned(),
                    oid: id.to_string(),
                });
            }
        }
        Ok(found)
    }

    fn peeled_commit(&self, reference: &mut gix::Reference<'_>) -> Option<gix::ObjectId> {
        let is_commit = |id: gix::ObjectId| {
            self.repo
                .find_header(id)
                .is_ok_and(|header| header.kind() == gix::object::Kind::Commit)
        };
        if let Some(direct) = reference.try_id().map(gix::Id::detach)
            && is_commit(direct)
        {
            return Some(direct);
        }
        let id = reference.peel_to_id().ok()?.detach();
        is_commit(id).then_some(id)
    }

    fn other_namespaces(&self) -> Option<std::collections::BTreeSet<Namespace>> {
        let store = &self.repo.refs;
        let common = store.common_dir_resolved();
        if common.join("reftable").exists() {
            return None;
        }
        let mut namespaces = std::collections::BTreeSet::new();
        let mut add = |name: &str, folder: bool| {
            if !folder && name.ends_with(".lock") {
                return;
            }
            if folder && SPLIT_ELSEWHERE.contains(&name) {
                return;
            }
            namespaces.insert(if folder {
                Namespace::Folder(format!("refs/{name}/"))
            } else {
                Namespace::Single(format!("refs/{name}"))
            });
        };
        let mut folders = vec![common.join("refs")];
        if store.git_dir() != common {
            folders.push(store.git_dir().join("refs"));
        }
        for folder in folders {
            let entries = match std::fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return None,
            };
            for entry in entries {
                let entry = entry.ok()?;
                let name = entry.file_name();
                let name = name.to_str()?;
                add(name, entry.file_type().ok()?.is_dir());
            }
        }
        let packed = store.cached_packed_buffer().ok()?;
        if let Some(packed) = packed {
            for reference in packed.iter().ok()? {
                let reference = reference.ok()?;
                let Some(rest) = reference.name.as_bstr().strip_prefix(b"refs/") else {
                    continue;
                };
                let rest = std::str::from_utf8(rest).ok()?;
                match rest.split_once('/') {
                    Some((name, _)) => add(name, true),
                    None => add(rest, false),
                }
            }
        }
        Some(namespaces)
    }

    /// The commit `ORIG_HEAD` names, if there is one: what the last reset, rebase or merge left.
    #[must_use]
    pub fn orig_head(&self) -> Option<String> {
        let mut reference = self.repo.find_reference("ORIG_HEAD").ok()?;
        let id = reference.peel_to_id().ok()?.detach();
        self.repo.find_commit(id).ok()?;
        Some(id.to_string())
    }

    /// Written by Repository ▸ Settings ▸ Tag-Grouping; an empty value turns folders off.
    #[must_use]
    pub fn tag_group_separator(&self) -> String {
        self.repo
            .config_snapshot()
            .string(TAG_SEPARATOR_KEY)
            .map_or_else(
                || DEFAULT_TAG_SEPARATOR.to_owned(),
                |value| value.to_string(),
            )
    }

    /// Read only when the user sorts by date: it opens one object per ref.
    pub fn ref_dates(&self) -> Result<Vec<RefDate>> {
        let platform = self
            .repo
            .references()
            .map_err(|err| GitError::Internal(format!("cannot read references: {err}")))?;
        let reader = crate::graph_walk::CommitReader::new(&self.repo);
        let mut dates = Vec::new();
        for prefix in ["refs/heads/", "refs/remotes/", "refs/tags/"] {
            let refs = platform
                .prefixed(prefix)
                .map_err(|err| GitError::Internal(format!("cannot list references: {err}")))?;
            for reference in self.loose_or(prefix.trim_end_matches('/'), refs).flatten() {
                let Some(id) = reference.try_id().map(gix::Id::detach) else {
                    continue;
                };
                let timestamp = reader.committed_at(&id).or_else(|| self.date_of(id));
                if let Some(timestamp) = timestamp {
                    dates.push(RefDate {
                        full_name: reference.name().as_bstr().to_string(),
                        timestamp,
                    });
                }
            }
        }
        Ok(dates)
    }

    fn date_of(&self, id: gix::ObjectId) -> Option<i64> {
        let object = self.repo.find_object(id).ok()?;
        match object.kind {
            gix::object::Kind::Commit => object
                .try_into_commit()
                .map(crate::lenient::mended)
                .ok()?
                .time()
                .ok()
                .map(|t| t.seconds),
            gix::object::Kind::Tag => {
                let tag = object.try_into_tag().ok()?;
                let tagged = tag
                    .tagger()
                    .ok()
                    .flatten()
                    .and_then(|tagger| tagger.time().ok());
                match tagged {
                    Some(time) => Some(time.seconds),
                    None => self.date_of(tag.target_id().ok()?.detach()),
                }
            }
            _ => None,
        }
    }
}
