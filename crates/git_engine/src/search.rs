use rayon::prelude::*;

use crate::graph_walk::{ByTime, CommitReader, CutParents, Horizon, Reuse, WalkedHistory};
use crate::smart_order::SmartOrder;
use crate::text_search::{TextMatch, contains_lowered};
use crate::topo::{
    LOOKAHEAD, in_date_order, in_graph_order, in_graph_order_streamed, merged_after_head,
};
use crate::{CommitRow, CommitText, Mailmap, RepoHandle, Result, TextFields};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SkippedRef {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct CommitQuery {
    pub author: Option<String>,
    pub message: Option<String>,
    pub oid_prefix: Option<String>,
    #[specta(type = Option<specta_typescript::Number>)]
    pub since: Option<i64>,
    #[specta(type = Option<specta_typescript::Number>)]
    pub until: Option<i64>,
    pub path: Option<String>,
    /// The filter's free text, looked for in the fields of `text_in` (F-560).
    pub text: Option<String>,
    #[serde(default)]
    pub text_in: TextFields,
    /// Refs the References panel ticked; `None` is every ref, `Some([])` is none.
    #[serde(default)]
    pub visible_refs: Option<Vec<String>>,
    /// How the graph shows the walked history; a filtered list ignores it.
    #[serde(default)]
    pub view: GraphView,
    /// Not a filter: how the graph this load lays out cuts long links (R-330).
    #[serde(default)]
    pub long_link_rows: Option<u32>,
}

/// Graph modes that decide which commits the graph shows: the walk follows first parents,
/// `graph_engine::ViewFilter` collapses merged branches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct GraphView {
    /// `--first-parent`: one line per ticked ref, merged branches left out.
    pub first_parent: bool,
    /// A merged branch is one row at its merge, but for the merges in `expanded`.
    pub collapse_merged: bool,
    pub expanded: Vec<String>,
    /// Show Graph While Filtering: a filtered list keeps lines between its matches (R-575).
    pub filtered_graph: bool,
    /// `--date-order` instead of the default `--topo-order` (R-766).
    pub date_order: bool,
    pub smart_order: bool,
}

/// Commits a name or content search tests at once, and the share one thread takes (R-625).
const SCAN_BATCH: usize = 1024;
const SCAN_CHUNK: usize = 16;

#[test]
fn a_stopped_graph_walk_bounds_parent_reads_before_the_first_match() {
    #[derive(Debug, Default)]
    struct History {
        stop: crate::NetworkStop,
        reads: std::cell::Cell<usize>,
    }

    impl crate::KnownCommits for History {
        fn time_and_parents(&self, _: &gix::ObjectId) -> Option<(i64, crate::Parents)> {
            let count = self.reads.get() + 1;
            self.reads.set(count);
            if count == 64 {
                self.stop.stop();
            }
            None
        }
    }

    let f = test_fixtures::stress(8192).unwrap();
    for indexed in [false, true] {
        if indexed {
            f.git(&["commit-graph", "write", "--reachable"]).unwrap();
        }
        for smart_order in [false, true] {
            let history = History::default();
            let repo = RepoHandle::open(f.path())
                .unwrap()
                .with_stop(history.stop.clone());
            let query = CommitQuery {
                text: Some("absent-0".into()),
                text_in: TextFields {
                    content: true,
                    ..Default::default()
                },
                view: GraphView {
                    smart_order,
                    ..Default::default()
                },
                ..Default::default()
            };
            let rows = GraphRows {
                reuse: Some(Reuse { history: &history }),
                record: None,
                text: true,
                cut: None,
            };
            repo.graph_commits(&query, 128, rows, |_| panic!()).unwrap();
            assert!(history.stop.is_stopped());
            let reads = history.reads.get();
            assert!(
                reads <= SCAN_BATCH,
                "{reads} reads, indexed={indexed}, smart={smart_order}"
            );
        }
    }
}

