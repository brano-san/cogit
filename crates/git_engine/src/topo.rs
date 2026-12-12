//! The two orders of the graph: `git log --date-order`, newest first, never a parent above a
//! child (R-162), streamed through a window; and `--topo-order`, the default (R-766).

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::hash::Hash;

/// Read ahead: a clock skewed by fewer commits than this is put right.
pub(crate) const LOOKAHEAD: usize = 2048;

/// What the order needs of a walked commit; the rest rides along.
pub(crate) trait Walked<Id> {
    fn id(&self) -> Id;
    fn parents(&self) -> &[Id];
}

impl<Id: Copy> Walked<Id> for (Id, Vec<Id>) {
    fn id(&self) -> Id {
        self.0
    }

    fn parents(&self) -> &[Id] {
        &self.1
    }
}

/// With the commit time the walk read, so a row needs no second read for it.
impl<Id: Copy> Walked<Id> for (Id, Vec<Id>, i64) {
    fn id(&self) -> Id {
        self.0
    }

    fn parents(&self) -> &[Id] {
        &self.1
    }
}

/// The walk's own parents: two inline, as a commit read from the object store has them.
impl<Id: Copy> Walked<Id> for (Id, smallvec::SmallVec<[Id; 2]>, i64) {
    fn id(&self) -> Id {
        self.0
    }

    fn parents(&self) -> &[Id] {
        &self.1
    }
}

pub(crate) struct AfterHead<T, Id> {
    pub(crate) item: T,
    parents: smallvec::SmallVec<[Id; 2]>,
}

impl<Id: Copy, T: Walked<Id>> Walked<Id> for AfterHead<T, Id> {
    fn id(&self) -> Id {
        self.item.id()
    }

    fn parents(&self) -> &[Id] {
        &self.parents
    }
}

pub(crate) fn merged_after_head<Id, T, I>(
    walk: I,
    head: Id,
    merge: Id,
) -> impl Iterator<Item = AfterHead<T, Id>>
where
    Id: Copy + Eq,
    T: Walked<Id>,
    I: Iterator<Item = T>,
{
    walk.map(move |item| {
        let mut parents = smallvec::SmallVec::from_slice(item.parents());
        if item.id() == head {
            parents.push(merge);
        }
        AfterHead { item, parents }
    })
}

pub(crate) struct Ordered<Id, T, I> {
    source: I,
    drained: bool,
    lookahead: usize,
    arrived: u64,
    window: HashMap<Id, (u64, T)>,
    /// Unemitted children each commit still waits for; may exist before the commit.
    waiting: HashMap<Id, usize>,
    /// Earliest arrival first; an entry that gained a child to wait for is skipped.
    ready: BinaryHeap<Reverse<(u64, Id)>>,
    /// Goes out as soon as its children have: the commit HEAD is on.
    first: Option<Id>,
    first_arrived: bool,
}

/// `source` is newest first by commit time; `first` must be in it, or all of it is read first.
pub(crate) fn in_date_order<Id, T, I>(
    source: I,
    lookahead: usize,
    first: Option<Id>,
) -> Ordered<Id, T, I>
where
    Id: Copy + Eq + Ord + Hash,
    T: Walked<Id>,
    I: Iterator<Item = T>,
{
    Ordered {
        source,
        drained: false,
        lookahead: lookahead.max(1),
        arrived: 0,
        window: HashMap::new(),
        waiting: HashMap::new(),
        ready: BinaryHeap::new(),
        first,
        first_arrived: false,
    }
}

