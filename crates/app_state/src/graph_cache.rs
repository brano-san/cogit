//! The laid-out graph stays on this side; the UI asks for the rows it shows (R-193). One
//! is kept per repository shown recently, so switching back is a lookup, not a walk (R-300);
//! a new walk takes time and parents from the last one instead of reading them (R-301); and
//! subject and author are read only for the rows a window hands out (R-302).

use crate::graph_overlay::PaintCache;
use crate::{AppState, GraphChunk, RepoId};
use git_engine::{
    CommitQuery, CommitRow, CommitText, GitError, GraphCommit, GraphRows, KnownCommits, Mailmap,
    ObjectId, ObjectMap, RepoHandle, Reuse, SkippedRef, WalkedHistory,
};
use graph_engine::GraphRow;
use parking_lot::{Condvar, Mutex, MutexGuard, RwLock, RwLockWriteGuard};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

/// Rows the background reader reads between two looks at whether it should stop.
const PREFILL_BATCH: usize = 256;

/// Graphs stay until together they pass this; the one asked for last always stays. A
/// 50 000-commit history takes about 13 MB: seven such repositories, or dozens of usual ones.
const GRAPH_CACHE_BYTES: usize = 96 << 20;

/// Between two progress reports after the first: often enough for the scrollbar, rare
/// enough that fifty thousand commits are a handful of messages, not 250.
pub(crate) const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

/// Whether to send a report: the first, the last and one per `every` between them; the rest
/// wait here, not in the IPC layer (INV-09, R-16).
pub(crate) fn progress_due(every: std::time::Duration) -> impl FnMut(bool) -> bool {
    let mut last: Option<std::time::Instant> = None;
    move |is_last| {
        let due = is_last || last.is_none_or(|at| at.elapsed() >= every);
        if due {
            last = Some(std::time::Instant::now());
        }
        due
    }
}

macro_rules! graph_progress {
    ($(#[$attr:meta])* pub struct $name:ident { $($fields:tt)* }) => {
        $(#[$attr])*
        #[derive(Clone, Copy, PartialEq, Eq)]
        #[specta(collect = false)]
        pub struct $name {
            $($fields)*
        }

        #[derive(Debug, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct GraphReport {
            $($fields)*
            #[serde(default, deserialize_with = "present_tree", skip_serializing_if = "Option::is_none")]
            pub working_tree: Option<Option<GraphRow>>,
        }

        impl specta::Type for GraphReport {
            fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
                $(#[$attr])*
                #[serde(rename = "GraphProgress")]
                struct ReportSchema {
                    $($fields)*
                    #[specta(optional)]
                    pub working_tree: Option<GraphRow>,
                }
                ReportSchema::definition(types)
            }
        }
    };
}

graph_progress! {
/// How far the walk got. The rows themselves travel only when asked for, by window.
#[derive(Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GraphProgress {
    pub generation: u32,
    /// Rows laid out so far: the list is this long while the rest is being walked.
    pub total: u32,
    pub is_last: bool,
    /// The graph this one replaces; its first `kept` rows are these rows, row for row, so
    /// the blocks already fetched of them stay good (R-301).
    pub base: Option<u32>,
    pub kept: u32,
}
}

fn present_tree<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<GraphRow>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GraphWindow {
    pub start: u32,
    pub total: u32,
    pub complete: bool,
    pub commits: Vec<CommitRow>,
    /// One per commit, in the same order.
    pub rows: Vec<GraphRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    pub(crate) id: ObjectId,
    pub(crate) time: i64,
    pub(crate) parents: git_engine::Parents,
}

pub(crate) fn take_text(commit: &mut GraphCommit) -> CommitText {
    std::mem::take(&mut commit.text)
}

impl Node {
    pub(crate) fn of(commit: &GraphCommit) -> Self {
        Self {
            id: commit.id,
            time: commit.time,
            parents: commit.parents.clone(),
        }
    }

    fn row(&self, text: CommitText) -> CommitRow {
        CommitRow {
            oid: self.id.to_string(),
            parents: self.parents.iter().map(ToString::to_string).collect(),
            summary: text.summary,
            author_name: text.author_name.to_string(),
            author_email: text.author_email.to_string(),
            committer_identity: text.committer_identity.as_deref().map(str::to_owned),
            timestamp: self.time,
            tz_offset_minutes: text.tz_offset_minutes,
        }
    }

    fn bytes(&self) -> usize {
        size_of::<Self>()
            + if self.parents.spilled() {
                self.parents.capacity() * size_of::<ObjectId>()
            } else {
                0
            }
    }
}

/// Rows of a window, copied out of the cache; `carried` when the rows hold their texts.
struct WindowSlice {
    total: u32,
    commits: Vec<Node>,
    carried: Option<Vec<CommitText>>,
    rows: Vec<GraphRow>,
    texts: Option<Arc<Mutex<Texts>>>,
    complete: bool,
}

/// A laid-out node and its text, as the wire writes them.
struct WireNode<'a> {
    node: &'a Node,
    text: &'a CommitText,
}

impl crate::graph_wire::WireCommit for WireNode<'_> {
    fn timestamp(&self) -> i64 {
        self.node.time
    }

    fn tz_offset_minutes(&self) -> i32 {
        self.text.tz_offset_minutes
    }

    fn texts(&self) -> [&str; 4] {
        [
            &self.text.summary,
            &self.text.author_name,
            &self.text.author_email,
            self.text.committer_identity.as_deref().unwrap_or_default(),
        ]
    }

    fn oid_len(&self) -> usize {
        self.node.id.kind().len_in_hex()
    }

    fn write_oid(&self, out: &mut Vec<u8>, oid_bytes: usize) {
        let mut hex = [0_u8; 64];
        let hex = self.node.id.hex_to_buf(&mut hex);
        crate::graph_wire::write_padded(out, hex.as_bytes(), oid_bytes);
    }
}

#[derive(Debug)]
struct NodeIndex<'a> {
    nodes: &'a [Node],
    at: ObjectMap<ObjectId, u32>,
}

impl<'a> NodeIndex<'a> {
    fn new(nodes: &'a [Node]) -> Self {
        let mut at = ObjectMap::default();
        at.reserve(nodes.len());
        for (row, node) in nodes.iter().enumerate() {
            at.insert(node.id, u32::try_from(row).unwrap_or(u32::MAX));
        }
        Self { nodes, at }
    }
}

impl KnownCommits for NodeIndex<'_> {
    fn time_and_parents(&self, id: &ObjectId) -> Option<(i64, git_engine::Parents)> {
        let node = self.nodes.get(usize::try_from(*self.at.get(id)?).ok()?)?;
        Some((node.time, node.parents.clone()))
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct Laid {
    pub(crate) commits: Vec<Node>,
    texts: Vec<CommitText>,
    rows: Vec<GraphRow>,
    /// Filled once the walk is over; what the next walk takes time and parents from.
    history: Option<WalkedHistory>,
    /// Merges folded by `collapse_merged` and how many commits each holds (#26).
    folds: BTreeMap<u32, u32>,
    /// A merge in progress: the Working Tree row, laid out with the commits (07 §4).
    working_tree: Option<GraphRow>,
}

impl Laid {
    fn total(&self) -> u32 {
        u32::try_from(self.rows.len()).unwrap_or(u32::MAX)
    }

    fn range(&self, start: u32, count: u32) -> std::ops::Range<usize> {
        let len = self.rows.len();
        let from = usize::try_from(start).unwrap_or(usize::MAX).min(len);
        let to = from
            .saturating_add(usize::try_from(count).unwrap_or(usize::MAX))
            .min(len);
        from..to
    }
}

/// Subject and author by commit, through one mailmap (R-390). Shared by the graphs of a
/// repository that read names the same way, so a rebuilt graph starts with them (R-303).
#[derive(Debug)]
struct Texts {
    mailmap: Arc<Mailmap>,
    by_oid: ObjectMap<ObjectId, CommitText>,
    /// Every author once, whichever reader read them (`text_bytes` counts only the pointers).
    names: git_engine::Names,
    bytes: usize,
    loading: Vec<(ObjectId, std::thread::ThreadId)>,
    ready: Arc<Condvar>,
    filled: Weak<Laid>,
    /// A background reader is at work on these.
    filling: bool,
}

fn text_bytes(text: &CommitText) -> usize {
    size_of::<(ObjectId, CommitText)>() + 1 + text.summary.len() + 16
}

impl Texts {
    fn new(mailmap: Arc<Mailmap>) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            mailmap,
            by_oid: ObjectMap::default(),
            names: git_engine::Names::default(),
            bytes: 0,
            loading: Vec::new(),
            ready: Arc::default(),
            filled: Weak::new(),
            filling: false,
        }))
    }

    /// `text` read by another reader takes this cache's copies of its names.
    fn insert(&mut self, oid: ObjectId, mut text: CommitText) {
        self.names.share(&mut text);
        self.bytes += text_bytes(&text);
        if let Some(old) = self.by_oid.insert(oid, text) {
            self.bytes -= text_bytes(&old);
        }
    }

    fn footprint(&self) -> usize {
        self.bytes + self.names.bytes()
    }
}

