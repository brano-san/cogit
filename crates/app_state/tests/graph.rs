// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use app_state::{AppState, GraphProgress, RepoId};

/// What the product shows: `build_graph`, then one window over every row (R-193).
struct Laid {
    commits: Vec<git_engine::CommitRow>,
    rows: Vec<graph_engine::GraphRow>,
}

fn laid_out(
    state: &AppState,
    repo: RepoId,
    query: &git_engine::CommitQuery,
    chunk_size: usize,
) -> (Vec<Laid>, Vec<GraphProgress>) {
    let generation = state.begin_graph();
    let mut progress = Vec::new();
    state
        .build_graph(repo, query, generation, chunk_size, |p| {
            progress.push(p);
            true
        })
        .unwrap();
    let window = state.graph_window(repo, generation, 0, u32::MAX).unwrap();
    let laid = Laid {
        commits: window.commits,
        rows: window.rows,
    };
    (vec![laid], progress)
}

fn stream(state: &AppState, repo: RepoId, chunk_size: usize) -> Vec<Laid> {
    laid_out(state, repo, &git_engine::CommitQuery::default(), chunk_size).0
}

/// Opens `f`, reads its status and draws its graph, as opening it in the window does.
fn opens_reads_and_draws(
    f: &test_fixtures::Fixture,
    state_is: &git_engine::RepoState,
    conflicted: u32,
    locked: bool,
) {
    let head = f.oid("HEAD").unwrap();
    let state = AppState::new();
    let opened = state.open_repository(f.path()).unwrap();
    assert_eq!(&opened.state, state_is);
    assert_eq!(opened.index_lock.is_some(), locked);
    assert_eq!(
        state.repo_status(opened.repo).unwrap().conflicted,
        conflicted
    );
    let chunks = stream(&state, opened.repo, 100);
    assert!(
        chunks
            .iter()
            .any(|c| c.commits.iter().any(|row| row.oid == head)),
        "HEAD is in the graph"
    );
    assert!(chunks.iter().any(|c| !c.rows.is_empty()));
}

#[test]
fn a_detached_head_opens_reads_and_draws() {
    let f = test_fixtures::detached_head().unwrap();
    let oid = f.oid("HEAD").unwrap();
    opens_reads_and_draws(&f, &git_engine::RepoState::DetachedHead { oid }, 0, false);
}

#[test]
fn a_merge_in_progress_opens_reads_and_draws() {
    let f = test_fixtures::conflicted().unwrap();
    opens_reads_and_draws(&f, &git_engine::RepoState::Merging, 1, false);
}

#[test]
fn a_rebase_in_progress_opens_reads_and_draws() {
    let f = test_fixtures::conflicted().unwrap();
    f.git(&["merge", "--abort"]).unwrap();
    assert!(
        f.git(&["rebase", "dev"]).is_err(),
        "the rebase stops on its conflict"
    );
    opens_reads_and_draws(&f, &git_engine::RepoState::Rebasing, 1, false);
}

#[test]
fn a_locked_index_opens_reads_and_draws() {
    let f = test_fixtures::linear(3).unwrap();
    std::fs::write(f.git_dir().join("index.lock"), "held").unwrap();
    opens_reads_and_draws(&f, &git_engine::RepoState::Clean, 0, true);
}

#[test]
fn every_commit_arrives_with_a_lane() {
    let f = test_fixtures::linear(5).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let chunks = stream(&state, repo, 100);
    let commits: usize = chunks.iter().map(|c| c.commits.len()).sum();
    let rows: usize = chunks.iter().map(|c| c.rows.len()).sum();
    assert_eq!(commits, 5);
    assert_eq!(rows, commits, "each commit needs exactly one placement");
}

#[test]
fn the_stream_ends_with_a_chunk_marked_last() {
    let f = test_fixtures::linear(3).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let (_, progress) = laid_out(&state, repo, &git_engine::CommitQuery::default(), 1);
    assert!(
        progress.last().unwrap().is_last,
        "the UI needs to know when to stop waiting"
    );
    assert_eq!(progress.iter().filter(|p| p.is_last).count(), 1);
}

#[test]
fn an_empty_repository_still_reports_completion() {
    let f = test_fixtures::empty().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let (laid, progress) = laid_out(&state, repo, &git_engine::CommitQuery::default(), 100);
    assert_eq!(progress.len(), 1);
    assert!(progress[0].is_last);
    assert!(laid[0].commits.is_empty());
}