#[test]
fn a_stop_between_batches_works_without_a_single_match() {
    let f = test_fixtures::linear(1).unwrap();
    let id = gix::ObjectId::from_hex(f.oid("HEAD").unwrap().as_bytes()).unwrap();
    for heavy in [false, true] {
        let stop = crate::NetworkStop::default();
        let repo = RepoHandle::open(f.path()).unwrap().with_stop(stop.clone());
        let query = CommitQuery {
            text: Some("absent-text".into()),
            text_in: TextFields {
                name: heavy,
                ..Default::default()
            },
            ..Default::default()
        };
        let passed = PassedCommits::default();
        let rows = Rows {
            record: None,
            text: true,
            single_pass: false,
            passed: Some(&passed),
        };
        let walk = (0..SCAN_BATCH * 3).map(|i| {
            if i == 63 {
                stop.stop();
            }
            (id, crate::Parents::new(), 0)
        });
        repo.stream_rows(&query, None, 200, walk, rows, |_| panic!())
            .unwrap();
        assert!(stop.is_stopped());
        assert!(passed.take().len() <= SCAN_BATCH);
    }
}

impl CommitQuery {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.filters_rows() && self.visible_refs.is_none() && self.view == GraphView::default()
    }

    /// A per-commit predicate forces a flat list; narrowing the ticked refs or following
    /// first parents only does not (R-51). The fields to search mean nothing without text.
    #[must_use]
    pub fn filters_rows(&self) -> bool {
        self.author.is_some()
            || self.message.is_some()
            || self.oid_prefix.is_some()
            || self.since.is_some()
            || self.until.is_some()
            || self.path.is_some()
            || self.text.is_some()
    }
}

/// A query's per-commit fields, lowered once per walk instead of once per row.
#[derive(Debug)]
struct RowFilter {
    message: Option<String>,
    author: Option<String>,
    oid_prefix: Option<String>,
    since: Option<i64>,
    until: Option<i64>,
}

impl RowFilter {
    fn of(query: &CommitQuery) -> Self {
        Self {
            message: query.message.as_deref().map(str::to_lowercase),
            author: query.author.as_deref().map(str::to_lowercase),
            oid_prefix: query.oid_prefix.as_deref().map(str::to_ascii_lowercase),
            since: query.since,
            until: query.until,
        }
    }

    fn matches(&self, commit: &CommitView<'_>) -> bool {
        if let Some(message) = &self.message
            && !contains_lowered(&commit.summary, message)
        {
            return false;
        }
        if let Some(author) = &self.author
            && !contains_lowered(commit.author_name, author)
            && !contains_lowered(commit.author_email, author)
        {
            return false;
        }
        if let Some(prefix) = &self.oid_prefix {
            let mut hex = [0_u8; 64];
            if !commit
                .object
                .id
                .hex_to_buf(&mut hex)
                .starts_with(prefix.as_str())
            {
                return false;
            }
        }
        if self.since.is_some_and(|since| commit.time < since) {
            return false;
        }
        if self.until.is_some_and(|until| commit.time > until) {
            return false;
        }
        true
    }
}

pub(crate) struct CommitView<'a> {
    pub(crate) object: &'a gix::Commit<'a>,
    pub(crate) time: i64,
    pub(crate) tz_offset_minutes: i32,
    pub(crate) summary: std::borrow::Cow<'a, str>,
    pub(crate) message: &'a [u8],
    pub(crate) author_name: &'a str,
    pub(crate) author_email: &'a str,
    pub(crate) committer: gix::actor::SignatureRef<'a>,
    pub(crate) same_author: bool,
}

impl CommitView<'_> {
    pub(crate) fn into_text(self, mailmap: &Mailmap, names: &mut crate::Names) -> CommitText {
        let committer_identity = if self.same_author {
            None
        } else {
            let name = lossy(self.committer.name);
            let email = lossy(self.committer.email);
            crate::history::distinct_committer(
                (self.author_name, self.author_email),
                mailmap.canonical(&name, &email),
            )
            .map(|identity| names.intern(&identity))
        };
        CommitText {
            summary: self.summary.into_owned(),
            author_name: names.intern(self.author_name),
            author_email: names.intern(self.author_email),
            committer_identity,
            tz_offset_minutes: self.tz_offset_minutes,
        }
    }
}

