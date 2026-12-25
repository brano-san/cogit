// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The status of a row of the Repositories list off screen (R-353): tracking from the local
//! remote-tracking refs, changes as the full status counts them (R-540).

use git_engine::{RepoHandle, pulse};

#[test]
fn a_clean_repository_without_a_remote() {
    let f = test_fixtures::linear(2).unwrap();

    let found = pulse(f.path());

    assert!(!found.missing);
    assert_eq!(found.branch.as_deref(), Some("main"));
    assert!(!found.tracked);
    assert_eq!((found.ahead, found.behind), (0, 0));
    assert!(!found.dirty);
}

#[test]
fn tracking_comes_from_the_local_remote_tracking_ref() {
    let f = test_fixtures::with_remote().unwrap();

    let found = pulse(f.path());

    assert!(found.tracked);
    assert_eq!((found.ahead, found.behind), (2, 1));
}

#[test]
fn a_file_of_another_size_is_a_change() {
    let f = test_fixtures::linear(2).unwrap();
    std::fs::write(
        f.path().join("file0.txt"),
        "a longer line than it was before\n",
    )
    .unwrap();

    assert!(pulse(f.path()).dirty);
}

// Same size, written later: only the modification time says so, and that is enough.
#[test]
fn a_rewritten_file_of_the_same_size_is_a_change() {
    let f = test_fixtures::linear(2).unwrap();
    let path = f.path().join("file0.txt");
    let before = std::fs::read(&path).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let same_size: Vec<u8> = before
        .iter()
        .map(|b| if *b == b'\n' { b'\n' } else { b'x' })
        .collect();
    std::fs::write(&path, same_size).unwrap();

    assert!(pulse(f.path()).dirty);
}

#[test]
fn a_deleted_file_is_a_change() {
    let f = test_fixtures::linear(2).unwrap();
    std::fs::remove_file(f.path().join("file0.txt")).unwrap();

    assert!(pulse(f.path()).dirty);
}

#[test]
fn a_staged_change_is_a_change_even_with_the_worktree_matching_the_index() {
    let f = test_fixtures::linear(2).unwrap();
    std::fs::write(f.path().join("file0.txt"), "staged content\n").unwrap();
    f.git(&["add", "--", "file0.txt"]).unwrap();

    assert!(pulse(f.path()).dirty);
}

fn status_is_dirty(root: &std::path::Path) -> bool {
    !RepoHandle::open_root(root)
        .unwrap()
        .status()
        .unwrap()
        .is_clean()
}

// The row on screen takes its dot from the full status, every other row from the pulse:
// a repository with only an untracked file had the dot while selected and lost it when
// the user went on to another one.
#[test]
fn an_untracked_file_is_a_change() {
    let f = test_fixtures::linear(2).unwrap();
    std::fs::write(f.path().join("new.txt"), "untracked\n").unwrap();

    assert!(pulse(f.path()).dirty);
    assert_eq!(pulse(f.path()).dirty, status_is_dirty(f.path()));
}

#[test]
fn a_submodule_on_another_commit_is_a_change() {
    let f = test_fixtures::with_submodule().unwrap();
    let inner = f.path().join("vendor/lib");
    f.git_in(&inner, &["commit", "--allow-empty", "-m", "moved on"])
        .unwrap();

    assert!(pulse(f.path()).dirty);
    assert_eq!(pulse(f.path()).dirty, status_is_dirty(f.path()));
}

#[test]
fn a_submodule_with_an_edited_file_is_no_change_of_the_parent() {
    let f = test_fixtures::with_submodule().unwrap();
    std::fs::write(f.path().join("vendor/lib/file0.txt"), "edited inside\n").unwrap();

    // As in Files: the edit belongs to the submodule, whose own row carries the dot.
    assert_eq!(pulse(f.path()).dirty, status_is_dirty(f.path()));
    assert!(!pulse(f.path()).dirty);
    assert!(pulse(&f.path().join("vendor/lib")).dirty);
}

// The other way round: the stat moved, the content did not. The status hashes the file and
// calls it clean, so the dot must not appear only while the row is off screen.
#[test]
fn a_file_rewritten_with_the_same_content_is_not_a_change() {
    let f = test_fixtures::linear(2).unwrap();
    let path = f.path().join("file0.txt");
    let before = std::fs::read(&path).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(&path, before).unwrap();

    assert_eq!(pulse(f.path()).dirty, status_is_dirty(f.path()));
    assert!(!pulse(f.path()).dirty);
}

#[test]
fn a_clean_repository_with_a_submodule_is_clean() {
    let f = test_fixtures::with_submodule().unwrap();

    assert!(!status_is_dirty(f.path()));
    assert!(!pulse(f.path()).dirty);
}

#[test]
fn a_detached_head_has_no_branch_and_no_tracking() {
    let f = test_fixtures::detached_head().unwrap();

    let found = pulse(f.path());

    assert!(found.branch.is_none());
    assert!(!found.tracked);
}

#[test]
fn a_folder_that_is_gone_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let found = pulse(&dir.path().join("gone"));

    assert!(found.missing);
    assert!(!found.dirty);
}

#[test]
fn a_background_fetch_brings_the_remote_tracking_ref() {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["update-ref", "-d", "refs/remotes/origin/main"])
        .unwrap();
    assert!(!pulse(f.path()).tracked);

    RepoHandle::open(f.path())
        .unwrap()
        .background_fetch()
        .unwrap();

    let found = pulse(f.path());
    assert!(found.tracked);
    assert_eq!(found.behind, 1);
}