impl<Id, T, I> Ordered<Id, T, I>
where
    Id: Copy + Eq + Ord + Hash,
    T: Walked<Id>,
    I: Iterator<Item = T>,
{
    fn fill(&mut self) {
        while !self.drained
            && (self.window.len() < self.lookahead || self.first.is_some() && !self.first_arrived)
        {
            let Some(item) = self.source.next() else {
                self.drained = true;
                return;
            };
            let id = item.id();
            for parent in item.parents() {
                *self.waiting.entry(*parent).or_insert(0) += 1;
            }
            self.first_arrived |= self.first == Some(id);
            let seq = self.arrived;
            self.arrived += 1;
            if self.waiting.get(&id).copied().unwrap_or(0) == 0 {
                self.ready.push(Reverse((seq, id)));
            }
            self.window.insert(id, (seq, item));
        }
    }

    fn is_ready(&self, id: &Id) -> bool {
        self.window.contains_key(id) && self.waiting.get(id).copied().unwrap_or(0) == 0
    }

    fn emit(&mut self, id: Id) -> Option<T> {
        let (_, item) = self.window.remove(&id)?;
        for parent in item.parents() {
            let Some(count) = self.waiting.get_mut(parent) else {
                continue;
            };
            *count = count.saturating_sub(1);
            if *count == 0
                && let Some((seq, _)) = self.window.get(parent)
            {
                self.ready.push(Reverse((*seq, *parent)));
            }
        }
        Some(item)
    }

    /// Unreachable on an acyclic history; loud and deterministic rather than lossy.
    fn unblock(&mut self) {
        tracing::error!(
            stranded = self.window.len(),
            "commit order stalled; falling back to date order for the rest"
        );
        for (id, (seq, _)) in &self.window {
            self.waiting.remove(id);
            self.ready.push(Reverse((*seq, *id)));
        }
    }
}

impl<Id, T, I> Iterator for Ordered<Id, T, I>
where
    Id: Copy + Eq + Ord + Hash,
    T: Walked<Id>,
    I: Iterator<Item = T>,
{
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            self.fill();
            if let Some(first) = self.first.filter(|first| self.is_ready(first)) {
                self.first = None;
                if let Some(emitted) = self.emit(first) {
                    return Some(emitted);
                }
            }
            let Some(Reverse((_, id))) = self.ready.pop() else {
                if self.window.is_empty() {
                    return None;
                }
                self.unblock();
                continue;
            };
            if !self.is_ready(&id) {
                continue;
            }
            if let Some(emitted) = self.emit(id) {
                return Some(emitted);
            }
        }
    }
}

/// `git log --topo-order` (`sort_in_topological_order`, graph order): Kahn's algorithm on a
/// stack, so a merged branch follows its merge in one run before the line it joined goes on.
/// Needs the whole walk before the first row: a tip's children could come last. `source` is
/// newest first; tips leave in that order, `first` ahead of them when it is one (R-164).
/// `first_parent` sorts by first parents only, as `--first-parent` does.
pub(crate) fn in_graph_order<Id, T, I>(
    source: I,
    first: Option<Id>,
    first_parent: bool,
) -> std::vec::IntoIter<T>
where
    Id: Copy + Eq + Hash,
    T: Walked<Id>,
    I: Iterator<Item = T>,
{
    let mut items: Vec<Option<T>> = source.map(Some).collect();
    let mut at = HashMap::<Id, usize>::with_capacity(items.len());
    at.extend(
        items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| item.as_ref().map(|item| (item.id(), index))),
    );
    let follow = if first_parent { 1 } else { usize::MAX };
    let mut children = vec![0_usize; items.len()];
    for item in items.iter().flatten() {
        for parent in item.parents().iter().take(follow) {
            if let Some(&index) = at.get(parent) {
                children[index] += 1;
            }
        }
    }
    let mut stack: Vec<usize> = (0..items.len())
        .rev()
        .filter(|&index| children[index] == 0)
        .collect();
    if let Some(head) = first.and_then(|first| at.get(&first).copied())
        && let Some(position) = stack.iter().position(|&index| index == head)
    {
        stack.remove(position);
        stack.push(head);
    }
    let mut out = Vec::with_capacity(items.len());
    while let Some(index) = stack.pop() {
        let Some(item) = items[index].take() else {
            continue;
        };
        for parent in item.parents().iter().take(follow) {
            if let Some(&parent) = at.get(parent) {
                children[parent] -= 1;
                if children[parent] == 0 {
                    stack.push(parent);
                }
            }
        }
        out.push(item);
    }
    if out.len() < items.len() {
        tracing::error!(
            stranded = items.len() - out.len(),
            "commit order stalled; the rest goes out in walk order"
        );
        out.extend(items.into_iter().flatten());
    }
    out.into_iter()
}