/// A walked commit as the graph takes it: ids, not hex; `text` stays empty unless read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphCommit {
    pub id: gix::ObjectId,
    /// Git order: the first parent is the mainline, which lane allocation relies on.
    pub parents: crate::Parents,
    pub time: i64,
    pub text: CommitText,
}

impl GraphCommit {
    /// The row search and history hand out: hex at the IPC edge.
    #[must_use]
    pub fn into_row(self) -> CommitRow {
        CommitRow {
            oid: self.id.to_string(),
            parents: self.parents.iter().map(ToString::to_string).collect(),
            summary: self.text.summary,
            author_name: self.text.author_name.to_string(),
            author_email: self.text.author_email.to_string(),
            committer_identity: self.text.committer_identity.as_deref().map(str::to_owned),
            timestamp: self.time,
            tz_offset_minutes: self.text.tz_offset_minutes,
        }
    }
}

impl RepoHandle {
    /// Every tip peeled to a commit; a ref that names none is reported, not fatal (R-157).
    /// The commits the walk for `query` starts from, as hex ids.
    pub fn walk_tips(&self, query: &CommitQuery) -> Result<Vec<gix::ObjectId>> {
        Ok(self.tips_for(query, &GraphHeads::read(self))?.ids)
    }

    pub(crate) fn tips_for(&self, query: &CommitQuery, heads: &GraphHeads) -> Result<Tips> {
        #[cfg(feature = "test-probes")]
        crate::probes::hit(crate::probes::Operation::Tips);
        #[cfg(test)]
        RESOLUTIONS.set(RESOLUTIONS.get() + 1);
        let Some(names) = query.visible_refs.as_deref() else {
            return Ok(Tips {
                ids: self.graph_tips(heads)?,
                ..Tips::default()
            });
        };

        let mut tips = Tips::default();
        for rev in names {
            let Some(id) = (if rev == "HEAD" {
                heads
                    .head
                    .map(|id| gix::prelude::ObjectIdExt::attach(id, &self.repo))
            } else {
                crate::repo::rev_id(&self.repo, rev.as_str()).ok()
            }) else {
                tracing::debug!(rev, "a ticked ref no longer resolves");
                continue;
            };
            match id.object().map(gix::Object::peel_to_commit) {
                Ok(Ok(commit)) => {
                    tips.ids.push(commit.id);
                }
                _ => tips.skipped.push(SkippedRef {
                    name: rev.clone(),
                    reason: "Tag does not point to a commit".to_owned(),
                }),
            }
        }
        // With HEAD comes the branch a merge in progress takes in: drawn as merged (07 §4).
        if names.iter().any(|name| name == "HEAD") {
            tips.ids.extend(heads.merge);
        }
        if !tips.skipped.is_empty() {
            tracing::warn!(
                skipped = tips.skipped.len(),
                "ticked refs left out of the graph"
            );
        }
        tips.ids.sort_unstable();
        tips.ids.dedup();
        Ok(tips)
    }

    /// In the graph's order (`query.view`): for search, history, Investigate.
    pub fn search_commits(
        &self,
        query: &CommitQuery,
        chunk_size: usize,
        mut on_chunk: impl FnMut(Vec<CommitRow>) -> bool,
    ) -> Result<Vec<SkippedRef>> {
        let rows = GraphRows {
            reuse: None,
            record: None,
            text: true,
            cut: None,
        };
        self.graph_commits(query, chunk_size, rows, |chunk| {
            on_chunk(chunk.into_iter().map(GraphCommit::into_row).collect())
        })
    }

    /// `search_commits` for the graph: time and parents of a commit `reuse` holds come from
    /// there (R-301); `record` lists every row for the walk after it; without `text`, rows
    /// carry no subject or author, only what the walk read (R-302); `cut` hears of the
    /// parents the walk will never list, before the row that names them.
    pub fn graph_commits(
        &self,
        query: &CommitQuery,
        chunk_size: usize,
        rows: GraphRows<'_, '_>,
        on_chunk: impl FnMut(Vec<GraphCommit>) -> bool,
    ) -> Result<Vec<SkippedRef>> {
        self.graph_commits_passing(query, chunk_size, rows, None, None, on_chunk)
    }

