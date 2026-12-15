//! The parser's part of the three-way merge (doc/08-diff-engine.md §8): which top-level
//! node of the base each edit belongs to, and whether two sides can therefore be combined.

use crate::merge::{Edit, apply};
use std::ops::Range;

pub(crate) type Node = Range<usize>;

pub(crate) fn top_level_nodes(base: &str, language: &str) -> Option<Vec<Node>> {
    let grammar = match language {
        "cpp" | "c++" | "c" => tree_sitter_cpp::LANGUAGE.into(),
        "typescript" | "ts" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "tsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
        _ => return None,
    };

    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&grammar).ok()?;
    let tree = parser.parse(base, None)?;
    let root = tree.root_node();
    // A tree with an error in it says nothing trustworthy about where a node ends, and
    // the whole point of this step is certainty.
    if root.has_error() {
        return None;
    }

    let mut cursor = root.walk();
    Some(
        root.named_children(&mut cursor)
            .map(|node| node.start_position().row..node.end_position().row + 1)
            .collect(),
    )
}

fn node_of(nodes: &[Node], edit: &Edit<'_>) -> Option<usize> {
    // An insertion has an empty base range; it belongs to the node it is inside.
    let touched = edit.base.start..edit.base.end.max(edit.base.start + 1);
    let index = nodes.partition_point(|node| node.end <= touched.start);
    if nodes.get(index)?.start >= touched.end
        || nodes
            .get(index + 1)
            .is_some_and(|node| node.start < touched.end)
    {
        return None;
    }
    Some(index)
}

/// The two sides combined, when every edit of each lands in a node the other never
/// touched. Anything less certain returns `None` and the region stays a conflict.
pub(crate) fn settle<'a>(
    nodes: &[Node],
    base: &[&'a str],
    span: Range<usize>,
    ours: &[Edit<'a>],
    theirs: &[Edit<'a>],
) -> Option<Vec<&'a str>> {
    if ours.is_empty() || theirs.is_empty() {
        return None;
    }

    let mut combined = Vec::with_capacity(ours.len() + theirs.len());
    let mut mine = ours.iter().peekable();
    let mut yours = theirs.iter().peekable();
    let mut previous = None;
    loop {
        let own = match (mine.peek(), yours.peek()) {
            (Some(a), Some(b)) => a.base.start <= b.base.start,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        let edit = if own { mine.next()? } else { yours.next()? };
        let node = node_of(nodes, edit)?;
        if previous == Some((node, !own)) {
            return None;
        }
        previous = Some((node, own));
        combined.push(edit);
    }
    // Two edits that overlap in the base cannot both be applied, whatever the tree says.
    if combined
        .windows(2)
        .any(|pair| pair[0].base.end > pair[1].base.start)
    {
        return None;
    }

    Some(apply(base, combined, span))
}

#[test]
fn shared_rows_gaps_and_spanning_edits_are_ambiguous() {
    let nodes = [0..3, 2..4, 5..7, 7..8];
    let lookup = |base| node_of(&nodes, &Edit { base, lines: &[] });
    assert_eq!(lookup(0..2), Some(0));
    assert_eq!(lookup(2..2), None);
    assert_eq!(lookup(3..4), Some(1));
    assert_eq!(lookup(4..5), None);
    assert_eq!(lookup(5..8), None);
    assert_eq!(lookup(7..7), Some(3));
    assert_eq!(lookup(8..8), None);
}