#[derive(Default)]
struct TextReader {
    names: git_engine::Names,
}

struct Loading<'a, 'b> {
    cache: &'a mut MutexGuard<'b, Texts>,
    oid: ObjectId,
}

impl Drop for Loading<'_, '_> {
    fn drop(&mut self) {
        self.cache.loading.retain(|(id, _)| *id != self.oid);
        self.cache.ready.notify_all();
    }
}

impl TextReader {
    fn read(
        &mut self,
        texts: &Mutex<Texts>,
        commits: &[Node],
        mut lookup: impl FnMut(ObjectId, &Mailmap, &mut git_engine::Names) -> Option<CommitText>,
    ) -> usize {
        let current = std::thread::current().id();
        let mut read = 0;
        for batch in commits.chunks(PREFILL_BATCH) {
            let mut cache = texts.lock();
            let mailmap = Arc::clone(&cache.mailmap);
            'node: for node in batch {
                let oid = node.id;
                while let Some((_, owner)) = cache.loading.iter().find(|(id, _)| *id == oid) {
                    if *owner == current {
                        continue 'node;
                    }
                    Arc::clone(&cache.ready).wait(&mut cache);
                }
                if cache.by_oid.contains_key(&oid) {
                    continue;
                }
                cache.loading.push((oid, current));
                let loading = Loading {
                    cache: &mut cache,
                    oid,
                };
                if let Some(text) =
                    MutexGuard::unlocked(loading.cache, || lookup(oid, &mailmap, &mut self.names))
                {
                    loading.cache.insert(oid, text);
                    read += 1;
                }
            }
            drop(cache);
            if self.names.bytes() > 64 * 1024 {
                self.names = git_engine::Names::default();
            }
        }
        read
    }
}

/// A graph as windows read it: rows, the overlay's paint of them, the texts handed out.
#[derive(Debug, Clone)]
struct Shown {
    generation: u32,
    laid: Arc<Laid>,
    paint: Arc<PaintCache>,
    /// `None` when the rows carry their text, as a filtered list's do.
    texts: Option<Arc<Mutex<Texts>>>,
}

#[derive(Debug)]
struct Graph {
    shown: Shown,
    encoding: Option<String>,
    query: CommitQuery,
    /// `None` when the refs could not be read; such a graph is never reused.
    refs: Option<u64>,
    /// The names a filtered list's rows were matched and read with.
    mailmap: Arc<Mailmap>,
    skipped: Vec<SkippedRef>,
    /// Every row is in.
    ended: bool,
    /// And so is the history: a walk may copy from this graph, a request be answered by it.
    complete: bool,
    /// The graph this walk replaces: still served by its generation until this one ends.
    base: Option<Shown>,
    replaced: Option<Shown>,
    /// What `base`'s rows count toward the budget; its texts and paint are counted live.
    base_bytes: usize,
    /// Leading rows equal to `base`'s, and whether a row that differs has come yet.
    kept: u32,
    parted: bool,
    bytes: usize,
    used: u64,
    /// A filtered list keeps the graph shown before it, whole: clearing the filter goes
    /// back to it with its texts instead of walking and reading everything again.
    unfiltered: Option<Box<Graph>>,
}

impl Graph {
    fn total(&self) -> u32 {
        self.shown.laid.total()
    }

    /// What the cache's budget counts for this graph, and for the one it keeps.
    fn footprint(&self) -> usize {
        self.bytes
            + self
                .shown
                .texts
                .as_ref()
                .map_or(0, |t| t.lock().footprint())
            + self.shown.paint.bytes()
            + self.base.as_ref().map_or(0, |base| {
                let texts = base
                    .texts
                    .as_ref()
                    .filter(|t| {
                        self.shown
                            .texts
                            .as_ref()
                            .is_none_or(|own| !Arc::ptr_eq(t, own))
                    })
                    .map_or(0, |t| t.lock().footprint());
                self.base_bytes + texts + base.paint.bytes()
            })
            + self
                .unfiltered
                .as_ref()
                .map_or(0, |graph| graph.footprint())
    }

    /// What a filtered list replacing this graph keeps for the way back.
    fn unfiltered(mut self) -> (Option<Box<Self>>, Option<Self>) {
        if self.complete && self.shown.texts.is_some() {
            (Some(Box::new(self)), None)
        } else {
            (self.unfiltered.take(), Some(self))
        }
    }

    /// The same rows: same query over the same refs. A filtered list matched its authors
    /// through the mailmap, so it needs that to be the same too.
    fn answers(&self, query: &CommitQuery, refs: Option<u64>, mailmap: &Arc<Mailmap>) -> bool {
        self.complete
            && refs.is_some()
            && self.refs == refs
            && self.query == *query
            && (self.shown.texts.is_some() || &self.mailmap == mailmap)
    }

    /// What a new walk copies from: this graph once complete, else the one it replaces.
    fn reusable(&self) -> Option<Shown> {
        if self.complete {
            Some(self.shown.clone())
        } else {
            self.base.clone()
        }
    }

    /// Counts how far the rows from `from` on repeat `base`, up to the first that differs.
    fn compare(&mut self, from: usize) {
        let Some(base) = &self.base else {
            self.parted = true;
            return;
        };
        if self.parted {
            return;
        }
        let (old, new) = (&base.laid, &self.shown.laid);
        for at in from..new.rows.len() {
            let same = old.rows.get(at) == new.rows.get(at)
                && old.commits.get(at).map(|c| c.id) == new.commits.get(at).map(|c| c.id);
            if !same {
                self.parted = true;
                return;
            }
            self.kept += 1;
        }
    }

    fn progress(&self, is_last: bool) -> GraphProgress {
        GraphProgress {
            generation: self.shown.generation,
            total: self.total(),
            is_last,
            base: self.base.as_ref().map(|base| base.generation),
            kept: self.kept,
        }
    }

    /// Shown again as `generation`; the texts it drops are for the caller to free off the lock.
    fn reissue(
        &mut self,
        generation: u32,
        used: u64,
        mailmap: &Arc<Mailmap>,
    ) -> (GraphProgress, Option<Arc<Mutex<Texts>>>) {
        let mut progress = GraphProgress {
            generation,
            total: self.total(),
            is_last: true,
            base: Some(self.shown.generation),
            kept: self.total(),
        };
        // `.mailmap` changed: the layout stands, the names are read again.
        let mut renamed = None;
        if let Some(texts) = &self.shown.texts
            && &texts.lock().mailmap != mailmap
        {
            renamed = self.shown.texts.replace(Texts::new(Arc::clone(mailmap)));
            progress.kept = 0;
        }
        self.shown.generation = generation;
        self.used = used;
        (progress, renamed)
    }
}