    /// `graph_commits` that lists in `passed` the commits the filter left out, in order.
    pub fn graph_commits_passing(
        &self,
        query: &CommitQuery,
        chunk_size: usize,
        rows: GraphRows<'_, '_>,
        passed: Option<&PassedCommits>,
        topology: Option<&mut dyn crate::Topology>,
        on_chunk: impl FnMut(Vec<GraphCommit>) -> bool,
    ) -> Result<Vec<SkippedRef>> {
        self.walk_graph(
            GraphRequest::new(query),
            chunk_size,
            rows,
            passed,
            topology,
            on_chunk,
        )
    }

    pub fn walk_graph(
        &self,
        mut request: GraphRequest<'_>,
        chunk_size: usize,
        rows: GraphRows<'_, '_>,
        passed: Option<&PassedCommits>,
        topology: Option<&mut dyn crate::Topology>,
        on_chunk: impl FnMut(Vec<GraphCommit>) -> bool,
    ) -> Result<Vec<SkippedRef>> {
        let query = request.query;
        let GraphRows {
            reuse,
            record,
            text,
            cut,
        } = rows;
        // Rows without text cannot be matched against a filter.
        let text = text || query.filters_rows();
        let heads = request
            .heads
            .take()
            .unwrap_or_else(|| GraphHeads::read(self));
        let Tips { ids: tips, skipped } = match request.tips {
            Some(tips) => tips,
            None => self.tips_for(query, &heads)?,
        };
        if !tips.is_empty() && !self.graph_stopped() {
            let head = heads.first_of(&tips);
            let mut uncached;
            let objects = if text {
                &self.repo
            } else {
                uncached = self.repo.clone();
                uncached.object_cache_size(None);
                &uncached
            };
            let mut reader = CommitReader::new(objects);
            // A filtered list shows matches from every line, the merged ones too (#26).
            let first_parent = query.view.first_parent && !query.filters_rows();
            let shallow = self.shallow_commits();
            let merging = head.zip(heads.merge).filter(|_| !first_parent);
            if let Some(cache) = topology
                && !reader.has_graph()
                && !query.view.date_order
                && merging.is_none()
                && shallow.is_empty()
                && self.allows_topology()
                && cache.load(self.common_dir())
            {
                reader.topology = Some(cache);
            }
            let leveled = !query.view.date_order
                && merging.is_none()
                && shallow.is_empty()
                && reader.has_sound_levels();
            let batch = tips.len() >= 128
                && !query.view.date_order
                && !text
                && !first_parent
                && merging.is_none()
                && shallow.is_empty()
                && reuse.is_none()
                && !reader.has_graph()
                && !leveled;
            let pool = batch
                .then(crate::graph_walk::read_pool)
                .flatten()
                .filter(|pool| pool.current_num_threads() > 1);
            let rows = Rows {
                record,
                text,
                passed,
                single_pass: query.filters_rows() && query.path.is_none() && reader.covers(&tips),
            };
            let mut until_poll = 0;
            let mut stop_walk = || {
                if until_poll == 0 {
                    if self.graph_stopped() {
                        return true;
                    }
                    until_poll = SCAN_CHUNK;
                }
                until_poll -= 1;
                false
            };
            if pool.is_some() || query.view.smart_order && !query.view.date_order {
                let read = |id| {
                    if stop_walk() {
                        return None;
                    }
                    let found = reuse
                        .and_then(|reuse| reuse.read(&id))
                        .map(|(time, parents)| {
                            (time, parents, reader.level(&id).unwrap_or(u32::MAX))
                        })
                        .or_else(|| reader.read_with_level(id));
                    if let Some(cut) = cut {
                        if found.is_none() {
                            cut.insert(id);
                        }
                        if shallow.binary_search(&id).is_ok() {
                            cut.insert_shallow(id);
                        }
                    }
                    found.map(|(time, parents, level)| {
                        (time, parents, if leveled { level } else { u32::MAX })
                    })
                };
                let mut ordered =
                    SmartOrder::new(tips, read, head, first_parent, shallow.clone(), merging);
                if let Some(pool) = pool {
                    ordered.expand_all(
                        query.view.smart_order,
                        cut,
                        crate::graph_walk::decoder(objects, pool),
                    );
                }
                self.stream_rows(query, request.shown, chunk_size, ordered, rows, on_chunk)?;
                return Ok(skipped);
            }
            let read = |id| {
                if stop_walk() {
                    return None;
                }
                let found = reuse
                    .and_then(|reuse| reuse.read(&id))
                    .or_else(|| reader.read(id));
                if found.is_none()
                    && let Some(cut) = cut
                {
                    cut.insert(id);
                }
                found
            };
            let horizon = Horizon::default();
            let levels = leveled.then(|| (|id: &gix::ObjectId| reader.level(id), horizon.clone()));
            let walk = ByTime::leveled(tips, read, levels, first_parent, shallow.clone()).inspect(
                |(id, _, _)| {
                    if let Some(cut) = cut
                        && shallow.binary_search(id).is_ok()
                    {
                        cut.insert_shallow(*id);
                    }
                },
            );
            let settled = |id: &gix::ObjectId| horizon.settles(reader.level(id));
            // A filtered list keeps the graph's order: it only leaves rows out.
            let ordered: Box<dyn Iterator<Item = _>> = match (merging, query.view.date_order) {
                (Some((head, merge)), true) => Box::new(
                    in_date_order(merged_after_head(walk, head, merge), LOOKAHEAD, Some(head))
                        .map(|ordered| ordered.item),
                ),
                (Some((head, merge)), false) => Box::new(
                    in_graph_order(
                        merged_after_head(walk, head, merge),
                        Some(head),
                        first_parent,
                    )
                    .map(|ordered| ordered.item),
                ),
                (None, true) => Box::new(in_date_order(walk, LOOKAHEAD, head)),
                (None, false) if leveled => {
                    Box::new(in_graph_order_streamed(walk, head, first_parent, settled))
                }
                (None, false) => Box::new(in_graph_order(walk, head, first_parent)),
            };
            self.stream_rows(query, request.shown, chunk_size, ordered, rows, on_chunk)?;
        }
        Ok(skipped)
    }

