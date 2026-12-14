// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! One graph per repository survives switching between them (R-300).

use app_state::{AppState, GraphProgress, RepoId};
use git_engine::CommitQuery;

fn build_with(state: &AppState, repo: RepoId, query: &CommitQuery) -> (u32, Vec<GraphProgress>) {
    let generation = state.begin_graph();
    let mut progress = Vec::new();
    state
        .build_graph(repo, query, generation, 4, |p| {
            progress.push(p);
            true
        })
        .unwrap();
    (generation, progress)
}

fn build(state: &AppState, repo: RepoId) -> (u32, Vec<GraphProgress>) {
    build_with(state, repo, &CommitQuery::default())
}

fn totals(progress: &[GraphProgress]) -> Vec<u32> {
    progress.iter().map(|p| p.total).collect()
}

fn summaries(state: &AppState, repo: RepoId, generation: u32) -> Vec<String> {
    state
        .graph_window(repo, generation, 0, 100)
        .unwrap()
        .commits
        .into_iter()
        .map(|c| c.summary)
        .collect()
}

#[test]
fn switching_back_answers_from_the_cache_without_a_walk() {
    let a = test_fixtures::linear(10).unwrap();
    let b = test_fixtures::linear(3).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let rb = state.open_repository(b.path()).unwrap().repo;

    let (_, first) = build(&state, ra);
    build(&state, rb);
    let (generation, again) = build(&state, ra);

    assert_eq!(totals(&first), [4, 8, 10, 10]);
    assert_eq!(
        totals(&again),
        [10],
        "one message, the whole graph, no chunks"
    );
    assert!(again[0].is_last && again[0].generation == generation);
    assert_eq!(summaries(&state, ra, generation).len(), 10);
}

#[test]
fn a_fetch_that_moved_only_unticked_refs_leaves_a_head_only_graph_as_it_was() {
    let f = test_fixtures::linear(10).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let query = CommitQuery {
        visible_refs: Some(vec!["HEAD".to_owned()]),
        ..CommitQuery::default()
    };
    build_with(&state, repo, &query);

    f.git(&["update-ref", "refs/remotes/origin/x", "HEAD~1"])
        .unwrap();
    f.git(&["tag", "v1", "HEAD~2"]).unwrap();
    let (_, same) = build_with(&state, repo, &query);
    assert_eq!(totals(&same), [10], "answered from the cache");

    f.git(&["commit", "--allow-empty", "-q", "-m", "more"])
        .unwrap();
    let (_, moved) = build_with(&state, repo, &query);
    assert_eq!(totals(&moved), [4, 8, 11, 11], "HEAD moved: walked again");
}

#[test]
fn the_graph_on_screen_stays_readable_while_another_is_built() {
    let a = test_fixtures::linear(5).unwrap();
    let b = test_fixtures::linear(3).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let rb = state.open_repository(b.path()).unwrap().repo;

    let (shown, _) = build(&state, ra);
    build(&state, rb);

    assert_eq!(summaries(&state, ra, shown).len(), 5);
}

#[test]
fn refs_changed_outside_while_away_are_in_the_graph_after_switching_back() {
    let a = test_fixtures::linear(4).unwrap();
    let b = test_fixtures::linear(2).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let rb = state.open_repository(b.path()).unwrap().repo;
    build(&state, ra);
    build(&state, rb);

    // Git from a terminal while B is on screen; nothing tells the state about it.
    a.commit_file(10, "outside.txt", "outside\n").unwrap();
    a.git(&["branch", "side", "HEAD~2"]).unwrap();
    let (generation, progress) = build(&state, ra);

    assert_eq!(progress.last().unwrap().total, 5);
    assert_eq!(summaries(&state, ra, generation)[0], "commit 10");
}

#[test]
fn a_ref_moved_back_outside_is_noticed_too() {
    let a = test_fixtures::linear(4).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    build(&state, ra);

    a.git(&["reset", "--hard", "HEAD~1"]).unwrap();
    let (generation, progress) = build(&state, ra);

    assert_eq!(progress.last().unwrap().total, 3);
    assert_eq!(summaries(&state, ra, generation)[0], "commit 2");
}

