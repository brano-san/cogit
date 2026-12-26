//! One grep-able line per operation, on its own tracing target so a day of work can be
//! read back without the rest of the log: `grep 'cogit::profile' cogit.log`.

use git_engine::phases::{PhaseTimer, bottleneck};
use parking_lot::Mutex;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// Below this an entry says nothing a human would act on, and a scroll produces hundreds: at
/// 5 ms, four lines of a user's log in ten were answers nobody waited for.
const FLOOR: Duration = git_engine::NOTABLE;

/// Half a second is where a click stops feeling answered. Anything past it earns a warning
/// of its own, so "the interface hung" has something to point at.
const SLOW: Duration = Duration::from_millis(500);

/// Read in the background all day (R-353): one line each was 72 % of a user's logs. A probe
/// also waits for a server, so its time is no fault of the window.
const ROUTINE: [&str; 2] = ["repo_pulse", "pull_probe"];
const PROBE: &str = "pull_probe";
const ROUTINE_EVERY: Duration = Duration::from_secs(5 * 60);

struct Routine {
    since: Instant,
    calls: u32,
    total: Duration,
    max: Duration,
}

impl Routine {
    fn new(since: Instant) -> Self {
        Self {
            since,
            calls: 0,
            total: Duration::ZERO,
            max: Duration::ZERO,
        }
    }

    /// Calls, their total and the longest, once every `ROUTINE_EVERY`.
    fn add(&mut self, elapsed: Duration, now: Instant) -> Option<(u32, Duration, Duration)> {
        self.calls += 1;
        self.total += elapsed;
        self.max = self.max.max(elapsed);
        if now.duration_since(self.since) < ROUTINE_EVERY {
            return None;
        }
        let ended = std::mem::replace(self, Self::new(now));
        Some((ended.calls, ended.total, ended.max))
    }
}

static ROUTINES: LazyLock<Mutex<[Routine; 2]>> =
    LazyLock::new(|| Mutex::new(ROUTINE.map(|_| Routine::new(Instant::now()))));

fn millis(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

pub fn call(label: &str, elapsed: Duration, failed: Option<&git_engine::GitError>) {
    let ok = failed.is_none();
    if let Some(err) = failed {
        // What the page was told, so an `ok=false` below can be read on its own (R-1014).
        if app_state::is_repository_closed(err) {
            tracing::debug!(op = label, "the repository was closed meanwhile");
        } else if label != PROBE {
            tracing::warn!(op = label, ms = millis(elapsed), error = %err, "ipc command failed");
        }
    }

    // Every command, however fast. The profile stream below has a floor so that scrolling
    // cannot bury the file, but diagnosing a freeze needs the calls that returned quickly
    // just as much as the one that did not. Default target, so `Log level` governs it.
    tracing::debug!(op = label, ms = millis(elapsed), ok, "ipc");

    if let Some(at) = ROUTINE.iter().position(|routine| *routine == label) {
        let ended = ROUTINES.lock()[at].add(elapsed, Instant::now());
        if let Some((calls, total, max)) = ended {
            tracing::info!(target: "cogit::profile", kind = "routine", op = label, calls, ms = millis(total), max_ms = millis(max));
        }
        if label == PROBE || (ok && elapsed < SLOW) {
            return;
        }
    }
    if elapsed < FLOOR && ok {
        return;
    }
    let ms = millis(elapsed);
    if elapsed >= SLOW {
        tracing::warn!(target: "cogit::profile", kind = "ipc", op = label, ms, ok, "slow ipc command");
    } else {
        tracing::info!(target: "cogit::profile", kind = "ipc", op = label, ms, ok);
    }
}

/// A write waited this long for the writes before it in its repository's lane (R-1016).
pub fn queued(label: &str, waited: Duration) {
    if waited >= FLOOR {
        tracing::info!(target: "cogit::profile", kind = "queue", op = label, ms = millis(waited));
    }
}

/// Reported by the frontend: the interval between a click and the screen showing its result.
pub fn ui(label: &str, elapsed_ms: u64, detail: &str) {
    tracing::info!(target: "cogit::profile", kind = "ui", op = label, ms = elapsed_ms, detail);
}

/// A network operation, split into the phases `git --progress` announces, so a slow pull
/// can be blamed on the right party instead of on the client by default.
pub fn network(op: &str, remote: &str, timer: PhaseTimer, ok: bool) {
    let timings = timer.finish();
    tracing::info!(
        target: "cogit::profile",
        kind = "network",
        op,
        remote,
        ok,
        ms = millis(timings.total),
        objects = timings.objects.unwrap_or_default(),
        bytes = timings.bytes.unwrap_or_default(),
        kib_per_s = timings.transfer_rate().unwrap_or_default() / 1024.0,
        phases = %timings.summary(),
        slowest = bottleneck(&timings),
    );
}

/// What the renderer reports every ten seconds in a debug build.
///
/// A heap figure on its own cannot tell a leak from a large repository, so the counters
/// that separate the three diagnoses — growth with time, with actions, or in one jump —
/// travel with it.
#[derive(Debug, Clone, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RendererMemory {
    /// KiB, not bytes: specta forbids 64-bit integers over IPC, and 32 bits of KiB is
    /// four terabytes — past anything a renderer can hold.
    pub used_heap_kib: u32,
    pub total_heap_kib: u32,
    pub limit_kib: u32,
    pub dom_nodes: u32,
    pub listeners: u32,
    /// Sorted by key, so two samples an hour apart diff line by line.
    pub caches: std::collections::BTreeMap<String, u32>,
}