pub(crate) fn in_graph_order_streamed<Id, T, I, S>(
    source: I,
    first: Option<Id>,
    first_parent: bool,
    settled: S,
) -> GraphOrdered<Id, T, I, S>
where
    Id: Copy + Eq + Hash,
    T: Walked<Id>,
    I: Iterator<Item = T>,
    S: FnMut(&Id) -> bool,
{
    GraphOrdered {
        source,
        settled,
        drained: false,
        follow: if first_parent { 1 } else { usize::MAX },
        arrived: 0,
        nodes: HashMap::new(),
        tips: VecDeque::new(),
        stack: Vec::new(),
        first,
        first_decided: false,
        left: 0,
        stranded: None,
    }
}

struct Node<T> {
    seq: u64,
    item: Option<T>,
    children: usize,
    waiting: usize,
}

impl<T> Default for Node<T> {
    fn default() -> Self {
        Self {
            seq: 0,
            item: None,
            children: 0,
            waiting: 0,
        }
    }
}

pub(crate) struct GraphOrdered<Id, T, I, S> {
    source: I,
    settled: S,
    drained: bool,
    follow: usize,
    arrived: u64,
    nodes: HashMap<Id, Node<T>>,
    tips: VecDeque<Id>,
    stack: Vec<Id>,
    first: Option<Id>,
    first_decided: bool,
    left: usize,
    stranded: Option<std::vec::IntoIter<T>>,
}

impl<Id, T, I, S> GraphOrdered<Id, T, I, S>
where
    Id: Copy + Eq + Hash,
    T: Walked<Id>,
    I: Iterator<Item = T>,
    S: FnMut(&Id) -> bool,
{
    fn pull(&mut self) {
        let Some(item) = self.source.next() else {
            self.drained = true;
            return;
        };
        for parent in item.parents().iter().take(self.follow) {
            let node = self.nodes.entry(*parent).or_default();
            node.children += 1;
            node.waiting += 1;
        }
        let id = item.id();
        let seq = self.arrived;
        self.arrived += 1;
        let node = self.nodes.entry(id).or_default();
        node.seq = seq;
        node.item = Some(item);
        if node.children == 0 {
            self.tips.push_back(id);
        }
        self.left += 1;
    }

    fn known(&mut self, id: &Id) -> bool {
        self.drained || (self.settled)(id)
    }

    fn has_arrived(&self, id: &Id) -> bool {
        self.nodes.get(id).is_some_and(|node| node.item.is_some())
    }

    fn decide_first(&mut self) -> bool {
        let Some(first) = self.first else {
            return true;
        };
        if !self.has_arrived(&first) {
            return self.drained;
        }
        let childless = self
            .nodes
            .get(&first)
            .is_some_and(|node| node.children == 0);
        if childless {
            if !self.known(&first) {
                return false;
            }
            self.stack.push(first);
        }
        true
    }

    fn next_tip(&mut self) -> Option<Option<Id>> {
        while let Some(id) = self.tips.front() {
            if self
                .nodes
                .get(id)
                .is_some_and(|node| node.item.is_some() && node.children == 0)
            {
                break;
            }
            self.tips.pop_front();
        }
        let &id = self.tips.front()?;
        if !self.known(&id) {
            return Some(None);
        }
        self.tips.pop_front();
        Some(Some(id))
    }

    fn frees_only_settled(&mut self, top: &Id) -> bool {
        let Some(item) = self.nodes.get(top).and_then(|node| node.item.as_ref()) else {
            return false;
        };
        let parents: smallvec::SmallVec<[Id; 4]> =
            item.parents().iter().take(self.follow).copied().collect();
        for (at, parent) in parents.iter().enumerate() {
            if parents[..at].contains(parent) {
                continue;
            }
            let times = parents.iter().filter(|other| *other == parent).count();
            let waiting = self.nodes.get(parent).map_or(0, |node| node.waiting);
            if waiting <= times && !self.known(parent) {
                return false;
            }
        }
        true
    }

    fn emit(&mut self, top: Id) -> Option<T> {
        let item = self.nodes.remove(&top)?.item?;
        self.left -= 1;
        for parent in item.parents().iter().take(self.follow) {
            if let Some(node) = self.nodes.get_mut(parent) {
                node.waiting = node.waiting.saturating_sub(1);
                if node.waiting == 0 {
                    self.stack.push(*parent);
                }
            }
        }
        Some(item)
    }

    fn strand(&mut self) {
        tracing::error!(
            stranded = self.left,
            "commit order stalled; the rest goes out in walk order"
        );
        let mut rest: Vec<(u64, T)> = self
            .nodes
            .drain()
            .filter_map(|(_, node)| node.item.map(|item| (node.seq, item)))
            .collect();
        rest.sort_by_key(|(seq, _)| *seq);
        self.left = 0;
        self.stranded = Some(
            rest.into_iter()
                .map(|(_, item)| item)
                .collect::<Vec<_>>()
                .into_iter(),
        );
    }
}