/// What the background reader needs: weak, so a dropped graph ends it.
struct Prefill {
    laid: Weak<Laid>,
    texts: Weak<Mutex<Texts>>,
    walks: Arc<AtomicU64>,
    since: u64,
    /// Trimmed once the texts are in: they count toward its budget.
    cache: Weak<RwLock<GraphCache>>,
}

/// `None` when the rows carry their text or a reader is already on these texts.
fn prefill_of(
    shown: &Shown,
    walks: &Arc<AtomicU64>,
    cache: Weak<RwLock<GraphCache>>,
) -> Option<Prefill> {
    let texts = shown.texts.as_ref()?;
    let laid = Arc::downgrade(&shown.laid);
    {
        let mut texts = texts.lock();
        if texts.filling || texts.filled.ptr_eq(&laid) {
            return None;
        }
        texts.filling = true;
    }
    Some(Prefill {
        laid,
        texts: Arc::downgrade(texts),
        walks: Arc::clone(walks),
        since: walks.load(Ordering::SeqCst),
        cache,
    })
}

impl Drop for Prefill {
    fn drop(&mut self) {
        if let Some(texts) = self.texts.upgrade() {
            texts.lock().filling = false;
        }
    }
}

impl Prefill {
    fn run(self, root: &std::path::Path) {
        let started = std::time::Instant::now();
        let read = self.read(root);
        // The texts came after the walk that last trimmed the cache. Trimmed before the
        // reader says it is done, so that done means the cache is settled too: a budget
        // changed in between was met by this trim, which keeps the newest graph.
        if let Some(cache) = self.cache.upgrade() {
            let evicted = cache.write().trim_newest();
            drop(evicted);
        }
        match read {
            Ok(rows) => git_engine::log_timed!(
                started.elapsed(),
                rows,
                elapsed_ms = started.elapsed().as_millis(),
                "graph texts read ahead"
            ),
            Err(err) => tracing::error!(error = ?err, context = "graph text reader"),
        }
    }

    fn read(&self, root: &std::path::Path) -> Result<usize, GitError> {
        let handle = RepoHandle::open_root(root)?;
        let mut from = 0;
        let mut read = 0;
        let mut complete = true;
        // This reader's own: the cache's lock is not held while it reads.
        let mut reader = TextReader::default();
        loop {
            if self.walks.load(Ordering::SeqCst) != self.since {
                return Ok(read);
            }
            let (Some(laid), Some(texts)) = (self.laid.upgrade(), self.texts.upgrade()) else {
                return Ok(read);
            };
            let to = (from + PREFILL_BATCH).min(laid.commits.len());
            if from >= to {
                if complete {
                    texts.lock().filled = self.laid.clone();
                }
                return Ok(read);
            }
            read += reader.read(&texts, &laid.commits[from..to], |oid, mailmap, names| {
                handle
                    .commit_text_of(oid, mailmap, names)
                    .inspect_err(|err| {
                        complete = false;
                        tracing::error!(error = ?err, context = "graph text");
                    })
                    .ok()
            });
            from = to;
        }
    }
}

/// Blocks fetched of `base` stay good only if their names were read through this mailmap.
fn same_names(base: &Shown, mailmap: &Arc<Mailmap>) -> bool {
    base.texts
        .as_ref()
        .is_some_and(|texts| &texts.lock().mailmap == mailmap)
}

#[derive(Debug, Default)]
pub(crate) struct GraphCache {
    graphs: HashMap<RepoId, Graph>,
    closed: HashMap<std::path::PathBuf, RepoId>,
    clock: u64,
    /// Bumped by every walk: a background reader stops rather than compete with one.
    walks: Arc<AtomicU64>,
    /// `GRAPH_CACHE_BYTES` unless a test set another.
    budget: Option<usize>,
}

impl GraphCache {
    /// The graph windows of `generation` read: the one on screen or the one it replaces.
    fn view(&self, repo: RepoId, generation: u32) -> Option<(&Shown, bool)> {
        if self.closed.values().any(|closed| *closed == repo) {
            return None;
        }
        let graph = self.graphs.get(&repo)?;
        if graph.shown.generation == generation {
            return Some((&graph.shown, graph.ended));
        }
        graph
            .base
            .iter()
            .chain(&graph.replaced)
            .find(|base| base.generation == generation)
            .map(|base| (base, true))
    }

    fn held_mut(&mut self, repo: RepoId, generation: u32) -> Option<&mut Graph> {
        self.graphs
            .get_mut(&repo)
            .filter(|graph| graph.shown.generation == generation)
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// The graphs evicted, for the caller to [`release`] once the lock is let go.
    #[must_use]
    fn trim(&mut self, keep: RepoId) -> Vec<Graph> {
        let sizes: Vec<(RepoId, usize, u64)> = self
            .graphs
            .iter()
            .map(|(repo, graph)| (*repo, graph.footprint(), graph.used))
            .collect();
        evicted(&sizes, keep, self.budget.unwrap_or(GRAPH_CACHE_BYTES))
            .into_iter()
            .filter_map(|repo| {
                tracing::info!(repo = repo.0, "commit graph dropped from the cache");
                self.graphs.remove(&repo)
            })
            .collect()
    }

    /// `trim`, keeping the graph asked for last.
    #[must_use]
    fn trim_newest(&mut self) -> Vec<Graph> {
        let newest = self
            .graphs
            .iter()
            .max_by_key(|(_, graph)| graph.used)
            .map(|(repo, _)| *repo);
        newest.map_or_else(Vec::new, |repo| self.trim(repo))
    }
}

/// Frees what a graph held on a thread of its own, after the cache lock is let go: a large
/// graph is hundreds of thousands of allocations, and while they are freed under the lock
/// the windows and paint of every other repository wait, and so does the close.
fn release<T: Send + 'static>(gone: T) {
    let spawned = std::thread::Builder::new()
        .name("graph-free".to_owned())
        .spawn(move || drop(gone));
    if let Err(err) = spawned {
        tracing::error!(error = ?err, context = "graph cache: free off the lock");
    }
}

/// Least recently used first, until the rest fits in `budget`; `keep` is never chosen.
/// By bytes, not by count: one history can be a thousand times another.
fn evicted<K: Copy + Eq>(graphs: &[(K, usize, u64)], keep: K, budget: usize) -> Vec<K> {
    let mut total: usize = graphs.iter().map(|(_, bytes, _)| bytes).sum();
    let mut oldest: Vec<&(K, usize, u64)> =
        graphs.iter().filter(|(key, ..)| *key != keep).collect();
    oldest.sort_by_key(|(_, _, used)| *used);
    let mut out = Vec::new();
    for (key, bytes, _) in oldest {
        if total <= budget {
            break;
        }
        total -= bytes;
        out.push(*key);
    }
    out
}

fn carried_bytes(text: &CommitText) -> usize {
    size_of::<CommitText>()
        + text.summary.len()
        + text.author_name.len()
        + text.author_email.len()
        + text.committer_identity.as_deref().map_or(0, str::len)
}

fn row_bytes(row: &GraphRow) -> usize {
    size_of::<GraphRow>()
        + if row.segments.spilled() {
            row.segments.capacity() * size_of::<graph_engine::Segment>()
        } else {
            0
        }
        + row
            .links
            .iter()
            .map(|link| size_of::<graph_engine::LongLink>() + link.oid.len())
            .sum::<usize>()
}

