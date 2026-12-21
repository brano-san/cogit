//! `git notes`: text attached to a commit from outside it, one namespace per `refs/notes/*`.

use crate::{RepoHandle, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitNote {
    /// `commits` for `refs/notes/commits`.
    pub namespace: String,
    pub text: String,
}

impl RepoHandle {
    /// Writes `refs/notes/commits`; blank text removes the note.
    pub fn set_note(&self, rev: &str, text: &str) -> Result<()> {
        let oid = self.resolve_commit(rev)?.to_string();
        if text.trim().is_empty() {
            self.write_git(&["notes", "remove", "--ignore-missing", &oid])?;
        } else {
            self.write_git_fed(&["notes", "add", "-f", "-F", "-", &oid], text.as_bytes())?;
        }
        Ok(())
    }

    /// Every commit with a note in any namespace, without reading the notes themselves.
    pub fn noted_commits(&self) -> Vec<String> {
        let Ok(platform) = self.repo.references() else {
            return Vec::new();
        };
        let Ok(refs) = platform.prefixed("refs/notes/") else {
            return Vec::new();
        };
        let full = self.repo.object_hash().len_in_hex();
        let mut found = std::collections::BTreeSet::new();
        for mut reference in refs.flatten() {
            if let Some(tree) = reference.peel_to_commit().ok().and_then(|c| c.tree().ok()) {
                self.collect_noted(tree, "", full, &mut |name, _| {
                    found.insert(name);
                });
            }
        }
        found.into_iter().collect()
    }

    /// Note blobs by the commit they annotate, every namespace; the blobs stay unread.
    pub(crate) fn note_blobs(
        &self,
    ) -> std::collections::HashMap<gix::ObjectId, Vec<gix::ObjectId>> {
        let mut blobs: std::collections::HashMap<_, Vec<_>> = std::collections::HashMap::new();
        let Ok(platform) = self.repo.references() else {
            return blobs;
        };
        let Ok(refs) = platform.prefixed("refs/notes/") else {
            return blobs;
        };
        let full = self.repo.object_hash().len_in_hex();
        for mut reference in refs.flatten() {
            if let Some(tree) = reference.peel_to_commit().ok().and_then(|c| c.tree().ok()) {
                self.collect_noted(tree, "", full, &mut |name, blob| {
                    if let Ok(id) = gix::ObjectId::from_hex(name.as_bytes()) {
                        blobs.entry(id).or_default().push(blob);
                    }
                });
            }
        }
        blobs
    }

    pub(crate) fn collect_noted(
        &self,
        tree: gix::Tree<'_>,
        prefix: &str,
        full: usize,
        found: &mut impl FnMut(String, gix::ObjectId),
    ) {
        for entry in tree.iter().flatten() {
            let name = format!("{prefix}{}", entry.filename());
            if entry.mode().is_blob() && name.len() == full {
                found(name, entry.oid().to_owned());
            } else if entry.mode().is_tree()
                && name.len() < full
                && let Some(sub) = self
                    .repo
                    .find_object(entry.oid())
                    .ok()
                    .and_then(|o| o.try_into_tree().ok())
            {
                self.collect_noted(sub, &name, full, found);
            }
        }
    }

    /// The notes of one commit, every namespace.
    pub fn commit_notes(&self, rev: &str) -> Result<Vec<CommitNote>> {
        Ok(self.notes_of(self.resolve_commit(rev)?))
    }

    pub(crate) fn notes_of(&self, oid: gix::ObjectId) -> Vec<CommitNote> {
        self.notes_in_trees(&self.notes_trees(), oid)
    }

    pub(crate) fn notes_trees(&self) -> Vec<(String, gix::Tree<'_>)> {
        let Ok(platform) = self.repo.references() else {
            return Vec::new();
        };
        let Ok(refs) = platform.prefixed("refs/notes/") else {
            return Vec::new();
        };
        let mut trees = Vec::new();
        for mut reference in refs.flatten() {
            let Some(tree) = reference.peel_to_commit().ok().and_then(|c| c.tree().ok()) else {
                continue;
            };
            let name = reference.name().as_bstr().to_string();
            trees.push((name.trim_start_matches("refs/notes/").to_owned(), tree));
        }
        trees
    }

    pub(crate) fn notes_in_trees(
        &self,
        trees: &[(String, gix::Tree<'_>)],
        oid: gix::ObjectId,
    ) -> Vec<CommitNote> {
        if trees.is_empty() {
            return Vec::new();
        }
        let mut buffer = [0_u8; 64];
        let hex: &str = oid.hex_to_buf(&mut buffer);
        trees
            .iter()
            .filter_map(|(namespace, tree)| {
                Some(CommitNote {
                    namespace: namespace.clone(),
                    text: self.note_in(tree, hex)?,
                })
            })
            .collect()
    }

    /// Notes trees fan out as `ab/cdef…` once they grow; each level eats a prefix.
    fn note_in(&self, tree: &gix::Tree<'_>, hex: &str) -> Option<String> {
        for entry in tree.iter().flatten() {
            let name: &[u8] = entry.filename();
            if entry.mode().is_blob() && name == hex.as_bytes() {
                let blob = self.repo.find_object(entry.oid()).ok()?;
                return Some(String::from_utf8_lossy(&blob.data).trim_end().to_owned());
            }
            if entry.mode().is_tree() && hex.len() > name.len() && hex.as_bytes().starts_with(name)
            {
                let sub = self
                    .repo
                    .find_object(entry.oid())
                    .ok()?
                    .try_into_tree()
                    .ok()?;
                return self.note_in(&sub, &hex[name.len()..]);
            }
        }
        None
    }
}