/// One `kind=mem` line per sample from the webview.
pub fn renderer(sample: &RendererMemory) {
    tracing::info!(
        target: "cogit::profile",
        kind = "mem",
        used_kib = sample.used_heap_kib,
        total_kib = sample.total_heap_kib,
        limit_kib = sample.limit_kib,
        dom = sample.dom_nodes,
        listeners = sample.listeners,
        caches = %counters(&sample.caches),
    );
}

fn counters(caches: &std::collections::BTreeMap<String, u32>) -> String {
    caches
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// One `kind=procmem` line per sample from the host, which outlives the renderer.
pub fn processes(totals: &crate::webview_memory::Totals) {
    tracing::info!(
        target: "cogit::profile",
        kind = "procmem",
        processes = totals.count,
        rss_kib = totals.rss_kib,
        largest_kib = totals.largest_kib,
    );
}

#[cfg(test)]
mod tests {
    // A write waits behind the writes before it in its repository's lane; the time it runs
    // said nothing about that wait (R-1016).
    #[test]
    fn a_write_that_waited_for_its_turn_says_how_long() {
        let text = test_fixtures::captured_logs(|| {
            super::queued("checkout", std::time::Duration::from_millis(1200));
            super::queued("commit", std::time::Duration::from_millis(3));
        });
        let lines: Vec<_> = text
            .lines()
            .filter(|line| line.contains("kind=\"queue\""))
            .collect();
        assert_eq!(lines.len(), 1, "{text}");
        assert!(
            lines[0].contains("op=\"checkout\"") && lines[0].contains("ms=1200"),
            "{text}"
        );
    }

    // 50 798 of 70 433 lines of a user's logs were `repo_pulse`: ten files of 10 MB held days
    // instead of weeks.
    #[test]
    fn routine_reads_are_summed_and_only_slow_or_failed_ones_written() {
        let start = std::time::Instant::now();
        let mut routine = super::Routine::new(start);
        let ms = std::time::Duration::from_millis;
        assert_eq!(routine.add(ms(20), start + ms(100)), None);
        assert_eq!(routine.add(ms(70), start + ms(200)), None);
        let summary = routine.add(ms(30), start + super::ROUTINE_EVERY);
        assert_eq!(summary, Some((3, ms(120), ms(70))));
        assert_eq!(
            routine.add(ms(5), start + super::ROUTINE_EVERY + ms(1)),
            None
        );

        let text = test_fixtures::captured_logs(|| {
            super::call("repo_pulse", ms(40), None);
            super::call("repo_pulse", ms(900), None);
            super::call("worktrees", ms(80), None);
            super::call("worktrees", ms(20), None);
            super::call("pull_probe", ms(2_000), None);
        });
        let lines: Vec<_> = text
            .lines()
            .filter(|line| line.contains("cogit::profile"))
            .collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(
            lines[0].contains("ms=900") && lines[1].contains("worktrees"),
            "{text}"
        );
    }

    // Closing a repository while its notes are read is not a fault.
    #[test]
    fn a_call_for_a_repository_closed_meanwhile_is_no_warning() {
        let state = app_state::AppState::new();
        let repo = state.register("closed".into(), "closed".into());
        state.close_repository(repo);
        let err = state.repo_status(repo).unwrap_err();
        let text = test_fixtures::captured_logs(|| {
            super::call(
                "noted_commits",
                std::time::Duration::from_millis(1),
                Some(&err),
            );
        });
        assert!(!text.contains("WARN"), "{text}");
        assert!(text.contains("ok=false"), "{text}");
    }

    // Logs of 0.13–0.15: `op="open_submodule" ms=800 ok=false` and nothing more (R-1014).
    #[test]
    fn a_failed_command_says_why() {
        let err = git_engine::GitError::Unavailable("the agent of Ubuntu exited".to_owned());
        let text = test_fixtures::captured_logs(|| {
            super::call(
                "open_submodule",
                std::time::Duration::from_millis(800),
                Some(&err),
            );
            super::call("status", std::time::Duration::from_millis(1), None);
        });
        let failed: Vec<_> = text
            .lines()
            .filter(|line| line.contains("ipc command failed"))
            .collect();
        assert_eq!(failed.len(), 1, "{text}");
        assert!(
            failed[0].contains("open_submodule")
                && failed[0].contains("the agent of Ubuntu exited"),
            "{text}"
        );
    }
}