/// `fetch --unshallow` brings the history below the boundary and moves no ref.
#[test]
fn a_deepened_clone_is_walked_again() {
    let upstream = test_fixtures::linear(5).unwrap();
    let clone = tempfile::tempdir().unwrap();
    let url = format!(
        "file://{}",
        upstream.path().to_string_lossy().replace('\\', "/")
    );
    let target = clone.path().join("shallow");
    let git = |args: &[&str], at: &std::path::Path| {
        let status = test_fixtures::git_command_in(at)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "{args:?}");
    };
    git(
        &["clone", "-q", "--depth", "2", &url, "shallow"],
        clone.path(),
    );
    let state = AppState::new();
    let repo = state.open_repository(&target).unwrap().repo;
    let (_, before) = build(&state, repo);

    git(&["fetch", "-q", "--unshallow"], &target);
    let (_, after) = build(&state, repo);

    assert_eq!(before.last().unwrap().total, 2);
    assert_eq!(after.last().unwrap().total, 5);
}

/// Dropping a stash below the top leaves `refs/stash` where it was, but `stash@{1}` then
/// names the stash under the dropped one.
#[test]
fn a_ticked_stash_is_walked_again_after_a_drop_below_the_top() {
    let a = test_fixtures::linear(2).unwrap();
    for name in ["one", "two", "three"] {
        a.write_file("file0.txt", &format!("{name}\n")).unwrap();
        a.git(&["stash", "push", "--message", name]).unwrap();
    }
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let query = CommitQuery {
        visible_refs: Some(vec!["stash@{1}".to_owned()]),
        ..CommitQuery::default()
    };
    let (generation, _) = build_with(&state, ra, &query);
    assert!(summaries(&state, ra, generation).contains(&"On main: two".to_owned()));

    a.git(&["stash", "drop", "stash@{1}"]).unwrap();
    let (generation, _) = build_with(&state, ra, &query);

    let shown = summaries(&state, ra, generation);
    assert!(shown.contains(&"On main: one".to_owned()), "{shown:?}");
    assert!(!shown.contains(&"On main: two".to_owned()), "{shown:?}");
}

#[test]
fn another_query_is_walked_not_served() {
    let a = test_fixtures::linear(6).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    build(&state, ra);

    let query = CommitQuery {
        message: Some("commit 1".to_owned()),
        ..CommitQuery::default()
    };
    let (generation, _) = build_with(&state, ra, &query);

    assert_eq!(summaries(&state, ra, generation), ["commit 1"]);
}

#[test]
fn closing_a_repository_drops_its_graph() {
    let a = test_fixtures::linear(3).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let (generation, _) = build(&state, ra);

    state.close_repository(ra);

    assert!(state.graph_window(ra, generation, 0, 10).is_none());
}

/// Editing `.mailmap` renames the rows on screen; the layout is not walked again (R-302).
#[test]
fn a_new_mailmap_renames_the_cached_rows_without_a_walk() {
    let a = test_fixtures::linear(6).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let (first, _) = build(&state, ra);
    let before = state.graph_window(ra, first, 0, 1).unwrap().commits[0].clone();

    std::fs::write(
        a.path().join(".mailmap"),
        format!(
            "Someone Else <else@example.test> <{}>\n",
            before.author_email
        ),
    )
    .unwrap();
    let (generation, progress) = build(&state, ra);

    assert_eq!(totals(&progress), [6], "one message, no walk");
    assert_eq!(
        progress[0].kept, 0,
        "blocks fetched with the old names are not kept"
    );
    let after = &state.graph_window(ra, generation, 0, 1).unwrap().commits[0];
    assert_eq!(
        (after.author_name.as_str(), after.author_email.as_str()),
        ("Someone Else", "else@example.test")
    );
    assert_eq!(after.summary, before.summary);
}

/// A filter by author matches through the mailmap, so a new one walks again.
#[test]
fn a_new_mailmap_walks_an_author_filter_again() {
    let a = test_fixtures::linear(4).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let query = CommitQuery {
        author: Some("Someone Else".to_owned()),
        ..CommitQuery::default()
    };
    let (_, progress) = build_with(&state, ra, &query);
    assert_eq!(progress.last().unwrap().total, 0);
    let email = a
        .git(&["log", "-1", "--format=%ae"])
        .unwrap()
        .trim()
        .to_owned();

    std::fs::write(
        a.path().join(".mailmap"),
        format!("Someone Else <else@example.test> <{email}>\n"),
    )
    .unwrap();
    let (_, progress) = build_with(&state, ra, &query);

    assert_eq!(progress.last().unwrap().total, 4);
}

