use crate::graph_cache::Node;
use git_engine::{ObjectId, ObjectMap, Parents};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MIN_COMMITS: usize = 20_000;

pub(crate) struct Store {
    dir: PathBuf,
    min: usize,
}

impl crate::AppState {
    pub fn use_topology_cache(&self, cache_dir: PathBuf) {
        self.topology.get_or_init(|| Store {
            dir: cache_dir.join("topology"),
            min: MIN_COMMITS,
        });
    }
}

pub(crate) struct Visit<'a> {
    store: &'a Store,
    file: Option<FileKey>,
    index: Option<Index>,
    missed: std::cell::Cell<bool>,
}

impl Store {
    pub(crate) fn visit(&self) -> Visit<'_> {
        Visit {
            store: self,
            file: None,
            index: None,
            missed: std::cell::Cell::new(false),
        }
    }
}

impl git_engine::Topology for Visit<'_> {
    fn load(&mut self, common: &Path) -> bool {
        let Ok(common) = common
            .canonicalize()
            .inspect_err(|err| tracing::warn!(?err, context = "topology identity"))
        else {
            return false;
        };
        let file = FileKey::new(&self.store.dir, &common);
        self.index = file.read().filter(|index| index.at.len() >= self.store.min);
        self.file = Some(file);
        self.index.is_some()
    }

    fn lookup(&self, id: &ObjectId) -> Option<(i64, Parents, u32)> {
        let found = self.index.as_ref()?.lookup(id);
        if found.is_none() {
            self.missed.set(true);
        }
        found
    }

    fn level(&self, id: &ObjectId) -> Option<u32> {
        word(&self.index.as_ref()?.row(id)?[28..])
    }
}

impl Visit<'_> {
    pub(crate) fn finish(self, laid: std::sync::Arc<crate::graph_cache::Laid>) {
        let count = laid.commits.len();
        let Some(file) = self.file else { return };
        if count < self.store.min || self.index.is_some() && !self.missed.get() {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("graph-store".into())
            .spawn(move || {
                static WRITER: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
                let _guard = WRITER.lock();
                let started = std::time::Instant::now();
                if let Err(err) = file.save(&laid.commits, LIMIT) {
                    tracing::warn!(?err, context = "saving topology cache");
                } else {
                    tracing::info!(
                        count,
                        elapsed_ms = started.elapsed().as_millis(),
                        "topology cache write finished"
                    );
                }
            });
        if let Err(err) = spawned {
            tracing::warn!(?err, context = "starting topology writer");
        }
    }
}

struct FileKey {
    path: PathBuf,
    key: [u8; 32],
}

impl FileKey {
    fn new(dir: &Path, common: &Path) -> Self {
        let hash = Sha256::new()
            .chain_update(b"sha1\0")
            .chain_update(common.as_os_str().as_encoded_bytes())
            .finalize();
        Self {
            path: dir.join(format!("{}.topo", crate::hex::encode(&hash))),
            key: hash.into(),
        }
    }

    fn read(&self) -> Option<Index> {
        match self.try_read() {
            Ok(Some(index)) => Some(index),
            Ok(None) => {
                tracing::warn!(path = %self.path.display(), "invalid topology cache");
                None
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => {
                tracing::warn!(?err, context = "reading topology cache");
                None
            }
        }
    }

    fn try_read(&self) -> io::Result<Option<Index>> {
        let meta = fs::symlink_metadata(&self.path)?;
        if !meta.is_file() || meta.len() > LIMIT {
            return Ok(None);
        }
        let mut file = fs::File::options()
            .read(true)
            .write(true)
            .open(&self.path)?;
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        Read::by_ref(&mut file)
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Ok(None);
        }
        let index = Index::decode(&self.key, bytes);
        if index.is_some()
            && let Err(err) = file.set_modified(std::time::SystemTime::now())
        {
            tracing::warn!(?err, context = "touching topology cache");
        }
        Ok(index)
    }