#[test]
fn rows_keep_counting_across_chunk_boundaries() {
    let f = test_fixtures::linear(7).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let rows: Vec<u32> = stream(&state, repo, 3)
        .iter()
        .flat_map(|c| c.rows.iter().map(|l| l.row))
        .collect();
    assert_eq!(rows, (0..7).collect::<Vec<u32>>());
}

#[test]
fn a_diamond_is_two_columns_wide_while_it_is_open() {
    let f = test_fixtures::diamond().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let widest = stream(&state, repo, 100)
        .iter()
        .flat_map(|c| c.rows.iter().map(|row| row.width))
        .max()
        .unwrap();
    assert_eq!(widest, 2);
}

/// The main line follows HEAD's first parents; with HEAD unticked it follows nothing, and
/// column 0 is the top commit's either way (doc/12-risks.md, R-161, R-783).
#[test]
fn the_main_column_follows_head_when_head_is_ticked_and_nothing_when_it_is_not() {
    let f = test_fixtures::linear(3).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let with_head = git_engine::CommitQuery {
        visible_refs: Some(vec!["HEAD".to_owned()]),
        ..git_engine::CommitQuery::default()
    };
    let rows: Vec<_> = search(&state, repo, &with_head)
        .into_iter()
        .flat_map(|c| c.rows)
        .collect();
    assert!(rows.iter().all(|row| row.primary && row.lane == 0));

    let without = git_engine::CommitQuery {
        visible_refs: Some(vec![
            "refs/heads/other".to_owned(),
            "refs/heads/main".to_owned(),
        ]),
        ..git_engine::CommitQuery::default()
    };
    let rows: Vec<_> = search(&state, repo, &without)
        .into_iter()
        .flat_map(|c| c.rows)
        .collect();
    assert!(
        rows.iter().all(|row| row.lane == 0),
        "main is ticked, so main takes column 0"
    );
}

#[test]
fn refusing_a_chunk_stops_the_stream() {
    // Two more than the chunk, so the first chunk cannot also be the last one.
    let f = test_fixtures::linear(12).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let generation = state.begin_graph();
    let mut seen = 0;
    let mut saw_last = false;
    state
        .build_graph(
            repo,
            &git_engine::CommitQuery::default(),
            generation,
            10,
            |progress| {
                seen = progress.total;
                saw_last |= progress.is_last;
                false
            },
        )
        .unwrap();

    assert_eq!(seen, 10);
    assert!(!saw_last, "a cancelled stream must not claim it finished");
    let window = state.graph_window(repo, generation, 0, 100).unwrap();
    assert!(!window.complete);
}

#[test]
fn an_unknown_repository_is_reported_as_missing() {
    let state = AppState::new();
    let generation = state.begin_graph();
    let result = state.build_graph(
        RepoId(999),
        &git_engine::CommitQuery::default(),
        generation,
        10,
        |_| true,
    );
    assert!(result.is_err());
}

fn search(state: &AppState, repo: RepoId, query: &git_engine::CommitQuery) -> Vec<Laid> {
    laid_out(state, repo, query, 100).0
}

#[test]
fn a_filter_narrows_the_stream() {
    let f = test_fixtures::linear(5).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let query = git_engine::CommitQuery {
        message: Some("commit 3".to_owned()),
        ..git_engine::CommitQuery::default()
    };
    let commits: Vec<String> = search(&state, repo, &query)
        .iter()
        .flat_map(|c| c.commits.iter().map(|r| r.summary.clone()))
        .collect();

    assert_eq!(commits, ["commit 3"]);
}

/// A filtered list draws a line only between a commit and a parent it also shows; a line
/// to a parent it does not show ends in an arrow, and never claims a lineage (R-161).
#[test]
fn a_filtered_result_links_what_it_shows_and_ends_the_rest_in_an_arrow() {
    let f = test_fixtures::linear(5).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let all: Vec<_> = stream(&state, repo, 100)
        .into_iter()
        .flat_map(|c| c.commits)
        .collect();

    let query = git_engine::CommitQuery {
        since: Some(all[2].timestamp),
        ..git_engine::CommitQuery::default()
    };
    let rows: Vec<_> = search(&state, repo, &query)
        .into_iter()
        .flat_map(|c| c.rows)
        .collect();

    assert_eq!(rows.len(), 3);
    let arrows = |row: &graph_engine::GraphRow| row.segments.iter().filter(|seg| seg.arrow).count();
    assert_eq!(arrows(&rows[0]), 0, "its parent is in the list");
    assert_eq!(arrows(&rows[1]), 0);
    assert_eq!(
        arrows(&rows[2]),
        1,
        "the oldest match's parent is filtered out"
    );
    assert!(rows.iter().all(|row| row.width == 1), "{rows:?}");
}