fn texts_reach(state: &AppState, repo: RepoId, rows: usize) -> bool {
    let until =
        std::time::Instant::now() + test_fixtures::scaled(std::time::Duration::from_secs(20));
    while std::time::Instant::now() < until {
        // Done reading means the trim after it ran too: a budget set next meets no late trim.
        if state.graph_texts_read(repo) >= rows && !state.graph_texts_filling(repo) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

/// A jump through the list finds the rows' text read already (R-303).
#[test]
fn every_row_text_is_read_ahead_once_the_walk_is_over() {
    let a = test_fixtures::linear(600).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;

    build(&state, ra);

    assert!(
        texts_reach(&state, ra, 600),
        "{}",
        state.graph_texts_read(ra)
    );
}

/// A rebuilt graph starts with the texts the last one read.
#[test]
fn a_rebuilt_graph_keeps_the_texts_read_for_the_last_one() {
    let a = test_fixtures::linear(300).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    build(&state, ra);
    assert!(texts_reach(&state, ra, 300));

    a.commit_file(400, "new.txt", "new\n").unwrap();
    build(&state, ra);

    assert!(state.graph_texts_read(ra) >= 300);
    assert!(texts_reach(&state, ra, 301));
}

/// Texts read ahead count toward the budget (R-303), though they come after the walk that
/// last trimmed the cache.
#[test]
fn texts_read_ahead_push_an_older_graph_out_of_a_full_cache() {
    let a = test_fixtures::linear(300).unwrap();
    let b = test_fixtures::linear(300).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let rb = state.open_repository(b.path()).unwrap().repo;
    let (shown_a, _) = build(&state, ra);
    assert!(texts_reach(&state, ra, 300));
    let whole = state.graph_footprint(ra);

    // Room for A and B's rows, not for B's texts as well.
    state.set_graph_cache_budget(2 * whole - 1);
    build(&state, rb);
    assert!(texts_reach(&state, rb, 300));

    assert!(
        state.graph_window(ra, shown_a, 0, 1).is_none(),
        "B's completed text read-ahead must evict A"
    );
}

/// A walk stopped after its first chunk still holds the graph it would have copied from.
#[test]
fn a_stopped_walk_counts_the_graph_it_replaces() {
    let a = test_fixtures::linear(300).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    build(&state, ra);
    assert!(texts_reach(&state, ra, 300));
    let whole = state.graph_footprint(ra);

    a.commit_file(400, "new.txt", "new\n").unwrap();
    state
        .build_graph(ra, &CommitQuery::default(), state.begin_graph(), 4, |_| {
            false
        })
        .unwrap();

    assert!(state.graph_footprint(ra) >= whole);
}

/// Switching back is answered from the cache, and a cache over its budget is trimmed then.
#[test]
fn a_graph_answered_from_the_cache_trims_the_cache_too() {
    let a = test_fixtures::linear(300).unwrap();
    let b = test_fixtures::linear(300).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let rb = state.open_repository(b.path()).unwrap().repo;
    let query = CommitQuery {
        visible_refs: Some(vec!["HEAD".to_owned()]),
        ..CommitQuery::default()
    };
    build_with(&state, ra, &query);
    assert!(texts_reach(&state, ra, 300));
    let (shown_b, _) = build_with(&state, rb, &query);
    assert!(texts_reach(&state, rb, 300));

    state.set_graph_cache_budget(state.graph_footprint(ra) + state.graph_footprint(rb) - 1);
    let (_, progress) = build_with(&state, ra, &query);

    assert_eq!(totals(&progress), [300], "from the cache");
    assert!(state.graph_window(rb, shown_b, 0, 1).is_none());
}

/// Clearing a search goes back to the graph shown before it, with every text read for it:
/// the filtered list does not push that graph out of the cache (R-300, R-303).
#[test]
fn clearing_a_filter_answers_from_the_graph_shown_before_it() {
    let a = test_fixtures::linear(300).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    build(&state, ra);
    assert!(texts_reach(&state, ra, 300));
    let query = CommitQuery {
        message: Some("commit 1".to_owned()),
        ..CommitQuery::default()
    };
    build_with(&state, ra, &query);

    let (generation, progress) = build(&state, ra);

    assert_eq!(totals(&progress), [300], "one message, from the cache");
    assert_eq!(state.graph_texts_read(ra), 300);
    assert_eq!(summaries(&state, ra, generation).len(), 100);
}

/// A commit made meanwhile walks the graph again, but the texts read before the search stay.
#[test]
fn clearing_a_filter_after_a_commit_keeps_the_texts_read() {
    let a = test_fixtures::linear(300).unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    build(&state, ra);
    assert!(texts_reach(&state, ra, 300));
    let query = CommitQuery {
        message: Some("commit 1".to_owned()),
        ..CommitQuery::default()
    };
    build_with(&state, ra, &query);
    a.commit_file(400, "new.txt", "new\n").unwrap();

    let (_, progress) = build(&state, ra);

    assert_eq!(progress.last().unwrap().total, 301);
    assert!(state.graph_texts_read(ra) >= 300);
}

/// A ticked stash shows its index and untracked commits as rows of their own.
#[test]
fn a_ticked_stash_shows_its_index_and_untracked_commits() {
    let a = test_fixtures::linear(2).unwrap();
    a.write_file("file0.txt", "changed\n").unwrap();
    a.write_file("new.txt", "untracked\n").unwrap();
    a.git(&["stash", "push", "--include-untracked", "--message", "wip"])
        .unwrap();
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    let query = CommitQuery {
        visible_refs: Some(vec!["HEAD".to_owned(), "stash@{0}".to_owned()]),
        ..CommitQuery::default()
    };

    let (generation, _) = build_with(&state, ra, &query);

    let window = state.graph_window(ra, generation, 0, 100).unwrap();
    let shown: Vec<&str> = window.commits.iter().map(|c| c.summary.as_str()).collect();
    assert_eq!(
        shown.len(),
        5,
        "the stash, its index and untracked commits, and the two commits: {shown:?}"
    );
    let stash = window
        .commits
        .iter()
        .find(|c| c.summary == "On main: wip")
        .unwrap();
    assert_eq!(stash.parents.len(), 3);
    assert_eq!(stash.parents[0], a.oid("HEAD").unwrap());
}

#[test]
fn a_settled_loose_ref_moved_outside_is_noticed() {
    let settle = std::time::Duration::from_millis(2_300);
    let a = test_fixtures::linear(4).unwrap();
    a.git(&["branch", "feature/deep/x", "HEAD~2"]).unwrap();
    std::thread::sleep(settle);
    let state = AppState::new();
    let ra = state.open_repository(a.path()).unwrap().repo;
    build(&state, ra);
    assert_eq!(totals(&build(&state, ra).1), [4], "unmoved: from the cache");

    a.git(&["update-ref", "refs/heads/feature/deep/x", "HEAD~3"])
        .unwrap();
    a.commit_file(10, "outside.txt", "outside\n").unwrap();
    std::thread::sleep(settle);
    let (generation, progress) = build(&state, ra);

    assert_eq!(progress.last().unwrap().total, 5);
    assert_eq!(summaries(&state, ra, generation)[0], "commit 10");
    a.git(&["update-ref", "refs/heads/feature/deep/x", "HEAD~1"])
        .unwrap();
    std::thread::sleep(settle);
    assert_ne!(totals(&build(&state, ra).1), [5], "moved: walked again");
}

#[test]
fn review_graph_refreshes_headerless_messages_after_encoding_changes() {
    let f = test_fixtures::linear(1).unwrap();
    let tree = f.oid("HEAD^{tree}").unwrap();
    let mut raw = format!("tree {tree}\nauthor A <a@example.org> 1000000000 +0000\ncommitter A <a@example.org> 1000000000 +0000\n\n").into_bytes();
    raw.extend_from_slice(b"price \x80\n");
    let file = f.git_dir().join("legacy-commit");
    std::fs::write(&file, raw).unwrap();
    let id = f
        .git(&["hash-object", "-t", "commit", "-w", file.to_str().unwrap()])
        .unwrap();
    f.git(&["update-ref", "HEAD", id.trim()]).unwrap();
    f.git(&["config", "i18n.commitEncoding", "Windows-1252"])
        .unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let (first, _) = build(&state, repo);
    assert_eq!(summaries(&state, repo, first), ["price €"]);
    f.git(&["config", "i18n.commitEncoding", "ISO-8859-1"])
        .unwrap();
    let (next, progress) = build(&state, repo);
    assert_eq!(progress[0].kept, 0);
    assert_eq!(summaries(&state, repo, next), ["price \u{80}"]);
}
