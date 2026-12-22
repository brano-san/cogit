//! One lane per repository: everything the user asked for runs, in the order they asked.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use app_state::{AppEvent, AppState, OperationKind, OperationPhase, RepoId};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn opened() -> (Arc<AppState>, RepoId) {
    let state = Arc::new(AppState::new());
    let repo = state.register(PathBuf::from("/somewhere"), "fixture".into());
    (state, repo)
}

/// Waits for the queue to hold exactly this many operations, so a test never depends on
/// how fast a task happens to be scheduled.
async fn until(state: &AppState, count: usize) {
    for _ in 0..400 {
        if state.operations().len() == count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the queue never reached {count} operations");
}

#[tokio::test]
async fn a_second_push_waits_for_the_first() {
    let (state, repo) = opened();
    let first = state.enqueue(repo, OperationKind::Push, "Pushing").await;

    let second = Arc::clone(&state);
    let waiting = tokio::spawn(async move {
        second
            .enqueue(repo, OperationKind::Push, "Pushing")
            .await
            .finish(true);
    });

    until(&state, 2).await;
    assert!(
        !waiting.is_finished(),
        "two pushes at once fight over the ref"
    );

    first.finish(true);
    waiting.await.unwrap();
    assert!(state.operations().is_empty());
}

#[tokio::test]
async fn three_clicks_run_three_times_in_order() {
    let (state, repo) = opened();
    let (done, mut order) = tokio::sync::mpsc::unbounded_channel();
    let held = state
        .enqueue(repo, OperationKind::Tag, "Pushing a tag")
        .await;

    let mut tasks = Vec::new();
    for number in 1usize..=3 {
        let clicked = Arc::clone(&state);
        let done = done.clone();
        tasks.push(tokio::spawn(async move {
            let permit = clicked
                .enqueue(repo, OperationKind::Tag, "Pushing a tag")
                .await;
            let _ = done.send(number);
            permit.finish(true);
        }));
        // Its place is taken by the time the next one asks for one.
        until(&state, 1 + number).await;
    }

    held.finish(true);
    for task in tasks {
        task.await.unwrap();
    }

    let mut seen = Vec::new();
    while let Ok(number) = order.try_recv() {
        seen.push(number);
    }
    assert_eq!(seen, vec![1, 2, 3], "none dropped, none overtaken");
}

#[tokio::test]
async fn two_repositories_do_not_wait_for_each_other() {
    let (state, one) = opened();
    let two = state.register(PathBuf::from("/elsewhere"), "other".into());

    let held = state.enqueue(one, OperationKind::Fetch, "Fetching").await;
    let other = state.enqueue(two, OperationKind::Fetch, "Fetching").await;

    let running = state
        .operations()
        .into_iter()
        .filter(|operation| operation.phase == OperationPhase::Running)
        .count();
    assert_eq!(
        running, 2,
        "a slow fetch in one repository is not the other's problem"
    );

    held.finish(true);
    other.finish(true);
}

#[tokio::test]
async fn a_permit_dropped_on_the_way_out_still_frees_the_lane() {
    let (state, repo) = opened();
    {
        let _abandoned = state.enqueue(repo, OperationKind::Merge, "Merging").await;
    }

    let next = state.enqueue(repo, OperationKind::Merge, "Merging").await;
    assert_eq!(state.operations().len(), 1, "the lane reopened");
    next.finish(true);
}

#[tokio::test]
async fn canceling_either_side_of_a_handoff_preserves_the_next_turn() {
    for handed_off in [false, true] {
        let (state, repo) = opened();
        let mut events = state.subscribe();
        let first = state.enqueue(repo, OperationKind::Stage, "first").await;
        let mut second = Box::pin(state.enqueue(repo, OperationKind::Stage, "second"));
        let mut third = Box::pin(state.enqueue(repo, OperationKind::Stage, "third"));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(second.as_mut().poll(&mut context).is_pending());
        assert!(third.as_mut().poll(&mut context).is_pending());
        if handed_off {
            first.finish(true);
            drop(second);
        } else {
            drop(second);
            assert!(third.as_mut().poll(&mut context).is_pending());
            first.finish(true);
        }
        let std::task::Poll::Ready(next) = third.as_mut().poll(&mut context) else {
            panic!("the abandoned operation kept the lane");
        };
        next.finish(true);
        assert!(state.operations().is_empty());
        let mut failures = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let AppEvent::Operation(op) = event
                && op.success == Some(false)
            {
                failures.push(op.label);
            }
        }
        assert_eq!(failures, ["second"]);
    }
}

