use crate::ci::{CiState, CiStatus};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const PENDING_FIRST: Duration = Duration::from_secs(15);
const PENDING_MAX: Duration = Duration::from_secs(300);
const NONE_FIRST: Duration = Duration::from_secs(120);
const NONE_MAX: Duration = Duration::from_secs(3600);
const FINISHED: Duration = Duration::from_secs(3600);
const MISSING: Duration = Duration::from_secs(1800);
const FAILED_FIRST: Duration = Duration::from_secs(300);
const FAILED_MAX: Duration = Duration::from_secs(1800);
const IN_FLIGHT: Duration = Duration::from_secs(60);
const CAP: usize = 4000;

fn doubled(first: Duration, max: Duration, round: u32) -> Duration {
    first.saturating_mul(1u32 << round.min(16)).min(max)
}

#[must_use]
pub fn ttl(state: CiState, round: u32) -> Duration {
    match state {
        CiState::Pending => doubled(PENDING_FIRST, PENDING_MAX, round),
        CiState::None => doubled(NONE_FIRST, NONE_MAX, round),
        CiState::Success | CiState::Failure | CiState::Neutral => FINISHED,
    }
}

#[derive(Debug, Clone)]
struct Entry {
    status: Option<CiStatus>,
    due: Instant,
    used: Instant,
    round: u32,
    failures: u32,
}

#[derive(Debug, Clone)]
struct Block {
    until: Instant,
    reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub status: Option<CiStatus>,
    pub due: bool,
}

#[derive(Debug)]
pub struct CiCache {
    entries: HashMap<String, HashMap<String, Entry>>,
    len: usize,
    blocks: HashMap<String, Block>,
    cap: usize,
}

impl Default for CiCache {
    fn default() -> Self {
        Self::with_cap(CAP)
    }
}

impl CiCache {
    #[must_use]
    pub fn with_cap(cap: usize) -> Self {
        Self {
            entries: HashMap::new(),
            len: 0,
            blocks: HashMap::new(),
            cap: cap.max(1),
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn get_mut(&mut self, source: &str, sha: &str) -> Option<&mut Entry> {
        self.entries.get_mut(source)?.get_mut(sha)
    }

    fn entry(&mut self, source: &str, sha: &str, now: Instant) -> &mut Entry {
        let group = self.entries.entry(source.to_owned()).or_default();
        group.entry(sha.to_owned()).or_insert_with(|| {
            self.len += 1;
            Entry {
                status: None,
                due: now,
                used: now,
                round: 0,
                failures: 0,
            }
        })
    }

    fn touch(&mut self, source: &str, sha: &str, now: Instant) -> Option<&Entry> {
        let entry = self.get_mut(source, sha)?;
        entry.used = now;
        Some(entry)
    }

    #[must_use]
    pub fn touch_due(&mut self, source: &str, sha: &str, now: Instant) -> bool {
        self.touch(source, sha, now)
            .is_none_or(|entry| entry.due <= now)
    }

    pub fn lookup(&mut self, source: &str, sha: &str, now: Instant) -> Lookup {
        let entry = self.touch(source, sha, now);
        Lookup {
            status: entry.and_then(|entry| entry.status.clone()),
            due: entry.is_none_or(|entry| entry.due <= now),
        }
    }

    pub fn claim(&mut self, source: &str, sha: &str, now: Instant) -> bool {
        let entry = match self.get_mut(source, sha) {
            Some(entry) => entry,
            None => self.entry(source, sha, now),
        };
        if entry.due > now {
            return false;
        }
        entry.due = now + IN_FLIGHT;
        entry.used = now;
        self.trim();
        true
    }

    pub fn store(&mut self, source: &str, status: CiStatus, now: Instant) {
        let state = status.state;
        let entry = self.entry(source, &status.sha, now);
        let same = entry
            .status
            .as_ref()
            .is_some_and(|held| held.state == state);
        entry.round = if same && !state.finished() {
            entry.round.saturating_add(1)
        } else {
            0
        };
        entry.due = now + ttl(state, entry.round);
        entry.status = Some(status);
        entry.used = now;
        entry.failures = 0;
        self.trim();
    }

    pub fn missing(&mut self, source: &str, sha: &str, now: Instant) {
        self.store(
            source,
            CiStatus {
                sha: sha.to_owned(),
                state: CiState::None,
                checks: Vec::new(),
                url: None,
                note: None,
            },
            now,
        );
        if let Some(entry) = self.get_mut(source, sha) {
            entry.due = now + MISSING;
        }
    }

    pub fn failed(&mut self, source: &str, sha: &str, now: Instant) {
        if let Some(entry) = self.get_mut(source, sha) {
            entry.due = now + doubled(FAILED_FIRST, FAILED_MAX, entry.failures);
            entry.failures = entry.failures.saturating_add(1);
        }
    }

    pub fn release(&mut self, source: &str, sha: &str, now: Instant) {
        if let Some(entry) = self.get_mut(source, sha) {
            entry.due = now;
        }
    }

    pub fn block(&mut self, account: &str, until: Instant, reason: String) {
        self.blocks
            .insert(account.to_owned(), Block { until, reason });
    }

    #[must_use]
    pub fn blocked(&self, account: &str, now: Instant) -> Option<&str> {
        self.blocks
            .get(account)
            .filter(|block| block.until > now)
            .map(|block| block.reason.as_str())
    }

    #[must_use]
    pub fn blocked_until(&self, account: &str, now: Instant) -> Option<Instant> {
        self.blocks
            .get(account)
            .filter(|block| block.until > now)
            .map(|block| block.until)
    }

    #[must_use]
    pub fn due_in(&self, source: &str, sha: &str, now: Instant) -> Option<Duration> {
        let entry = self.entries.get(source)?.get(sha)?;
        let unfinished = entry
            .status
            .as_ref()
            .is_none_or(|held| !held.state.finished());
        unfinished.then(|| entry.due.saturating_duration_since(now))
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.len = 0;
        self.blocks.clear();
    }

    fn trim(&mut self) {
        if self.len <= self.cap {
            return;
        }
        let oldest = self
            .entries
            .iter()
            .filter_map(|(source, group)| {
                let (sha, entry) = group.iter().min_by_key(|(_, entry)| entry.used)?;
                Some((source, sha, entry.used))
            })
            .min_by_key(|(_, _, used)| *used)
            .map(|(source, sha, _)| (source.clone(), sha.clone()));
        if let Some((source, sha)) = oldest
            && let Some(group) = self.entries.get_mut(&source)
        {
            group.remove(&sha);
            self.len -= 1;
            if group.is_empty() {
                self.entries.remove(&source);
            } else if group.capacity() > 8 && group.len() < group.capacity() / 4 {
                group.shrink_to_fit();
            }
        }
    }
}

#[cfg(test)]
#[test]
fn sparse_sources_release_their_old_buckets() {
    let mut cache = CiCache::with_cap(256);
    let mut time = Instant::now();
    let sources: Vec<_> = (0..12).map(|i| format!("source-{i}")).collect();
    for (i, source) in sources.iter().enumerate() {
        for j in i..256 {
            time += Duration::from_millis(1);
            cache.missing(source, &format!("{j:040x}"), time);
        }
        for old in &sources[..=i] {
            time += Duration::from_millis(1);
            assert!(
                cache
                    .lookup(old, &format!("{:040x}", 255), time)
                    .status
                    .is_some()
            );
        }
    }
    assert_eq!(cache.len(), 256);
    assert!(cache.entries.values().map(HashMap::capacity).sum::<usize>() <= 3 * cache.len());
}
