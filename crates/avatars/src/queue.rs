//! One queue for the whole application. The graph hands it the addresses on screen and
//! forgets about them; a picture arrives later or never (M14 T14.2).

use crate::cache::Cache;
use crate::identity::{digest, hex_digest, is_noreply};
use parking_lot::{Condvar, Mutex};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

const DEFAULT_WORKERS: usize = 4;

#[derive(Debug)]
pub enum Fetched {
    Image(Vec<u8>),
    /// The service answered, and there is no picture for this address.
    Missing,
    /// The request itself did not complete. Worth one more try, not a remembered miss.
    Failed,
}

pub trait Source: Send + Sync + 'static {
    fn get(&self, email: &str) -> Fetched;
}

#[derive(Default)]
struct State {
    pending: VecDeque<String>,
    running: HashSet<[u8; 16]>,
    stopped: bool,
}

struct Inner {
    cache: Arc<Cache>,
    source: Arc<dyn Source>,
    ready: Box<dyn Fn(&str) + Send + Sync>,
    state: Mutex<State>,
    work: Condvar,
    idle: Condvar,
}

pub struct Queue {
    inner: Arc<Inner>,
    workers: Mutex<Vec<std::thread::JoinHandle<()>>>,
    count: Mutex<usize>,
}

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

impl Queue {
    pub fn new<S: Source>(
        cache: Arc<Cache>,
        source: Arc<S>,
        ready: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        Self::from_source(cache, source, ready)
    }

    pub fn source(&self) -> Arc<dyn Source> {
        Arc::clone(&self.inner.source)
    }

    pub fn from_source(
        cache: Arc<Cache>,
        source: Arc<dyn Source>,
        ready: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                cache,
                source,
                ready: Box::new(ready),
                state: Mutex::new(State::default()),
                work: Condvar::new(),
                idle: Condvar::new(),
            }),
            workers: Mutex::new(Vec::new()),
            count: Mutex::new(DEFAULT_WORKERS),
        }
    }

    pub fn with_workers(self, workers: usize) -> Self {
        *self.count.lock() = workers.max(1);
        self
    }

    /// The addresses visible right now, in the order they should arrive. Anything queued
    /// and not named here is dropped: those rows have scrolled away.
    pub fn request(&self, window: &[String]) {
        let mut expired = false;
        let (pending, idle) = {
            let mut state = self.inner.state.lock();
            state.pending.clear();
            let mut queued = HashSet::new();

            for email in window {
                let trimmed = email.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let key = digest(trimmed);
                if state.running.contains(&key) {
                    continue;
                }
                // Known first: a noreply address is written down as missing once, not on
                // every scroll.
                if self
                    .inner
                    .cache
                    .known_in_window(&hex_digest(key), &mut expired)
                {
                    continue;
                }
                if is_noreply(trimmed) {
                    remember_miss(&self.inner.cache, trimmed);
                    continue;
                }
                if queued.insert(key) {
                    state.pending.push_back(trimmed.to_string());
                }
            }
            (
                !state.pending.is_empty(),
                state.pending.is_empty() && state.running.is_empty(),
            )
        };
        if idle || expired {
            self.inner.cache.settle();
        }
        if idle {
            self.inner.idle.notify_all();
        }
        if pending {
            self.start();
            self.inner.work.notify_all();
        }
    }

    /// Blocks until the queue is empty and what it stored is on disk. For tests and for
    /// shutdown, never for the UI.
    pub fn drain(&self) {
        let mut state = self.inner.state.lock();
        while !state.pending.is_empty() || !state.running.is_empty() {
            self.inner.idle.wait(&mut state);
        }
        drop(state);
        self.inner.cache.settle();
    }

    fn start(&self) {
        let mut workers = self.workers.lock();
        if !workers.is_empty() {
            return;
        }
        for _ in 0..*self.count.lock() {
            let inner = Arc::clone(&self.inner);
            workers.push(std::thread::spawn(move || work(&inner)));
        }
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        self.inner.state.lock().stopped = true;
        self.inner.work.notify_all();
        for worker in self.workers.lock().drain(..) {
            let _ = worker.join();
        }
    }
}

fn work(inner: &Inner) {
    loop {
        let (key, email) = {
            let mut state = inner.state.lock();
            loop {
                if state.stopped {
                    return;
                }
                if let Some(email) = state.pending.pop_front() {
                    let key = digest(&email);
                    state.running.insert(key);
                    break (key, email);
                }
                inner.work.wait(&mut state);
            }
        };

        fetch(inner, &email);

        let settled = {
            let mut state = inner.state.lock();
            state.running.remove(&key);
            state.pending.is_empty() && state.running.is_empty()
        };
        if settled {
            inner.cache.settle();
            inner.idle.notify_all();
        }
    }
}

/// One retry, then the address is remembered as missing: a service that is down would
/// otherwise be asked again on every repaint for the rest of the session.
fn fetch(inner: &Inner, email: &str) {
    for attempt in 0..2 {
        match inner.source.get(email) {
            Fetched::Image(bytes) => {
                match inner.cache.store(email, &bytes) {
                    Ok(_) => (inner.ready)(email),
                    Err(error) => tracing::warn!(?error, "could not store an avatar"),
                }
                return;
            }
            Fetched::Failed if attempt == 0 => (),
            Fetched::Missing | Fetched::Failed => return remember_miss(&inner.cache, email),
        }
    }
}

fn remember_miss(cache: &Cache, email: &str) {
    if let Err(error) = cache.store_missing(email) {
        tracing::warn!(?error, "could not record a missing avatar");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Absent;

    impl Source for Absent {
        fn get(&self, _: &str) -> Fetched {
            Fetched::Missing
        }
    }

    #[test]
    fn a_cached_window_does_not_start_workers() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Arc::new(Cache::open(dir.path().into()).unwrap());
        cache.store_missing("known@test").unwrap();
        let queue = Queue::new(cache, Arc::new(Absent), |_| {});
        queue.request(&["known@test".into()]);
        queue.drain();
        assert!(queue.workers.lock().is_empty());
        queue.request(&["other@test".into()]);
        queue.drain();
        assert_eq!(queue.workers.lock().len(), DEFAULT_WORKERS);
    }
}