impl AppState {
    fn graph_walk(
        &self,
        generation: u32,
        handle: RepoHandle,
    ) -> Option<(RepoHandle, git_engine::NetworkStop)> {
        let mut active = self.graph_generation.lock();
        if !active.current(generation) {
            return None;
        }
        let stop = active.stop.get_or_insert_default().clone();
        Some((handle.with_stop(stop.clone()), stop))
    }

    /// Walks and lays out the history into the cache; `on_progress` hears how many rows
    /// are ready after every chunk. A newer `begin_graph` ends the walk at its next chunk.
    /// The same query over the same refs is answered from the cache at once: commits never
    /// change, so only a moved ref can change the graph (R-300). Otherwise the walk takes
    /// time and parents of every commit the last graph of this repository holds and reads
    /// only the new ones (R-301).
    pub fn build_graph(
        &self,
        repo: RepoId,
        query: &CommitQuery,
        generation: u32,
        chunk_size: usize,
        mut on_progress: impl FnMut(GraphProgress) -> bool,
    ) -> Result<Vec<SkippedRef>, GitError> {
        if let Some(remote) = self.remote(repo) {
            return self.graph_through(&remote, query, generation, chunk_size, &mut on_progress);
        }
        let started = std::time::Instant::now();
        let handle = self.handle(repo)?;
        // Before the walk: a ref moving during it leaves an older print, never a newer one.
        let mut request = git_engine::GraphRequest::new(query);
        let refs = handle
            .graph_fingerprint(&mut request)
            .inspect_err(|err| tracing::error!(error = ?err, context = "graph cache: refs"))
            .ok();
        #[cfg(all(test, not(feature = "loopback")))]
        if let Some(start) = AFTER_FINGERPRINT.take() {
            start();
        }
        let mailmap = handle.mailmap();
        let encoding = handle.commit_encoding().map(str::to_owned);
        // A filtered list needs the text to match; a graph reads it by window (R-302).
        let lazy = !query.filters_rows();
        let (handle, stop, source, replaced) = {
            let mut cache = self.graph.write();
            let used = cache.tick();
            let walks = Arc::clone(&cache.walks);
            let mut base = None;
            let mut replaced_shown = None;
            let mut base_bytes = 0;
            let mut source = None;
            let mut list = None;
            // A walk that started late must not wipe the graph of the request after it.
            if !self.is_current_graph(generation)
                || cache
                    .graphs
                    .get(&repo)
                    .is_some_and(|graph| generation < graph.shown.generation)
            {
                return Ok(Vec::new());
            }
            if let Some(graph) = cache
                .graphs
                .get_mut(&repo)
                .filter(|graph| graph.encoding == encoding)
            {
                // Back from a filtered list to the graph shown before it.
                if lazy
                    && graph
                        .unfiltered
                        .as_ref()
                        .is_some_and(|unfiltered| unfiltered.answers(query, refs, &mailmap))
                    && let Some(unfiltered) = graph.unfiltered.take()
                {
                    list = Some(std::mem::replace(graph, *unfiltered));
                }
                if graph.answers(query, refs, &mailmap) {
                    let (progress, renamed) = graph.reissue(generation, used, &mailmap);
                    let skipped = graph.skipped.clone();
                    let prefill = prefill_of(&graph.shown, &walks, Arc::downgrade(&self.graph));
                    self.settle(cache, repo, prefill, (renamed, list));
                    tracing::debug!(
                        repo = repo.0,
                        rows = progress.total,
                        "commit graph from the cache"
                    );
                    on_progress(progress);
                    return Ok(skipped);
                }
                base = graph.reusable();
                replaced_shown = (!graph.complete).then(|| graph.shown.clone());
                base_bytes = if graph.complete {
                    graph.bytes
                } else {
                    graph.base_bytes
                };
                // A filtered list copies little: the graph it keeps holds the whole history.
                source = graph
                    .unfiltered
                    .as_ref()
                    .and_then(|unfiltered| unfiltered.reusable())
                    .or_else(|| base.clone());
            }
            // Retired already: a walk that would stop at its first chunk keeps the cache.
            let Some((handle, stop)) = self.graph_walk(generation, handle) else {
                return Ok(Vec::new());
            };
            let parted = !lazy || !base.as_ref().is_some_and(|b| same_names(b, &mailmap));
            let texts = lazy.then(|| {
                source
                    .as_ref()
                    .filter(|source| same_names(source, &mailmap))
                    .and_then(|source| source.texts.clone())
                    .unwrap_or_else(|| Texts::new(Arc::clone(&mailmap)))
            });
            cache.walks.fetch_add(1, Ordering::SeqCst);
            let mut graph = Graph {
                shown: Shown {
                    generation,
                    laid: Arc::default(),
                    paint: Arc::default(),
                    texts,
                },
                query: query.clone(),
                encoding,
                refs,
                mailmap,
                skipped: Vec::new(),
                ended: false,
                complete: false,
                base,
                replaced: replaced_shown,
                base_bytes,
                kept: 0,
                parted,
                bytes: 0,
                used,
                unfiltered: None,
            };
            // Closed meanwhile: close has cleared the cache already, and nothing would again.
            if !self.repos.read().contains_key(&repo) {
                return Ok(Vec::new());
            }
            let mut replaced = cache.graphs.remove(&repo);
            if !lazy
                && replaced
                    .as_ref()
                    .is_some_and(|old| old.encoding == graph.encoding)
                && let Some(old) = replaced.take()
            {
                (graph.unfiltered, replaced) = old.unfiltered();
            }
            cache.graphs.insert(repo, graph);
            (handle, stop, source, (replaced, list))
        };
        // Out of the lock: a graph cut short by a newer request held its rows alone.
        drop(replaced);

        let raw = lazy && !query.view.first_parent && !query.view.collapse_merged;
        let mut record = (!raw).then(WalkedHistory::default);
        let index = source
            .as_ref()
            .filter(|source| source.laid.history.is_none())
            .map(|source| NodeIndex::new(&source.laid.commits));
        let known: Option<&dyn KnownCommits> = match (&source, &index) {
            (_, Some(index)) => Some(index),
            (Some(source), None) => source
                .laid
                .history
                .as_ref()
                .map(|history| history as &dyn KnownCommits),
            (None, None) => None,
        };
        let rows = GraphRows {
            reuse: known.map(|history| Reuse { history }),
            record: record.as_mut(),
            text: !lazy,
            cut: None,
        };
        let on_chunk = |chunk: GraphChunk| {
            let progress = {
                let mut cache = self.graph.write();
                if stop.is_stopped() {
                    return false;
                }
                let Some(graph) = cache.held_mut(repo, generation) else {
                    return false;
                };
                graph.ended |= chunk.is_last;
                // Rows lag commits by the long-link lookahead (R-330), so each is counted alone.
                graph.bytes += chunk.commits.iter().map(Node::bytes).sum::<usize>()
                    + chunk.texts.iter().map(carried_bytes).sum::<usize>()
                    + chunk.rows.iter().map(row_bytes).sum::<usize>();
                let from = graph.shown.laid.rows.len();
                let laid = Arc::make_mut(&mut graph.shown.laid);
                laid.commits.extend(chunk.commits);
                laid.texts.extend(chunk.texts);
                laid.rows.extend(chunk.rows);
                laid.folds
                    .extend(chunk.folds.iter().map(|fold| (fold.row, fold.hidden)));
                if chunk.working_tree.is_some() {
                    laid.working_tree = chunk.working_tree;
                }
                graph.compare(from);
                graph.progress(chunk.is_last)
            };
            on_progress(progress)
        };
        let mut visit = self.topology.get().map(crate::topology::Store::visit);
        let skipped = crate::graph_layout::lay_out(
            &handle,
            request,
            chunk_size,
            rows,
            visit
                .as_mut()
                .map(|cache| cache as &mut dyn git_engine::Topology),
            on_chunk,
        )?;
        let skipped =
            self.finish_walk(repo, generation, skipped, record, source.is_some(), started);
        if raw && let Some(visit) = visit {
            let laid = self
                .graph
                .read()
                .view(repo, generation)
                .filter(|(_, ended)| *ended)
                .map(|(shown, _)| Arc::clone(&shown.laid));
            if let Some(laid) = laid {
                visit.finish(laid);
            }
        }
        Ok(skipped)
    }

