// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use app_state::{AppState, GraphWindow, graph_wire};
use git_engine::{CommitQuery, CommitRow};
use graph_engine::{GraphRow, LongLink, NodeKind, Segment, Span};

/// The same bytes are decoded by `frontend/src/lib/graph-wire.test.ts`.
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../frontend/src/lib/graph-wire.golden.bin"
);

fn commit(oid: char, summary: &str, name: &str, timestamp: i64, zone: i32) -> CommitRow {
    CommitRow {
        oid: oid.to_string().repeat(40),
        parents: vec!["f".repeat(40)],
        summary: summary.to_owned(),
        author_name: name.to_owned(),
        author_email: format!("{}@example.com", name.to_lowercase()),
        committer_identity: None,
        timestamp,
        tz_offset_minutes: zone,
    }
}

fn segment(from: u16, to: u16, span: Span, primary: bool, arrow: bool) -> Segment {
    Segment {
        from,
        to,
        span,
        primary,
        color: from.try_into().unwrap(),
        arrow,
    }
}

fn sample() -> GraphWindow {
    let mut other = commit('b', "Übersicht — 修正", "Bo", 1_600_000_000, -300);
    other.committer_identity = Some("Élodie <elodie@example.com>".to_owned());
    GraphWindow {
        start: 40,
        total: 1000,
        complete: false,
        commits: vec![
            commit('a', "Merge branch 'feature'", "Ann", 1_700_000_000, 180),
            other,
        ],
        rows: vec![
            GraphRow {
                row: 40,
                lane: 0,
                color: 0,
                kind: NodeKind::Merge,
                primary: true,
                width: 2,
                segments: graph_engine::Segments::from_vec(vec![
                    segment(0, 0, Span::Bottom, true, false),
                    segment(0, 1, Span::Bottom, false, false),
                ]),
                links: Vec::new(),
            },
            GraphRow {
                row: 41,
                lane: 1,
                color: 3,
                kind: NodeKind::Root,
                primary: false,
                width: 2,
                segments: graph_engine::Segments::from_vec(vec![segment(
                    1,
                    1,
                    Span::Top,
                    false,
                    true,
                )]),
                links: vec![LongLink {
                    segment: 0,
                    oid: "c".repeat(40),
                }],
            },
        ],
    }
}

#[test]
fn a_canceled_stream_can_reissue_both_cached_and_larger_wire_windows() {
    let fixture = test_fixtures::linear(601).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(fixture.path()).unwrap().repo;
    let mut heard = Vec::new();
    state
        .stream_commits(repo, &CommitQuery::default(), state.begin_graph(), |p| {
            heard.push(p.is_last);
            false
        })
        .unwrap();
    assert_eq!(heard, [false]);

    let generation = state.begin_graph();
    let mut last = None;
    state
        .stream_commits(repo, &CommitQuery::default(), generation, |p| {
            last = Some((p.total, p.is_last, p.working_tree.is_some()));
            true
        })
        .unwrap();
    assert_eq!(last, Some((601, true, true)));
    for (from, count) in [
        (0, 0),
        (0, 200),
        (0, 201),
        (0, u32::MAX),
        (u32::MAX, u32::MAX),
        (600, 199),
    ] {
        let wire = state.graph_window_wire(repo, generation, from, count);
        let window = state.graph_window(repo, generation, from, count).unwrap();
        assert_eq!(wire, diff_engine::base64(&graph_wire::encode(&window)));
    }
}

#[test]
fn the_frontend_decodes_the_same_bytes() {
    let bytes = graph_wire::encode(&sample());
    if std::env::var_os("COGIT_BLESS").is_some() {
        std::fs::write(GOLDEN, &bytes).unwrap();
    }
    assert_eq!(
        bytes,
        std::fs::read(GOLDEN).unwrap(),
        "the format changed: bless with COGIT_BLESS=1 and update graph-wire.test.ts"
    );
}

#[test]
fn the_buffer_is_as_long_as_its_columns() {
    let window = sample();
    let bytes = graph_wire::encode(&window);

    let rows = 2;
    let segments = 3;
    let text: usize = window
        .commits
        .iter()
        .map(|c| {
            c.summary.len()
                + c.author_name.len()
                + c.author_email.len()
                + c.committer_identity.as_deref().map_or(0, str::len)
        })
        .sum();
    let links = 1;
    let columns = rows * (8 + 4 + 4 + 4 + 2 + 2 + 1 + 1 + 40) + 4 + 4 + (rows * 4 + 1) * 4;
    assert_eq!(
        bytes.len(),
        32 + columns + segments * (2 + 2 + 1 + 1) + links * (2 + 40) + text
    );
}

#[test]
fn author_only_windows_keep_the_v2_size() {
    let mut window = sample();
    let mixed = graph_wire::encode(&window);
    let committer = window.commits[1].committer_identity.take().unwrap();
    let author_only = graph_wire::encode(&window);

    assert_eq!(author_only.len(), 337);
    assert_eq!(
        mixed.len() - author_only.len(),
        4 * window.rows.len() + committer.len()
    );
}

#[test]
fn the_wire_window_is_the_encoded_window_in_base64() {
    let f = test_fixtures::linear(6).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let build = |state: &AppState| {
        let generation = state.begin_graph();
        state
            .build_graph(repo, &CommitQuery::default(), generation, 100, |_| true)
            .unwrap();
        generation
    };
    let old = build(&state);
    let newest = build(&state);

    let window = state.graph_window(repo, newest, 1, 4).unwrap();
    assert_eq!(
        state.graph_window_wire(repo, newest, 1, 4),
        diff_engine::base64(&graph_wire::encode(&window))
    );
    assert!(state.graph_window(repo, old, 0, 4).is_none());
    assert_eq!(state.graph_window_wire(repo, old, 0, 4), "");
}

/// The wire is written straight from the cache: the same bytes whether the texts were read
/// for it or carried by the rows of a filtered list.
#[test]
fn the_wire_window_reads_texts_and_carried_rows_as_the_window_does() {
    let f = test_fixtures::linear(6).unwrap();
    f.git_at(
        9,
        &[
            "commit",
            "--allow-empty",
            "--author",
            "Jane Doe <jane@example.com>",
            "-m",
            "Different committer",
        ],
    )
    .unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    for query in [
        CommitQuery::default(),
        CommitQuery {
            oid_prefix: Some(String::new()),
            ..CommitQuery::default()
        },
    ] {
        assert_eq!(query.oid_prefix.is_some(), query.filters_rows());
        let generation = state.begin_graph();
        state
            .build_graph(repo, &query, generation, 100, |_| true)
            .unwrap();
        // Texts unread: the wire reads them.
        let wire = state.graph_window_wire(repo, generation, 0, 7);
        let window = state.graph_window(repo, generation, 0, 7).unwrap();
        assert_eq!(window.commits.len(), 7);
        assert!(window.commits.iter().all(|c| !c.summary.is_empty()));
        assert_eq!(
            window.commits[0].committer_identity.as_deref(),
            Some("Cogit Fixture <fixture@cogit.test>")
        );
        assert!(
            window.commits[1..]
                .iter()
                .all(|c| c.committer_identity.is_none())
        );
        assert_eq!(wire, diff_engine::base64(&graph_wire::encode(&window)));
    }
}

#[test]
fn an_empty_window_is_a_header() {
    let window = GraphWindow {
        start: 0,
        total: 0,
        complete: true,
        commits: Vec::new(),
        rows: Vec::new(),
    };
    // The segment, link and text offset columns still end with their closing offset.
    assert_eq!(graph_wire::encode(&window).len(), 32 + 4 + 4 + 4);
}