#[test]
fn a_background_fetch_without_remotes_does_nothing() {
    let f = test_fixtures::linear(2).unwrap();
    RepoHandle::open(f.path())
        .unwrap()
        .background_fetch()
        .unwrap();
}

#[test]
fn a_background_fetch_from_a_remote_that_is_gone_fails() {
    let f = test_fixtures::linear(2).unwrap();
    let gone = f.path().join("no-such-remote.git");
    f.git(&["remote", "add", "origin", &gone.to_string_lossy()])
        .unwrap();

    assert!(
        RepoHandle::open(f.path())
            .unwrap()
            .background_fetch()
            .is_err()
    );
}

// A server that takes the connection and then says nothing held a background check for as
// long as it liked: the list stopped waiting after 120 s, the process never did (R-482).
#[test]
fn a_background_check_gives_up_on_a_server_that_stops_sending() {
    let f = test_fixtures::linear(2).unwrap();
    let gone = f.path().join("no-such-remote.git");
    f.git(&["remote", "add", "origin", &gone.to_string_lossy()])
        .unwrap();
    f.git(&["config", "branch.main.remote", "origin"]).unwrap();
    f.git(&["config", "branch.main.merge", "refs/heads/main"])
        .unwrap();
    let handle = RepoHandle::open(f.path()).unwrap();

    for err in [
        handle.background_fetch().unwrap_err(),
        handle.pull_probe(|_| None).unwrap_err(),
    ] {
        let text = format!("{err:?}");
        assert!(text.contains("-c http.lowSpeedLimit=1"), "{text}");
        assert!(text.contains("-c http.lowSpeedTime=60"), "{text}");
        if text.contains("BatchMode=yes") {
            assert!(text.contains("-o ConnectTimeout=20"), "{text}");
            assert!(text.contains("-o ServerAliveInterval=15"), "{text}");
        }
    }
}

/// A measurement on the benchmark's `large` set, run by hand: `COGIT_BENCH_LARGE=… cargo
/// nextest run -p git_engine --test pulse --run-ignored only --no-capture`.
#[test]
#[ignore = "needs the benchmark's large repository in COGIT_BENCH_LARGE"]
#[allow(clippy::print_stderr)]
fn a_pulse_of_the_large_set_takes() {
    let Some(path) = std::env::var_os("COGIT_BENCH_LARGE") else {
        return;
    };
    let path = std::path::PathBuf::from(path);
    let mut times = Vec::new();
    for _ in 0..5 {
        let started = std::time::Instant::now();
        let found = pulse(&path);
        times.push(started.elapsed().as_micros());
        assert!(!found.missing);
    }
    times.sort_unstable();
    eprintln!(
        "pulse of {}: median {} µs, all {times:?}",
        path.display(),
        times[2]
    );
}

#[test]
fn an_unresolved_merge_conflict_is_reported() {
    let f = test_fixtures::conflicted().unwrap();
    let found = pulse(f.path());
    assert!(found.dirty && found.conflicted);
}

#[test]
fn a_plain_change_is_not_a_conflict() {
    let f = test_fixtures::linear(2).unwrap();
    std::fs::write(f.path().join("file0.txt"), "a longer line than before\n").unwrap();
    let found = pulse(f.path());
    assert!(found.dirty && !found.conflicted);
}

#[test]
fn a_detached_head_names_the_branch_at_its_commit() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["checkout", "-q", "--detach"]).unwrap();

    let found = pulse(f.path());

    assert_eq!(found.branch, None);
    assert_eq!(found.branch_at.as_deref(), Some("main"));
}

#[test]
fn a_detached_head_off_every_branch_names_its_commit() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["checkout", "-q", "--detach", "HEAD~1"]).unwrap();
    let oid = f.oid("HEAD").unwrap();
    let subject = f.git(&["log", "-1", "--format=%s"]).unwrap();

    assert_eq!(
        pulse(f.path()).branch_at,
        Some(format!("{}: {}", &oid[..7], subject.trim()))
    );
}

#[test]
fn branch_at_orders_local_ties_before_remote_tips() {
    let f = test_fixtures::linear(2).unwrap();
    let oid = f.oid("HEAD").unwrap();
    f.git(&["branch", "a-local"]).unwrap();
    f.git(&["update-ref", "refs/remotes/aaa/dev", &oid])
        .unwrap();
    let repo = git_engine::RepoHandle::open(f.path()).unwrap();
    assert_eq!(repo.branch_at(&oid).as_deref(), Some("a-local"));
    assert_eq!(repo.branch_at(&oid[..7]), None);
    if oid.chars().any(|c| c.is_ascii_lowercase()) {
        assert_eq!(repo.branch_at(&oid.to_ascii_uppercase()), None);
    }
}

#[test]
fn the_url_is_origins_or_the_first_remotes() {
    let f = test_fixtures::linear(1).unwrap();
    assert_eq!(pulse(f.path()).url, None);

    f.git(&["remote", "add", "fork", "https://example.org/fork.git"])
        .unwrap();
    assert_eq!(
        pulse(f.path()).url.as_deref(),
        Some("https://example.org/fork.git")
    );

    f.git(&["remote", "add", "origin", "https://example.org/main.git"])
        .unwrap();
    assert_eq!(
        pulse(f.path()).url.as_deref(),
        Some("https://example.org/main.git")
    );
}
