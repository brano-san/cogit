use crate::{RepoRefs, RepoSummary};
use git_engine::{BlameLine, Branch, FileEntry, Tag, WorktreeFiles};
use serde::{Deserialize, Serialize, Serializer};
use std::sync::Arc;

pub(crate) struct Compact<T>(pub T);

impl Serialize for Compact<&[Branch]> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|b| {
            (
                &b.name,
                &b.full_name,
                b.kind,
                &b.oid,
                b.is_head,
                &b.upstream,
                &b.push_remote,
                &b.push_target,
                b.ahead,
                b.behind,
                b.push_ahead,
                b.push_behind,
            )
        }))
    }
}

impl Serialize for Compact<&[Tag]> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|t| {
            (
                &t.name,
                &t.full_name,
                &t.oid,
                t.is_annotated,
                t.points_to_commit,
                &t.group,
            )
        }))
    }
}

impl Serialize for Compact<&RepoSummary> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let r = self.0;
        (
            r.repo,
            &r.root,
            &r.name,
            r.is_bare,
            &r.head,
            Compact(r.branches.as_slice()),
            Compact(r.tags.as_slice()),
            &r.status,
            &r.state,
            &r.index_lock,
            &r.tag_group_separator,
        )
            .serialize(serializer)
    }
}

impl Serialize for Compact<&RepoRefs> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let r = self.0;
        (
            &r.head,
            Compact(r.branches.as_slice()),
            Compact(r.tags.as_slice()),
            &r.state,
            &r.index_lock,
        )
            .serialize(serializer)
    }
}

impl Serialize for Compact<&FileEntry> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let f = self.0;
        if f.mode_change.is_none()
            && f.similarity.is_none()
            && f.submodule.is_none()
            && f.conflict.is_none()
        {
            (&f.path, &f.old_path, &f.status, &f.mode).serialize(serializer)
        } else {
            f.serialize(serializer)
        }
    }
}

impl Serialize for Compact<&Vec<FileEntry>> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(Compact))
    }
}

impl Serialize for Compact<&Vec<BlameLine>> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|line| {
            (
                line.line,
                &line.text,
                &line.oid,
                &line.summary,
                &line.author,
                &line.email,
                line.timestamp,
            )
        }))
    }
}

#[derive(Serialize, Deserialize)]
struct Indexed<T, L = T> {
    commits: Vec<(T, T, T, T, i64)>,
    lines: Vec<(u32, L, usize)>,
}

const METADATA_BUDGET: usize = 256 * 1024 * 1024;

fn index_blame(rows: &[BlameLine]) -> Option<Indexed<&str>> {
    if rows.len() < 32 || rows[..32].windows(2).all(|pair| pair[0].oid != pair[1].oid) {
        return None;
    }
    let mut keys = std::collections::HashMap::new();
    let mut commits = Vec::new();
    let mut lines = Vec::with_capacity(rows.len());
    let mut budget = METADATA_BUDGET;
    for row in rows {
        let key = (
            row.oid.as_ref(),
            row.summary.as_ref(),
            row.author.as_ref(),
            row.email.as_ref(),
            row.timestamp,
        );
        budget = budget.checked_sub(key.0.len() + key.1.len() + key.2.len() + key.3.len())?;
        let index = *keys.entry(key).or_insert_with(|| {
            commits.push(key);
            commits.len() - 1
        });
        if commits.len() > rows.len() / 2 {
            return None;
        }
        lines.push((row.line, row.text.as_str(), index));
    }
    Some(Indexed { commits, lines })
}

pub(crate) fn blame_reply(
    result: Result<Vec<BlameLine>, git_engine::GitError>,
    compact: bool,
    indexed: bool,
) -> Result<agent::Json, agent::Json> {
    if compact
        && indexed
        && let Ok(rows) = &result
        && let Some(data) = index_blame(rows)
    {
        return Ok(crate::backend::to_raw(&data));
    }
    reply(result, compact)
}

pub(crate) struct Blame(pub(crate) Vec<BlameLine>);