    fn graph_stopped(&self) -> bool {
        self.stop
            .as_ref()
            .is_some_and(crate::NetworkStop::is_stopped)
    }

    fn stream_rows(
        &self,
        query: &CommitQuery,
        shown: Option<&ShownBy<'_>>,
        chunk_size: usize,
        walk: impl Iterator<Item = (gix::ObjectId, crate::Parents, i64)>,
        mut rows: Rows<'_>,
        mut on_chunk: impl FnMut(Vec<GraphCommit>) -> bool,
    ) -> Result<()> {
        let chunk_size = chunk_size.max(1);
        let stopped = || self.graph_stopped();
        let mut chunk = Vec::with_capacity(chunk_size);
        // Once per walk: a `stat` per row would cost more than reading the commit.
        let prepared;
        let ShownBy {
            mailmap,
            filter,
            text,
            ..
        } = if let Some(shown) = shown {
            shown
        } else {
            prepared = ShownBy {
                query,
                filter: RowFilter::of(query),
                mailmap: if rows.text {
                    self.mailmap()
                } else {
                    std::sync::Arc::default()
                },
                text: self.text_match(query),
            };
            &prepared
        };
        let encoding = rows.text.then(|| self.commit_encoding()).flatten();
        let read = |repo: &gix::Repository,
                    trees: &gix::Repository,
                    id,
                    names: &mut crate::Names,
                    last: &mut Option<PathEntry>| {
            crate::history::inspect_commit(repo, id, encoding, mailmap, |view| {
                // The path last, because it costs two tree lookups per candidate.
                (filter.matches(&view)
                    && text
                        .as_ref()
                        .is_none_or(|text| text.matches(repo, &view, mailmap))
                    && query
                        .path
                        .as_deref()
                        .is_none_or(|path| Self::touches(trees, view.object, path, last)))
                .then(|| (view.time, view.into_text(mailmap, names)))
            })
        };
        let mut emit = |id, parents: crate::Parents, matched: Option<(i64, CommitText)>| {
            let Some((time, text)) = matched else {
                if let Some(passed) = rows.passed {
                    passed.0.borrow_mut().push(Passed {
                        before: chunk.len(),
                        oid: id,
                        first_parent: parents.first().copied(),
                    });
                }
                return true;
            };
            let commit = GraphCommit {
                id,
                parents,
                time,
                text,
            };

            if let Some(record) = rows.record.as_deref_mut() {
                record.push(commit.id, commit.time, &commit.parents);
            }
            chunk.push(commit);
            if chunk.len() >= chunk_size {
                let full = std::mem::replace(&mut chunk, Vec::with_capacity(chunk_size));
                if stopped() || !on_chunk(full) {
                    return false;
                }
            }
            true
        };
        if text.as_ref().is_some_and(TextMatch::is_heavy) {
            let shared = self.repo.clone().into_sync();
            let pool = std::sync::Mutex::new(Vec::new());
            let readers = || {
                pool.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            };
            let mut walk = walk;
            let mut batch = Vec::new();
            let mut hits = Vec::new();
            while !stopped() {
                // Diffing trees costs far more than walking, so a batch of those is tested at
                // once on every core; the rows still leave in walk order.
                batch.extend(walk.by_ref().take(SCAN_BATCH));
                if batch.is_empty() || stopped() {
                    break;
                }
                hits.resize_with(batch.len(), || Ok(None));
                batch
                    .par_chunks(SCAN_CHUNK)
                    .zip(hits.par_chunks_mut(SCAN_CHUNK))
                    .for_each(|(items, results)| {
                        let repo = readers().pop().unwrap_or_else(|| shared.to_thread_local());
                        let mut names = crate::Names::default();
                        let mut last = None;
                        for ((id, _, _), hit) in items.iter().zip(results) {
                            *hit = read(&repo, &repo, *id, &mut names, &mut last);
                        }
                        readers().push(repo);
                    });
                for ((id, parents, _), hit) in batch.drain(..).zip(hits.drain(..)) {
                    if !emit(id, parents, hit?) {
                        return Ok(());
                    }
                }
            }
        } else {
            let mut uncached;
            let objects = if rows.single_pass || query.path.is_some() {
                uncached = self.repo.clone();
                uncached.object_cache_size(None);
                &uncached
            } else {
                &self.repo
            };
            let repo = if rows.single_pass {
                objects
            } else {
                &self.repo
            };
            let mut names = crate::Names::default();
            let mut last = None;
            for (at, (id, parents, time)) in walk.enumerate() {
                if at.is_multiple_of(SCAN_BATCH) && stopped() {
                    return Ok(());
                }
                let hit = if rows.text {
                    read(repo, objects, id, &mut names, &mut last)?
                } else {
                    Some((time, CommitText::default()))
                };
                if !emit(id, parents, hit) {
                    return Ok(());
                }
            }
        }

        if !chunk.is_empty() && !stopped() {
            on_chunk(chunk);
        }
        Ok(())
    }