impl<Id, T, I, S> Iterator for GraphOrdered<Id, T, I, S>
where
    Id: Copy + Eq + Hash,
    T: Walked<Id>,
    I: Iterator<Item = T>,
    S: FnMut(&Id) -> bool,
{
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(rest) = &mut self.stranded {
                return rest.next();
            }
            if !self.first_decided {
                if self.decide_first() {
                    self.first_decided = true;
                } else {
                    self.pull();
                }
                continue;
            }
            let Some(&top) = self.stack.last() else {
                match self.next_tip() {
                    Some(Some(tip)) => self.stack.push(tip),
                    Some(None) => self.pull(),
                    None if !self.drained => self.pull(),
                    None if self.left == 0 => return None,
                    None => self.strand(),
                }
                continue;
            };
            if !self.has_arrived(&top) {
                if self.drained {
                    self.stack.pop();
                } else {
                    self.pull();
                }
                continue;
            }
            if !self.frees_only_settled(&top) {
                self.pull();
                continue;
            }
            self.stack.pop();
            if let Some(item) = self.emit(top) {
                return Some(item);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::in_date_order as order;

    #[test]
    fn a_merge_in_progress_comes_after_head_in_both_orders() {
        let commits: Vec<(u32, Vec<u32>)> =
            vec![(9, vec![1]), (5, vec![2]), (2, vec![1]), (1, vec![])];
        let date: Vec<u32> = order(
            super::merged_after_head(commits.clone().into_iter(), 2, 9),
            16,
            Some(2),
        )
        .map(|ordered| ordered.item.0)
        .collect();
        let graph: Vec<u32> = super::in_graph_order(
            super::merged_after_head(commits.into_iter(), 2, 9),
            Some(2),
            false,
        )
        .map(|ordered| ordered.item.0)
        .collect();
        for order in [date, graph] {
            let at = |id: u32| order.iter().position(|seen| *seen == id);
            assert!(at(2) < at(9), "{order:?}");
        }
    }
    use std::collections::HashSet;

    fn run(commits: &[(u32, &[u32])], lookahead: usize) -> Vec<u32> {
        run_first(commits, lookahead, None)
    }

    fn run_first(commits: &[(u32, &[u32])], lookahead: usize, first: Option<u32>) -> Vec<u32> {
        let source = commits
            .iter()
            .map(|(id, parents)| (*id, parents.to_vec()))
            .collect::<Vec<_>>();
        order(source.into_iter(), lookahead, first)
            .map(|(id, _)| id)
            .collect()
    }

    fn is_topological(order: &[u32], commits: &[(u32, &[u32])]) -> bool {
        let position = |id: u32| order.iter().position(|seen| *seen == id);
        commits.iter().all(|(id, parents)| {
            parents
                .iter()
                .all(|parent| match (position(*id), position(*parent)) {
                    (Some(child), Some(parent)) => child < parent,
                    _ => true,
                })
        })
    }

    /// main: 8 -- 6 -- 4 -- 2 -- 1, side: 7 -- 5 -- 3, merged by 8. The id is the date.
    const INTERLEAVED: &[(u32, &[u32])] = &[
        (8, &[6, 7]),
        (7, &[5]),
        (6, &[4]),
        (5, &[3]),
        (4, &[2]),
        (3, &[2]),
        (2, &[1]),
        (1, &[]),
    ];

    #[test]
    fn a_straight_line_comes_out_untouched() {
        let line: &[(u32, &[u32])] = &[(4, &[3]), (3, &[2]), (2, &[1]), (1, &[])];
        assert_eq!(run(line, 16), vec![4, 3, 2, 1]);
    }

    /// Lines that lived side by side stay side by side: every edge as short as it can be.
    #[test]
    fn lines_that_lived_at_the_same_time_stay_in_date_order() {
        assert_eq!(run(INTERLEAVED, 16), vec![8, 7, 6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn a_parent_dated_after_its_child_still_comes_after_it() {
        let skewed: &[(u32, &[u32])] = &[(4, &[]), (3, &[4]), (2, &[3]), (1, &[])];
        let order = run(skewed, 16);
        assert_eq!(order, vec![2, 3, 4, 1]);
        assert!(is_topological(&order, skewed));
    }

    #[test]
    fn a_merge_is_never_emitted_after_the_branch_it_joins() {
        let order = run(INTERLEAVED, 16);
        assert!(is_topological(&order, INTERLEAVED), "{order:?}");
    }

    #[test]
    fn every_commit_is_emitted_exactly_once() {
        let skewed: &[(u32, &[u32])] = &[(4, &[]), (3, &[4]), (2, &[3]), (1, &[])];
        for lookahead in [1, 2, 3, 8, 64] {
            for commits in [INTERLEAVED, skewed] {
                let order = run(commits, lookahead);
                let unique: HashSet<u32> = order.iter().copied().collect();
                assert_eq!(unique.len(), commits.len(), "lookahead {lookahead}");
                assert_eq!(order.len(), commits.len(), "lookahead {lookahead}");
            }
        }
    }

    #[test]
    fn an_octopus_merge_comes_out_in_date_order() {
        let octopus: &[(u32, &[u32])] = &[
            (9, &[8, 6, 4]),
            (8, &[7]),
            (7, &[2]),
            (6, &[5]),
            (5, &[2]),
            (4, &[3]),
            (3, &[2]),
            (2, &[1]),
            (1, &[]),
        ];
        let order = run(octopus, 16);
        assert_eq!(order, vec![9, 8, 7, 6, 5, 4, 3, 2, 1]);
        assert!(is_topological(&order, octopus));
    }

    #[test]
    fn several_tips_come_out_newest_first() {
        let forest: &[(u32, &[u32])] = &[(4, &[2]), (3, &[1]), (2, &[]), (1, &[])];
        assert_eq!(run(forest, 16), vec![4, 3, 2, 1]);
    }

    #[test]
    fn the_commit_asked_for_first_comes_first_when_nothing_above_it_waits() {
        let two: &[(u32, &[u32])] = &[(5, &[3]), (4, &[2]), (3, &[1]), (2, &[1]), (1, &[])];
        assert_eq!(run_first(two, 16, Some(4)), vec![4, 5, 3, 2, 1]);
    }

    #[test]
    fn the_commit_asked_for_first_still_comes_after_its_children() {
        let behind: &[(u32, &[u32])] = &[(5, &[3]), (4, &[1]), (3, &[1]), (1, &[])];
        let order = run_first(behind, 16, Some(3));
        assert_eq!(order, vec![5, 3, 4, 1]);
        assert!(is_topological(&order, behind));
    }

    #[test]
    fn the_commit_asked_for_first_comes_first_however_far_down_its_date_puts_it() {
        let far: &[(u32, &[u32])] = &[(9, &[8]), (8, &[7]), (7, &[]), (2, &[1]), (1, &[])];
        assert_eq!(run_first(far, 2, Some(2)), vec![2, 9, 8, 7, 1]);
    }

    #[test]
    fn an_empty_stream_ends_at_once() {
        assert!(run(&[], 16).is_empty());
    }
}

#[cfg(test)]
mod graph_order_tests {
    use super::in_graph_order_streamed;

    fn in_graph_order(
        source: impl Iterator<Item = (u32, Vec<u32>)>,
        first: Option<u32>,
        first_parent: bool,
    ) -> std::vec::IntoIter<(u32, Vec<u32>)> {
        let source: Vec<_> = source.collect();
        let whole: Vec<_> =
            super::in_graph_order(source.clone().into_iter(), first, first_parent).collect();
        let streamed: Vec<_> =
            in_graph_order_streamed(source.into_iter(), first, first_parent, |_| false).collect();
        assert_eq!(streamed, whole);
        whole.into_iter()
    }

    /// `(id, parents)` newest first by date, as the walk hands them over; the id is the date.
    fn run(commits: &[(u32, &[u32])], first: Option<u32>) -> Vec<u32> {
        let source: Vec<(u32, Vec<u32>)> = commits
            .iter()
            .map(|(id, parents)| (*id, parents.to_vec()))
            .collect();
        in_graph_order(source.into_iter(), first, false)
            .map(|(id, _)| id)
            .collect()
    }

    fn dates<'a>(commits: &[(u32, &'a [u32])]) -> Vec<(u32, &'a [u32])> {
        let mut sorted = commits.to_vec();
        sorted.sort_by_key(|a| std::cmp::Reverse(a.0));
        sorted
    }

    /// `git help rev-list`, --topo-order: lines 1-2-4-7 and 1-3-5-6-8, 7 merged into 8.
    #[test]
    fn the_example_of_git_help_rev_list() {
        let first_parent_low = dates(&[
            (8, &[6, 7]),
            (7, &[4]),
            (6, &[5]),
            (5, &[3]),
            (4, &[2]),
            (3, &[1]),
            (2, &[1]),
            (1, &[]),
        ]);
        assert_eq!(run(&first_parent_low, None), vec![8, 7, 4, 2, 6, 5, 3, 1]);
        let first_parent_high = dates(&[
            (8, &[7, 6]),
            (7, &[4]),
            (6, &[5]),
            (5, &[3]),
            (4, &[2]),
            (3, &[1]),
            (2, &[1]),
            (1, &[]),
        ]);
        assert_eq!(run(&first_parent_high, None), vec![8, 6, 5, 3, 7, 4, 2, 1]);
    }

    /// The merged branch is older than the main line's commits: it still comes right after
    /// the merge, all of it, before the main line goes on.
    #[test]
    fn a_merged_branch_follows_its_merge_in_one_run() {
        let history = dates(&[
            (9, &[8, 3]),
            (8, &[7]),
            (7, &[6]),
            (6, &[1]),
            (3, &[2]),
            (2, &[1]),
            (1, &[]),
        ]);
        assert_eq!(run(&history, None), vec![9, 3, 2, 8, 7, 6, 1]);
    }

    /// master merges bugfix, which had merged master in before.
    #[test]
    fn a_chain_of_merges_back_and_forth() {
        let history = dates(&[
            (10, &[8, 9]),
            (9, &[7, 6]),
            (8, &[6]),
            (7, &[5]),
            (6, &[4]),
            (5, &[4]),
            (4, &[]),
        ]);
        assert_eq!(run(&history, None), vec![10, 9, 7, 5, 8, 6, 4]);
    }

    #[test]
    fn an_octopus_shows_its_last_parent_first() {
        let history = dates(&[(9, &[8, 6, 4]), (8, &[2]), (6, &[2]), (4, &[2]), (2, &[])]);
        assert_eq!(run(&history, None), vec![9, 4, 6, 8, 2]);
    }

    /// Tips newest first; a branch with no common history keeps to itself.
    #[test]
    fn several_tips_and_an_unrelated_root() {
        let history = dates(&[
            (7, &[3]),
            (6, &[5]),
            (5, &[]),
            (4, &[3]),
            (3, &[1]),
            (1, &[]),
        ]);
        assert_eq!(run(&history, None), vec![7, 6, 5, 4, 3, 1]);
    }

    /// Tips of the same date keep the walk's order, so the graph does not jump between loads.
    #[test]
    fn tips_of_one_date_keep_the_order_they_arrived_in() {
        let source = vec![(2, vec![1]), (3, vec![1]), (1, vec![])];
        let order: Vec<u32> = in_graph_order(source.into_iter(), None, false)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(order, vec![2, 3, 1]);
    }

    /// HEAD goes first when no commit above it waits (R-164).
    #[test]
    fn the_commit_asked_for_first_leads_when_it_is_a_tip() {
        let history = dates(&[(5, &[3]), (4, &[2]), (3, &[1]), (2, &[1]), (1, &[])]);
        assert_eq!(run(&history, Some(4)), vec![4, 2, 5, 3, 1]);
        assert_eq!(
            run(&history, Some(3)),
            vec![5, 3, 4, 2, 1],
            "3 has a child: git's order"
        );
    }

    #[test]
    fn nothing_in_nothing_out() {
        assert!(run(&[], None).is_empty());
    }
}