/// A shallow clone has no parents for its boundary commits. Their lines end in an arrow,
/// as a filtered list's do, rather than wait for a commit the walk never brings: column 0
/// ran on past HEAD's last commit to the bottom of the list.
#[test]
fn a_shallow_boundary_ends_its_lines_in_arrows() {
    let upstream = test_fixtures::linear(6).unwrap();
    upstream
        .git(&["switch", "-q", "-c", "side", "HEAD~3"])
        .unwrap();
    upstream.commit_file(10, "side.txt", "side\n").unwrap();
    upstream.git(&["switch", "-q", "main"]).unwrap();
    let clone = tempfile::tempdir().unwrap();
    let url = format!(
        "file://{}",
        upstream.path().to_string_lossy().replace('\\', "/")
    );
    let target = clone.path().join("shallow");
    let status = test_fixtures::git_command_in(clone.path())
        .args(["clone", "-q", "--depth", "2", "--no-single-branch", &url])
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success());
    let state = AppState::new();
    let repo = state.open_repository(&target).unwrap().repo;

    let chunks = stream(&state, repo, 100);
    let commits: Vec<_> = chunks.iter().flat_map(|c| c.commits.iter()).collect();
    let rows: Vec<_> = chunks.iter().flat_map(|c| c.rows.iter()).collect();
    let row_of = |summary: &str| {
        let at = commits.iter().position(|c| c.summary == summary).unwrap();
        rows[at]
    };

    for boundary in ["commit 4", "commit 2"] {
        let row = row_of(boundary);
        assert!(row.segments.iter().any(|s| s.arrow), "{boundary}: {row:?}");
    }
    let last_main = row_of("commit 4").row;
    for row in rows.iter().filter(|row| row.row > last_main) {
        assert!(
            row.segments.iter().all(|s| !s.primary || s.arrow),
            "{row:?}"
        );
    }
}

/// A shallow boundary belongs to the child: another commit with the same parent still has
/// it, so a pull request fetched `--depth 1` must not cut main's own history (R-161).
#[test]
fn a_parent_of_a_shallow_commit_stays_linked_to_its_other_children() {
    let upstream = test_fixtures::linear(6).unwrap();
    upstream
        .git(&["switch", "-q", "-c", "pr", "HEAD~1"])
        .unwrap();
    upstream.commit_file(10, "pr.txt", "pr\n").unwrap();
    upstream.git(&["switch", "-q", "main"]).unwrap();
    let clone = tempfile::tempdir().unwrap();
    let url = format!(
        "file://{}",
        upstream.path().to_string_lossy().replace('\\', "/")
    );
    let target = clone.path().join("full");
    let status = test_fixtures::git_command_in(clone.path())
        .args(["clone", "-q", "--single-branch", "--branch", "main", &url])
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success());
    let status = test_fixtures::git_command_in(&target)
        .args(["fetch", "-q", "--depth", "1", "origin", "pr:refs/heads/pr"])
        .status()
        .unwrap();
    assert!(status.success());
    let state = AppState::new();
    let repo = state.open_repository(&target).unwrap().repo;

    let chunks = stream(&state, repo, 100);
    let commits: Vec<_> = chunks.iter().flat_map(|c| c.commits.iter()).collect();
    let rows: Vec<_> = chunks.iter().flat_map(|c| c.rows.iter()).collect();
    let row_of = |summary: &str| {
        let at = commits
            .iter()
            .position(|c| c.summary == summary)
            .unwrap_or_else(|| panic!("{summary} in {commits:?}"));
        rows[at]
    };

    let head = row_of("commit 5");
    assert!(head.segments.iter().all(|s| !s.arrow), "{head:?}");
    assert_eq!(row_of("commit 4").lane, 0);
    let pr = row_of("commit 10");
    assert!(pr.segments.iter().any(|s| s.arrow), "{pr:?}");
}