    /// Whether the list for `query` holds this commit: a match streams by before its
    /// parents do, and the graph has to know then whether a line to them will end.
    pub fn shown_by(&self, query: &CommitQuery, oid: &str) -> bool {
        self.shown_filter(query).shows(self, oid)
    }

    /// `shown_by` for many commits: the mailmap and the ref names are read once for all.
    #[must_use]
    pub fn shown_filter<'q>(&self, query: &'q CommitQuery) -> ShownBy<'q> {
        ShownBy {
            query,
            filter: RowFilter::of(query),
            mailmap: self.mailmap(),
            text: self.text_match(query),
        }
    }

    /// Against the first parent, as `git log -- path` does before following renames.
    fn touches(
        trees: &gix::Repository,
        commit: &gix::Commit<'_>,
        path: &str,
        last: &mut Option<PathEntry>,
    ) -> bool {
        let current = PathEntry::lookup(trees, commit, path, last);
        let Some(parent) = commit.parent_ids().next() else {
            return current.is_some();
        };
        let before = parent
            .object()
            .ok()
            .and_then(|parent| parent.try_into_commit().ok())
            .and_then(|parent| PathEntry::lookup(trees, &parent, path, last));
        current != before
    }
}

type PathValue = (gix::object::tree::EntryMode, gix::ObjectId);