    fn finish_walk(
        &self,
        repo: RepoId,
        generation: u32,
        skipped: Vec<SkippedRef>,
        record: Option<WalkedHistory>,
        copied: bool,
        started: std::time::Instant,
    ) -> Vec<SkippedRef> {
        let mut cache = self.graph.write();
        let walks = Arc::clone(&cache.walks);
        let mut prefill = None;
        if let Some(graph) = cache.held_mut(repo, generation) {
            graph.skipped.clone_from(&skipped);
            if graph.ended {
                graph.complete = true;
                if let Some(laid) = Arc::get_mut(&mut graph.shown.laid) {
                    laid.commits.shrink_to_fit();
                    laid.texts.shrink_to_fit();
                    laid.rows.shrink_to_fit();
                }
                if let Some(record) = record {
                    graph.bytes += record.bytes();
                    Arc::make_mut(&mut graph.shown.laid).history = Some(record);
                }
                graph.base = None;
                graph.replaced = None;
                graph.base_bytes = 0;
                prefill = prefill_of(&graph.shown, &walks, Arc::downgrade(&self.graph));
                tracing::info!(
                    repo = repo.0,
                    rows = graph.total(),
                    kept = graph.kept,
                    copied,
                    elapsed_ms = started.elapsed().as_millis(),
                    "commit graph laid out"
                );
            }
        }
        self.settle(cache, repo, prefill, ());
        skipped
    }

    /// Trims the cache; `gone` and the evicted graphs are freed after the guard, taken by value.
    fn settle<T>(
        &self,
        mut cache: RwLockWriteGuard<'_, GraphCache>,
        repo: RepoId,
        prefill: Option<Prefill>,
        gone: T,
    ) {
        let evicted = cache.trim(repo);
        drop(cache);
        drop(gone);
        if !evicted.is_empty() {
            release(evicted);
        }
        self.prefill(repo, prefill);
    }

    /// Reads the text of every row the graph has none for yet, top first, on a thread of
    /// its own: a jump through the list then finds it read (R-303). Stops when another walk
    /// starts or the graph is dropped; what it read stays.
    fn prefill(&self, repo: RepoId, prefill: Option<Prefill>) {
        let Some(prefill) = prefill else {
            return;
        };
        let Some(root) = self.get(repo).map(|open| open.root) else {
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("graph-text".to_owned())
            .spawn(move || prefill.run(&root));
        if let Err(err) = spawned {
            tracing::error!(error = ?err, context = "graph text reader");
        }
    }

    /// The rows are copied under the lock and the texts read after it: a walk's next chunk
    /// waits for neither, and no second `Arc<Laid>` makes its `make_mut` copy the graph.
    fn window_slice(
        &self,
        repo: RepoId,
        generation: u32,
        start: u32,
        count: u32,
    ) -> Option<WindowSlice> {
        let cache = self.graph.read();
        let (shown, complete) = cache.view(repo, generation)?;
        let laid = &shown.laid;
        let range = laid.range(start, count);
        Some(WindowSlice {
            total: laid.total(),
            commits: laid.commits[range.clone()].to_vec(),
            carried: laid.texts.get(range.clone()).map(<[CommitText]>::to_vec),
            rows: laid.rows[range].to_vec(),
            texts: shown.texts.clone(),
            complete,
        })
    }

    fn read_window(&self, repo: RepoId, texts: &Mutex<Texts>, commits: &[Node]) {
        let mut handle = None;
        TextReader::default().read(texts, commits, |oid, mailmap, names| {
            handle
                .get_or_insert_with(|| {
                    self.handle(repo)
                        .inspect_err(|err| tracing::error!(error = ?err, context = "graph window"))
                        .ok()
                })
                .as_ref()?
                .commit_text_of(oid, mailmap, names)
                .inspect_err(
                    |err| tracing::error!(error = ?err, context = "graph window: commit text"),
                )
                .ok()
        });
    }

    /// Rows `start..start + count` of graph `generation`, cut short at what is laid out;
    /// `None` once a newer graph replaced it. A graph's rows get their subject and author
    /// here, read once per row (R-302).
    #[must_use]
    pub(crate) fn local_graph_window(
        &self,
        repo: RepoId,
        generation: u32,
        start: u32,
        count: u32,
    ) -> Option<GraphWindow> {
        let WindowSlice {
            total,
            commits,
            carried,
            rows,
            texts,
            complete,
        } = self.window_slice(repo, generation, start, count)?;
        let commits = match (&texts, carried) {
            (Some(texts), _) => {
                self.read_window(repo, texts, &commits);
                let texts = texts.lock();
                commits
                    .iter()
                    .map(|node| node.row(texts.by_oid.get(&node.id).cloned().unwrap_or_default()))
                    .collect()
            }
            (None, Some(carried)) => commits
                .iter()
                .zip(carried)
                .map(|(node, text)| node.row(text))
                .collect(),
            (None, None) => commits
                .iter()
                .map(|node| node.row(CommitText::default()))
                .collect(),
        };
        Some(GraphWindow {
            start,
            total,
            complete,
            commits,
            rows,
        })
    }

    /// [`Self::graph_window`] in the wire format (`graph_wire`) as base64: one string for
    /// the `postMessage` transport (R-192, R-194). Empty once a newer graph replaced it.
    /// A repository on this machine is written straight from the cache.
    #[must_use]
    pub fn graph_window_wire(
        &self,
        repo: RepoId,
        generation: u32,
        start: u32,
        count: u32,
    ) -> String {
        self.try_graph_window_wire(repo, generation, start, count)
            .unwrap_or_else(|err| {
                tracing::error!(error = ?err, context = "graph window");
                String::new()
            })
    }

    pub fn try_graph_window_wire(
        &self,
        repo: RepoId,
        generation: u32,
        start: u32,
        count: u32,
    ) -> Result<String, git_engine::GitError> {
        match self.remote(repo) {
            Some(remote) if remote.graph_wire == Some(crate::graph_wire::WIRE_VERSION) => remote
                .ask(
                    &crate::backend::Request::GraphWindowWire {
                        repo: remote.id(),
                        generation,
                        start,
                        count,
                    },
                    None,
                ),
            Some(remote) => Ok(remote
                .legacy_window(generation, start, count)?
                .map(|window| diff_engine::base64(&crate::graph_wire::encode(&window)))
                .unwrap_or_default()),
            None => Ok(self
                .local_graph_window_wire(repo, generation, start, count)
                .map(|bytes| diff_engine::base64(&bytes))
                .unwrap_or_default()),
        }
    }

    fn cached_wire(
        &self,
        repo: RepoId,
        generation: u32,
        start: u32,
        count: u32,
    ) -> Option<Vec<u8>> {
        let cache = self.graph.read();
        let (shown, complete) = cache.view(repo, generation)?;
        let laid = &shown.laid;
        let range = laid.range(start, count);
        if range.len() > crate::DEFAULT_CHUNK_SIZE {
            return None;
        }
        let texts = match &shown.texts {
            Some(texts) => Some(texts.try_lock()?),
            None => None,
        };
        let mut wire = Vec::with_capacity(range.len());
        for index in range.clone() {
            let node = &laid.commits[index];
            let text = match &texts {
                Some(texts) => texts.by_oid.get(&node.id)?,
                None => laid.texts.get(index)?,
            };
            wire.push(WireNode { node, text });
        }
        Some(crate::graph_wire::encode_rows(
            start,
            laid.total(),
            complete,
            &wire,
            &laid.rows[range],
        ))
    }

    /// [`Self::local_graph_window`] encoded as it is read: no `CommitRow`, no hex string per
    /// id, no copy of a text the cache holds.
    fn local_graph_window_wire(
        &self,
        repo: RepoId,
        generation: u32,
        start: u32,
        count: u32,
    ) -> Option<Vec<u8>> {
        if let Some(bytes) = self.cached_wire(repo, generation, start, count) {
            return Some(bytes);
        }
        let WindowSlice {
            total,
            commits,
            carried,
            rows,
            texts,
            complete,
        } = self.window_slice(repo, generation, start, count)?;
        let none = CommitText::default();
        let encode = |wire: Vec<WireNode<'_>>| {
            crate::graph_wire::encode_rows(start, total, complete, &wire, &rows)
        };
        Some(match (&texts, &carried) {
            (Some(texts), _) => {
                self.read_window(repo, texts, &commits);
                let texts = texts.lock();
                encode(
                    commits
                        .iter()
                        .map(|node| WireNode {
                            node,
                            text: texts.by_oid.get(&node.id).unwrap_or(&none),
                        })
                        .collect(),
                )
            }
            (None, _) => encode(
                commits
                    .iter()
                    .enumerate()
                    .map(|(index, node)| WireNode {
                        node,
                        text: carried
                            .as_ref()
                            .and_then(|texts| texts.get(index))
                            .unwrap_or(&none),
                    })
                    .collect(),
            ),
        })
    }