#[test]
fn rows_keep_counting_across_chunks_when_filtered() {
    let f = test_fixtures::linear(5).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let query = git_engine::CommitQuery {
        author: Some("fixture".to_owned()),
        ..git_engine::CommitQuery::default()
    };
    let (laid, progress) = laid_out(&state, repo, &query, 2);
    let rows: Vec<u32> = laid[0].rows.iter().map(|l| l.row).collect();

    assert!(progress.len() > 1, "more than one chunk: {progress:?}");
    assert_eq!(rows, [0, 1, 2, 3, 4]);
}

#[test]
fn an_empty_query_still_draws_the_graph() {
    let f = test_fixtures::diamond().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let chunks = search(&state, repo, &git_engine::CommitQuery::default());

    assert!(
        chunks
            .iter()
            .any(|c| c.rows.iter().any(|row| row.width > 1))
    );
}

fn visible(names: &[&str]) -> git_engine::CommitQuery {
    git_engine::CommitQuery {
        visible_refs: Some(names.iter().map(|name| (*name).to_owned()).collect()),
        ..git_engine::CommitQuery::default()
    }
}

#[test]
fn narrowing_the_visible_refs_keeps_the_graph_a_graph() {
    let f = test_fixtures::diamond().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let chunks = search(
        &state,
        repo,
        &visible(&["refs/heads/main", "refs/heads/dev"]),
    );

    assert!(
        chunks.iter().any(|c| c.rows.iter().any(|row| row.lane > 0)),
        "unticking a ref drops whole tips; the second lane of the diamond survives"
    );
}

#[test]
fn one_visible_ref_walks_only_its_own_history() {
    let f = test_fixtures::diamond().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let summaries: Vec<String> = search(&state, repo, &visible(&["refs/heads/dev"]))
        .iter()
        .flat_map(|c| c.commits.iter().map(|r| r.summary.clone()))
        .collect();

    assert_eq!(summaries, ["commit 1", "commit 0"]);
}

#[test]
fn unticking_everything_shows_nothing() {
    let f = test_fixtures::diamond().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let chunks = search(&state, repo, &visible(&[]));

    assert_eq!(chunks.iter().map(|c| c.commits.len()).sum::<usize>(), 0);
}

/// R-51 kept a filtered list flat; now it links whatever it shows (R-161), so a search
/// that every commit matches is simply the graph.
#[test]
fn a_search_every_commit_matches_draws_the_whole_graph() {
    let f = test_fixtures::diamond().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    let query = git_engine::CommitQuery {
        message: Some("commit".to_owned()),
        ..visible(&["refs/heads/main", "refs/heads/dev"])
    };
    let chunks = search(&state, repo, &query);

    assert!(
        chunks
            .iter()
            .any(|c| c.rows.iter().any(|row| row.width > 1))
    );
    assert!(
        chunks
            .iter()
            .flat_map(|c| &c.rows)
            .all(|row| row.segments.iter().all(|seg| !seg.arrow))
    );
}

// --- ticking refs: the walk that lost its reason to run stops (doc/12-risks.md, R-157) --

#[test]
fn a_newer_graph_request_retires_the_one_before() {
    let state = AppState::new();
    let first = state.begin_graph();
    let second = state.begin_graph();
    assert!(!state.is_current_graph(first));
    assert!(state.is_current_graph(second));
}

#[test]
fn a_tag_on_a_tree_is_reported_and_the_graph_is_drawn_without_it() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["tag", "-a", "v-tree", "-m", "a tree", "HEAD^{tree}"])
        .unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let query = git_engine::CommitQuery {
        visible_refs: Some(vec!["HEAD".to_owned(), "refs/tags/v-tree".to_owned()]),
        ..git_engine::CommitQuery::default()
    };

    let generation = state.begin_graph();
    let skipped = state
        .build_graph(repo, &query, generation, 50, |_| true)
        .unwrap();
    let commits = state
        .graph_window(repo, generation, 0, 100)
        .unwrap()
        .commits
        .len();

    assert_eq!(commits, 2);
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].name, "refs/tags/v-tree");
}