#[tokio::test]
async fn the_queue_survives_the_panel_being_reopened() {
    let (state, repo) = opened();
    let held = state
        .enqueue(repo, OperationKind::Commit, "Committing")
        .await;

    let second = Arc::clone(&state);
    let waiting = tokio::spawn(async move {
        second
            .enqueue(repo, OperationKind::Commit, "Committing")
            .await
            .finish(true);
    });
    until(&state, 2).await;

    let snapshot = state.operations();
    assert_eq!(snapshot[0].phase, OperationPhase::Running);
    assert_eq!(snapshot[1].phase, OperationPhase::Queued);
    assert!(
        snapshot[0].id < snapshot[1].id,
        "running first, then the line behind it"
    );

    held.finish(true);
    waiting.await.unwrap();
}

#[tokio::test]
async fn every_phase_is_announced() {
    let (state, repo) = opened();
    let mut events = state.subscribe();

    let held = state.enqueue(repo, OperationKind::Pull, "Pulling").await;
    let second = Arc::clone(&state);
    let waiting = tokio::spawn(async move {
        second
            .enqueue(repo, OperationKind::Pull, "Pulling")
            .await
            .finish(false);
    });
    until(&state, 2).await;
    held.finish(true);
    waiting.await.unwrap();

    let mut phases = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let AppEvent::Operation(operation) = event {
            phases.push((operation.id, operation.phase, operation.success));
        }
    }

    assert_eq!(
        phases,
        vec![
            (0, OperationPhase::Running, None),
            (1, OperationPhase::Queued, None),
            (0, OperationPhase::Done, Some(true)),
            (1, OperationPhase::Running, None),
            (1, OperationPhase::Done, Some(false)),
        ]
    );
}

#[test]
fn the_session_may_end_when_nothing_is_queued() {
    let (state, _) = opened();
    assert_eq!(state.session_end_blocker(), None);
}

#[tokio::test]
async fn the_session_end_is_held_while_a_push_runs() {
    let (state, repo) = opened();
    let held = state.enqueue(repo, OperationKind::Push, "Pushing").await;

    assert_eq!(
        state.session_end_blocker().as_deref(),
        Some("1 operation is still running")
    );

    held.finish(true);
    assert_eq!(state.session_end_blocker(), None);
}

#[tokio::test]
async fn the_session_end_counts_what_waits_behind_it() {
    let (state, repo) = opened();
    let held = state.enqueue(repo, OperationKind::Push, "Pushing").await;
    let second = Arc::clone(&state);
    let waiting = tokio::spawn(async move {
        second
            .enqueue(repo, OperationKind::Fetch, "Fetching")
            .await
            .finish(true);
    });
    until(&state, 2).await;

    assert_eq!(
        state.session_end_blocker().as_deref(),
        Some("2 operations are still running")
    );

    held.finish(true);
    waiting.await.unwrap();
}

#[tokio::test]
async fn an_empty_queue_is_idle_at_once() {
    let (state, _) = opened();
    tokio::time::timeout(
        test_fixtures::scaled(Duration::from_secs(1)),
        state.until_idle(),
    )
    .await
    .unwrap();
}

// The close watchdog exited two seconds after a silent page with a rebase running, and
// the exit killed git half-way: index.lock left behind, a rebase half done.
#[tokio::test]
async fn idle_waits_for_the_operation_running_and_the_one_behind_it() {
    let (state, repo) = opened();
    let held = state.enqueue(repo, OperationKind::Rebase, "Rebasing").await;
    let second = Arc::clone(&state);
    let (go, wait) = tokio::sync::oneshot::channel::<()>();
    let behind = tokio::spawn(async move {
        let permit = second
            .enqueue(repo, OperationKind::Commit, "Committing")
            .await;
        let _ = wait.await;
        permit.finish(true);
    });
    until(&state, 2).await;
    let waiter = Arc::clone(&state);
    let idle = tokio::spawn(async move { waiter.until_idle().await });

    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!idle.is_finished(), "two operations are still in the queue");
    held.finish(true);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !idle.is_finished(),
        "the commit behind the rebase is running now"
    );

    go.send(()).unwrap();
    behind.await.unwrap();
    tokio::time::timeout(test_fixtures::scaled(Duration::from_secs(5)), idle)
        .await
        .unwrap()
        .unwrap();
}

