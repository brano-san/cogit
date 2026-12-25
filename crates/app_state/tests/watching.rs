//! Only the repository the panels show is watched (R-351). A watch holds a handle open on
//! every folder it covers, and Windows refuses to rename a folder with a handle open
//! anywhere below it — so a watcher left on a repository nobody looks at kept its folder,
//! and every folder above it, from being renamed or moved.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use app_state::{AppEvent, AppState, DEFAULT_CHUNK_SIZE, RepoId};
use git_engine::CommitQuery;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::Receiver;

/// Past the debounce and the quiet window a watcher starts with.
const SETTLE: Duration = Duration::from_millis(1500);

fn heard(events: &mut Receiver<AppEvent>, repo: RepoId, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    loop {
        match events.try_recv() {
            Ok(AppEvent::RepoChanged { repo: from, .. }) if from == repo => return true,
            Ok(_) => {}
            Err(_) if Instant::now() > deadline => return false,
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn graph_total(state: &AppState, repo: RepoId) -> u32 {
    let generation = state.begin_graph();
    state
        .build_graph(
            repo,
            &CommitQuery::default(),
            generation,
            DEFAULT_CHUNK_SIZE,
            |_| true,
        )
        .unwrap();
    state.graph_window(repo, generation, 0, 0).unwrap().total
}

#[test]
fn opening_a_repository_is_not_showing_it() {
    let a = test_fixtures::linear(2).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(a.path()).unwrap().repo;
    let mut events = state.subscribe();

    std::fs::write(a.path().join("file0.txt"), "opened, not shown\n").unwrap();
    assert!(
        !heard(&mut events, repo, SETTLE),
        "restoring a session opens every repository; only the one shown is watched"
    );

    state.show_repository(Some(repo));
    std::fs::write(a.path().join("file0.txt"), "shown now\n").unwrap();
    assert!(heard(
        &mut events,
        repo,
        test_fixtures::scaled(Duration::from_secs(5))
    ));
}

#[cfg(not(windows))]
#[test]
fn the_last_three_repositories_shown_stay_watched() {
    let fixtures: Vec<_> = (0..4).map(|_| test_fixtures::linear(1).unwrap()).collect();
    let state = AppState::new();
    let repos: Vec<RepoId> = fixtures
        .iter()
        .map(|f| state.open_repository(f.path()).unwrap().repo)
        .collect();
    for repo in &repos {
        state.show_repository(Some(*repo));
    }
    let mut events = state.subscribe();

    std::fs::write(
        fixtures[0].path().join("file0.txt"),
        "shown four switches ago
",
    )
    .unwrap();
    assert!(!heard(&mut events, repos[0], SETTLE));

    std::fs::write(
        fixtures[1].path().join("file0.txt"),
        "shown three switches ago
",
    )
    .unwrap();
    assert!(heard(
        &mut events,
        repos[1],
        test_fixtures::scaled(Duration::from_secs(5))
    ));
}

#[cfg(windows)]
#[test]
fn a_repository_left_for_another_is_not_watched() {
    let a = test_fixtures::linear(2).unwrap();
    let b = test_fixtures::branched().unwrap();
    let state = AppState::new();
    let first = state.open_repository(a.path()).unwrap().repo;
    let second = state.open_repository(b.path()).unwrap().repo;
    state.show_repository(Some(first));
    state.show_repository(Some(second));
    let mut events = state.subscribe();

    std::fs::write(a.path().join("file0.txt"), "changed while b is shown\n").unwrap();
    assert!(!heard(&mut events, first, SETTLE));

    std::fs::write(b.path().join("new.txt"), "b is shown\n").unwrap();
    assert!(heard(
        &mut events,
        second,
        test_fixtures::scaled(Duration::from_secs(5))
    ));
    assert!(state.get(first).is_some(), "left, not closed");
}

#[test]
fn the_folder_above_a_repository_left_for_another_can_be_renamed() {
    let source = test_fixtures::linear(2).unwrap();
    let other = test_fixtures::linear(1).unwrap();
    let outer = tempfile::tempdir().unwrap();
    let above = outer.path().join("projects");
    let root = above.join("repo");
    source
        .git(&[
            "clone",
            "-q",
            &source.path().to_string_lossy(),
            &root.to_string_lossy(),
        ])
        .unwrap();
    let state = AppState::new();
    let repo = state.open_repository(&root).unwrap().repo;
    let elsewhere = state.open_repository(other.path()).unwrap().repo;
    let moved = outer.path().join("renamed");

    state.show_repository(Some(repo));
    #[cfg(windows)]
    {
        let held = std::fs::rename(&above, &moved);
        if held.is_ok() {
            std::fs::rename(&moved, &above).unwrap();
        }
        assert!(
            held.is_err(),
            "the check proves nothing if a watch holds no handle"
        );
    }

    state.show_repository(Some(elsewhere));
    let renamed = std::fs::rename(&above, &moved);
    if renamed.is_ok() {
        std::fs::rename(&moved, &above).unwrap();
    }
    renamed.unwrap();
}

#[test]
fn coming_back_sees_what_changed_while_it_was_not_watched() {
    let a = test_fixtures::linear(2).unwrap();
    let b = test_fixtures::linear(1).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(a.path()).unwrap().repo;
    let other = state.open_repository(b.path()).unwrap().repo;
    state.show_repository(Some(repo));
    let before = graph_total(&state, repo);
    assert!(
        !state
            .overviews()
            .iter()
            .any(|row| row.repo == repo && row.dirty)
    );

    state.show_repository(Some(other));
    let oid = a
        .commit_file(10, "while-away.txt", "from a terminal\n")
        .unwrap();
    std::fs::write(a.path().join("file0.txt"), "edited while away\n").unwrap();
    state.show_repository(Some(repo));

    let row = state
        .overviews()
        .into_iter()
        .find(|row| row.repo == repo)
        .unwrap();
    assert!(
        row.dirty,
        "the row read before leaving is not the answer any more"
    );
    let summary = state.open_repository(a.path()).unwrap();
    assert!(matches!(summary.head, git_engine::Head::Branch { oid: head, .. } if head == oid));
    assert_eq!(
        graph_total(&state, repo),
        before + 1,
        "the moved ref retires the cached graph"
    );

    let mut events = state.subscribe();
    std::fs::write(a.path().join("file1.txt"), "watched again\n").unwrap();
    assert!(heard(
        &mut events,
        repo,
        test_fixtures::scaled(Duration::from_secs(5))
    ));
}

// With no watcher nothing tells the row of a repository left behind that it went stale;
// its pulse, read from the disk when the window regains focus, does.
#[test]
fn a_pulse_that_contradicts_the_row_of_a_repository_not_watched_retires_it() {
    let a = test_fixtures::linear(2).unwrap();
    let b = test_fixtures::linear(1).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(a.path()).unwrap().repo;
    state.open_repository(b.path()).unwrap();
    // Nothing shown, so nothing is watched: the watcher of a shown repository hears the
    // reads of its own row (an index refresh, `.git/hooks`) and drops it at a random moment.
    state.show_repository(None);
    let branch = |state: &AppState| {
        state
            .overviews()
            .into_iter()
            .find(|row| row.repo == repo)
            .and_then(|row| row.branch)
    };
    assert_eq!(branch(&state).as_deref(), Some("main"));

    a.git(&["checkout", "-q", "-b", "elsewhere"]).unwrap();
    let pulse = state.pulse(a.path());

    assert_eq!(pulse.branch.as_deref(), Some("elsewhere"));
    assert_eq!(branch(&state).as_deref(), Some("elsewhere"));
    let read = state.rows_read();
    let _ = state.pulse(a.path());
    let _ = state.overviews();
    assert_eq!(state.rows_read(), read, "a pulse that agrees keeps the row");
}

// A branch that pushes to a fork: the row counted ahead against the fork, the pulse against
// the upstream, so every pulse took the row for stale and read the whole status again.
#[test]
fn a_pulse_agrees_with_the_row_of_a_branch_that_pushes_elsewhere() {
    let a = test_fixtures::with_remote().unwrap();
    a.commit_file(
        60, "mine.txt", "mine
",
    )
    .unwrap();
    a.git(&["remote", "add", "fork", "https://example.invalid/fork.git"])
        .unwrap();
    a.git(&["config", "remote.pushDefault", "fork"]).unwrap();
    a.git(&["update-ref", "refs/remotes/fork/main", "HEAD"])
        .unwrap();
    let b = test_fixtures::linear(1).unwrap();
    let state = AppState::new();
    state.open_repository(a.path()).unwrap();
    state.open_repository(b.path()).unwrap();
    state.show_repository(None);
    let _ = state.overviews();
    let read = state.rows_read();

    let pulse = state.pulse(a.path());
    let _ = state.overviews();

    assert!(pulse.ahead > 0, "origin lacks the new commit");
    assert_eq!(state.rows_read(), read, "the row agrees and is kept");
}

// The pulse counts what the status counts now (R-540), so a clean one retires a dirty row:
// the untracked file the row saw was deleted in another program.
#[test]
fn a_clean_pulse_retires_a_dirty_row_of_a_repository_not_watched() {
    let a = test_fixtures::linear(2).unwrap();
    let b = test_fixtures::linear(1).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(a.path()).unwrap().repo;
    let other = state.open_repository(b.path()).unwrap().repo;
    std::fs::write(a.path().join("scratch.txt"), "untracked\n").unwrap();
    state.show_repository(Some(other));
    let dirty = |state: &AppState| {
        state
            .overviews()
            .into_iter()
            .find(|row| row.repo == repo)
            .is_some_and(|row| row.dirty)
    };
    assert!(dirty(&state));

    std::fs::remove_file(a.path().join("scratch.txt")).unwrap();
    assert!(!state.pulse(a.path()).dirty);

    assert!(!dirty(&state), "the row follows the pulse");
}

// notify drops its watch when the folder is removed and says nothing; a repository cloned
// again into the same path stayed unwatched until another one was shown and this one again.
#[test]
fn a_repository_recreated_in_its_folder_is_watched_again_after_a_reread() {
    let fixture = test_fixtures::linear(1).unwrap();
    let root = fixture.path().to_path_buf();
    let state = AppState::new();
    let repo = state.open_repository(&root).unwrap().repo;
    state.show_repository(Some(repo));
    let mut events = state.subscribe();

    for entry in std::fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
    std::fs::remove_dir(&root).unwrap();
    std::thread::sleep(SETTLE);
    std::fs::create_dir(&root).unwrap();
    let init = test_fixtures::git_command_in(&root)
        .args(["init", "--object-format=sha1", "--ref-format=files", "-q"])
        .status()
        .unwrap();
    assert!(init.success());
    state.reread_repository(repo).unwrap();
    while events.try_recv().is_ok() {}

    std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/other\n").unwrap();

    assert!(heard(
        &mut events,
        repo,
        test_fixtures::scaled(Duration::from_secs(5))
    ));
}

// A watcher whose folder was removed is still in the map but watches nothing: the pulse must
// treat the repository as not watched, or its row never learns of what happened.
#[test]
fn a_pulse_does_not_count_a_dead_watcher_as_watching() {
    let fixture = test_fixtures::linear(1).unwrap();
    let root = fixture.path().to_path_buf();
    let state = AppState::new();
    let repo = state.open_repository(&root).unwrap().repo;
    state.show_repository(Some(repo));
    let branch = |state: &AppState| {
        state
            .overviews()
            .into_iter()
            .find(|row| row.repo == repo)
            .and_then(|row| row.branch)
    };
    assert_eq!(branch(&state).as_deref(), Some("main"));

    for entry in std::fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
    std::fs::remove_dir(&root).unwrap();
    std::thread::sleep(SETTLE);
    std::fs::create_dir(&root).unwrap();
    let init = test_fixtures::git_command_in(&root)
        .args([
            "init",
            "--object-format=sha1",
            "--ref-format=files",
            "-q",
            "-b",
            "other",
        ])
        .status()
        .unwrap();
    assert!(init.success());
    let commit = test_fixtures::git_command_in(&root)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "x",
        ])
        .status()
        .unwrap();
    assert!(commit.success());

    // What the deletion told is over; the row is now read from the new repository.
    std::thread::sleep(SETTLE);
    assert_eq!(branch(&state).as_deref(), Some("other"));
    let switched = test_fixtures::git_command_in(&root)
        .args(["checkout", "-q", "-b", "third"])
        .status()
        .unwrap();
    assert!(switched.success());
    std::thread::sleep(SETTLE);
    // Nothing heard it: that is what a dead watcher is.
    assert_eq!(branch(&state).as_deref(), Some("other"));

    let pulse = state.pulse(&root);

    assert_eq!(pulse.branch.as_deref(), Some("third"));
    assert_eq!(
        branch(&state).as_deref(),
        Some("third"),
        "the stale row is retired"
    );
}

// A CMake tree named `build_release` made the panels read everything again up to ten times a
// second for the whole build: only a folder called `build` was left out.
#[test]
fn output_in_an_ignored_folder_is_not_heard_until_the_rule_goes() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitignore", "build_*/\n").unwrap();
    f.write_file("build_release/a.o", "0").unwrap();
    f.write_file("build_debug/kept.json", "0").unwrap();
    f.git(&["add", "-f", ".gitignore", "build_debug/kept.json"])
        .unwrap();
    f.commit_staged(1, "rules").unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    state.show_repository(Some(repo));
    let mut events = state.subscribe();
    std::thread::sleep(SETTLE);
    while events.try_recv().is_ok() {}

    for round in 0..50 {
        f.write_file("build_release/a.o", &round.to_string())
            .unwrap();
    }
    assert!(!heard(&mut events, repo, SETTLE), "build output");

    f.write_file("build_debug/kept.json", "1").unwrap();
    assert!(heard(&mut events, repo, SETTLE * 10), "a tracked file");

    f.write_file(".gitignore", "nothing\n").unwrap();
    assert!(heard(&mut events, repo, SETTLE * 10), "the rules");
    std::thread::sleep(SETTLE);
    while events.try_recv().is_ok() {}

    f.write_file("build_release/a.o", "again").unwrap();
    assert!(heard(&mut events, repo, SETTLE * 10), "no longer ignored");
}
