//! A close waits for the lane; until it gets it, the repository is already on its way out.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use app_state::{AppEvent, AppState, OperationKind, OperationPhase, RepoId};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

fn open(state: &AppState, remote: bool, path: &Path) -> RepoId {
    if remote {
        let host = app_state::Host::Loopback(env!("CARGO_BIN_EXE_cogit-agent").into());
        state.open_repository_on(&host, path)
    } else {
        state.open_repository(path)
    }
    .unwrap()
    .repo
}

/// Starts a close and returns once it stands in the lane behind what holds it.
async fn close_behind(
    state: &Arc<AppState>,
    repo: RepoId,
    turns: char,
) -> tokio::task::JoinHandle<bool> {
    let closer = Arc::clone(state);
    let close = tokio::task::spawn_blocking(move || closer.close_repository(repo));
    while !close.is_finished()
        && !state
            .session_end_blocker()
            .is_some_and(|told| told.starts_with(turns))
    {
        tokio::task::yield_now().await;
    }
    close
}

#[tokio::test]
async fn a_repository_opened_again_while_its_close_waits_stays_open() {
    for remote in [false, true] {
        let f = test_fixtures::linear(2).unwrap();
        let state = Arc::new(AppState::new());
        let repo = open(&state, remote, f.path());
        let push = state.enqueue(repo, OperationKind::Push, "Push").await;
        let close = close_behind(&state, repo, '2').await;

        assert!(
            state.overviews().is_empty(),
            "still listed, remote={remote}"
        );
        assert_eq!(state.find_by_root(f.path()), None);

        let again = open(&state, remote, f.path());
        push.finish(true);
        assert!(!close.await.unwrap(), "closed what was opened again");
        assert_eq!(state.overviews().len(), 1);
        assert!(state.repo_status(again).is_ok(), "remote={remote}");
        assert!(state.close_repository(again));
        assert!(state.list().is_empty());
    }
}

#[tokio::test]
async fn a_re_read_does_not_take_a_waiting_close_back() {
    for remote in [false, true] {
        let f = test_fixtures::linear(2).unwrap();
        let state = Arc::new(AppState::new());
        let repo = open(&state, remote, f.path());
        let push = state.enqueue(repo, OperationKind::Push, "Push").await;
        let close = close_behind(&state, repo, '2').await;

        state.reread_repository(repo).unwrap();
        push.finish(true);

        assert!(close.await.unwrap());
        assert!(state.get(repo).is_none(), "remote={remote}");
    }
}

#[tokio::test]
async fn a_close_waiting_behind_an_operation_is_in_the_footer() {
    let f = test_fixtures::linear(1).unwrap();
    let state = Arc::new(AppState::new());
    let repo = open(&state, false, f.path());
    let mut events = state.subscribe();
    let push = state.enqueue(repo, OperationKind::Push, "Push").await;
    let close = close_behind(&state, repo, '2').await;

    let shown = state.operations();
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert_eq!(shown[1].label, "Closing repository");
    assert_eq!(shown[1].phase, OperationPhase::Queued);
    push.finish(true);
    assert!(close.await.unwrap());

    let mut phases = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let AppEvent::Operation(op) = event
            && op.label == "Closing repository"
        {
            phases.push(op.phase);
        }
    }
    assert_eq!(
        phases,
        [
            OperationPhase::Queued,
            OperationPhase::Running,
            OperationPhase::Done
        ]
    );
}

