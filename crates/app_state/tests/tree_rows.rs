//! The Repositories panel asks for the whole tree on every refresh. Reading git for a row
//! nothing happened to is waste, and on a repository the size of `dtv_device` it is the
//! waste that made the panel stutter (problem 5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use app_state::AppState;

fn opened() -> (AppState, app_state::RepoId, test_fixtures::Fixture) {
    let fixture = test_fixtures::linear(2).unwrap();
    let state = AppState::new();
    let repo = state.register(fixture.path().to_path_buf(), "fixture".into());
    (state, repo, fixture)
}

#[test]
fn a_quiet_repository_is_read_once_however_often_the_panel_asks() {
    let (state, _, _fixture) = opened();

    for _ in 0..5 {
        assert_eq!(state.overviews().len(), 1);
    }

    assert_eq!(state.rows_read(), 1, "four of those five were free");
}

#[test]
fn overview_and_health_share_the_registered_repository() {
    let (state, repo, fixture) = opened();
    assert!(!state.overviews()[0].missing);
    assert_eq!(state.repositories_opened(), 1);
    state.health(repo).unwrap();
    assert_eq!(state.repositories_opened(), 1);
    drop(fixture);
    state.forget_row(repo);
    assert!(state.overviews()[0].missing);
    assert_eq!(state.repositories_held(), 0);
}

#[test]
fn a_cached_submodule_with_a_removed_gitfile_is_missing() {
    let f = test_fixtures::with_submodule().unwrap();
    let root = f.path().join("vendor/lib");
    let state = AppState::new();
    let repo = state.register(root.clone(), "lib".into());
    state.repo_status(repo).unwrap();
    assert!(!state.overviews()[0].missing);
    std::fs::remove_file(root.join(".git")).unwrap();
    state.forget_row(repo);
    assert!(state.overviews()[0].missing);
}

#[test]
fn cached_and_rebuilt_rows_with_matching_names_stay_in_open_order() {
    let (state, first, _fixture) = opened();
    let second = test_fixtures::linear(1).unwrap();
    let id = state.register(second.path().to_path_buf(), "fixture".into());
    for changed in [first, id, first] {
        state.forget_row(changed);
        let ids: Vec<_> = state.overviews().iter().map(|row| row.repo).collect();
        assert_eq!(ids, [first, id]);
    }
}

#[test]
fn forgetting_a_row_makes_the_next_look_real() {
    let (state, repo, fixture) = opened();
    assert!(!state.overviews()[0].dirty);

    std::fs::write(fixture.path().join("new.txt"), "x").unwrap();
    state.forget_row(repo);

    assert!(
        state.overviews()[0].dirty,
        "the row was read again, not served from before"
    );
    assert_eq!(state.rows_read(), 2);
}

#[test]
fn forgetting_one_repository_leaves_the_others_cached() {
    let (state, repo, _fixture) = opened();
    let other = test_fixtures::linear(1).unwrap();
    state.register(other.path().to_path_buf(), "other".into());

    assert_eq!(state.overviews().len(), 2);
    assert_eq!(state.rows_read(), 2);

    state.forget_row(repo);
    let _ = state.overviews();

    assert_eq!(state.rows_read(), 3, "only the one that was forgotten");
}

#[test]
fn closing_a_repository_takes_its_row_with_it() {
    let (state, repo, _fixture) = opened();
    let _ = state.overviews();

    assert!(state.close_repository(repo));
    assert!(state.overviews().is_empty());
}

// Clicking through the graph reads a commit per keystroke; each read dropped every cached
// row and silenced the watcher for the next 400 ms, as a write would.
#[test]
fn reading_a_commit_is_not_a_write() {
    let (state, repo, _fixture) = opened();
    let _ = state.overviews();

    state.commit_details(repo, "HEAD").unwrap();
    let _ = state.overviews();

    assert_eq!(state.rows_read(), 1, "the row survived a read");
}