/// The walk itself follows first parents (R-301); the merge draws its first line only (#26).
#[test]
fn first_parents_only_leave_the_merged_side_out_and_draw_one_line() {
    let f = test_fixtures::diamond().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let query = git_engine::CommitQuery {
        view: git_engine::GraphView {
            first_parent: true,
            ..git_engine::GraphView::default()
        },
        ..visible(&["refs/heads/main", "HEAD"])
    };

    let chunks = search(&state, repo, &query);
    let summaries: Vec<&str> = chunks
        .iter()
        .flat_map(|c| c.commits.iter().map(|r| r.summary.as_str()))
        .collect();
    let rows: Vec<_> = chunks.iter().flat_map(|c| &c.rows).collect();

    assert_eq!(summaries, ["merge dev into main", "commit 2", "commit 0"]);
    assert!(rows.iter().all(|row| row.lane == 0 && row.width == 1));
    assert!(rows.iter().all(|row| row.segments.iter().all(|s| !s.arrow)));
    assert_eq!(chunks[0].commits[0].parents, [f.oid("main~1").unwrap()]);
}

/// Cutting long links holds the last rows back until the walk ends (R-330); they come
/// with the closing chunk, and every commit still gets its row, in order.
#[test]
fn rows_held_back_for_long_links_arrive_with_the_last_chunk() {
    let f = test_fixtures::linear(12).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let query = git_engine::CommitQuery {
        long_link_rows: Some(4),
        ..git_engine::CommitQuery::default()
    };

    let (laid, progress) = laid_out(&state, repo, &query, 5);

    let totals: Vec<u32> = progress.iter().map(|p| p.total).collect();
    assert!(progress.last().unwrap().is_last);
    assert_eq!(totals.last(), Some(&12));
    assert!(
        totals[totals.len() - 2] <= 12 - 4,
        "the lookahead is emptied at the end: {totals:?}"
    );
    let rows: Vec<u32> = laid[0].rows.iter().map(|row| row.row).collect();
    assert_eq!(rows, (0..12).collect::<Vec<_>>());
    assert!(!query.filters_rows(), "a layout option is not a filter");
}

/// A merge stopped on conflicts is drawn as if it were done: the Working Tree row is a
/// commit of HEAD and MERGE_HEAD, so the merged branch shows though only HEAD is ticked.
#[test]
fn a_merge_in_progress_draws_the_merged_branch_into_the_working_tree() {
    let f = test_fixtures::conflicted().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let generation = state.begin_graph();
    state
        .build_graph(repo, &visible(&["HEAD"]), generation, 100, |_| true)
        .unwrap();
    let window = state.graph_window(repo, generation, 0, u32::MAX).unwrap();

    let summaries: Vec<&str> = window.commits.iter().map(|c| c.summary.as_str()).collect();
    assert_eq!(summaries, ["commit 2", "commit 1", "commit 0"]);
    let rows: Vec<u32> = window.rows.iter().map(|row| row.row).collect();
    assert_eq!(
        rows,
        [0, 1, 2],
        "the Working Tree row is not one of the commit rows"
    );

    let tree = state
        .graph_working_tree(repo, generation)
        .expect("a Working Tree row");
    assert_eq!(tree.kind, graph_engine::NodeKind::WorkingTree);
    assert_eq!(tree.lane, 0);
    let mut edges: Vec<u16> = tree
        .segments
        .iter()
        .filter(|segment| segment.span == graph_engine::Span::Bottom)
        .map(|segment| segment.to)
        .collect();
    edges.sort_unstable();
    assert_eq!(edges, [0, 1], "one line to HEAD, one to the merged commit");
    assert_eq!(window.rows[0].lane, 0);
    assert_eq!(window.rows[1].lane, 1);
    assert!(
        window.rows[0]
            .segments
            .iter()
            .any(|segment| segment.from == 1 && segment.span != graph_engine::Span::Bottom),
        "the line to the merged commit passes HEAD's row"
    );
}

#[test]
fn without_a_merge_there_is_no_working_tree_row() {
    let f = test_fixtures::diamond().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let generation = state.begin_graph();
    state
        .build_graph(repo, &visible(&["HEAD"]), generation, 100, |_| true)
        .unwrap();
    assert!(state.graph_working_tree(repo, generation).is_none());
}

