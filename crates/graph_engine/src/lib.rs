mod lanes;
mod paint;
mod view;

pub use lanes::{finish, layout, pass_through, push, push_into};
pub use paint::{PAINT_DIM, PAINT_SLOT, Paint, PaintSpec, ParentRows, paint};
pub use view::{Fold, ViewFilter};

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

const LANE_COLORS: u8 = 8;

/// What a commit goes by: an object id in the app, any string in tests. Hex only at the
/// edge, for the far end of a cut link.
pub trait CommitId: Clone + Eq + std::hash::Hash + std::fmt::Display + std::fmt::Debug {}

impl<T: Clone + Eq + std::hash::Hash + std::fmt::Display + std::fmt::Debug> CommitId for T {}

/// A commit's parents: two fit inline, so a merge needs no heap either.
pub type Parents<I> = smallvec::SmallVec<[I; 2]>;

/// A row's segments, inline up to four.
pub type Segments = smallvec::SmallVec<[Segment; 4]>;

/// The rows of one commit's parents as laid out, `None` when not listed; two inline.
pub type ParentSlots = smallvec::SmallVec<[Option<u32>; 2]>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitNode<I = String> {
    pub oid: I,
    pub parents: Parents<I>,
    /// Parents the list does not show; their line ends in an arrow under the node.
    pub hidden: Vec<I>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum NodeKind {
    Normal,
    Merge,
    Root,
    WorkingTree,
}

/// The part of its row a segment covers: the upper half, the lower half or all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Span {
    Top,
    Bottom,
    Through,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub from: u16,
    pub to: u16,
    pub span: Span,
    pub primary: bool,
    pub color: u8,
    pub arrow: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GraphRow {
    pub row: u32,
    pub lane: u16,
    pub color: u8,
    pub kind: NodeKind,
    pub primary: bool,
    /// Columns used by the top edge, the node and the bottom edge together.
    pub width: u16,
    // Two or three in most rows; four fit inline, so a row needs no heap of its own.
    #[specta(type = Vec<Segment>)]
    pub segments: Segments,
    /// Stubs standing for a link too long to draw whole (R-330), with the far end of each.
    pub links: Vec<LongLink>,
}

/// `segments[segment]` is one stub of a cut link; `oid` is the commit at its other end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LongLink {
    pub segment: u16,
    pub oid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Above {
    pub(crate) id: u64,
    pub(crate) color: u8,
    pub(crate) primary: bool,
}

/// A line on its way down to the commit it waits for. Lines sit side by side without
/// holes: a column is a line's for one gap between two rows, not for its whole life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lane<I> {
    pub(crate) id: u64,
    pub(crate) waits: I,
    pub(crate) color: u8,
    pub(crate) primary: bool,
    /// The row of the commit it waits for, `u32::MAX` past the lookahead.
    pub(crate) ends: u32,
}

#[derive(Debug, Clone)]
pub struct LayoutCursor<I = String> {
    pub(crate) lanes: Vec<Lane<I>>,
    pub(crate) next_id: u64,
    pub(crate) next_color: u8,
    pub(crate) next_row: u32,
    /// The primary ref's commit: its lane turns primary there, wherever the layout put it.
    pub(crate) mainline: Option<I>,
    pub(crate) above: Vec<Above>,
    pub(crate) converging: Vec<u64>,
    pub(crate) leaving: Vec<u64>,
    pub(crate) middle: Vec<u64>,
    /// Links longer than this many rows are cut into two stubs; 0 draws every link whole.
    pub(crate) long_links: usize,
    /// Commits held back before they are placed: how long a new line is, is known within them.
    pub(crate) lookahead: usize,
    /// The next `lookahead` commits, not placed yet, with the row each will get.
    pub(crate) pending: VecDeque<CommitNode<I>>,
    pub(crate) ahead: HashMap<I, u32>,
    pub(crate) indexed: usize,
    /// A parent whose links were cut, and the children at their upper ends.
    pub(crate) cut_into: HashMap<I, Vec<I>>,
    /// A parent whose first-parent link was cut, and the colour of the child: the line goes
    /// on in it below the arrow.
    pub(crate) cut_colour: HashMap<I, u8>,
}

impl<I> Default for LayoutCursor<I> {
    fn default() -> Self {
        Self {
            lanes: Vec::new(),
            next_id: 0,
            next_color: 0,
            next_row: 0,
            mainline: None,
            above: Vec::new(),
            converging: Vec::new(),
            leaving: Vec::new(),
            middle: Vec::new(),
            long_links: 0,
            lookahead: 0,
            pending: VecDeque::new(),
            ahead: HashMap::new(),
            indexed: 0,
            cut_into: HashMap::new(),
            cut_colour: HashMap::new(),
        }
    }
}

impl<I> LayoutCursor<I> {
    /// The main line starts at `tip` and follows its first parents (R-115); it only marks
    /// lines, the columns are the top commit's (R-783).
    #[must_use]
    pub fn with_mainline(tip: Option<I>) -> Self {
        Self {
            mainline: tip,
            ..Self::default()
        }
    }

    /// Cuts links longer than `rows` rows (R-330); rows then come out `rows` commits late.
    #[must_use]
    pub fn with_long_links(mut self, rows: u32) -> Self {
        self.long_links = usize::try_from(rows).unwrap_or(usize::MAX);
        self.lookahead = self.lookahead.max(self.long_links);
        self
    }

    /// Holds `rows` commits back so a new line knows how long it is (07 §3); rows then come
    /// out that many commits late. Without it every new line counts as long.
    #[must_use]
    pub fn with_lookahead(mut self, rows: u32) -> Self {
        self.lookahead = usize::try_from(rows)
            .unwrap_or(usize::MAX)
            .max(self.long_links);
        self
    }

    pub(crate) fn take_color(&mut self) -> u8 {
        let color = self.next_color % LANE_COLORS;
        self.next_color = self.next_color.wrapping_add(1);
        color
    }

    pub(crate) fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

pub const MAINLINE_NAMES: [&str; 2] = ["master", "main"];

/// HEAD's line, failing that `master`, then `main` (R-115).
#[must_use]
pub fn mainline_tip(local_branches: &[(&str, &str)], head_oid: Option<&str>) -> Option<String> {
    if let Some(oid) = head_oid {
        return Some(oid.to_owned());
    }
    for wanted in MAINLINE_NAMES {
        if let Some((_, oid)) = local_branches.iter().find(|(name, _)| *name == wanted) {
            return Some((*oid).to_owned());
        }
    }
    None
}