struct PathEntry {
    id: gix::ObjectId,
    trees: Vec<gix::ObjectId>,
    value: Option<PathValue>,
}

impl PathEntry {
    /// Mode and id: `git log -- path` counts a commit that only makes a file executable.
    fn lookup(
        repo: &gix::Repository,
        commit: &gix::Commit<'_>,
        path: &str,
        last: &mut Option<Self>,
    ) -> Option<PathValue> {
        let cached = last.get_or_insert_with(|| Self {
            id: commit.id,
            trees: Vec::new(),
            value: None,
        });
        if cached.id == commit.id && !cached.trees.is_empty() {
            return cached.value;
        }
        let mut tree = commit.tree_id().ok()?.detach();
        cached.id = commit.id;
        let mut components = std::path::Path::new(path)
            .components()
            .map(|part| part.as_os_str().as_encoded_bytes())
            .peekable();
        let mut depth = 0;
        loop {
            if cached.trees.get(depth) == Some(&tree) {
                return cached.value;
            }
            let Ok(object) = repo.find_object(tree) else {
                cached.trees.clear();
                return None;
            };
            if let Some(slot) = cached.trees.get_mut(depth) {
                *slot = tree;
            } else {
                cached.trees.push(tree);
            }
            depth += 1;
            let data = gix::objs::Data::new(&object.data, object.kind, tree.kind());
            match gix::objs::tree::next_entry(&mut components, data) {
                std::ops::ControlFlow::Continue(next) => tree = next,
                std::ops::ControlFlow::Break(entry) => {
                    cached.trees.truncate(depth);
                    cached.value = entry.map(|e| (e.mode, e.oid.to_owned()));
                    return cached.value;
                }
            }
        }
    }
}

/// Whether commits are in the list for one query (`RepoHandle::shown_filter`).
#[derive(Debug)]
pub struct ShownBy<'q> {
    query: &'q CommitQuery,
    filter: RowFilter,
    mailmap: std::sync::Arc<Mailmap>,
    text: Option<TextMatch>,
}

/// Text of a commit object as `str`, copied only when it is not UTF-8.
pub(crate) fn lossy(bytes: &gix::bstr::BStr) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(<gix::bstr::BStr as AsRef<[u8]>>::as_ref(bytes))
}

impl ShownBy<'_> {
    #[must_use]
    pub fn shows(&self, handle: &RepoHandle, oid: &str) -> bool {
        gix::ObjectId::from_hex(oid.as_bytes()).is_ok_and(|id| self.shows_id(handle, id))
    }

    #[must_use]
    pub fn shows_id(&self, handle: &RepoHandle, id: gix::ObjectId) -> bool {
        #[cfg(feature = "test-probes")]
        crate::probes::hit(crate::probes::Operation::Predicate);
        // Matched where it lies in the object: nothing is copied for a yes or a no.
        crate::history::inspect_commit(
            &handle.repo,
            id,
            handle.commit_encoding(),
            &self.mailmap,
            |commit| {
                self.filter.matches(&commit)
                    && self
                        .text
                        .as_ref()
                        .is_none_or(|text| text.matches(&handle.repo, &commit, &self.mailmap))
                    && self.query.path.as_deref().is_none_or(|path| {
                        RepoHandle::touches(&handle.repo, commit.object, path, &mut None)
                    })
            },
        )
        .unwrap_or(false)
    }
}

/// Where a walk lists its rows, and whether it reads their text.
struct Rows<'h> {
    record: Option<&'h mut WalkedHistory>,
    text: bool,
    single_pass: bool,
    passed: Option<&'h PassedCommits>,
}

/// A commit a filter left out, before the row `before` of the chunk being filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passed {
    pub before: usize,
    pub oid: gix::ObjectId,
    pub first_parent: Option<gix::ObjectId>,
}

/// What a filtered walk left out, taken chunk by chunk for lines drawn through it (R-575).
#[derive(Debug, Default)]
pub struct PassedCommits(std::cell::RefCell<Vec<Passed>>);

