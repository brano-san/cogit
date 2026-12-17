//! How long a watcher takes to start on a real tree, where inotify adds a watch per
//! folder (the agent's `show_repository`, 8.7 s in the logs of 0.15.1):
//! `COGIT_WATCH_BENCH=<root> cargo test -p fs_watcher --release --test start_bench
//! -- --ignored --nocapture`
#![allow(clippy::unwrap_used, clippy::print_stdout)]
use std::time::Instant;

#[test]
#[ignore = "needs COGIT_WATCH_BENCH"]
fn start_on_a_real_tree() {
    let Ok(root) = std::env::var("COGIT_WATCH_BENCH") else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    let git = root.join(".git");
    for round in 0..3 {
        let at = Instant::now();
        let watcher = fs_watcher::RepoWatcher::start(&root, &git, &git, |_| {}).unwrap();
        let started = at.elapsed();
        let at = Instant::now();
        drop(watcher);
        println!("round {round}: start {started:?}, drop {:?}", at.elapsed());
    }
}
