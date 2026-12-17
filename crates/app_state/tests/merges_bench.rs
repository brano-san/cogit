//! Branches ▸ merged marks on a launch with a cold cache and on the next launch (R-1010):
//! `COGIT_MERGE_BENCH=<repo> cargo test -p app_state --release --test merges_bench
//! -- --ignored --nocapture`
#![allow(clippy::unwrap_used, clippy::print_stdout)]
use app_state::AppState;
use std::time::Instant;

#[test]
#[ignore = "needs COGIT_MERGE_BENCH"]
fn cold_launch_then_next_launch() {
    let Ok(root) = std::env::var("COGIT_MERGE_BENCH") else {
        return;
    };
    let cache = tempfile::tempdir().unwrap();
    for launch in ["first launch", "next launch", "third launch"] {
        let state = AppState::new();
        state.use_merge_cache(cache.path().to_path_buf());
        let repo = state
            .open_repository(std::path::Path::new(&root))
            .unwrap()
            .repo;
        let at = Instant::now();
        let found = state.branch_merges(repo).unwrap();
        let first = at.elapsed();
        let at = Instant::now();
        let again = state.branch_merges(repo).unwrap();
        println!(
            "{launch}: {first:?} ({} merged), again in the same run {:?}",
            found.len(),
            at.elapsed()
        );
        assert_eq!(found, again);
        drop(state);
        app_state::wait_for_merge_cache_writes();
    }
}
