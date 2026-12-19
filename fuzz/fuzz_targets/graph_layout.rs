//! The lane layout of an arbitrary history never panics, gives one row per commit with its
//! node inside the row, and streamed in chunks lays out what one call does (as
//! `crates/graph_engine/tests/properties.rs`).
#![no_main]

use arbitrary::Arbitrary;
use graph_engine::{CommitNode, GraphRow, LayoutCursor, finish, layout, push};
use libfuzzer_sys::fuzz_target;

#[derive(Debug, Arbitrary)]
struct Input {
    commits: Vec<(Vec<u8>, u8)>,
    mainline: bool,
    lookahead: u8,
    long_links: u8,
    chunks: Vec<u8>,
}

fn history(picks: &[(Vec<u8>, u8)]) -> Vec<CommitNode> {
    let n = picks.len();
    picks
        .iter()
        .enumerate()
        .map(|(i, (parents, hidden))| {
            let mut node = CommitNode {
                oid: format!("c{i}"),
                parents: Default::default(),
                hidden: Vec::new(),
            };
            let later = n - i - 1;
            for &pick in parents.iter().take(4) {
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
}

fn cursor(input: &Input) -> LayoutCursor {
    let tip = input.mainline.then(|| "c0".to_owned());
    let cursor = LayoutCursor::with_mainline(tip).with_lookahead(u32::from(input.lookahead % 16));
    match input.long_links % 12 {
        0 => cursor,
        rows => cursor.with_long_links(u32::from(rows)),
    }
}

fuzz_target!(|input: Input| {
    if input.commits.len() > 512 {
        return;
    }
    let commits = history(&input.commits);

    let mut whole_cursor = cursor(&input);
    let mut whole: Vec<GraphRow> = layout(&commits, &mut whole_cursor);
    whole.extend(finish(&mut whole_cursor));
    assert_eq!(whole.len(), commits.len());
    for (index, row) in whole.iter().enumerate() {
        assert_eq!(row.row as usize, index);
        assert!(
            row.lane < row.width,
            "row {index}: lane {} of width {}",
            row.lane,
            row.width
        );
        assert!(
            row.links
                .iter()
                .all(|link| usize::from(link.segment) < row.segments.len())
        );
    }

    let mut streamed_cursor = cursor(&input);
    let mut streamed = Vec::new();
    let mut rest = commits.as_slice();
    let sizes = if input.chunks.is_empty() {
        vec![1]
    } else {
        input.chunks.clone()
    };
    for &size in sizes.iter().cycle() {
        if rest.is_empty() {
            break;
        }
        let (chunk, tail) = rest.split_at(usize::from(size).clamp(1, rest.len()));
        streamed.extend(push(chunk.to_vec(), &mut streamed_cursor));
        rest = tail;
    }
    streamed.extend(finish(&mut streamed_cursor));
    assert_eq!(whole, streamed);
});
