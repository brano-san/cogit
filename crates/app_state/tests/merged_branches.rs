// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use app_state::{AppState, RepoId};
use git_engine::NetworkStop;

fn open(f: &test_fixtures::Fixture) -> (AppState, RepoId) {
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    (state, repo)
}

/// `topic` was merged into `main` and deleted on `origin`; `keep` still has its upstream.
fn merged_and_cleaned_up() -> test_fixtures::Fixture {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["branch", "topic", "main~1"]).unwrap();
    f.git(&["branch", "keep", "main~1"]).unwrap();
    f.git(&["push", "--set-upstream", "origin", "topic", "keep"])
        .unwrap();
    f.git(&["push", "origin", "--delete", "topic"]).unwrap();
    f.git(&["fetch", "--prune", "origin"]).unwrap();
    f
}

#[test]
fn deleting_merged_branches_removes_only_the_gone_ones() {
    let f = merged_and_cleaned_up();
    let (state, repo) = open(&f);

    assert_eq!(
        names(state.delete_merged_branches(repo).unwrap()),
        ["topic"]
    );

    let left = f.git(&["branch", "--format=%(refname:short)"]).unwrap();
    assert!(!left.lines().any(|name| name == "topic"), "{left}");
    assert!(left.lines().any(|name| name == "keep"), "{left}");
}

#[test]
fn a_deleted_branch_can_be_brought_back_with_undo() {
    let f = merged_and_cleaned_up();
    let (state, repo) = open(&f);
    let tip = f.oid("topic").unwrap();

    state.delete_merged_branches(repo).unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(f.oid("topic").unwrap(), tip);
}

#[test]
fn nothing_to_delete_is_an_empty_list_not_an_error() {
    let f = test_fixtures::with_remote().unwrap();
    let (state, repo) = open(&f);
    assert!(state.delete_merged_branches(repo).unwrap().is_empty());
}

// F-311 end to end: the teammate deletes the merged branch on the server, and only Pull
// runs here — no `fetch --prune` of the fixture's own.
#[test]
fn a_branch_the_remote_deleted_goes_after_a_pull() {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["reset", "--hard", "origin/main"]).unwrap();
    f.git(&["branch", "topic", "main~1"]).unwrap();
    f.git(&["push", "--set-upstream", "origin", "topic"])
        .unwrap();
    let server = f.git(&["remote", "get-url", "origin"]).unwrap();
    f.git_in(
        std::path::Path::new(server.trim()),
        &["branch", "-D", "topic"],
    )
    .unwrap();
    let (state, repo) = open(&f);

    state
        .pull(repo, "origin", false, &NetworkStop::default(), None, |_| {})
        .unwrap();

    assert_eq!(
        names(state.delete_merged_branches(repo).unwrap()),
        ["topic"]
    );
}

/// `topic` (two commits) went into `main` by "Squash and merge" and was deleted on
/// `origin` (F-949).
fn squashed_and_cleaned_up() -> test_fixtures::Fixture {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["switch", "-c", "topic"]).unwrap();
    f.commit_file(40, "one.txt", "one\n").unwrap();
    f.commit_file(41, "two.txt", "two\n").unwrap();
    f.git(&["push", "--set-upstream", "origin", "topic"])
        .unwrap();
    f.git(&["switch", "main"]).unwrap();
    f.git(&["merge", "--squash", "topic"]).unwrap();
    f.commit_staged(42, "topic (#1)").unwrap();
    f.git(&["push", "origin", "--delete", "topic"]).unwrap();
    f.git(&["fetch", "--prune", "origin"]).unwrap();
    f
}

#[test]
fn a_squash_merged_branch_goes_with_force_and_undo_brings_it_back() {
    let f = squashed_and_cleaned_up();
    let (state, repo) = open(&f);
    let tip = f.oid("topic").unwrap();

    let deleted = state.delete_merged_branches(repo).unwrap();

    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].name, "topic");
    assert_eq!(deleted[0].kind, git_engine::MergeKind::Squash);
    assert!(f.oid("refs/heads/topic").is_err());
    state.undo_last(repo).unwrap();
    assert_eq!(f.oid("topic").unwrap(), tip);
}

#[test]
fn branch_merges_marks_the_squash_merged_branch() {
    let f = squashed_and_cleaned_up();
    let (state, repo) = open(&f);

    let found = state.branch_merges(repo).unwrap();

    let topic = found.iter().find(|branch| branch.name == "topic").unwrap();
    assert_eq!(topic.kind, git_engine::MergeKind::Squash);
}

// The first open of dtv_device in a run spent 7.7 s on these marks, every run (R-1010).
#[test]
fn branch_merges_judged_once_are_kept_for_the_next_run() {
    let f = squashed_and_cleaned_up();
    let cache = tempfile::tempdir().unwrap();
    let launch = || {
        let state = AppState::new();
        state.use_merge_cache(cache.path().to_path_buf());
        let repo = state.open_repository(f.path()).unwrap().repo;
        (state, repo)
    };

    let (state, repo) = launch();
    let first = state.branch_merges(repo).unwrap();
    drop(state);
    app_state::wait_for_merge_cache_writes();

    let files: Vec<_> = std::fs::read_dir(cache.path().join("merges"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect();
    assert_eq!(files.len(), 1);
    let kept = git_engine::MergeCache::decode(&files[0]).unwrap();
    assert!(!kept.is_empty());

    let (state, repo) = launch();
    assert_eq!(state.branch_merges(repo).unwrap(), first);
}

#[test]
fn a_damaged_cache_file_is_judged_again() {
    let f = squashed_and_cleaned_up();
    let cache = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state.use_merge_cache(cache.path().to_path_buf());
    let repo = state.open_repository(f.path()).unwrap().repo;
    let first = state.branch_merges(repo).unwrap();
    drop(state);
    app_state::wait_for_merge_cache_writes();
    for entry in std::fs::read_dir(cache.path().join("merges")).unwrap() {
        std::fs::write(entry.unwrap().path(), b"COGMRG01garbage").unwrap();
    }

    let state = AppState::new();
    state.use_merge_cache(cache.path().to_path_buf());
    let repo = state.open_repository(f.path()).unwrap().repo;
    assert_eq!(state.branch_merges(repo).unwrap(), first);
}

fn names(merged: Vec<git_engine::BranchMerge>) -> Vec<String> {
    merged.into_iter().map(|branch| branch.name).collect()
}
