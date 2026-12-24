//! What the submodule tree costs per read, which every Stage and every save waits for:
//! `COGIT_SUB_BENCH=<main> cargo test -p git_engine --release --test submodule_list_bench
//! -- --ignored --nocapture`
#![allow(clippy::unwrap_used, clippy::print_stdout)]
use git_engine::RepoHandle;
use std::time::{Duration, Instant};

#[test]
#[ignore = "needs COGIT_SUB_BENCH"]
fn list() {
    let Ok(main) = std::env::var("COGIT_SUB_BENCH") else {
        return;
    };
    let handle = RepoHandle::open_exact(std::path::Path::new(&main)).unwrap();
    let modules = handle.submodules().unwrap().len();
    let mut took: Vec<Duration> = (0..15)
        .map(|_| {
            let at = Instant::now();
            assert_eq!(handle.submodules().unwrap().len(), modules);
            at.elapsed()
        })
        .collect();
    took.sort();
    println!(
        "{modules} submodules: median {:?} min {:?} max {:?}",
        took[took.len() / 2],
        took[0],
        took[took.len() - 1],
    );
}