    fn save(&self, nodes: &[Node], limit: u64) -> io::Result<()> {
        let Some(bytes) = encode(&self.key, nodes) else {
            return Ok(());
        };
        let Some(dir) = self.path.parent() else {
            return Ok(());
        };
        fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&bytes)?;
        temp.persist(&self.path).map_err(|err| err.error)?;
        trim(dir, "topo", limit)
    }
}

/// Drops the least recently used `<sha256>.<extension>` files until the rest fit `limit`.
pub(crate) fn trim(dir: &Path, extension: &str, limit: u64) -> io::Result<()> {
    let mut files = Vec::new();
    let mut size = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != extension)
            || !path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        let meta = entry.metadata()?;
        size += meta.len();
        files.push((meta.modified()?, path, meta.len()));
    }
    files.sort_unstable();
    for (_, path, len) in files {
        if size <= limit {
            break;
        }
        match fs::remove_file(path) {
            Ok(()) => size -= len,
            Err(err) => tracing::warn!(?err, extension, context = "evicting a cache file"),
        }
    }
    Ok(())
}

const MAGIC: &[u8; 8] = b"COGTOPO1";
const LIMIT: u64 = 256 << 20;
const HEADER: usize = MAGIC.len() + 32;
const ROW: usize = 36;

fn encode(key: &[u8; 32], nodes: &[Node]) -> Option<Vec<u8>> {
    let len = nodes.iter().try_fold(HEADER + 32, |size, node| {
        size.checked_add(ROW + 4 * node.parents.len())
    })?;
    if len as u64 > LIMIT {
        return None;
    }
    let mut bytes = Vec::with_capacity(len);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(key);
    let mut at = ObjectMap::<ObjectId, (u32, u32)>::default();
    at.reserve(nodes.len());
    for node in nodes.iter().rev() {
        let start = bytes.len();
        bytes.extend_from_slice(node.id.as_bytes());
        bytes.extend_from_slice(&node.time.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(node.parents.len()).ok()?.to_le_bytes());
        let mut level = 1;
        for parent in &node.parents {
            let &(offset, generation) = at.get(parent)?;
            level = level.max(generation + 1);
            bytes.extend_from_slice(&offset.to_le_bytes());
        }
        bytes[start + 28..start + 32].copy_from_slice(&level.to_le_bytes());
        if at
            .insert(node.id, (u32::try_from(start).ok()?, level))
            .is_some()
        {
            return None;
        }
    }
    bytes.extend_from_slice(&Sha256::digest(&bytes));
    Some(bytes)
}

struct Index {
    data: Vec<u8>,
    at: ObjectMap<ObjectId, u32>,
}

fn word(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
}

fn oid(bytes: &[u8]) -> Option<ObjectId> {
    Some(ObjectId::Sha1(bytes.get(..20)?.try_into().ok()?))
}

impl Index {
    fn decode(key: &[u8; 32], mut data: Vec<u8>) -> Option<Self> {
        let end = data.len().checked_sub(32)?;
        if data.get(..MAGIC.len())? != MAGIC
            || data.get(MAGIC.len()..HEADER)? != key
            || Sha256::digest(&data[..end])[..] != data[end..]
        {
            return None;
        }
        data.truncate(end);
        let mut at = ObjectMap::default();
        at.reserve(end / (ROW + 4));
        let mut start = HEADER;
        while start < end {
            let fixed = data.get(start..start + ROW)?;
            let id = oid(fixed)?;
            let count = word(&fixed[32..])? as usize;
            let next = (start + ROW).checked_add(count.checked_mul(4)?)?;
            let mut level = 1u32;
            for link in data.get(start + ROW..next)?.as_chunks::<4>().0 {
                let offset = u32::from_le_bytes(*link);
                let parent = data.get(offset as usize..start)?;
                if at.get(&oid(parent)?) != Some(&offset) {
                    return None;
                }
                level = level.max(word(parent.get(28..)?)?.checked_add(1)?);
            }
            if word(&fixed[28..])? != level || at.insert(id, u32::try_from(start).ok()?).is_some() {
                return None;
            }
            start = next;
        }
        Some(Self { data, at })
    }

    fn row(&self, id: &ObjectId) -> Option<&[u8]> {
        self.data.get(*self.at.get(id)? as usize..)
    }