impl<'de> Deserialize<'de> for Blame {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Blame;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("blame lines or an indexed blame reply")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, seq: A) -> Result<Blame, A::Error> {
                Vec::deserialize(serde::de::value::SeqAccessDeserializer::new(seq)).map(Blame)
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Blame, A::Error> {
                let Indexed { commits, lines } =
                    Indexed::<std::sync::Arc<str>, String>::deserialize(
                        serde::de::value::MapAccessDeserializer::new(map),
                    )?;
                let mut out = Vec::with_capacity(lines.len());
                let mut budget = METADATA_BUDGET;
                for (line, text, i) in lines {
                    let (oid, summary, author, email, timestamp) = commits
                        .get(i)
                        .ok_or_else(|| serde::de::Error::custom("invalid blame commit index"))?;
                    budget = budget
                        .checked_sub(oid.len() + summary.len() + author.len() + email.len())
                        .ok_or_else(|| {
                            serde::de::Error::custom("blame metadata exceeds 256 MiB")
                        })?;
                    out.push(BlameLine {
                        line,
                        text,
                        oid: oid.clone(),
                        summary: summary.clone(),
                        author: author.clone(),
                        email: email.clone(),
                        timestamp: *timestamp,
                    });
                }
                Ok(Blame(out))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

impl Serialize for Compact<&Arc<WorktreeFiles>> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let files = self.0;
        (
            Compact(&files.staged),
            Compact(&files.unstaged),
            &files.state,
        )
            .serialize(serializer)
    }
}

pub(crate) fn reply<T: Serialize>(
    result: Result<T, git_engine::GitError>,
    compact: bool,
) -> Result<agent::Json, agent::Json>
where
    for<'a> Compact<&'a T>: Serialize,
{
    if compact {
        result
            .map(|value| crate::backend::to_raw(&Compact(&value)))
            .map_err(|error| crate::backend::to_raw(&error))
    } else {
        crate::backend::answer(result)
    }
}

#[test]
fn indexed_blame_keeps_complete_metadata_and_reads_both_legacy_shapes() {
    let mut rows: Vec<_> = (1..=64)
        .map(|line| BlameLine {
            line,
            text: format!("line {line} \r\n"),
            oid: "a".repeat(40).into(),
            summary: format!("summary {}", line % 2).into(),
            author: "José".into(),
            email: format!("{}@example.org", line % 3).into(),
            timestamp: -42,
        })
        .collect();
    let mut compact_len = 0;
    for (compact, indexed) in [(false, false), (true, false), (true, true)] {
        let body = blame_reply(Ok(rows.clone()), compact, indexed).unwrap();
        assert_eq!(body.get().starts_with('{'), indexed);
        assert_eq!(serde_json::from_str::<Blame>(body.get()).unwrap().0, rows);
        if indexed {
            assert!(body.get().len() < compact_len);
            let decoded = serde_json::from_str::<Blame>(body.get()).unwrap().0;
            let ids: std::collections::HashSet<_> =
                decoded.iter().map(|line| line.oid.as_ptr()).collect();
            assert_eq!(ids.len(), 6);
        } else {
            compact_len = body.get().len();
        }
    }
    assert!(index_blame(&rows[..8]).is_none());
    for row in &mut rows {
        row.oid = row.line.to_string().into();
    }
    assert!(index_blame(&rows).is_none());
    rows[0].oid = rows[1].oid.clone();
    assert!(index_blame(&rows).is_none());
    assert!(serde_json::from_str::<Blame>(r#"{"commits":[],"lines":[[1,"x",0]]}"#).is_err());
}

#[test]
fn packed_fields_keep_distinct_tracking_counts_tag_groups_and_rename_details() {
    let branches = [Branch {
        name: "topic".into(),
        full_name: "refs/heads/topic".into(),
        kind: git_engine::BranchKind::Local,
        oid: "abcdef".into(),
        is_head: true,
        upstream: Some("main/topic".into()),
        push_remote: Some("fork".into()),
        push_target: Some("fork/topic".into()),
        ahead: 1,
        behind: 2,
        push_ahead: Some(3),
        push_behind: Some(4),
    }];
    let tags = [Tag {
        name: "release/1".into(),
        full_name: "refs/tags/release/1".into(),
        oid: "fedcba".into(),
        is_annotated: true,
        points_to_commit: false,
        group: Some("release".into()),
    }];
    let files = vec![FileEntry {
        path: "after".into(),
        old_path: Some("before".into()),
        status: git_engine::FileStatus::Renamed,
        mode: git_engine::FileMode::Plain,
        mode_change: Some(git_engine::FileMode::Executable),
        similarity: Some(93),
        submodule: None,
        conflict: None,
    }];
    fn decode<T: serde::de::DeserializeOwned>(packed: impl Serialize) -> T {
        serde_json::from_slice(&serde_json::to_vec(&packed).unwrap()).unwrap()
    }
    assert_eq!(decode::<Vec<Branch>>(Compact(&branches[..])), branches);
    assert_eq!(decode::<Vec<Tag>>(Compact(&tags[..])), tags);
    assert_eq!(decode::<Vec<FileEntry>>(Compact(&files)), files);
}
