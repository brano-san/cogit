use crate::{RepoRefs, RepoSummary};
use git_engine::{Branch, FileEntry, Tag, WorktreeFiles};
use serde::{Serialize, Serializer};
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