#[test]
fn smart_order_places_the_screenshot_history_together_in_both_walks() {
    let f = test_fixtures::linear(1).unwrap();
    let root = f.oid("HEAD").unwrap();
    let tree = f.oid("HEAD^{tree}").unwrap();
    let commit = |name: &str, time, parents: &[&str]| {
        let mut args = vec!["commit-tree", &tree, "-m", name];
        for parent in parents {
            args.extend(["-p", parent]);
        }
        f.git_at(time, &args).unwrap().trim().to_owned()
    };
    let side_16254 = commit("16254", 14 * 60 + 3, &[&root]);
    let l = commit("L", 14 * 60 + 3, &[&root, &side_16254]);
    let i = commit("I", 19 * 60 + 1, &[&l]);
    let g = commit("G", 19 * 60 + 1, &[&l, &i]);
    let k = commit("K", 15 * 60 + 27, &[&l]);
    let j = commit("J", 1440 + 12 * 60 + 19, &[&k]);
    let e = commit("E", 1440 + 12 * 60 + 21, &[&j, &g]);
    let f_side = commit("F", 1440 + 12 * 60 + 43, &[&g]);
    let c = commit("C", 1440 + 12 * 60 + 43, &[&g, &f_side]);
    let b = commit("B", 1440 + 12 * 60 + 45, &[&c]);
    let a = commit("A", 1440 + 15 * 60 + 51, &[&e]);
    for (reference, oid) in [
        ("refs/heads/main", &g),
        ("refs/remotes/origin/master", &b),
        ("refs/remotes/origin/feature", &a),
        ("refs/heads/feature", &e),
    ] {
        f.git(&["update-ref", reference, oid]).unwrap();
    }
    let query: git_engine::CommitQuery =
        serde_json::from_value(serde_json::json!({"view": {"smartOrder": true}})).unwrap();
    for indexed in [false, true] {
        if indexed {
            f.git(&["commit-graph", "write", "--reachable"]).unwrap();
        }
        let state = AppState::new();
        let repo = state.open_repository(f.path()).unwrap().repo;
        let generation = state.begin_graph();
        state
            .build_graph(repo, &query, generation, 2, |_| true)
            .unwrap();
        let wire = state.graph_window_wire(repo, generation, 0, 11);
        let window = state.graph_window(repo, generation, 0, 11).unwrap();
        assert_eq!(
            wire,
            diff_engine::base64(&app_state::graph_wire::encode(&window))
        );
        let commits = &window.commits;
        let mut rows: Vec<_> = commits
            .iter()
            .map(|commit| commit.summary.as_str())
            .collect();
        let head = commits.iter().position(|commit| commit.oid == g).unwrap();
        rows.insert(head, "WT");
        assert_eq!(
            rows,
            [
                "A", "B", "C", "F", "E", "WT", "G", "I", "J", "K", "L", "16254"
            ]
        );
    }
}

#[test]
fn smart_order_places_the_working_tree_above_a_merge_of_a_descendant() {
    let f = test_fixtures::linear(1).unwrap();
    let head = f.oid("HEAD").unwrap();
    f.git(&["switch", "-q", "-c", "side"]).unwrap();
    let side = f.commit_file(10, "side.txt", "side\n").unwrap();
    f.git(&["switch", "-q", "main"]).unwrap();
    f.git(&["merge", "--no-ff", "--no-commit", "side"]).unwrap();

    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let mut query = visible(&["HEAD"]);
    query.view.smart_order = true;
    let generation = state.begin_graph();
    state
        .build_graph(repo, &query, generation, 1, |_| true)
        .unwrap();
    let window = state.graph_window(repo, generation, 0, 2).unwrap();
    assert_eq!(
        window.commits.iter().map(|c| &c.oid).collect::<Vec<_>>(),
        [&side, &head]
    );
    let tree = state.graph_working_tree(repo, generation).unwrap();
    assert_eq!(tree.row, 0);
    assert_eq!(
        tree.segments
            .iter()
            .filter(|s| s.span == graph_engine::Span::Bottom)
            .count(),
        2
    );
}

#[test]
fn the_working_tree_row_of_a_merge_comes_out_when_rows_are_held_back_too() {
    let f = test_fixtures::conflicted().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let generation = state.begin_graph();
    let query = git_engine::CommitQuery {
        long_link_rows: Some(40),
        ..visible(&["HEAD"])
    };
    state
        .build_graph(repo, &query, generation, 1, |_| true)
        .unwrap();
    let window = state.graph_window(repo, generation, 0, u32::MAX).unwrap();

    let rows: Vec<(u32, u16)> = window.rows.iter().map(|row| (row.row, row.lane)).collect();
    assert_eq!(rows, [(0, 0), (1, 1), (2, 0)]);
    assert!(state.graph_working_tree(repo, generation).is_some());
}

