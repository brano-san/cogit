//! What Stage, Unstage and Discard of a whole long list cost (doc/12-risks.md, R-311).
//! `COGIT_BENCH_FILES=2000,8000 cargo nextest run -p app_state --test staging_bench
//! --run-ignored only --no-capture`; `COGIT_BENCH_ROUNDS` defaults to 3.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use app_state::AppState;
use std::time::{Duration, Instant};

fn median(mut samples: Vec<Duration>) -> u128 {
    samples.sort();
    samples[samples.len() / 2].as_millis()
}

fn timed(samples: &mut Vec<Duration>, run: impl FnOnce()) {
    let started = Instant::now();
    run();
    samples.push(started.elapsed());
}

#[test]
#[ignore = "needs COGIT_BENCH_FILES"]
fn a_whole_list_is_staged_unstaged_and_discarded() {
    let Ok(sizes) = std::env::var("COGIT_BENCH_FILES") else {
        return;
    };
    let rounds = std::env::var("COGIT_BENCH_ROUNDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3);
    let discards = std::env::var_os("COGIT_BENCH_NO_DISCARD").is_none();
    for size in sizes.split(',') {
        let count: usize = size.parse().unwrap();
        let f = test_fixtures::linear(1).unwrap();
        f.git(&["config", "core.autocrlf", "false"]).unwrap();
        let paths: Vec<String> = (0..count)
            .map(|i| format!("src/{:03}/file{i}.txt", i / 100))
            .collect();
        let write = |text: &str| {
            for (i, path) in paths.iter().enumerate() {
                f.write_file(path, &format!("{text} {i}\n")).unwrap();
            }
        };
        write("first");
        f.git(&["add", "--all"]).unwrap();
        f.git(&["commit", "-q", "-m", "files"]).unwrap();

        let state = AppState::new();
        let repo = state.open_repository(f.path()).unwrap().repo;
        let (mut stage, mut unstage, mut discard) = (Vec::new(), Vec::new(), Vec::new());
        for round in 0..rounds {
            write(&format!("round {round} of"));
            timed(&mut stage, || state.stage_snapshot(repo, &paths).unwrap());
            assert_eq!(state.repo_status(repo).unwrap().staged as usize, count);
            timed(&mut unstage, || state.unstage_paths(repo, &paths).unwrap());
            assert_eq!(state.repo_status(repo).unwrap().unstaged as usize, count);
            if discards {
                timed(&mut discard, || state.discard_paths(repo, &paths).unwrap());
                assert!(state.repo_status(repo).unwrap().is_clean());
            }
        }
        let discard = if discards { median(discard) } else { 0 };
        println!(
            "{count:>6} files: stage {:>6} ms, unstage {:>6} ms, discard {discard:>6} ms",
            median(stage),
            median(unstage)
        );
    }
}
