use crate::{
    Above, CommitId, CommitNode, GraphRow, Lane, LayoutCursor, LongLink, NodeKind, Segment, Span,
};
use std::borrow::Borrow;

/// The top commit's line: it keeps column 0 down its first parents (07 §3).
const TRUNK: u64 = 0;

/// One row per commit, unless the cursor looks ahead: then as [`push`].
#[must_use]
pub fn layout<I: CommitId>(
    commits: &[CommitNode<I>],
    cursor: &mut LayoutCursor<I>,
) -> Vec<GraphRow> {
    if cursor.lookahead == 0 {
        return commits.iter().map(|node| place(node, cursor)).collect();
    }
    collect_rows(commits.iter().cloned(), cursor)
}

/// Streams a chunk. Knowing how long a line is needs `lookahead` commits ahead, so that
/// many stay back until the next chunk or [`finish`].
#[must_use]
pub fn push<I: CommitId>(
    commits: Vec<CommitNode<I>>,
    cursor: &mut LayoutCursor<I>,
) -> Vec<GraphRow> {
    collect_rows(commits.into_iter(), cursor)
}

fn collect_rows<I: CommitId>(
    commits: impl ExactSizeIterator<Item = CommitNode<I>>,
    cursor: &mut LayoutCursor<I>,
) -> Vec<GraphRow> {
    let withheld = cursor.lookahead.saturating_sub(cursor.pending.len());
    let mut rows = Vec::with_capacity(commits.len().saturating_sub(withheld));
    push_into(commits, cursor, &mut rows);
    rows
}

/// [`push`] onto `rows`.
pub fn push_into<I: CommitId>(
    commits: impl IntoIterator<Item = CommitNode<I>>,
    cursor: &mut LayoutCursor<I>,
    rows: &mut Vec<GraphRow>,
) {
    if cursor.lookahead == 0 {
        rows.extend(commits.into_iter().map(|node| place(&node, cursor)));
        return;
    }
    let commits = commits.into_iter();
    if cursor.pending.capacity() == 0 && commits.size_hint().0 >= cursor.lookahead {
        cursor.pending.reserve(cursor.lookahead.saturating_add(1));
    }
    for node in commits {
        cursor.pending.push_back(node);
        while cursor.pending.len() > cursor.lookahead {
            rows.extend(place_pending(cursor));
        }
    }
}

/// The rows still held back when the history ends.
#[must_use]
pub fn finish<I: CommitId>(cursor: &mut LayoutCursor<I>) -> Vec<GraphRow> {
    let mut rows = Vec::with_capacity(cursor.pending.len());
    while let Some(row) = place_pending(cursor) {
        rows.push(row);
    }
    rows
}

fn place_pending<I: CommitId>(cursor: &mut LayoutCursor<I>) -> Option<GraphRow> {
    let node = cursor.pending.pop_front()?;
    if cursor.indexed > 0 {
        cursor.ahead.remove(&node.oid);
        cursor.indexed -= 1;
    }
    Some(place(&node, cursor))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a row with 65 536 lanes is not a history anyone draws"
)]
fn column(index: usize) -> u16 {
    index as u16
}

fn waits_for<I: PartialEq>(lane: &Lane<I>, oid: &I) -> bool {
    lane.waits == *oid
}