/// A remote that takes the connection and never says a word.
fn silent_remote(f: &test_fixtures::Fixture) {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let held: Vec<_> = server.incoming().take(4).collect();
        std::thread::sleep(Duration::from_secs(120));
        drop(held);
    });
    let url = format!("git://127.0.0.1:{port}/x.git");
    f.git(&["remote", "add", "quiet", &url]).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_stops_the_background_fetch_of_its_repository() {
    let f = test_fixtures::linear(1).unwrap();
    silent_remote(&f);
    let state = Arc::new(AppState::new());
    let repo = open(&state, false, f.path());
    let (prober, root) = (Arc::clone(&state), f.path().to_path_buf());
    let probe = tokio::task::spawn_blocking(move || prober.pull_probe(&root));
    while git_engine::children::running() == 0 {
        assert!(!probe.is_finished(), "the fetch never hung");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let closer = Arc::clone(&state);
    let close = tokio::task::spawn_blocking(move || closer.close_repository(repo));
    let closed = tokio::time::timeout(Duration::from_secs(20), close)
        .await
        .expect("the close waited for the fetch");

    assert!(closed.unwrap());
    assert!(matches!(
        probe.await.unwrap(),
        Err(git_engine::GitError::Cancelled(_))
    ));
}

/// The lane is shared, the fetch is not: the main repository still wants its own.
#[tokio::test]
async fn closing_a_worktree_leaves_the_background_fetch_of_the_main_one() {
    let f = test_fixtures::with_worktree().unwrap();
    let state = Arc::new(AppState::new());
    let main = open(&state, false, f.path());
    let linked = state
        .worktrees(main, false)
        .unwrap()
        .into_iter()
        .find(|entry| !entry.is_main)
        .unwrap()
        .path;
    let linked = open(&state, false, Path::new(&linked));
    let fetch = state.background_turn(main);
    let running = state.exit_operations(true, false)[0].id;
    state.exit_operations(false, false);
    let run = state.network_stop(running);

    let close = close_behind(&state, linked, '2').await;

    assert!(!run.token().is_stopped());
    let shown = state.operations();
    assert_eq!(shown.len(), 2, "both are named: {shown:?}");
    assert_eq!(shown[0].id, running);
    drop(fetch);
    assert!(close.await.unwrap());
}

fn tree_path(state: &AppState, repo: RepoId, main: bool) -> String {
    let all = state.worktrees(repo, false).unwrap();
    all.into_iter()
        .find(|entry| entry.is_main == main)
        .unwrap()
        .path
}

#[tokio::test]
async fn a_closing_entry_opened_from_a_tree_does_not_come_back_to_the_list() {
    for remote in [false, true] {
        let f = test_fixtures::with_worktree().unwrap();
        let state = Arc::new(AppState::new());
        let main = open(&state, remote, f.path());
        let path = tree_path(&state, main, false);
        let entry = open(&state, remote, Path::new(&path));
        assert_eq!(state.overviews().len(), 2);
        let push = state.enqueue(main, OperationKind::Push, "Push").await;
        let close = close_behind(&state, entry, '2').await;

        let again = state.open_worktree(main, &path).unwrap().repo;
        push.finish(true);

        assert!(!close.await.unwrap(), "closed what was opened again");
        assert!(state.get(again).is_some());
        assert_eq!(state.overviews().len(), 1, "remote={remote}");
        assert!(state.close_repository(main));
        assert!(state.get(again).is_none(), "outlived its tree");
    }
}

// Two repositories that own each other would be reached by no close.
#[tokio::test]
async fn a_closing_entry_opened_from_its_own_tree_stays_an_entry() {
    let f = test_fixtures::with_worktree().unwrap();
    let state = Arc::new(AppState::new());
    let main = open(&state, false, f.path());
    let (root, path) = (
        tree_path(&state, main, true),
        tree_path(&state, main, false),
    );
    let tree = state.open_worktree(main, &path).unwrap().repo;
    let push = state.enqueue(main, OperationKind::Push, "Push").await;
    let close = close_behind(&state, main, '2').await;

    let again = state.open_worktree(tree, &root).unwrap().repo;
    push.finish(true);

    assert!(!close.await.unwrap());
    assert_eq!(again, main);
    assert_eq!(state.overviews().len(), 1);
    assert!(state.close_repository(main));
    assert!(state.list().is_empty());
}
