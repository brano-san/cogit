//! Colour over a finished layout; the layout itself never changes for it (R-340).

use std::collections::HashMap;

use crate::{GraphRow, Segment, Span};

pub const PAINT_SLOT: u8 = 0x0f;
pub const PAINT_DIM: u8 = 0x10;

const NONE: u32 = u32::MAX;

/// Per row, the rows of its parents as laid out, `None` when not listed.
pub trait ParentRows {
    /// Empty past the last row.
    fn of(&self, row: usize) -> &[Option<u32>];
}

impl ParentRows for [Vec<Option<u32>>] {
    fn of(&self, row: usize) -> &[Option<u32>] {
        self.get(row).map_or(&[], Vec::as_slice)
    }
}

impl ParentRows for Vec<Vec<Option<u32>>> {
    fn of(&self, row: usize) -> &[Option<u32>] {
        self.as_slice().of(row)
    }
}

impl ParentRows for [crate::ParentSlots] {
    fn of(&self, row: usize) -> &[Option<u32>] {
        self.get(row).map_or(&[], |slots| slots.as_slice())
    }
}

impl ParentRows for Vec<crate::ParentSlots> {
    fn of(&self, row: usize) -> &[Option<u32>] {
        self.as_slice().of(row)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaintSpec {
    /// Tips by row with their palette slot; a tip higher up claims its line first.
    pub tips: Vec<(u32, u8)>,
    /// All but this commit, its ancestors and descendants is dimmed.
    pub ancestry_of: Option<u32>,
    /// Mergeable Coloring: HEAD's history is dimmed, what it has not merged stands out;
    /// it outranks `ancestry_of`.
    pub mergeable: bool,
    /// Varying Coloring: every branch (a chain of first parents) gets a colour of its own.
    pub varying: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Paint {
    pub node_lane: Vec<u32>,
    pub node_style: Vec<u8>,
    /// Where each row's segments start in `segment_lane` and `segment_style`, then the end.
    pub segment_first: Vec<u32>,
    pub segment_lane: Vec<u32>,
    pub segment_style: Vec<u8>,
}

/// A stretch of lane between two nodes: the commit it leaves and the node it ends in.
#[derive(Debug, Clone, Copy)]
struct Group {
    lane: u32,
    child: u32,
    own: bool,
    end: u32,
    style: (u8, bool),
}

#[derive(Debug, Default)]
struct Trace<const STYLED: bool> {
    groups: Vec<Group>,
    joins: Vec<(u32, u32, bool)>,
    /// A merge line into a lane already bound for its parent: its own colour, not the lane's.
    join_segments: Vec<(usize, u32, bool)>,
    node_lane: Vec<u32>,
    segment_first: Vec<u32>,
    segment_group: Vec<u32>,
}

fn index(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(NONE)
}

fn at(columns: &[u32], column: u16) -> u32 {
    columns.get(usize::from(column)).copied().unwrap_or(NONE)
}

fn put(columns: &mut Vec<u32>, column: u16, group: u32) {
    let column = usize::from(column);
    if columns.len() <= column {
        columns.resize(column + 1, NONE);
    }
    columns[column] = group;
}

impl<const STYLED: bool> Trace<STYLED> {
    fn open(&mut self, lane: u32, child: u32, own: bool) -> u32 {
        if !STYLED {
            return lane;
        }
        self.groups.push(Group {
            lane,
            child,
            own,
            end: NONE,
            style: (0, false),
        });
        index(self.groups.len() - 1)
    }

    fn finish(mut self, node_style: Vec<u8>, segment_style: Vec<u8>) -> Paint {
        if STYLED {
            for group in &mut self.segment_group {
                *group = self.groups.get(*group as usize).map_or(NONE, |g| g.lane);
            }
        }
        Paint {
            node_lane: self.node_lane,
            node_style,
            segment_first: self.segment_first,
            segment_lane: self.segment_group,
            segment_style,
        }
    }

    fn lane_of(&self, group: u32) -> u32 {
        if STYLED {
            self.groups.get(group as usize).map_or(NONE, |g| g.lane)
        } else {
            group
        }
    }
}

/// Finds every line's lane by its columns (the three lists of `07-graph-rendering.md` §3);
/// geometry it does not know becomes a lane of its own, never an error.
fn trace<const STYLED: bool>(
    rows: &[GraphRow],
    parents: &dyn ParentRows,
    row_of: &dyn Fn(&str) -> Option<u32>,
) -> Trace<STYLED> {
    let mut segments = 0;
    let mut groups = 0;
    for row in rows {
        segments += row.segments.len();
        if STYLED {
            groups += 1
                + usize::from(row.kind == crate::NodeKind::Merge)
                + usize::from(!row.links.is_empty());
        }
    }
    let mut trace = Trace {
        groups: Vec::with_capacity(groups),
        node_lane: Vec::with_capacity(rows.len()),
        segment_first: Vec::with_capacity(rows.len() + 1),
        segment_group: Vec::with_capacity(segments),
        ..Trace::default()
    };
    // Lane of the stub under a cut link's child, by (child, parent), for the stub above.
    let mut stubs: HashMap<(u32, u32), u32> = HashMap::new();
    let mut next_lane = 0_u32;
    let mut fresh = || {
        next_lane += 1;
        next_lane - 1
    };
    let mut above: Vec<u32> = Vec::new();
    let mut below: Vec<u32> = Vec::new();
    let mut middle: Vec<u32> = Vec::new();

    for (r, row) in rows.iter().enumerate() {
        let r = index(r);
        below.clear();
        middle.clear();
        let first = trace.segment_group.len();
        trace.segment_first.push(index(first));
        if let [incoming] = above.as_mut_slice()
            && *incoming != NONE
            && row.lane == 0
            && let [top, bottom] = row.segments.as_slice()
            && top.span == Span::Top
            && bottom.span == Span::Bottom
            && !top.arrow
            && !bottom.arrow
            && top.from == 0
            && top.to == 0
            && bottom.from == 0
            && bottom.to == 0
        {
            let lane = trace.lane_of(*incoming);
            if STYLED {
                trace.groups[*incoming as usize].end = r;
            }
            let outgoing = trace.open(lane, r, true);
            trace.node_lane.push(lane);
            trace.segment_group.extend([*incoming, outgoing]);
            *incoming = outgoing;
            continue;
        }
        trace.segment_group.resize(first + row.segments.len(), NONE);
        let into_node = |s: &Segment| s.span == Span::Top && s.to == row.lane;

        // The leftmost lane meeting in the node, as the layout picks it; the main line too.
        let own_in = row
            .segments
            .iter()
            .filter(|s| into_node(s))
            .min_by_key(|s| s.from)
            .map(|s| at(&above, s.from))
            .filter(|group| *group != NONE);
        let node_lane = match own_in {
            Some(group) => trace.lane_of(group),
            None => across_cut(row, r, parents, row_of, &stubs).unwrap_or_else(&mut fresh),
        };
        trace.node_lane.push(node_lane);

        let ends = |i: usize| {
            row.links
                .iter()
                .filter(move |link| usize::from(link.segment) == i)
                .filter_map(|link| row_of(&link.oid))
        };
        for (i, s) in row.segments.iter().enumerate() {
            if s.span == Span::Bottom {
                continue;
            }
            if s.arrow {
                let children: smallvec::SmallVec<[u32; 2]> = ends(i).collect();
                let own = |c: u32| first_parent(parents, c) == Some(r);
                let Some(&lead) = children.iter().find(|c| own(**c)).or(children.first()) else {
                    trace.segment_group[first + i] = trace.open(fresh(), NONE, false);
                    continue;
                };
                let lane = stubs.get(&(lead, r)).copied().unwrap_or_else(&mut fresh);
                let group = trace.open(lane, lead, own(lead));
                if STYLED {
                    trace.groups[group as usize].end = r;
                    for &child in children.iter().filter(|c| **c != lead) {
                        trace.joins.push((group, child, own(child)));
                    }
                }
                trace.segment_group[first + i] = group;
                continue;
            }
            let mut group = at(&above, s.from);
            if group == NONE {
                group = trace.open(fresh(), NONE, false);
            }
            trace.segment_group[first + i] = group;
            match s.span {
                Span::Through => put(&mut below, s.to, group),
                Span::Top if into_node(s) => {
                    if STYLED {
                        trace.groups[group as usize].end = r;
                    }
                }
                _ => put(&mut middle, s.to, group),
            }
        }

        // Lanes passing the node first, so a merge into one of them finds it.
        for (i, s) in row.segments.iter().enumerate() {
            if s.span != Span::Bottom || s.arrow || s.from == row.lane {
                continue;
            }
            let mut group = at(&middle, s.from);
            if group == NONE {
                group = trace.open(fresh(), NONE, false);
            }
            trace.segment_group[first + i] = group;
            put(&mut below, s.to, group);
        }

        let first_hidden = row.segments.iter().any(|s| s.arrow && s.from == s.to);
        let mut own_done = first_hidden;
        for (i, s) in row.segments.iter().enumerate() {
            if s.span != Span::Bottom || s.from != row.lane {
                continue;
            }
            let group = if s.arrow {
                let own = s.from == s.to;
                let lane = if own { node_lane } else { fresh() };
                let group = trace.open(lane, r, own);
                for parent in ends(i) {
                    stubs.insert((r, parent), lane);
                    if STYLED && trace.groups[group as usize].end == NONE {
                        trace.groups[group as usize].end = parent;
                    }
                }
                group
            } else {
                // The first parent turning into a line already bound for it ends there; one
                // going straight on is the line that line turns into.
                let own = !own_done;
                own_done = true;
                let joined = at(&below, s.to);
                if own && (joined == NONE || s.from == s.to) {
                    let group = trace.open(node_lane, r, true);
                    put(&mut below, s.to, group);
                    group
                } else if joined == NONE {
                    let group = trace.open(fresh(), r, false);
                    put(&mut below, s.to, group);
                    group
                } else {
                    // A first parent turning into the line below keeps that line's colour.
                    if STYLED {
                        if !own {
                            trace.joins.push((joined, r, false));
                        }
                        trace.join_segments.push((first + i, r, own));
                    }
                    joined
                }
            };
            trace.segment_group[first + i] = group;
        }
        std::mem::swap(&mut above, &mut below);
    }
    trace.segment_first.push(index(trace.segment_group.len()));
    trace
}

/// The lane of the stub above `row` from a child whose first-parent link to it was cut:
/// the branch goes on across the cut as if the line were whole (07 §5). The child is the
/// one that stub is traced from.
fn across_cut(
    row: &GraphRow,
    r: u32,
    parents: &dyn ParentRows,
    row_of: &dyn Fn(&str) -> Option<u32>,
    stubs: &HashMap<(u32, u32), u32>,
) -> Option<u32> {
    row.segments
        .iter()
        .enumerate()
        .filter(|(_, s)| s.arrow && s.span == Span::Top)
        .find_map(|(i, _)| {
            row.links
                .iter()
                .filter(|link| usize::from(link.segment) == i)
                .filter_map(|link| row_of(&link.oid))
                .find(|child| first_parent(parents, *child) == Some(r))
                .and_then(|child| stubs.get(&(child, r)).copied())
        })
}

fn first_parent(parents: &dyn ParentRows, row: u32) -> Option<u32> {
    parents.of(row as usize).first().copied().flatten()
}

fn main_history(rows: &[GraphRow], parents: &dyn ParentRows) -> Vec<bool> {
    let mut reached = vec![false; rows.len()];
    let Some(tip) = rows.iter().position(|row| row.primary) else {
        return reached;
    };
    reached[tip] = true;
    for row in tip..rows.len() {
        if !reached[row] {
            continue;
        }
        for &parent in parents.of(row).iter().flatten() {
            if let Some(r) = reached.get_mut(parent as usize) {
                *r = true;
            }
        }
    }
    reached
}

/// Each tip's first parents, down to what the main line reaches or a tip above took.
fn chains(rows: &[GraphRow], parents: &dyn ParentRows, tips: &[(u32, u8)]) -> Vec<u8> {
    let mut claimed = vec![0_u8; rows.len()];
    if tips.is_empty() {
        return claimed;
    }
    let shared = main_history(rows, parents);
    let mut order = std::borrow::Cow::Borrowed(tips);
    if !tips.is_sorted_by_key(|(row, _)| *row) {
        order.to_mut().sort_by_key(|(row, _)| *row);
    }
    for &(tip, slot) in order.iter() {
        let mark = slot.min(PAINT_SLOT - 1) + 1;
        let mut at = Some(tip);
        while let Some(commit) = at {
            let Some(row) = rows.get(commit as usize) else {
                break;
            };
            if row.primary || shared[commit as usize] || claimed[commit as usize] != 0 {
                break;
            }
            claimed[commit as usize] = mark;
            at = first_parent(parents, commit);
        }
    }
    claimed
}

/// Palette slots Varying Coloring cycles through; the main line keeps the first.
const VARYING_SLOTS: u8 = 8;

/// Varying Coloring: what no tick claimed is coloured branch by branch. A row nothing above
/// claimed is a tip; its first parents down to a claimed row are one branch, so a merged
/// branch keeps its colour through the merge, the merge line taking it from the parent.
fn varying(rows: &[GraphRow], parents: &dyn ParentRows, claimed: &mut [u8]) {
    let mut next = 0_u8;
    for tip in 0..rows.len() {
        if claimed[tip] != 0 {
            continue;
        }
        let mark = if rows[tip].primary {
            1
        } else {
            next = next % (VARYING_SLOTS - 1) + 1;
            next + 1
        };
        let mut at = Some(tip);
        while let Some(commit) = at {
            let Some(slot) = claimed.get_mut(commit) else {
                break;
            };
            if *slot != 0 || (commit != tip && rows[commit].primary) {
                break;
            }
            *slot = mark;
            at = first_parent(parents, index(commit)).map(|p| p as usize);
        }
    }
}

const DESCENDANT: u8 = 1;
const CHOSEN: u8 = 2;
const ANCESTOR: u8 = 3;

/// Rows sit below every child: one pass up finds the descendants, one pass down the ancestors.
fn ancestry(parents: &dyn ParentRows, chosen: u32, len: usize) -> Vec<u8> {
    let mut kin = vec![0_u8; len];
    let chosen = chosen as usize;
    if chosen >= len {
        return kin;
    }
    kin[chosen] = CHOSEN;
    for row in (0..chosen).rev() {
        let leads_down = parents.of(row).iter().flatten().any(|&parent| {
            kin.get(parent as usize)
                .is_some_and(|k| *k == CHOSEN || *k == DESCENDANT)
        });
        if leads_down {
            kin[row] = DESCENDANT;
        }
    }
    for row in chosen..len {
        if kin[row] < CHOSEN {
            continue;
        }
        for &parent in parents.of(row).iter().flatten() {
            if let Some(k) = kin.get_mut(parent as usize) {
                *k = ANCESTOR;
            }
        }
    }
    kin
}

/// The chosen commit and its ancestors the main line does not have yet.
fn mergeable(rows: &[GraphRow], parents: &dyn ParentRows) -> Vec<u8> {
    let mut kin: Vec<u8> = main_history(rows, parents)
        .into_iter()
        .map(|shared| if shared { 0 } else { CHOSEN })
        .collect();
    if let Some(head) = rows.iter().position(|row| row.primary) {
        kin[head] = CHOSEN;
    }
    kin
}

/// `parents`: per row, the rows of its parents as laid out, `None` when not listed;
/// `row_of` finds the row of a commit at the far end of a cut link.
#[must_use]
pub fn paint(
    rows: &[GraphRow],
    parents: &dyn ParentRows,
    row_of: &dyn Fn(&str) -> Option<u32>,
    spec: &PaintSpec,
) -> Paint {
    if spec.tips.is_empty() && !spec.varying && !spec.mergeable && spec.ancestry_of.is_none() {
        let trace = trace::<false>(rows, parents, row_of);
        let segments = trace.segment_group.len();
        return trace.finish(vec![0; rows.len()], vec![0; segments]);
    }
    let mut trace = trace::<true>(rows, parents, row_of);
    let mut claimed = chains(rows, parents, &spec.tips);
    if spec.varying {
        varying(rows, parents, &mut claimed);
    }
    let kin = match (spec.mergeable, spec.ancestry_of) {
        (true, _) => Some(mergeable(rows, parents)),
        (false, Some(chosen)) => Some(ancestry(parents, chosen, rows.len())),
        (false, None) => None,
    };
    let slot_of = |row: u32| claimed.get(row as usize).copied().unwrap_or(0);
    let kin_of = |row: u32| {
        kin.as_ref()
            .and_then(|k| k.get(row as usize).copied())
            .unwrap_or(0)
    };

    // First-parent lines take their child's colour, merged-in ones their parent's; a line
    // is lit when both its ends are kin of the chosen commit.
    let edge = |child: u32, own: bool, end: u32| -> (u8, bool) {
        let parent = if end != NONE {
            Some(end)
        } else if own {
            first_parent(parents, child)
        } else {
            None
        };
        let slot = if own {
            slot_of(child)
        } else {
            parent.map_or(0, slot_of)
        };
        let lit = kin_of(child) != 0 && parent.map_or(kin_of(child) >= CHOSEN, |p| kin_of(p) != 0);
        (slot, lit)
    };
    for g in &mut trace.groups {
        g.style = if g.child == NONE {
            (0, g.end != NONE && kin_of(g.end) != 0)
        } else {
            edge(g.child, g.own, g.end)
        };
    }
    for &(group, child, own) in &trace.joins {
        let end = trace.groups[group as usize].end;
        let (slot, lit) = edge(child, own, end);
        let style = &mut trace.groups[group as usize].style;
        if style.0 & PAINT_SLOT == 0 {
            style.0 |= slot;
        }
        style.1 |= lit;
    }

    let dim = |lit: bool| if kin.is_some() && !lit { PAINT_DIM } else { 0 };
    let mut segment_style: Vec<u8> = trace
        .segment_group
        .iter()
        .map(|&group| {
            let (slot, lit) = trace.groups[group as usize].style;
            slot | dim(lit)
        })
        .collect();
    for &(segment, child, own) in &trace.join_segments {
        let end = trace.groups[trace.segment_group[segment] as usize].end;
        let (slot, lit) = edge(child, own, end);
        segment_style[segment] = slot | dim(lit);
    }
    if let Some(kin) = kin {
        for (style, k) in claimed.iter_mut().zip(kin) {
            if k == 0 {
                *style |= PAINT_DIM;
            }
        }
    }
    trace.finish(claimed, segment_style)
}
