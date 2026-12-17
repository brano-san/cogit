//! The worktree list with every linked worktree's status, and what it costs a pulse read
//! meanwhile (the minute revisit of the logs, 0.15.1):
//! `COGIT_WT_BENCH=<main> cargo test -p git_engine --release --test worktree_list_bench
//! -- --ignored --nocapture`
#![allow(clippy::unwrap_used, clippy::print_stdout)]
use git_engine::RepoHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[test]
#[ignore = "needs COGIT_WT_BENCH"]
fn list_and_pulse_beside_it() {
    let Ok(main) = std::env::var("COGIT_WT_BENCH") else {
        return;
    };
    let root = std::path::PathBuf::from(&main);
    let handle = RepoHandle::open_exact(&root).unwrap();
    let mut alone: Vec<Duration> = (0..20)
        .map(|_| {
            let at = Instant::now();
            let _ = git_engine::pulse(&root);
            at.elapsed()
        })
        .collect();
    alone.sort();
    let rounds = 6;
    let mut lists = Vec::new();
    let mut pulses: Vec<Duration> = Vec::new();
    for _ in 0..rounds {
        let listing = AtomicBool::new(true);
        let (took, seen) = std::thread::scope(|scope| {
            let probe = scope.spawn(|| {
                let mut seen = Vec::new();
                while listing.load(Ordering::Acquire) {
                    let at = Instant::now();
                    let _ = git_engine::pulse(&root);
                    seen.push(at.elapsed());
                    std::thread::sleep(Duration::from_millis(20));
                }
                seen
            });
            let at = Instant::now();
            let entries = handle.worktrees().unwrap();
            let took = at.elapsed();
            listing.store(false, Ordering::Release);
            assert!(entries.len() > 1);
            (took, probe.join().unwrap())
        });
        lists.push(took);
        pulses.extend(seen);
    }
    lists.sort();
    pulses.sort();
    let at = |list: &[Duration], q: f64| list[((list.len() - 1) as f64 * q) as usize];
    println!(
        "pulse alone median {:?} | threads={} list median {:?} max {:?} | pulse beside it n={} median {:?} p95 {:?} max {:?}",
        alone[alone.len() / 2],
        std::thread::available_parallelism().unwrap(),
        at(&lists, 0.5),
        lists[lists.len() - 1],
        pulses.len(),
        at(&pulses, 0.5),
        at(&pulses, 0.95),
        pulses[pulses.len() - 1],
    );
}