impl PassedCommits {
    #[must_use]
    pub fn take(&self) -> Vec<Passed> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

#[derive(Debug, Hash)]
pub struct GraphHeads {
    pub head: Option<gix::ObjectId>,
    pub merge: Option<gix::ObjectId>,
    name: Option<gix::bstr::BString>,
}

impl GraphHeads {
    fn read(repo: &RepoHandle) -> Self {
        let head = repo.repo.head().ok();
        Self {
            head: head.as_ref().and_then(|h| h.id()).map(gix::Id::detach),
            name: head
                .as_ref()
                .and_then(|h| h.referent_name())
                .map(|n| n.as_bstr().to_owned()),
            merge: repo.merge_head(),
        }
    }

    /// HEAD, when it is a tip: `first` has to be in the walk, or all of it is read up front.
    fn first_of(&self, tips: &[gix::ObjectId]) -> Option<gix::ObjectId> {
        self.head.filter(|head| tips.contains(head))
    }
}

#[derive(Debug)]
pub struct GraphRequest<'q> {
    query: &'q CommitQuery,
    tips: Option<Tips>,
    heads: Option<GraphHeads>,
    shown: Option<&'q ShownBy<'q>>,
}

impl<'q> GraphRequest<'q> {
    #[must_use]
    pub fn new(query: &'q CommitQuery) -> Self {
        Self {
            query,
            tips: None,
            heads: None,
            shown: None,
        }
    }

    #[must_use]
    pub fn query(&self) -> &'q CommitQuery {
        self.query
    }

    #[must_use]
    pub fn with_filter(mut self, shown: Option<&'q ShownBy<'q>>) -> Self {
        self.shown = shown;
        self
    }

    pub fn heads(&mut self, repo: &RepoHandle) -> &GraphHeads {
        self.heads.get_or_insert_with(|| GraphHeads::read(repo))
    }

    pub(crate) fn resolve(&mut self, repo: &RepoHandle) -> Result<&Tips> {
        let heads = self.heads.get_or_insert_with(|| GraphHeads::read(repo));
        Ok(match &mut self.tips {
            Some(tips) => tips,
            empty => empty.insert(repo.tips_for(self.query, heads)?),
        })
    }

    pub fn roots(&mut self, repo: &RepoHandle) -> Result<&[gix::ObjectId]> {
        Ok(&self.resolve(repo)?.ids)
    }
}

/// The commits a walk starts from.
#[derive(Debug, Default)]
pub(crate) struct Tips {
    pub(crate) ids: Vec<gix::ObjectId>,
    pub(crate) skipped: Vec<SkippedRef>,
}

/// How a graph walk gets and gives its rows (`graph_commits`).
#[derive(Debug)]
pub struct GraphRows<'r, 'h> {
    pub reuse: Option<Reuse<'r>>,
    pub record: Option<&'h mut WalkedHistory>,
    pub text: bool,
    pub cut: Option<&'h CutParents>,
}

#[cfg(test)]
thread_local! {
    static RESOLUTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn collapsed_selection_resolves_once() {
    let f = test_fixtures::linear(2).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let query = CommitQuery {
        visible_refs: Some(vec!["HEAD".into()]),
        ..Default::default()
    };
    RESOLUTIONS.set(0);
    let mut request = GraphRequest::new(&query);
    let stamp = repo.graph_fingerprint(&mut request).unwrap();
    let roots = request.roots(&repo).unwrap().to_vec();
    f.write_file("fresh", "new").unwrap();
    f.git(&["add", "fresh"]).unwrap();
    f.commit_staged(3, "new tip").unwrap();
    let rows = GraphRows {
        reuse: None,
        record: None,
        text: false,
        cut: None,
    };
    let mut ids = Vec::new();
    repo.walk_graph(request, 128, rows, None, None, |chunk| {
        ids.extend(chunk.iter().map(|c| c.id));
        true
    })
    .unwrap();
    assert_eq!(roots, &ids[..1]);
    assert_eq!(RESOLUTIONS.get(), 1);
    assert_ne!(stamp, repo.refs_fingerprint(&query).unwrap());
}
