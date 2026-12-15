//! Canonical author identities, resolved the way `git check-mailmap` resolves them.
//! `gix::mailmap::Snapshot` drops an address an earlier line gave and rewrites the case of
//! a matched address; git does neither, so the lookup is git's own (R-390).

use crate::RepoHandle;
use gix::bstr::ByteSlice;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Rule {
    name: Option<String>,
    email: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ByEmail {
    rule: Rule,
    by_name: Vec<(String, Rule)>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Mailmap {
    entries: Vec<(String, ByEmail)>,
}

/// Entries are sorted by this: ASCII-only folding, as git's `strcasecmp`.
fn fold(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

struct Mapping {
    email: String,
    name: Option<String>,
    rule: Rule,
}

#[derive(Default)]
struct Builder(Vec<Mapping>);

impl Mapping {
    fn update(&mut self, rule: Rule) {
        if self.name.is_some() {
            self.rule = rule;
        } else {
            // Git fills in the parts a line names and keeps what an earlier line gave.
            if rule.name.is_some() {
                self.rule.name = rule.name;
            }
            if rule.email.is_some() {
                self.rule.email = rule.email;
            }
        }
    }
}

impl Builder {
    fn merge(&mut self, bytes: &[u8]) {
        const DIRECT_LIMIT: usize = 16;
        let folded = |mut text: String| {
            text.make_ascii_lowercase();
            text
        };
        for entry in gix::mailmap::parse_ignore_errors(bytes) {
            if self.0.len() == self.0.capacity() && self.0.len() > DIRECT_LIMIT {
                self.compact();
                self.0.reserve(self.0.len());
            }
            let rule = Rule {
                name: entry
                    .new_name()
                    .map(|name| name.to_str_lossy().into_owned()),
                email: entry
                    .new_email()
                    .map(|email| email.to_str_lossy().into_owned()),
            };
            let email = entry.old_email().to_str_lossy();
            let name = entry
                .old_name()
                .map(|name| folded(name.to_str_lossy().into_owned()));
            if self.0.len() <= DIRECT_LIMIT
                && let Some(same) = self
                    .0
                    .iter_mut()
                    .find(|m| m.name == name && m.email.eq_ignore_ascii_case(&email))
            {
                same.update(rule);
            } else {
                self.0.push(Mapping {
                    email: folded(email.into_owned()),
                    name,
                    rule,
                });
            }
        }
    }

    fn compact(&mut self) {
        self.0
            .sort_by(|a, b| (&a.email, &a.name).cmp(&(&b.email, &b.name)));
        self.0.dedup_by(|later, first| {
            if first.email != later.email || first.name != later.name {
                return false;
            }
            first.update(std::mem::take(&mut later.rule));
            true
        });
    }

    fn finish(mut self) -> Mailmap {
        self.compact();
        let count = self.0.chunk_by(|a, b| a.email == b.email).count();
        let mut entries: Vec<(String, ByEmail)> = Vec::with_capacity(count);
        for Mapping { email, name, rule } in self.0 {
            let entry = match entries.last_mut() {
                Some((old, entry)) if *old == email => entry,
                _ => &mut entries.push_mut((email, ByEmail::default())).1,
            };
            if let Some(name) = name {
                entry.by_name.push((name, rule));
            } else {
                entry.rule = rule;
            }
        }
        Mailmap { entries }
    }
}

impl Mailmap {
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        let mut map = Builder::default();
        map.merge(bytes);
        map.finish()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The name and address to show for `name <email>`: git's `map_user`.
    #[must_use]
    pub fn canonical<'a>(&'a self, name: &'a str, email: &'a str) -> (&'a str, &'a str) {
        let Ok(at) = self.entries.binary_search_by(|(old, _)| fold(old, email)) else {
            return (name, email);
        };
        let entry = &self.entries[at].1;
        let rule = entry
            .by_name
            .binary_search_by(|(old, _)| fold(old, name))
            .map_or(&entry.rule, |at| &entry.by_name[at].1);
        (
            rule.name.as_deref().unwrap_or(name),
            rule.email.as_deref().unwrap_or(email),
        )
    }

    /// Rewrites a name and an address in place; nothing is allocated when neither maps.
    pub fn apply(&self, name: &mut String, email: &mut String) {
        if self.is_empty() {
            return;
        }
        let (new_name, new_email) = self.canonical(name, email);
        let (new_name, new_email) = (
            (new_name != name.as_str()).then(|| new_name.to_owned()),
            (new_email != email.as_str()).then(|| new_email.to_owned()),
        );
        if let Some(new_name) = new_name {
            *name = new_name;
        }
        if let Some(new_email) = new_email {
            *email = new_email;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl FileStamp {
    fn of(metadata: &std::fs::Metadata) -> Self {
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

/// Equal stamps, same mailmap: a handle kept open still sees an edited `.mailmap`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    tree_file: Option<FileStamp>,
    blob: Option<gix::ObjectId>,
    file: Option<(PathBuf, Option<FileStamp>)>,
}

#[derive(Default)]
pub(crate) struct Cache(Mutex<Option<(Stamp, Arc<Mailmap>)>>);

impl RepoHandle {
    /// `.mailmap` in the working tree (`HEAD:.mailmap` in a bare repository), then
    /// `mailmap.blob`, then `mailmap.file`; read again only when one of them changed.
    #[must_use]
    pub fn mailmap(&self) -> Arc<Mailmap> {
        let stamp = self.mailmap_stamp();
        if let Some((seen, map)) = self
            .mailmap_cache
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            && *seen == stamp
        {
            return Arc::clone(map);
        }

        let map = Arc::new(self.read_mailmap(&stamp));
        self.mailmap_cache
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace((stamp, Arc::clone(&map)));
        map
    }

    fn mailmap_stamp(&self) -> Stamp {
        let tree_file = self.repo.workdir().and_then(|root| {
            // Git refuses to follow a symlinked `.mailmap` in the tree.
            std::fs::symlink_metadata(root.join(".mailmap"))
                .ok()
                .filter(|metadata| !metadata.file_type().is_symlink())
                .map(|metadata| FileStamp::of(&metadata))
        });

        let config = self.repo.config_snapshot();
        let spec = config
            .string("mailmap.blob")
            .map(|spec| spec.to_str_lossy().into_owned())
            .or_else(|| {
                self.repo
                    .workdir()
                    .is_none()
                    .then(|| "HEAD:.mailmap".to_owned())
            });
        let blob = spec.and_then(|spec| {
            crate::repo::rev_id(&self.repo, spec.as_str())
                .map_err(|err| tracing::debug!(error = %err, spec, "no mailmap.blob"))
                .ok()
                .map(gix::Id::detach)
        });

        let file = match config.trusted_path("mailmap.file") {
            Ok(path) => path.map(|path| {
                // Git resolves a relative path against where it runs, which for every
                // command Cogit spawns is the repository root.
                let path = if path.is_relative() {
                    self.root().join(path)
                } else {
                    path
                };
                let stamp = std::fs::metadata(&path).ok().map(|m| FileStamp::of(&m));
                (path, stamp)
            }),
            Err(err) => {
                tracing::warn!(error = %err, context = "mailmap.file");
                None
            }
        };

        Stamp {
            tree_file,
            blob,
            file,
        }
    }

    fn read_mailmap(&self, stamp: &Stamp) -> Mailmap {
        let mut map = Builder::default();
        if stamp.tree_file.is_some()
            && let Some(root) = self.repo.workdir()
        {
            merge_file(&mut map, &root.join(".mailmap"));
        }
        if let Some(blob) = stamp.blob {
            match self.repo.find_object(blob) {
                Ok(object) if object.kind == gix::object::Kind::Blob => map.merge(&object.data),
                Ok(object) => {
                    tracing::warn!(kind = %object.kind, "mailmap.blob is not a blob");
                }
                Err(err) => tracing::warn!(error = %err, context = "mailmap.blob"),
            }
        }
        if let Some((path, Some(_))) = &stamp.file {
            merge_file(&mut map, path);
        }
        map.finish()
    }
}

fn merge_file(map: &mut Builder, path: &Path) {
    match std::fs::read(path) {
        Ok(bytes) => map.merge(&bytes),
        Err(err) => tracing::warn!(error = %err, path = %path.display(), "cannot read a mailmap"),
    }
}

#[cfg(test)]
mod tests {
    use super::Mailmap;

    fn shown(map: &Mailmap, name: &str, email: &str) -> (String, String) {
        let (name, email) = map.canonical(name, email);
        (name.to_owned(), email.to_owned())
    }

    #[test]
    fn duplicate_rules_keep_only_a_bounded_batch_across_sources() {
        for keys in [1, 10, 53] {
            let mut builder = super::Builder::default();
            for i in 0..5000 {
                let key = i % keys;
                let line = format!("Person {i} <new{i}@x> <old{key}@x>\n");
                builder.merge(line.as_bytes());
                assert!(builder.0.len() <= keys * 4);
            }
            builder.merge(b"Last <OLD0@x>\n");
            let map = builder.finish();
            assert_eq!(map.entries.len(), keys);
            let address = format!("new{}@x", 4999 / keys * keys);
            assert_eq!(map.canonical("Old", "old0@x"), ("Last", address.as_str()));
        }
    }

    #[test]
    fn lossy_email_keys_keep_the_last_mapping() {
        let map = Mailmap::parse(b"A <\xff@x>\nB <\xff@x>\nC <\xef\xbf\xbd@x>\n");
        assert_eq!(map.canonical("Old", "\u{fffd}@x").0, "C");
    }

    #[test]
    fn unsorted_folded_duplicates_preserve_the_order_of_rules() {
        let map = Mailmap::parse(b"First <a@x> Bob <ALL@x>\nLast <last@x>\n<new@x> <all@x>\nOther <b@x> Ana <all@x>\nSecond <c@x> BOB <all@X>\nGroup <All@x>\n");
        assert_eq!(map.canonical("bob", "All@x"), ("Second", "c@x"));
        assert_eq!(map.canonical("ana", "all@x"), ("Other", "b@x"));
        assert_eq!(map.canonical("else", "all@X"), ("Group", "new@x"));
    }

    #[test]
    fn a_later_name_line_keeps_the_address_an_earlier_line_gave() {
        let map = Mailmap::parse(b"<new@x> <old@x>\nNew Name <old@x>\n");

        assert_eq!(
            shown(&map, "Old", "old@x"),
            ("New Name".to_owned(), "new@x".to_owned())
        );
    }

    #[test]
    fn a_match_by_address_keeps_the_case_it_was_committed_with() {
        let map = Mailmap::parse(b"Proper <ann@x>\n");

        assert_eq!(
            shown(&map, "ann", "Ann@X"),
            ("Proper".to_owned(), "Ann@X".to_owned())
        );
    }

    #[test]
    fn a_by_name_line_wins_over_the_address_line_only_for_that_name() {
        let map = Mailmap::parse(b"Everyone <all@x>\nRobert <rob@x> Bob <all@x>\n");

        assert_eq!(
            shown(&map, "BOB", "ALL@x"),
            ("Robert".to_owned(), "rob@x".to_owned())
        );
        assert_eq!(
            shown(&map, "Carol", "all@x"),
            ("Everyone".to_owned(), "all@x".to_owned())
        );
    }

    #[test]
    fn an_address_known_only_by_name_is_left_alone_for_other_names() {
        let map = Mailmap::parse(b"Robert <rob@x> Bob <all@x>\n");

        assert_eq!(
            shown(&map, "Carol", "all@x"),
            ("Carol".to_owned(), "all@x".to_owned())
        );
    }

    #[test]
    fn apply_leaves_an_unmapped_identity_untouched() {
        let map = Mailmap::parse(b"Proper <ann@x>\n");
        let (mut name, mut email) = ("Eve".to_owned(), "eve@x".to_owned());

        map.apply(&mut name, &mut email);

        assert_eq!((name.as_str(), email.as_str()), ("Eve", "eve@x"));
    }
}
