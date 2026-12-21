//! The agent's own log reaches the window's log through its stderr: it had no subscriber,
//! so what its watcher, registry and reads logged was lost (logs of 0.14.0, R-1009).

use tracing::Level;

/// Installed by `cogit-agent serve`: lines without time (the window stamps them), no colors.
pub fn install_agent_logging() {
    let filter = tracing_subscriber::EnvFilter::new("info,ureq=off,ureq_proto=off");
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .without_time()
        .with_ansi(false)
        .with_target(true)
        .try_init();
}

/// A line of the agent's log: its level and the rest, `target: message fields`.
pub(crate) fn parse(line: &str) -> Option<(Level, &str)> {
    let trimmed = line.trim_start();
    let (word, rest) = trimmed.split_once(' ')?;
    let level = match word {
        "ERROR" => Level::ERROR,
        "WARN" => Level::WARN,
        "INFO" => Level::INFO,
        "DEBUG" => Level::DEBUG,
        "TRACE" => Level::TRACE,
        _ => return None,
    };
    let (target, _) = rest.split_once(": ")?;
    let is_target = !target.is_empty()
        && target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':');
    is_target.then_some((level, rest))
}

/// Writes one stderr line of the agent into this log. Returns whether the line is worth
/// keeping for the message shown when the agent dies: a warning, an error or anything that
/// is not the log at all, such as a panic.
pub(crate) fn relay(host: &str, line: &str) -> bool {
    let Some((level, rest)) = parse(line) else {
        tracing::warn!(host, line, "agent stderr");
        return true;
    };
    match level {
        Level::ERROR => tracing::error!(target: "cogit::agent", host, "{rest}"),
        Level::WARN => tracing::warn!(target: "cogit::agent", host, "{rest}"),
        Level::INFO => tracing::info!(target: "cogit::agent", host, "{rest}"),
        Level::DEBUG => tracing::debug!(target: "cogit::agent", host, "{rest}"),
        Level::TRACE => tracing::trace!(target: "cogit::agent", host, "{rest}"),
    }
    level <= Level::WARN
}

/// Calls the agent took longer than this over are logged there with their own time, so
/// the window's `slow ipc command` splits into the agent's share and the wire's (R-1011).
const SLOW_CALL: std::time::Duration = std::time::Duration::from_millis(500);

/// `Show`, `Repo.worktrees`: the variant of a request, and the method of a repository call.
pub(crate) fn call_name(request: &serde_json::Value) -> String {
    fn named(value: &serde_json::Value) -> Option<(&str, Option<&serde_json::Value>)> {
        match value {
            serde_json::Value::String(name) => Some((name, None)),
            serde_json::Value::Object(map) if map.len() == 1 => map
                .iter()
                .next()
                .map(|(name, inner)| (name.as_str(), Some(inner))),
            _ => None,
        }
    }
    match named(request) {
        Some(("Repo", Some(inner))) => {
            named(inner).map_or_else(|| "Repo".to_owned(), |(method, _)| format!("Repo.{method}"))
        }
        Some((name, _)) => name.to_owned(),
        None => "?".to_owned(),
    }
}

struct Running {
    op: String,
    peak: usize,
}

/// The calls the agent is serving now, each with the most that ran at once while it did.
static RUNNING: parking_lot::Mutex<Vec<(u64, Running)>> = parking_lot::Mutex::new(Vec::new());
static NEXT_CALL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Runs one call of the agent and logs it when it was slow.
pub(crate) fn timed<T, E>(op: &str, serve: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    timed_over(op, SLOW_CALL, serve)
}