async fn waits_behind(state: &Arc<AppState>, running: RepoId, next: RepoId) {
    let held = state.enqueue(running, OperationKind::Push, "Pushing").await;
    let second = Arc::clone(state);
    let waiting = tokio::spawn(async move {
        second
            .enqueue(next, OperationKind::Worktree, "Removing worktree")
            .await
            .finish(true);
    });
    until(state, 2).await;
    assert!(
        !waiting.is_finished(),
        "two git processes at once in one repository's files"
    );
    held.finish(true);
    waiting.await.unwrap();
}

// A worktree or submodule opened from the tree had a lane of its own: the owner's Remove
// --force or Update Submodule ran in its folder beside its own push or commit (CC-007).
#[tokio::test]
async fn a_worktree_opened_from_its_owner_waits_in_the_owners_lane() {
    let f = test_fixtures::with_worktree().unwrap();
    let state = Arc::new(AppState::new());
    let owner = state.open_repository(f.path()).unwrap().repo;
    let path = state
        .worktrees(owner, false)
        .unwrap()
        .into_iter()
        .find(|entry| !entry.is_main)
        .unwrap()
        .path;
    let linked = state.open_worktree(owner, &path).unwrap().repo;

    waits_behind(&state, linked, owner).await;
    waits_behind(&state, owner, linked).await;
}

#[tokio::test]
async fn a_linked_worktree_opened_by_hand_shares_its_repository_lane() {
    let f = test_fixtures::with_worktree().unwrap();
    let state = Arc::new(AppState::new());
    let owner = state.open_repository(f.path()).unwrap().repo;
    let path = state
        .worktrees(owner, false)
        .unwrap()
        .into_iter()
        .find(|entry| !entry.is_main)
        .unwrap()
        .path;
    let linked = state
        .open_repository(std::path::Path::new(&path))
        .unwrap()
        .repo;

    waits_behind(&state, linked, owner).await;
}

#[tokio::test]
async fn a_submodule_opened_from_its_parent_waits_in_the_parents_lane() {
    let f = test_fixtures::with_submodule().unwrap();
    let state = Arc::new(AppState::new());
    let parent = state.open_repository(f.path()).unwrap().repo;
    let child = state.open_submodule(parent, "vendor/lib").unwrap().repo;

    waits_behind(&state, child, parent).await;
}