    /// The Working Tree row of graph `generation` while a merge is in progress.
    #[must_use]
    pub(crate) fn local_graph_working_tree(
        &self,
        repo: RepoId,
        generation: u32,
    ) -> Option<GraphRow> {
        let cache = self.graph.read();
        let (shown, _) = cache.view(repo, generation)?;
        shown.laid.working_tree.clone()
    }

    /// The row of `oid` in graph `generation`. A scan: fifty thousand comparisons are well
    /// under a millisecond, and an index would cost every load instead of the rare lookup.
    #[must_use]
    pub(crate) fn local_graph_row_of(
        &self,
        repo: RepoId,
        generation: u32,
        oid: &str,
    ) -> Option<u32> {
        let id = ObjectId::from_hex(oid.as_bytes()).ok()?;
        let cache = self.graph.read();
        let (shown, _) = cache.view(repo, generation)?;
        let row = shown
            .laid
            .commits
            .iter()
            .position(|commit| commit.id == id)?;
        // A commit walked but not laid out yet (R-330) has no row to scroll to.
        if row >= shown.laid.rows.len() {
            return None;
        }
        u32::try_from(row).ok()
    }

    pub(crate) fn local_graph_rows(
        &self,
        repo: RepoId,
        generation: u32,
        oids: &[String],
    ) -> Result<Option<Vec<Option<u32>>>, git_engine::GitError> {
        if oids.len() > 500 {
            return Err(git_engine::GitError::InvalidState(
                "Select at most 500 commits per lookup.".into(),
            ));
        }
        let ids: Vec<_> = oids
            .iter()
            .map(|oid| ObjectId::from_hex(oid.as_bytes()).ok())
            .collect();
        let mut positions: HashMap<_, Option<u32>> =
            ids.iter().flatten().map(|id| (*id, None)).collect();
        let mut left = positions.len();
        let cache = self.graph.read();
        if let Some((shown, _)) = cache.view(repo, generation) {
            for (row, commit) in shown
                .laid
                .commits
                .iter()
                .take(shown.laid.rows.len())
                .enumerate()
            {
                if let Some(slot) = positions.get_mut(&commit.id)
                    && slot.is_none()
                {
                    *slot = u32::try_from(row).ok();
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                }
            }
        }
        drop(cache);
        Ok(Some(
            ids.into_iter()
                .map(|id| id.and_then(|id| positions[&id]))
                .collect(),
        ))
    }

    pub(crate) fn read_graph<R>(
        &self,
        repo: RepoId,
        generation: u32,
        read: impl FnOnce(&[Node], &[GraphRow], &BTreeMap<u32, u32>, &PaintCache, bool) -> R,
    ) -> Option<R> {
        let cache = self.graph.read();
        let (shown, complete) = cache.view(repo, generation)?;
        let snapshot;
        let shown = if cache.graphs.get(&repo)?.complete {
            snapshot = shown.clone();
            drop(cache);
            &snapshot
        } else {
            shown
        };
        let laid = &shown.laid;
        Some(read(
            &laid.commits,
            &laid.rows,
            &laid.folds,
            &shown.paint,
            complete,
        ))
    }

    /// How many commits of `repo` have their subject and author read: a count for tests.
    #[must_use]
    pub(crate) fn local_graph_texts_read(&self, repo: RepoId) -> usize {
        let cache = self.graph.read();
        cache
            .graphs
            .get(&repo)
            .and_then(|graph| graph.shown.texts.as_ref())
            .map_or(0, |texts| texts.lock().by_oid.len())
    }

    /// Whether the texts of `repo`'s graph are still being read ahead, the trim after
    /// them included. For tests.
    #[must_use]
    pub(crate) fn local_graph_texts_filling(&self, repo: RepoId) -> bool {
        let cache = self.graph.read();
        cache
            .graphs
            .get(&repo)
            .and_then(|graph| graph.shown.texts.as_ref())
            .is_some_and(|texts| texts.lock().filling)
    }

    /// What the cache's budget counts for the graph of `repo`; 0 without one. For tests.
    #[must_use]
    pub(crate) fn local_graph_footprint(&self, repo: RepoId) -> usize {
        self.graph
            .read()
            .graphs
            .get(&repo)
            .map_or(0, Graph::footprint)
    }

    /// Another budget for the cache: filling the real one takes four large histories.
    pub fn set_graph_cache_budget(&self, bytes: usize) {
        self.graph.write().budget = Some(bytes);
        self.budget_on_agents(bytes);
    }

    pub(crate) fn graph_cache_budget(&self) -> Option<usize> {
        self.graph.read().budget
    }

    pub(crate) fn forget_graph(&self, repo: RepoId) {
        let gone = self.graph.write().graphs.remove(&repo);
        if gone.is_some() {
            release(gone);
        }
    }

    pub(crate) fn park_graph(&self, repo: RepoId, root: std::path::PathBuf) {
        let mut cache = self.graph.write();
        let GraphCache { graphs, closed, .. } = &mut *cache;
        closed.retain(|_, id| graphs.contains_key(id));
        if graphs.contains_key(&repo) {
            closed.insert(root, repo);
        }
    }