fn timed_over<T, E>(
    op: &str,
    slow: std::time::Duration,
    serve: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let id = NEXT_CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let beside = {
        let mut running = RUNNING.lock();
        let beside: Vec<&str> = running.iter().map(|(_, call)| call.op.as_str()).collect();
        let beside = beside.join(",");
        running.push((
            id,
            Running {
                op: op.to_owned(),
                peak: 0,
            },
        ));
        let count = running.len();
        for (_, call) in running.iter_mut() {
            call.peak = call.peak.max(count);
        }
        beside
    };
    struct Active(u64);
    impl Drop for Active {
        fn drop(&mut self) {
            RUNNING.lock().retain(|(id, _)| *id != self.0);
        }
    }
    let active = Active(id);
    let started = std::time::Instant::now();
    let outcome = serve();
    let elapsed = started.elapsed();
    let peak = RUNNING
        .lock()
        .iter()
        .find(|(each, _)| *each == id)
        .map_or(1, |(_, call)| call.peak);
    drop(active);
    if elapsed >= slow {
        // `beside`: what was running when this one came in; `peak`: most at once, this included.
        tracing::warn!(
            op,
            ms = elapsed.as_millis(),
            ok = outcome.is_ok(),
            peak,
            beside,
            "slow agent call"
        );
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    // 0.15.1: `show_repository` 8.7 s while `worktrees`, `lost_commits` and `branch_merges`
    // ran in the same agent; whether they were the cause was a guess (R-1016).
    #[test]
    fn a_slow_call_names_the_calls_beside_it() {
        let text = test_fixtures::captured_logs(|| {
            let _ = timed_over("Repo.worktrees", std::time::Duration::ZERO, || {
                timed_over("Show", std::time::Duration::ZERO, || Ok::<(), ()>(()))
            });
        });
        let show = text
            .lines()
            .find(|line| line.contains("op=\"Show\""))
            .unwrap_or_default();
        assert!(show.contains("peak=2"), "{text}");
        assert!(show.contains("beside=\"Repo.worktrees\""), "{text}");
        let outer = text
            .lines()
            .find(|line| line.contains("op=\"Repo.worktrees\""))
            .unwrap_or_default();
        assert!(
            outer.contains("peak=2") && outer.contains("beside=\"\""),
            "{text}"
        );
    }

    #[test]
    fn a_call_is_named_by_its_variant_and_a_repository_call_by_its_method() {
        use serde_json::json;
        assert_eq!(call_name(&json!({"Show": {"repo": 1}})), "Show");
        assert_eq!(call_name(&json!("CheckConnection")), "CheckConnection");
        assert_eq!(
            call_name(&json!({"Repo": {"worktrees": [3]}})),
            "Repo.worktrees"
        );
        assert_eq!(call_name(&json!({"Repo": "stashes"})), "Repo.stashes");
        assert_eq!(call_name(&json!(null)), "?");
    }

    #[test]
    fn a_log_line_gives_its_level_and_the_rest() {
        assert_eq!(
            parse(" INFO fs_watcher::watcher: watched path changed kind=WorkingTree"),
            Some((
                Level::INFO,
                "fs_watcher::watcher: watched path changed kind=WorkingTree"
            ))
        );
        assert_eq!(
            parse("ERROR app_state::backend: agent serve error=x"),
            Some((Level::ERROR, "app_state::backend: agent serve error=x"))
        );
    }

    #[test]
    fn anything_else_is_not_the_log() {
        for line in [
            "thread 'main' panicked at src/x.rs:1:1:",
            "INFO",
            "INFO no target here",
            "WARNING: something: else",
            "<3>WSL (12) ERROR: CreateProcessCommon:559: execvpe failed",
        ] {
            assert_eq!(parse(line), None, "{line}");
        }
    }

    #[test]
    fn only_warnings_errors_and_foreign_lines_are_last_words() {
        assert!(!relay(
            "Ubuntu",
            " INFO app_state::watching: showing a repository"
        ));
        assert!(!relay("Ubuntu", "DEBUG gix: something: x"));
        assert!(relay(
            "Ubuntu",
            " WARN fs_watcher::watcher: the file watcher lost events"
        ));
        assert!(relay("Ubuntu", "ERROR app_state::backend: agent serve"));
        assert!(relay("Ubuntu", "thread 'main' panicked at src/x.rs:1:1:"));
    }

    #[test]
    fn the_agent_writes_what_the_window_reads() {
        use std::io::Write;
        use std::sync::{Arc, Mutex};
        #[derive(Clone, Default)]
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl Write for Sink {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap_or_else(|e| e.into_inner()).write(buf)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sink = Sink::default();
        let writer = sink.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .without_time()
            .with_ansi(false)
            .with_target(true)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(kind = "WorkingTree", "watched path changed");
            tracing::warn!("lost events");
        });
        let text = String::from_utf8(sink.0.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .unwrap_or_default();
        let parsed: Vec<_> = text
            .lines()
            .filter_map(parse)
            .map(|(level, _)| level)
            .collect();
        assert_eq!(parsed, [Level::INFO, Level::WARN], "{text}");
    }
}