fn place<I: CommitId>(node: &CommitNode<I>, cursor: &mut LayoutCursor<I>) -> GraphRow {
    let row = cursor.next_row;
    cursor.next_row += 1;
    if let [lane] = cursor.lanes.as_slice()
        && lane.waits == node.oid
        && let [parent] = node.parents.as_slice()
        && node.hidden.is_empty()
        && cursor.cut_into.is_empty()
    {
        let primary = lane.primary || cursor.mainline.as_ref() == Some(&node.oid);
        let end = ends_of(cursor, parent);
        if primary || !far(end, row, cursor.long_links) {
            let lane = &mut cursor.lanes[0];
            let top = Segment {
                from: 0,
                to: 0,
                span: Span::Top,
                color: lane.color,
                primary: lane.primary,
                arrow: false,
            };
            let bottom = Segment {
                span: Span::Bottom,
                primary,
                ..top
            };
            lane.waits.clone_from(parent);
            lane.ends = end;
            lane.primary = primary;
            return GraphRow {
                row,
                lane: 0,
                color: lane.color,
                kind: NodeKind::Normal,
                primary,
                width: 1,
                segments: smallvec::smallvec![top, bottom],
                links: Vec::new(),
            };
        }
    }
    let mut above = std::mem::take(&mut cursor.above);
    let mut converging = std::mem::take(&mut cursor.converging);
    let mut leaving = std::mem::take(&mut cursor.leaving);
    let mut middle = std::mem::take(&mut cursor.middle);
    above.clear();
    converging.clear();
    leaving.clear();
    middle.clear();
    above.extend(cursor.lanes.iter().map(|lane| Above {
        id: lane.id,
        color: lane.color,
        primary: lane.primary,
    }));

    // 1. The node: on the leftmost line waiting for it, or a new one for a branch tip.
    let across = if cursor.cut_colour.is_empty() {
        None
    } else {
        cursor.cut_colour.remove(&node.oid)
    };
    let on_main = cursor.mainline.as_ref() == Some(&node.oid)
        || cursor
            .lanes
            .iter()
            .any(|lane| lane.primary && waits_for(lane, &node.oid));
    let waited = cursor
        .lanes
        .iter()
        .position(|lane| waits_for(lane, &node.oid));
    let node_id = match waited {
        Some(at) => cursor.lanes[at].id,
        None => open_tip(node, cursor, across, row),
    };

    // 2. Every other line waiting for it ends in it; the lines right of it close up.
    converging.extend(
        cursor
            .lanes
            .iter()
            .filter(|lane| lane.id != node_id && waits_for(lane, &node.oid))
            .map(|lane| lane.id),
    );
    if !converging.is_empty() {
        cursor.lanes.retain(|lane| !converging.contains(&lane.id));
    }
    let node_at = cursor
        .lanes
        .iter()
        .position(|lane| lane.id == node_id)
        .unwrap_or(0);
    let color = cursor.lanes.get(node_at).map_or(0, |lane| lane.color);
    middle.extend(cursor.lanes.iter().map(|lane| lane.id));

    // 3. The first parent goes on in the node's line. Lines to one commit become one as
    // soon as both exist: the right one turns into the left one in the gap under the node.
    let shown = |parent: &I| !node.hidden.contains(parent);
    // The main line is never cut: it is the one line the eye follows all the way down.
    let first = node.parents.first().filter(|parent| shown(parent));
    let end = first.map_or(row, |parent| ends_of(cursor, parent));
    let cut_first = !on_main && far(end, row, cursor.long_links);
    let first = first.filter(|_| !cut_first).cloned();
    // The node's own line below it, and the line its first parent goes on in.
    let mut own_at = None;
    let mut first_into = None;
    let mut merged = None;
    match first {
        None => {
            cursor.lanes.remove(node_at);
        }
        Some(parent) => {
            let other = cursor
                .lanes
                .iter()
                .position(|lane| lane.id != node_id && waits_for(lane, &parent));
            match other {
                Some(left) if left < node_at => {
                    cursor.lanes[left].primary |= on_main;
                    first_into = Some(cursor.lanes[left].id);
                    cursor.lanes.remove(node_at);
                }
                other => {
                    let mut primary = on_main;
                    if let Some(right) = other {
                        primary |= cursor.lanes[right].primary;
                        merged = Some(cursor.lanes.remove(right).id);
                    }
                    let lane = &mut cursor.lanes[node_at];
                    lane.waits = parent;
                    lane.ends = end;
                    lane.primary = primary;
                    own_at = Some(node_at);
                    first_into = Some(node_id);
                }
            }
        }
    }
    leaving.extend(first_into);

    // The other parents join a line already waiting for them, else get a new one right of
    // the node, past the lines that end before theirs.
    let mut insert_at = own_at.map_or(node_at, |at| at + 1);
    let mut cut_later = smallvec::SmallVec::<[I; 2]>::new();
    for parent in node.parents.iter().skip(1).filter(|parent| shown(parent)) {
        if let Some(lane) = cursor.lanes.iter().find(|lane| waits_for(lane, parent)) {
            if !leaving.contains(&lane.id) {
                leaving.push(lane.id);
            }
            continue;
        }
        // A line already on its way costs nothing more; only a new one is worth cutting.
        let ends = ends_of(cursor, parent);
        if far(ends, row, cursor.long_links) {
            cut_later.push(parent.clone());
            continue;
        }
        let lane = Lane {
            id: cursor.take_id(),
            waits: parent.clone(),
            color: cursor.take_color(),
            primary: false,
            ends,
        };
        leaving.push(lane.id);
        insert_at = settle(cursor, insert_at, lane) + 1;
    }

    // 4. Each line's column at the top edge, at the node and at the bottom edge: a line
    // passing the row moves between them in the gaps, a turn spanning the gap (07 §5).
    let (mut mid_from, mut to_from) = (0, 0);
    let mut segments = crate::Segments::with_capacity(above.len() + leaving.len());
    for (index, lane) in above.iter().enumerate() {
        let line = |from: usize, to: usize, span: Span| Segment {
            from: column(from),
            to: column(to),
            span,
            primary: lane.primary,
            color: lane.color,
            arrow: false,
        };
        if lane.id == node_id || converging.contains(&lane.id) {
            segments.push(line(index, node_at, Span::Top));
            continue;
        }
        let Some(mid) = find_from(&middle, mid_from, |id| *id == lane.id) else {
            continue;
        };
        mid_from = mid + 1;
        let to = if merged == Some(lane.id) {
            node_at
        } else {
            let Some(to) = find_from(&cursor.lanes, to_from, |other| other.id == lane.id) else {
                continue;
            };
            to_from = to + 1;
            to
        };
        if index == mid && mid == to {
            segments.push(line(index, to, Span::Through));
        } else {
            segments.push(line(index, mid, Span::Top));
            segments.push(line(mid, to, Span::Bottom));
        }
    }
    for &id in &leaving {
        if let Some(to) = cursor.lanes.iter().position(|lane| lane.id == id) {
            segments.push(Segment {
                from: column(node_at),
                to: column(to),
                span: Span::Bottom,
                // A side commit joining the main line is still a side line.
                primary: on_main && first_into == Some(id),
                color: cursor.lanes[to].color,
                arrow: false,
            });
        }
    }

    // Straight down for the first parent; a later one's stub leans right, off that line.
    let first_hidden = node.parents.first().is_some_and(|parent| !shown(parent));
    let later_hidden = node.parents.iter().skip(1).any(|parent| !shown(parent));
    for (lean, hidden) in [(0, first_hidden), (1, later_hidden)] {
        if !hidden {
            continue;
        }
        segments.push(Segment {
            from: column(node_at),
            to: column(node_at + lean),
            span: Span::Bottom,
            primary: on_main && lean == 0,
            color,
            arrow: true,
        });
    }

    // A cut link: a stub under the node towards the parent, one above it from the children.
    let into = cursor.cut_into.remove(&node.oid);
    let mut into = into.unwrap_or_default();
    into.reverse();
    let first_cut = &node.parents[..usize::from(cut_first)];
    let mut links = Vec::with_capacity(first_cut.len() + cut_later.len() + into.len());
    for (lean, span, ends) in [
        (0, Span::Bottom, first_cut),
        (1, Span::Bottom, cut_later.as_slice()),
        (1, Span::Top, into.as_slice()),
    ] {
        if ends.is_empty() {
            continue;
        }
        let segment = column(segments.len());
        segments.push(Segment {
            from: column(node_at),
            to: column(node_at + lean),
            span,
            primary: false,
            color,
            arrow: true,
        });
        for oid in ends {
            if span == Span::Bottom {
                cursor
                    .cut_into
                    .entry(oid.clone())
                    .or_default()
                    .push(node.oid.clone());
                if lean == 0 {
                    cursor.cut_colour.insert(oid.clone(), color);
                }
            }
            links.push(LongLink {
                segment,
                oid: oid.to_string(),
            });
        }
    }

    let width = column(above.len().max(middle.len()).max(cursor.lanes.len()) - 1) + 1;
    cursor.above = above;
    cursor.converging = converging;
    cursor.leaving = leaving;
    cursor.middle = middle;

    GraphRow {
        row,
        lane: column(node_at),
        color,
        kind: match node.parents.len() {
            0 => NodeKind::Root,
            1 => NodeKind::Normal,
            _ => NodeKind::Merge,
        },
        primary: on_main,
        width,
        segments,
        links,
    }
}