    pub(crate) fn adopt_graph(&self, root: &std::path::Path, repo: RepoId) {
        let candidates = self.graph.read().closed.clone();
        let matches = crate::registry::root_matcher(root);
        let Some((key, old)) = candidates
            .get_key_value(root)
            .or_else(|| candidates.iter().find(|(path, _)| matches(path)))
        else {
            return;
        };
        let mut cache = self.graph.write();
        if cache.closed.get(key) == Some(old)
            && cache.closed.remove(key).is_some()
            && let Some(graph) = cache.graphs.remove(old)
        {
            cache.graphs.insert(repo, graph);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{evicted, progress_due};
    use crate::AppState;
    use git_engine::CommitQuery;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn the_first_and_the_last_report_go_and_those_between_wait_their_turn() {
        let mut due = progress_due(Duration::from_secs(3600));
        assert_eq!(
            [false, false, false, true].map(&mut due),
            [true, false, false, true]
        );
    }

    #[test]
    fn with_no_wait_every_report_goes() {
        assert_eq!([false; 3].map(progress_due(Duration::ZERO)), [true; 3]);
    }

    #[test]
    fn a_superseded_no_match_search_stops_within_one_batch() {
        #[derive(Default)]
        struct Retire {
            state: AppState,
            reads: std::cell::Cell<usize>,
        }

        impl std::fmt::Debug for Retire {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.reads.fmt(f)
            }
        }

        impl git_engine::KnownCommits for Retire {
            fn time_and_parents(
                &self,
                _: &git_engine::ObjectId,
            ) -> Option<(i64, git_engine::Parents)> {
                self.reads.set(self.reads.get() + 1);
                if self.reads.get() == 64 {
                    self.state.begin_graph();
                }
                None
            }
        }

        let f = test_fixtures::stress(2048).unwrap();
        f.git(&["commit-graph", "write", "--reachable"]).unwrap();
        let history = Retire::default();
        let state = &history.state;
        let repo = state.register(f.path().to_owned(), "test".into());
        let generation = state.begin_graph();
        let (handle, _) = state
            .graph_walk(generation, state.handle(repo).unwrap())
            .unwrap();
        let passed = git_engine::PassedCommits::default();
        let query = CommitQuery {
            text: Some("absent-content".into()),
            text_in: git_engine::TextFields {
                content: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let rows = git_engine::GraphRows {
            reuse: Some(git_engine::Reuse { history: &history }),
            record: None,
            text: true,
            cut: None,
        };
        handle
            .graph_commits_passing(&query, 128, rows, Some(&passed), None, |_| panic!())
            .unwrap();
        let scanned = passed.take().len();
        assert!(!state.is_current_graph(generation));
        assert!(scanned <= 1024, "scanned {scanned} unmatched commits");
    }

    fn misses(count: u32) -> Vec<super::Node> {
        (0..count)
            .map(|index| super::Node {
                id: super::ObjectId::from_hex(
                    format!(
                        "{:016x}{index:024x}",
                        u64::from(index).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    )
                    .as_bytes(),
                )
                .unwrap(),
                time: 0,
                parents: Default::default(),
            })
            .collect()
    }

    #[test]
    fn foreground_misses_publish_in_bounded_batches() {
        let f = test_fixtures::linear(1).unwrap();
        let handle = git_engine::RepoHandle::open(f.path()).unwrap();
        let texts = super::Texts::new(handle.mailmap());
        let nodes = misses(50_000);
        let mut reader = super::TextReader::default();
        let mut published = 0;
        let count = reader.read(&texts, &nodes, |_, _, _| {
            let cache = texts.try_lock().unwrap();
            assert_eq!(cache.loading.len(), 1);
            published = cache.by_oid.len();
            Some(super::CommitText::default())
        });
        assert_eq!(count, nodes.len());
        assert!(texts.lock().loading.is_empty());
        assert_eq!(published, nodes.len() - 1);
    }

    #[test]
    fn overlapping_foreground_reads_load_each_missing_text_once() {
        let f = test_fixtures::linear(1).unwrap();
        let handle = git_engine::RepoHandle::open(f.path()).unwrap();
        let texts = super::Texts::new(handle.mailmap());
        let nodes = misses(200);
        let mut other = None;
        let mut lookups = 0;
        let first = super::TextReader::default().read(&texts, &nodes, |_, _, _| {
            lookups += 1;
            other.get_or_insert_with(|| {
                super::TextReader::default().read(&texts, &nodes, |_, _, _| {
                    lookups += 1;
                    Some(super::CommitText::default())
                })
            });
            Some(super::CommitText::default())
        });
        assert_eq!(lookups, nodes.len());
        assert_eq!(first + other.unwrap(), texts.lock().by_oid.len());
    }

    #[test]
    fn a_concurrent_reader_can_fill_another_key_then_share_the_pending_one() {
        let f = test_fixtures::linear(1).unwrap();
        let handle = git_engine::RepoHandle::open(f.path()).unwrap();
        let texts = super::Texts::new(handle.mailmap());
        let nodes = misses(2);
        let (entered, waiting) = std::sync::mpsc::channel();
        let (resume, paused) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let shared = &texts;
            let pending = &nodes[1..];
            let first = scope.spawn(move || {
                super::TextReader::default().read(shared, pending, |_, _, _| {
                    entered.send(()).unwrap();
                    paused.recv_timeout(Duration::from_secs(5)).unwrap();
                    Some(super::CommitText::default())
                })
            });
            waiting.recv_timeout(Duration::from_secs(5)).unwrap();
            let second = super::TextReader::default().read(&texts, &nodes, |oid, _, _| {
                assert_eq!(oid, nodes[0].id);
                resume.send(()).unwrap();
                Some(super::CommitText::default())
            });
            assert_eq!(second, 1);
            assert_eq!(first.join().unwrap(), 1);
        });
        assert_eq!(texts.lock().by_oid.len(), nodes.len());
    }

    #[test]
    fn completed_prefill_is_specific_to_layout_and_mailmap_and_retries_misses() {
        let f = test_fixtures::linear(1).unwrap();
        let handle = git_engine::RepoHandle::open(f.path()).unwrap();
        let walks = Arc::default();
        let mut shown = super::Shown {
            generation: 1,
            laid: Arc::new(super::Laid {
                commits: misses(1),
                ..Default::default()
            }),
            paint: Arc::default(),
            texts: Some(super::Texts::new(handle.mailmap())),
        };
        let next = |shown: &super::Shown| super::prefill_of(shown, &walks, std::sync::Weak::new());
        next(&shown).unwrap().run(f.path());
        next(&shown).unwrap().run(f.path());
        Arc::make_mut(&mut shown.laid).commits[0].id =
            super::ObjectId::from_hex(f.oid("HEAD").unwrap().as_bytes()).unwrap();
        next(&shown).unwrap().run(f.path());
        assert!(next(&shown).is_none());
        shown.laid = Arc::new((*shown.laid).clone());
        next(&shown).unwrap().run(f.path());
        shown.texts = Some(super::Texts::new(handle.mailmap()));
        drop(next(&shown).unwrap());
        assert!(next(&shown).is_some());
    }

    #[test]
    fn concurrent_text_readers_charge_a_row_and_its_names_once() {
        let f = test_fixtures::linear(1).unwrap();
        let handle = git_engine::RepoHandle::open(f.path()).unwrap();
        let texts = super::Texts::new(handle.mailmap());
        let id = super::ObjectId::from_hex(f.oid("HEAD").unwrap().as_bytes()).unwrap();
        let node = super::Node {
            id,
            time: 0,
            parents: Default::default(),
        };
        let mut reader = super::TextReader::default();
        let nodes = [node];
        assert_eq!(
            reader.read(&texts, &nodes, |oid, mailmap, names| {
                assert!(texts.try_lock().is_some());
                Some(handle.commit_text_of(oid, mailmap, names).unwrap())
            }),
            1
        );
        assert_eq!(reader.read(&texts, &nodes, |_, _, _| panic!()), 0);
        let mut texts = texts.lock();
        let text = texts.by_oid[&id].clone();
        let bytes = super::text_bytes(&text) + texts.names.bytes();
        assert_eq!(texts.footprint(), bytes);
        texts.insert(id, text);
        assert_eq!(texts.footprint(), bytes);
    }

    #[test]
    fn nothing_goes_while_everything_fits() {
        assert!(evicted(&[(1, 10, 1), (2, 10, 2)], 2, 20).is_empty());
    }

    #[test]
    fn the_least_recently_used_go_first_until_the_rest_fits() {
        let graphs = [(1, 10, 3), (2, 10, 1), (3, 10, 2), (4, 10, 4)];
        assert_eq!(evicted(&graphs, 4, 20), vec![2, 3]);
    }

    #[test]
    fn the_graph_asked_for_stays_however_large() {
        assert_eq!(evicted(&[(1, 100, 2), (2, 5, 1)], 1, 20), vec![2]);
    }

    #[test]
    fn review_trim_finishes_while_a_finished_overlay_is_painting() {
        let fixture = test_fixtures::linear(8).unwrap();
        let state = AppState::new();
        let repo = state.register(fixture.path().to_owned(), "history".into());
        let generation = state.begin_graph();
        state
            .build_graph(repo, &CommitQuery::default(), generation, 4, |_| true)
            .unwrap();
        state
            .local_graph_overlay(repo, generation, 0, 8, &Default::default())
            .unwrap();
        state
            .read_graph(repo, generation, |_, _, _, paint, _| {
                std::thread::scope(|scope| {
                    let guard = paint.memo.lock();
                    assert!(paint.bytes() > 0);
                    assert_eq!(paint.bytes(), guard.bytes());
                    let (started, ready) = std::sync::mpsc::channel();
                    let (trimmed, done) = std::sync::mpsc::channel();
                    let graph = &state.graph;
                    scope.spawn(move || {
                        let mut cache = graph.write();
                        started.send(()).unwrap();
                        drop(cache.trim_newest());
                        trimmed.send(()).unwrap();
                    });
                    ready.recv_timeout(Duration::from_secs(2)).unwrap();
                    let result = done.recv_timeout(Duration::from_millis(250));
                    drop(guard);
                    assert!(result.is_ok());
                });
            })
            .unwrap();
    }

    #[test]
    fn a_finished_overlay_allows_another_graph_to_publish() {
        let fixture = test_fixtures::linear(8).unwrap();
        let state = AppState::new();
        let repo = state.register(fixture.path().to_path_buf(), "history".into());
        let generation = state.begin_graph();
        state
            .build_graph(repo, &CommitQuery::default(), generation, 4, |_| true)
            .unwrap();
        state
            .read_graph(repo, generation, |commits, rows, _, _, _| {
                let published = std::thread::scope(|scope| {
                    scope
                        .spawn(|| state.graph.try_write_for(Duration::from_secs(1)).is_some())
                        .join()
                        .unwrap()
                });
                assert!(published);
                assert_eq!(commits.len(), rows.len());
            })
            .unwrap();
    }

    #[test]
    fn a_window_waiting_for_texts_holds_no_copy_of_the_graph() {
        let f = test_fixtures::linear(10).unwrap();
        let state = AppState::new();
        let repo = state.open_repository(f.path()).unwrap().repo;
        let generation = state.begin_graph();
        state
            .build_graph(repo, &CommitQuery::default(), generation, 4, |_| true)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while state.graph_texts_filling(repo) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(state.graph_texts_read(repo), 10);
        assert!(!state.graph_texts_filling(repo));
        let (laid, texts) = {
            let cache = state.graph.read();
            let (shown, _) = cache.view(repo, generation).unwrap();
            (Arc::downgrade(&shown.laid), shown.texts.clone().unwrap())
        };
        let held = texts.lock();
        let before = Arc::strong_count(&texts);
        let window = std::thread::scope(|scope| {
            let window = scope.spawn(|| state.graph_window(repo, generation, 0, 5));
            // The window has taken its texts handle, so it is at, or on its way to, the lock.
            let until = Instant::now() + Duration::from_secs(5);
            while Arc::strong_count(&texts) == before && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(Arc::strong_count(&texts) > before);
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(laid.strong_count(), 1);
            drop(held);
            window.join().unwrap()
        });
        assert_eq!(window.unwrap().commits.len(), 5);
    }

    #[test]
    fn a_repository_opened_again_takes_the_graph_it_had_when_closed() {
        let f = test_fixtures::stress(4096).unwrap();
        let state = AppState::new();
        let first = state.open_repository(f.path()).unwrap().repo;
        let generation = state.begin_graph();
        state
            .build_graph(first, &CommitQuery::default(), generation, 128, |_| true)
            .unwrap();
        let window = state.graph_window(first, generation, 0, 4096).unwrap();
        assert_eq!(window.commits.len(), 4096);
        state.close_repository(first);
        let walked = state
            .graph
            .read()
            .walks
            .load(std::sync::atomic::Ordering::SeqCst);

        let again = state.open_repository(f.path()).unwrap().repo;
        let mut kept = Vec::new();
        state
            .build_graph(
                again,
                &CommitQuery::default(),
                state.begin_graph(),
                128,
                |progress| {
                    kept.push(progress.kept);
                    true
                },
            )
            .unwrap();

        assert_ne!(first, again);
        assert_eq!(kept, [4096]);
        assert_eq!(state.graph_texts_read(again), 4096);
        assert_eq!(
            state
                .graph
                .read()
                .walks
                .load(std::sync::atomic::Ordering::SeqCst),
            walked
        );
        assert!(state.close_repository(again));
        let next = state.open_repository(f.path()).unwrap().repo;
        let mut reordered = CommitQuery::default();
        reordered.view.date_order = true;
        state
            .build_graph(next, &reordered, state.begin_graph(), 128, |progress| {
                if progress.is_last {
                    assert_eq!(progress.kept, 4096);
                }
                true
            })
            .unwrap();
        assert_eq!(state.graph_texts_read(next), 4096);
    }

    #[test]
    fn a_reopened_filtered_graph_reuses_only_equivalent_mailmaps() {
        let f = test_fixtures::stress(4096).unwrap();
        let state = AppState::new();
        let query = CommitQuery {
            message: Some("commit".into()),
            ..Default::default()
        };
        let open = || {
            let repo = state.open_repository(f.path()).unwrap().repo;
            let generation = state.begin_graph();
            let mut steps = 0;
            state
                .build_graph(repo, &query, generation, 128, |_| {
                    steps += 1;
                    true
                })
                .unwrap();
            let window = state.graph_window(repo, generation, 0, 1).unwrap();
            assert_eq!(window.total, 4096);
            assert!(state.close_repository(repo));
            (steps, window.commits[0].author_name.clone())
        };
        f.write_file(".mailmap", "Alice <fixture@cogit.test>\n")
            .unwrap();
        assert_eq!(open(), (33, "Alice".into()));
        for _ in 0..3 {
            assert_eq!(open(), (1, "Alice".into()));
        }
        f.write_file(".mailmap", "Clara <fixture@cogit.test>\n")
            .unwrap();
        assert_eq!(open(), (33, "Clara".into()));
    }
}

#[cfg(all(test, not(feature = "loopback")))]
thread_local! {
    static AFTER_FINGERPRINT: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

#[cfg(not(feature = "loopback"))]
#[test]
fn merge_started_after_fingerprinting_cannot_poison_cache() {
    let f = std::rc::Rc::new(test_fixtures::conflicted().unwrap());
    f.git(&["merge", "--abort"]).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let query = CommitQuery {
        visible_refs: Some(vec!["HEAD".into()]),
        ..Default::default()
    };
    let start = f.clone();
    AFTER_FINGERPRINT.set(Some(Box::new(move || {
        assert!(start.git(&["merge", "--no-edit", "dev"]).is_err());
        assert_eq!(start.oid("MERGE_HEAD").unwrap(), start.oid("dev").unwrap());
    })));
    for repeat in [false, true] {
        let generation = state.begin_graph();
        let mut kept = Vec::new();
        state
            .build_graph(repo, &query, generation, 1, |p| {
                kept.push(p.kept);
                true
            })
            .unwrap();
        if !repeat {
            f.git(&["merge", "--abort"]).unwrap();
        } else {
            assert_eq!(kept, [2]);
        }
        assert!(state.graph_working_tree(repo, generation).is_none());
        assert_eq!(
            state
                .graph_window(repo, generation, 0, 10)
                .unwrap()
                .commits
                .len(),
            2
        );
    }
}