#[tokio::test]
async fn a_background_fetch_waits_its_turn_and_holds_the_lane() {
    let (state, repo) = opened();
    let push = state.enqueue(repo, OperationKind::Push, "Pushing").await;

    let background = Arc::clone(&state);
    let (took, turn) = std::sync::mpsc::channel();
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let fetch = tokio::task::spawn_blocking(move || {
        let _turn = background.background_turn(repo);
        took.send(()).unwrap();
        finished.recv().unwrap();
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(turn.try_recv().is_err(), "it ran beside the push");
    assert_eq!(state.operations().len(), 1, "nobody waits on it yet");
    assert_eq!(
        state.session_end_blocker().as_deref(),
        Some("2 operations are still running")
    );

    push.finish(true);
    tokio::task::spawn_blocking(move || turn.recv().unwrap())
        .await
        .unwrap();

    let commit = Arc::clone(&state);
    let committing = tokio::spawn(async move {
        commit
            .enqueue(repo, OperationKind::Commit, "Committing")
            .await
            .finish(true);
    });
    until(&state, 2).await;
    let shown = state.operations();
    assert_eq!(shown[0].kind, OperationKind::Fetch);
    assert_eq!(shown[0].phase, OperationPhase::Running);
    assert_eq!(shown[1].phase, OperationPhase::Queued);

    done.send(()).unwrap();
    fetch.await.unwrap();
    committing.await.unwrap();
    until(&state, 0).await;
}

// A Commit sat "Queued" behind a background fetch with nothing shown running.
#[tokio::test]
async fn a_background_fetch_is_announced_once_someone_waits_behind_it() {
    let (state, repo) = opened();
    let mut events = state.subscribe();
    let background = Arc::clone(&state);
    let (took, turn) = std::sync::mpsc::channel();
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let fetch = tokio::task::spawn_blocking(move || {
        let _turn = background.background_turn(repo);
        took.send(()).unwrap();
        finished.recv().unwrap();
    });
    tokio::task::spawn_blocking(move || turn.recv().unwrap())
        .await
        .unwrap();
    assert!(state.operations().is_empty(), "alone, it stays quiet");

    let commit = Arc::clone(&state);
    let committing = tokio::spawn(async move {
        commit
            .enqueue(repo, OperationKind::Commit, "Committing")
            .await
            .finish(true);
    });
    until(&state, 2).await;
    done.send(()).unwrap();
    fetch.await.unwrap();
    committing.await.unwrap();

    let mut phases = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let AppEvent::Operation(operation) = event {
            phases.push((operation.kind, operation.phase, operation.cancellable));
        }
    }
    // The commit's `Running` and the fetch's `Done` come from two threads, in either order.
    assert_eq!(
        phases[..2],
        [
            (OperationKind::Fetch, OperationPhase::Running, true),
            (OperationKind::Commit, OperationPhase::Queued, false),
        ]
    );
    assert!(phases.contains(&(OperationKind::Fetch, OperationPhase::Done, true)));
    assert_eq!(
        phases.last(),
        Some(&(OperationKind::Commit, OperationPhase::Done, false))
    );
    assert_eq!(phases.len(), 5, "{phases:?}");
}

#[tokio::test]
async fn idle_and_the_session_end_wait_for_a_background_fetch() {
    let (state, repo) = opened();
    let background = Arc::clone(&state);
    let (took, turn) = std::sync::mpsc::channel();
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let fetch = tokio::task::spawn_blocking(move || {
        let _turn = background.background_turn(repo);
        took.send(()).unwrap();
        finished.recv().unwrap();
    });
    tokio::task::spawn_blocking(move || turn.recv().unwrap())
        .await
        .unwrap();

    assert_eq!(
        state.session_end_blocker().as_deref(),
        Some("1 operation is still running")
    );
    let waiter = Arc::clone(&state);
    let idle = tokio::spawn(async move { waiter.until_idle().await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!idle.is_finished(), "the fetch still writes refs");

    done.send(()).unwrap();
    fetch.await.unwrap();
    tokio::time::timeout(test_fixtures::scaled(Duration::from_secs(5)), idle)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state.session_end_blocker(), None);
}

#[tokio::test]
async fn hidden_probe_waits_for_parent() {
    let f = test_fixtures::with_submodule().unwrap();
    let state = Arc::new(AppState::new());
    let owner = state.open_repository(f.path()).unwrap().repo;
    let child = state.open_submodule(owner, "vendor/lib").unwrap().repo;
    let root = state.root_of(child).unwrap();
    assert_eq!(state.find_by_root(&root), None);
    let held = state.enqueue(owner, OperationKind::Push, "Push").await;
    let other = state.clone();
    let probe = tokio::task::spawn_blocking(move || other.pull_probe(&root));
    while !probe.is_finished() && !state.session_end_blocker().unwrap().starts_with('2') {
        tokio::task::yield_now().await;
    }
    assert!(!probe.is_finished());
    held.finish(true);
    probe.await.unwrap().unwrap();
}

fn agent_host() -> app_state::Host {
    app_state::Host::Loopback(env!("CARGO_BIN_EXE_cogit-agent").into())
}

#[test]
fn unregister_detaches_the_route() {
    let f = test_fixtures::linear(1).unwrap();
    let state = AppState::new();
    let id = state
        .open_repository_on(&agent_host(), f.path())
        .unwrap()
        .repo;
    assert!(state.close_repository(id));
    assert!(!state.is_remote(id));
}

#[tokio::test]
async fn owner_close_drains_child_writes() {
    for remote in [true, false] {
        let f = test_fixtures::with_worktree().unwrap();
        let state = Arc::new(AppState::new());
        let parent = if remote {
            state.open_repository_on(&agent_host(), f.path())
        } else {
            state.open_repository(f.path())
        }
        .unwrap()
        .repo;
        let path = state
            .worktrees(parent, false)
            .unwrap()
            .into_iter()
            .find(|w| !w.is_main)
            .unwrap()
            .path;
        let child = state.open_worktree(parent, &path).unwrap().repo;
        std::fs::write(state.root_of(child).unwrap().join("fresh"), "content").unwrap();
        let held = state.enqueue(parent, OperationKind::Push, "Push").await;
        let writer = state.clone();
        let stage = tokio::spawn(async move {
            let permit = writer.enqueue(child, OperationKind::Stage, "Stage").await;
            let result =
                tokio::task::spawn_blocking(move || writer.stage_paths(child, &["fresh".into()]))
                    .await
                    .unwrap();
            permit.finish(result.is_ok());
            result
        });
        until(&state, 2).await;
        let closer = state.clone();
        let close = tokio::task::spawn_blocking(move || closer.close_repository(parent));
        while !close.is_finished() && !state.session_end_blocker().unwrap().starts_with('3') {
            tokio::task::yield_now().await;
        }
        held.finish(true);
        stage.await.unwrap().unwrap();
        assert!(close.await.unwrap());
        assert!(state.get(child).is_none());
    }
}

#[test]
fn linked_gc_keeps_hidden_child_undo() {
    let f = test_fixtures::with_submodule().unwrap();
    let state = AppState::new();
    let parent = state.open_repository(f.path()).unwrap().repo;
    let child = state.open_submodule(parent, "vendor/lib").unwrap().repo;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("linked");
    state
        .add_worktree(
            child,
            path.to_str().unwrap(),
            &git_engine::WorktreeBranch::Detached { start: None },
        )
        .unwrap();
    let linked = state.open_repository(&path).unwrap().repo;
    let bytes = b"unique child bytes\x00";
    let root = state.root_of(child).unwrap();
    let file = if state.is_remote(child) {
        let file = root.join("file1.txt");
        state
            .reset_to(child, "HEAD~1", git_engine::ResetMode::Hard)
            .unwrap();
        assert!(!file.exists());
        std::fs::write(&file, bytes).unwrap();
        state
            .reset_to(child, "ORIG_HEAD", git_engine::ResetMode::Hard)
            .unwrap();
        assert_ne!(std::fs::read(&file).unwrap(), bytes);
        file
    } else {
        let file = root.join("fresh");
        std::fs::write(&file, bytes).unwrap();
        state
            .move_to_trash(child, &["fresh".into()], |paths| {
                std::fs::remove_file(&paths[0])
            })
            .unwrap();
        file
    };
    state
        .run_maintenance(
            linked,
            git_engine::MaintenanceTask::Gc,
            git_engine::GcPrune::Now,
        )
        .unwrap();
    state.undo_last(child).unwrap();
    assert_eq!(std::fs::read(file).unwrap(), bytes);
    assert_eq!(
        state.get(child).unwrap().lane,
        state.get(linked).unwrap().lane
    );
}

#[tokio::test]
async fn listed_child_joins_parent_on_tree_open() {
    let f = test_fixtures::with_submodule().unwrap();
    let state = Arc::new(AppState::new());
    let child = state
        .open_repository(&f.path().join("vendor/lib"))
        .unwrap()
        .repo;
    let parent = state.open_repository(f.path()).unwrap().repo;
    assert_eq!(
        state.open_submodule(parent, "vendor/lib").unwrap().repo,
        child
    );
    waits_behind(&state, child, parent).await;
    waits_behind(&state, parent, child).await;
    state.close_repository(parent);
    assert!(state.get(child).is_some());
}

#[test]
fn exit_counts_quiet_turns_without_a_footer_row() {
    let (state, repo) = opened();
    let fetch = state.background_turn(repo);
    let mut heard = state.subscribe();
    let exit = state.exit_operations(true, false);
    assert_eq!(exit.len(), 1);
    assert!(state.operations().is_empty());
    drop(fetch);
    assert!(
        matches!(heard.try_recv(), Ok(AppEvent::Operation(op)) if op.phase == OperationPhase::Done)
    );
    assert!(state.exit_operations(true, false).is_empty());
    state.exit_operations(false, false);
}

#[tokio::test]
async fn a_busy_child_keeps_its_live_permit_until_retry() {
    for remote in [false, true] {
        let f = test_fixtures::with_submodule().unwrap();
        let state = Arc::new(AppState::new());
        let open = |path: &std::path::Path| {
            if remote {
                state.open_repository_on(&agent_host(), path)
            } else {
                state.open_repository(path)
            }
            .unwrap()
            .repo
        };
        let child = open(&f.path().join("vendor/lib"));
        let parent = open(f.path());
        let held = state.enqueue(child, OperationKind::Commit, "Commit").await;
        assert!(state.open_submodule(parent, "vendor/lib").is_err());
        held.finish(true);
        assert_eq!(
            state.open_submodule(parent, "vendor/lib").unwrap().repo,
            child
        );
        waits_behind(&state, child, parent).await;
        state.close_repository(parent);
        assert!(state.repo_status(child).is_ok());
    }
}