/// The index of the first match at or after `from`.
fn find_from<T>(items: &[T], from: usize, is: impl Fn(&T) -> bool) -> Option<usize> {
    items.get(from..)?.iter().position(is).map(|at| at + from)
}

/// The row of a commit within the lookahead, else `u32::MAX`.
fn ends_of<I: CommitId>(cursor: &mut LayoutCursor<I>, oid: &I) -> u32 {
    let Some(next) = cursor.pending.front() else {
        return u32::MAX;
    };
    if next.oid == *oid {
        return cursor.next_row;
    }
    if cursor.indexed == 0
        && let Some(offset) = cursor
            .pending
            .iter()
            .take(16)
            .position(|node| node.oid == *oid)
    {
        return cursor
            .next_row
            .saturating_add(u32::try_from(offset).unwrap_or(u32::MAX));
    }
    for (index, node) in cursor.pending.iter().enumerate().skip(cursor.indexed) {
        let row = cursor
            .next_row
            .saturating_add(u32::try_from(index).unwrap_or(u32::MAX));
        cursor.ahead.insert(node.oid.clone(), row);
    }
    cursor.indexed = cursor.pending.len();
    cursor.ahead.get(oid).copied().unwrap_or(u32::MAX)
}

fn far(end: u32, row: u32, limit: usize) -> bool {
    limit > 0 && (end == u32::MAX || end.saturating_sub(row) as usize > limit)
}