    fn lookup(&self, id: &ObjectId) -> Option<(i64, Parents, u32)> {
        let row = self.row(id)?;
        let time = i64::from_le_bytes(row[20..28].try_into().ok()?);
        let level = word(&row[28..])?;
        let count = word(&row[32..])? as usize;
        let mut parents = Parents::new();
        for link in row[ROW..ROW + 4 * count].as_chunks::<4>().0 {
            parents.push(oid(&self.data[u32::from_le_bytes(*link) as usize..])?);
        }
        Some((time, parents, level))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_states_keep_wire_rows_identical_after_a_merge_and_cache_damage() {
        let fixture = test_fixtures::two_roots().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let handle = git_engine::RepoHandle::open(fixture.path()).unwrap();
        let file = FileKey::new(dir.path(), &handle.common_dir().canonicalize().unwrap());
        let window = |enabled, view, head_only: bool| {
            let state = crate::AppState::new();
            let id = if enabled {
                assert!(
                    state
                        .topology
                        .set(Store {
                            dir: dir.path().to_owned(),
                            min: 1
                        })
                        .is_ok()
                );
                state.register(fixture.path().to_path_buf(), "cached".into())
            } else {
                state.open_repository(fixture.path()).unwrap().repo
            };
            let query = git_engine::CommitQuery {
                visible_refs: Some(if head_only {
                    vec!["HEAD".to_owned()]
                } else {
                    handle
                        .branches_without_divergence()
                        .unwrap()
                        .into_iter()
                        .map(|branch| branch.full_name)
                        .chain(std::iter::once("HEAD".to_owned()))
                        .collect()
                }),
                view,
                long_link_rows: Some(40),
                ..Default::default()
            };
            let generation = state.begin_graph();
            state
                .build_graph(id, &query, generation, 2, |_| true)
                .unwrap();
            let wire = state.graph_window_wire(id, generation, 0, 128);
            assert!(!wire.is_empty());
            wire
        };
        let render = |enabled, smart_order, date_order| {
            window(
                enabled,
                git_engine::GraphView {
                    smart_order,
                    date_order,
                    ..Default::default()
                },
                false,
            )
        };
        let modes = |enabled| {
            let mut windows = Vec::new();
            for (smart_order, date_order) in [(false, false), (true, false), (false, true)] {
                for first_parent in [false, true] {
                    for head_only in [false, true] {
                        windows.push(window(
                            enabled,
                            git_engine::GraphView {
                                smart_order,
                                date_order,
                                first_parent,
                                ..Default::default()
                            },
                            head_only,
                        ));
                    }
                }
            }
            windows
        };
        let wait = |count| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !file.read().is_some_and(|index| index.at.len() == count) {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let count = || {
            fixture
                .git(&["rev-list", "--all", "--count"])
                .unwrap()
                .trim()
                .parse::<usize>()
                .unwrap()
        };
        assert_eq!(render(false, false, true), render(true, false, true));
        assert!(!file.path.exists());
        assert_eq!(render(false, false, false), render(true, false, false));
        wait(count());
        fixture.git(&["switch", "-c", "skew"]).unwrap();
        fixture.commit_file(30, "side", "side").unwrap();
        fixture.git(&["switch", "-"]).unwrap();
        fixture.merge(1, &["skew"], "merge").unwrap();
        for smart in [true, false] {
            assert_eq!(render(false, smart, false), render(true, smart, false));
            wait(count());
        }
        let tree = fixture.oid("HEAD^{tree}").unwrap();
        let mut ids = vec![fixture.oid("HEAD").unwrap(), fixture.oid("orphan").unwrap()];
        let mut seed = 7989u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        for n in 0..36 {
            let first = &ids[ids.len() - 1];
            let side = &ids[next() as usize % ids.len()];
            let message = format!("commit {n}");
            let mut args = vec!["commit-tree", &tree, "-p", first, "-m", &message];
            if first != side && !next().is_multiple_of(3) {
                args.extend(["-p", side]);
            }
            let id = fixture.git_at(i64::from(next() % 3), &args).unwrap();
            ids.push(id.trim().to_owned());
            if n % 12 == 11 {
                fixture
                    .git(&["branch", &format!("line-{n}"), ids.last().unwrap()])
                    .unwrap();
                let stale = fs::read(&file.path).unwrap();
                for smart in [false, true] {
                    fs::write(&file.path, &stale).unwrap();
                    assert_eq!(render(false, smart, false), render(true, smart, false));
                    wait(count());
                }
            }
        }
        file.save(&[node(99, &[])], LIMIT).unwrap();
        assert_eq!(render(false, true, false), render(true, true, false));
        wait(count());
        fs::write(&file.path, b"broken").unwrap();
        assert_eq!(render(false, true, false), render(true, true, false));
        wait(count());
        let serial = modes(false);
        assert_eq!(serial, modes(true));
        let merge = fixture.git_dir().join("MERGE_HEAD");
        let side = fixture
            .git_at(1, &["commit-tree", &tree, "-p", "orphan", "-m", "incoming"])
            .unwrap();
        fs::write(&merge, &side).unwrap();
        let merging = modes(false);
        assert_ne!(serial, merging);
        assert_eq!(merging, modes(true));
        fs::remove_file(&merge).unwrap();
        fixture
            .git(&["commit-graph", "write", "--reachable"])
            .unwrap();
        fs::write(&file.path, b"ignored").unwrap();
        assert_eq!(serial, modes(true));
        fs::write(&merge, &side).unwrap();
        assert_eq!(merging, modes(true));
        assert_eq!(fs::read(&file.path).unwrap(), b"ignored");
    }

    #[test]
    fn replacement_and_eviction_keep_the_last_hit_and_unrelated_files() {
        let temp = tempfile::tempdir().unwrap();
        let cache = |i| FileKey::new(temp.path(), std::path::Path::new(i));
        let a = cache("a");
        let b = cache("b");
        let c = cache("c");
        let write = |f: &FileKey| {
            f.save(&[node(1, &[])], 2 * (HEADER + ROW + 32) as u64)
                .unwrap()
        };
        write(&a);
        write(&b);
        std::fs::write(&a.path, b"broken").unwrap();
        assert!(a.read().is_none());
        write(&a);
        let other = temp.path().join("notes");
        std::fs::write(&other, b"keep").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&b.path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(60))
            .unwrap();
        assert!(a.read().is_some());
        write(&c);
        assert!(a.path.exists() && c.path.exists() && other.exists());
        assert!(!b.path.exists());
    }

    fn node(n: u8, parents: &[u8]) -> Node {
        let id = |b| ObjectId::from_bytes_or_panic(&[b; 20]);
        Node {
            id: id(n),
            time: -i64::from(n),
            parents: parents.iter().copied().map(id).collect(),
        }
    }

    #[test]
    fn topology_requires_closed_ancestry_and_preserves_every_parent() {
        let nodes = [
            node(4, &[2, 3, 1]),
            node(3, &[1]),
            node(2, &[]),
            node(1, &[]),
        ];
        let key = [7; 32];
        assert!(encode(&key, &nodes[..3]).is_none());
        let bytes = encode(&key, &nodes).unwrap();
        let index = Index::decode(&key, bytes).unwrap();
        for (row, level) in nodes.iter().zip([3, 2, 1, 1]) {
            assert_eq!(
                index.lookup(&row.id),
                Some((row.time, row.parents.clone(), level))
            );
        }
        assert!(index.lookup(&node(5, &[]).id).is_none());
    }

    #[test]
    fn truncated_corrupt_foreign_and_future_files_are_misses() {
        let key = [8; 32];
        let bytes = encode(&key, &[node(2, &[1]), node(1, &[])]).unwrap();
        assert!(Index::decode(&[9; 32], bytes.clone()).is_none());
        for len in 0..bytes.len() {
            assert!(Index::decode(&key, bytes[..len].to_vec()).is_none());
            let mut bad = bytes.clone();
            bad[len] ^= 1;
            assert!(Index::decode(&key, bad).is_none());
        }
    }
}
