// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Properties of the lane layout over arbitrary histories: the same checks as the
//! `graph_layout` fuzz target (fuzz/), on stable in every test run.

use graph_engine::{CommitNode, GraphRow, LayoutCursor, finish, layout, push};
use proptest::prelude::*;

/// A history in walk order: each commit's parents come after it. Parents outside the list
/// are hidden, as a filtered walk leaves them.
fn history() -> impl Strategy<Value = Vec<CommitNode>> {
    (1usize..48).prop_flat_map(|n| {
        prop::collection::vec((prop::collection::vec(any::<u8>(), 0..4), any::<u8>()), n).prop_map(
            move |picks| {
                picks
                    .iter()
                    .enumerate()
                    .map(|(i, (parents, hidden))| {
                        let mut node = CommitNode {
                            oid: format!("c{i}"),
                            parents: Default::default(),
                            hidden: Vec::new(),
                        };
                        for &pick in parents {
                            let later = n - i - 1;
                            if later == 0 {
                                break;
                            }
                            let oid = format!("c{}", i + 1 + usize::from(pick) % later);
                            if !node.parents.contains(&oid) {
                                node.parents.push(oid);
                            }
                        }
                        if hidden % 7 == 0 {
                            node.hidden.push(format!("gone{i}"));
                        }
                        node
                    })
                    .collect()
            },
        )
    })
}

fn cursor(mainline: bool, lookahead: u32, long_links: u32) -> LayoutCursor {
    let tip = mainline.then(|| "c0".to_owned());
    let cursor = LayoutCursor::with_mainline(tip).with_lookahead(lookahead);
    if long_links == 0 {
        cursor
    } else {
        cursor.with_long_links(long_links)
    }
}

fn whole(commits: &[CommitNode], mut cursor: LayoutCursor) -> Vec<GraphRow> {
    let mut rows = layout(commits, &mut cursor);
    rows.extend(finish(&mut cursor));
    rows
}

fn streamed(commits: &[CommitNode], mut cursor: LayoutCursor, chunks: &[usize]) -> Vec<GraphRow> {
    let mut rows = Vec::new();
    let mut rest = commits;
    for &size in chunks.iter().cycle() {
        if rest.is_empty() {
            break;
        }
        let (chunk, tail) = rest.split_at(size.clamp(1, rest.len()));
        rows.extend(push(chunk.to_vec(), &mut cursor));
        rest = tail;
    }
    rows.extend(finish(&mut cursor));
    rows
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn one_row_per_commit_with_the_node_inside_the_row(
        commits in history(),
        mainline in any::<bool>(),
        lookahead in 0u32..8,
        long_links in 0u32..6,
    ) {
        let rows = whole(&commits, cursor(mainline, lookahead, long_links));
        prop_assert_eq!(rows.len(), commits.len());
        for (index, row) in rows.iter().enumerate() {
            prop_assert_eq!(row.row as usize, index);
            prop_assert!(row.lane < row.width, "row {index}: lane {} of width {}", row.lane, row.width);
            for link in &row.links {
                prop_assert!(usize::from(link.segment) < row.segments.len());
            }
        }
    }

    #[test]
    fn streaming_in_chunks_lays_out_what_one_call_does(
        commits in history(),
        mainline in any::<bool>(),
        lookahead in 0u32..8,
        long_links in 0u32..6,
        chunks in prop::collection::vec(1usize..9, 1..6),
    ) {
        let once = whole(&commits, cursor(mainline, lookahead, long_links));
        let parts = streamed(&commits, cursor(mainline, lookahead, long_links), &chunks);
        prop_assert_eq!(once, parts);
    }
}