#[test]
fn a_nearby_merge_does_not_index_the_whole_pending_window() {
    let nodes = (0..101).map(|oid| CommitNode {
        oid,
        parents: if oid == 0 {
            smallvec::smallvec![7, 1]
        } else {
            smallvec::smallvec![oid + 1]
        },
        hidden: Vec::new(),
    });
    let mut cursor = LayoutCursor::with_mainline(Some(0)).with_long_links(100);
    let mut rows = Vec::new();
    push_into(nodes, &mut cursor, &mut rows);
    assert_eq!(rows.len(), 1);
    assert_eq!(cursor.lanes[0].ends, 7);
    assert_eq!(cursor.lanes[1].ends, 1);
    assert!(cursor.ahead.len() <= 7);
}

/// A commit nobody was waiting for. Its first parent already awaited: right beside that
/// line, the lines beyond stepping aside for the row, and its own line turns into that one
/// under it. Otherwise past the lines that end before its line does. Below a cut
/// first-parent link it takes the colour of the child above the cut, `across`.
fn open_tip<I: CommitId>(
    node: &CommitNode<I>,
    cursor: &mut LayoutCursor<I>,
    across: Option<u8>,
    row: u32,
) -> u64 {
    let parent = node
        .parents
        .first()
        .filter(|parent| !node.hidden.contains(parent));
    let beside =
        parent.and_then(|parent| cursor.lanes.iter().position(|lane| waits_for(lane, parent)));
    // Taken either way, so the lanes after it keep their colours.
    let next = cursor.take_color();
    let lane = Lane {
        id: cursor.take_id(),
        waits: node.oid.clone(),
        color: across.unwrap_or(next),
        primary: false,
        ends: parent.map_or(row, |parent| ends_of(cursor, parent)),
    };
    let id = lane.id;
    match beside {
        Some(at) => cursor.lanes.insert(at + 1, lane),
        None => {
            let from = usize::from(cursor.lanes.first().is_some_and(|lane| lane.id == TRUNK));
            settle(cursor, from, lane);
        }
    }
    id
}

/// Puts a new line at `from` or right of it, past the lines that end no later than it;
/// those that go on longer step aside. Returns the column.
fn settle<I>(cursor: &mut LayoutCursor<I>, from: usize, lane: Lane<I>) -> usize {
    let at = find_from(&cursor.lanes, from, |other| other.ends > lane.ends)
        .unwrap_or(cursor.lanes.len());
    cursor.lanes.insert(at, lane);
    at
}

/// A commit a filter leaves out of a graph drawn with lines (F-561): every line waiting for
/// it goes on to its first parent, so a match joins the nearest match down that path. No
/// parent keeps the line waiting: the history goes on below the list.
pub fn pass_through<I, Q>(cursor: &mut LayoutCursor<I>, oid: &Q, first_parent: Option<&Q>)
where
    I: CommitId + Borrow<Q>,
    Q: ?Sized + Eq + ToOwned<Owned = I>,
{
    let Some(parent) = first_parent else {
        return;
    };
    if cursor.mainline.as_ref().map(Borrow::borrow) == Some(oid) {
        cursor.mainline = Some(parent.to_owned());
    }
    for lane in &mut cursor.lanes {
        if lane.waits.borrow() == oid {
            parent.clone_into(&mut lane.waits);
        }
    }
}