#[test]
fn a_merge_of_a_newer_branch_keeps_its_commit_below_the_working_tree() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["switch", "-q", "-c", "other"]).unwrap();
    f.commit_file(30, "x.txt", "other\n").unwrap();
    let merged = f.oid("HEAD").unwrap();
    f.git(&["switch", "-q", "main"]).unwrap();
    let head = f.commit_file(10, "x.txt", "main\n").unwrap();
    f.git(&["switch", "-q", "-c", "feature"]).unwrap();
    f.commit_file(20, "y.txt", "feature\n").unwrap();
    f.git(&["switch", "-q", "main"]).unwrap();
    assert!(f.git(&["merge", "other"]).is_err());
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;

    for (date_order, smart_order) in [(false, false), (true, false), (false, true)] {
        let mut query = visible(&["HEAD", "refs/heads/feature", "refs/heads/other"]);
        query.view.date_order = date_order;
        query.view.smart_order = smart_order;
        let generation = state.begin_graph();
        state
            .build_graph(repo, &query, generation, 100, |_| true)
            .unwrap();
        let window = state.graph_window(repo, generation, 0, u32::MAX).unwrap();
        let at = |oid: &str| window.commits.iter().position(|c| c.oid == oid).unwrap();

        assert!(
            at(&head) < at(&merged),
            "date {date_order}, smart {smart_order}"
        );
    }
}

#[test]
fn a_cut_line_from_the_working_tree_points_at_head() {
    let f = test_fixtures::conflicted().unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let head = f.oid("HEAD").unwrap();
    let generation = state.begin_graph();
    let query = git_engine::CommitQuery {
        long_link_rows: Some(1),
        ..visible(&["HEAD"])
    };
    state
        .build_graph(repo, &query, generation, 100, |_| true)
        .unwrap();
    let window = state.graph_window(repo, generation, 0, u32::MAX).unwrap();

    let links: Vec<&str> = window
        .rows
        .iter()
        .flat_map(|row| &row.links)
        .map(|link| link.oid.as_str())
        .collect();
    assert!(!links.contains(&"working-tree"), "{links:?}");
    assert!(links.contains(&head.as_str()), "{links:?}");
}

#[test]
fn group_rows_preserve_missing_and_duplicate_positions() {
    let fixture = test_fixtures::linear(4).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(fixture.path()).unwrap().repo;
    let generation = state.begin_graph();
    state
        .build_graph(
            repo,
            &git_engine::CommitQuery::default(),
            generation,
            100,
            |_| true,
        )
        .unwrap();
    let head = fixture.oid("HEAD").unwrap();
    let ids = vec![
        fixture.oid("HEAD~2").unwrap(),
        head.clone(),
        "absent".into(),
        head,
    ];
    assert_eq!(
        state.graph_rows(repo, generation, &ids).unwrap(),
        Some(vec![Some(2), Some(0), None, Some(0)])
    );
    assert_eq!(
        state.graph_rows(repo, generation + 1, &ids).unwrap(),
        Some(vec![None; 4])
    );
}

#[test]
fn message_batches_preserve_clipboard_text() {
    let fixture = test_fixtures::linear(2).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(fixture.path()).unwrap().repo;
    let ids = vec![fixture.oid("HEAD").unwrap(), fixture.oid("HEAD~1").unwrap()];
    let expected: Vec<_> = ids
        .iter()
        .map(|id| {
            let detail = state.commit_details(repo, id).unwrap();
            if detail.body.is_empty() {
                detail.summary
            } else {
                format!("{}\n\n{}", detail.summary, detail.body)
            }
        })
        .collect();
    assert_eq!(state.commit_messages(repo, &ids).unwrap(), Some(expected));
    assert!(state.commit_messages(repo, &["missing".into()]).is_err());
}

#[test]
fn oversized_first_message_is_an_empty_projection() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("message", &"x".repeat(1024 * 1024 + 1))
        .unwrap();
    f.git(&["commit", "--allow-empty", "-F", "message"])
        .unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let ids = [f.oid("HEAD").unwrap(), f.oid("HEAD~1").unwrap()];
    assert_eq!(state.commit_messages(repo, &ids).unwrap(), Some(vec![]));
    assert_eq!(
        state
            .commit_messages(repo, &ids[1..])
            .unwrap()
            .unwrap()
            .len(),
        1
    );
}
