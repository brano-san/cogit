use crate::{DiffRow, FileDiff, FileDiffEntry, Hunk, MoveScope};
use std::collections::HashMap;

/// Cogit's own floor: a line or two that match are coincidence more often than a move.
/// Git's default mode has none, only the letters-and-digits rule below.
pub const MIN_MOVED_LINES: usize = 3;

/// Git's `COLOR_MOVED_MIN_ALNUM_COUNT`: a block with fewer letters and digits is braces
/// and blank lines that happen to repeat.
pub const MIN_MOVED_ALNUM: usize = 20;

/// Marks deletions and additions that carry the same lines, so a function moved across a
/// file reads as one fact instead of two blocks of noise.
pub fn detect_moves(diff: &mut FileDiff) {
    let FileDiff::Text { hunks, .. } = diff else {
        return;
    };
    let mut runs = Runs::default();
    runs.collect(hunks, 0, false);
    for pair in runs.pairs(0, false) {
        mark(hunks, pair, MoveScope::WithinFile);
    }
}

/// The second pass, over a whole batch: a block that left one file for another cannot be
/// seen from inside either of them.
///
/// It also renumbers what the per-file pass found. Each file numbers its own moves from
/// zero, so without this two unrelated moves in two files would share an identifier and
/// the UI would draw them as one pair.
pub fn link_moves_across_files(entries: &mut [FileDiffEntry]) {
    let next_id = renumber(entries);
    if entries.len() < 2 {
        return;
    }
    let mut runs = Runs::default();
    for (file, entry) in entries.iter().enumerate() {
        if let FileDiff::Text { hunks, .. } = &entry.diff {
            runs.collect(hunks, file, true);
        }
    }
    for pair in runs.pairs(next_id, true) {
        if let FileDiff::Text { hunks, .. } = &mut entries[pair.file].diff {
            mark(hunks, pair, MoveScope::AcrossFiles);
        }
    }
}

#[derive(Clone, Copy)]
struct Block {
    file: usize,
    hunk: usize,
    row: usize,
    len: usize,
    id: u32,
    deletes: bool,
}

fn mark(hunks: &mut [Hunk], block: Block, scope: MoveScope) {
    for row in &mut hunks[block.hunk].rows[block.row..block.row + block.len] {
        set(row, block.id, block.deletes, scope);
    }
}

struct Run {
    file: usize,
    hunk: usize,
    row: usize,
    lines: std::ops::Range<usize>,
}

impl Run {
    fn block(&self, offset: usize, len: usize, id: u32, deletes: bool) -> Block {
        Block {
            file: self.file,
            hunk: self.hunk,
            row: self.row + offset,
            len,
            id,
            deletes,
        }
    }
}

#[derive(Default)]
struct Runs<'a> {
    deleted: Vec<Run>,
    inserted: Vec<Run>,
    old_lines: Vec<&'a str>,
    new_lines: Vec<&'a str>,
}

fn changed(row: &DiffRow, across: bool) -> Option<(bool, &str)> {
    let (deletes, text) = match row {
        DiffRow::Delete { text, move_id, .. } if !across || move_id.is_none() => (true, text),
        DiffRow::Insert { text, move_id, .. } if !across || move_id.is_none() => (false, text),
        _ => return None,
    };
    let text = normalize(text);
    (!text.is_empty()).then_some((deletes, text))
}

#[derive(Default)]
struct Window {
    end: usize,
    alnum: usize,
}

impl Window {
    fn minimum(&mut self, lines: &[&str], start: usize) -> Option<usize> {
        self.end = self.end.max(start);
        while self.alnum < MIN_MOVED_ALNUM {
            self.alnum += letters(lines.get(self.end)?);
            self.end += 1;
        }
        self.alnum -= letters(lines[start]);
        Some((self.end - start).max(MIN_MOVED_LINES))
    }
}

fn anchor<'a>(lines: &[&'a str], min: usize) -> Anchor<'a> {
    let tail = lines[min - 1].as_bytes();
    let sample = &tail[..tail.len().min(32)];
    #[cfg(test)]
    tests::TAIL_BYTES.update(|n| n + sample.len());
    (std::array::from_fn(|i| lines[i]), sample)
}

type Candidate = (usize, usize, Option<usize>);
type Anchor<'a> = ([&'a str; MIN_MOVED_LINES], &'a [u8]);

const REFINE_AFTER: usize = 32;

#[derive(Default)]
struct Chain<'a> {
    first: Option<usize>,
    fourths: Vec<&'a str>,
}

impl<'a> Chain<'a> {
    fn index_fourths(&mut self, runs: &[Run], inserted: &[&'a str], candidates: &[Candidate]) {
        let mut next = self.first;
        while let Some(id) = next {
            let (i, at, link) = candidates[id];
            next = link;
            let lines = &inserted[runs[i].lines.clone()];
            let fourth = lines.get(at + MIN_MOVED_LINES).copied().unwrap_or_default();
            if self.fourths.last() != Some(&fourth) {
                self.fourths.push(fourth);
            }
        }
        self.fourths.sort_unstable();
        self.fourths.dedup();
    }
}

fn refine<'a>(
    runs: &[Run],
    inserted: &[&'a str],
    candidates: &mut [Candidate],
    first: usize,
    index: &mut HashMap<Anchor<'a>, Chain<'a>>,
) {
    let mut span = Window::default();
    let mut prior = None;
    let mut next = Some(first);
    while let Some(id) = next {
        let (i, at, link) = candidates[id];
        next = link;
        let lines = &inserted[runs[i].lines.clone()];
        if let Some((run, from)) = prior
            && run == i
            && at < span.end
        {
            for line in &lines[from..at] {
                span.alnum -= letters(line);
            }
        } else {
            span = Window::default();
        }
        prior = Some((i, at + 1));
        if let Some(min) = span.minimum(lines, at) {
            let chain = index.entry(anchor(&lines[at..], min)).or_default();
            candidates[id].2 = chain.first.replace(id);
        }
    }
}

impl<'a> Runs<'a> {
    /// Equal rows in step on both sides. A run never spans a line that stayed: the rows of each
    /// side must follow one another in one hunk, or three braces far apart pair up with three
    /// together.
    fn collect(&mut self, hunks: &'a [Hunk], file: usize, across: bool) {
        for (hunk, h) in hunks.iter().enumerate() {
            let mut row = 0;
            while row + MIN_MOVED_LINES <= h.rows.len() {
                let Some((deletes, first)) = changed(&h.rows[row], across) else {
                    row += 1;
                    continue;
                };
                let start = row;
                let mut prefix = [first; MIN_MOVED_LINES];
                row += 1;
                while row < h.rows.len()
                    && let Some((d, text)) = changed(&h.rows[row], across)
                    && d == deletes
                {
                    if let Some(slot) = prefix.get_mut(row - start) {
                        *slot = text;
                    }
                    row += 1;
                }
                if row - start < MIN_MOVED_LINES {
                    continue;
                }
                let rest = h.rows[start + MIN_MOVED_LINES..row]
                    .iter()
                    .filter_map(|r| changed(r, across).map(|(_, text)| text));
                let lines = prefix.into_iter().chain(rest);
                if !qualifies(lines.clone()) {
                    continue;
                }
                let (runs, buffer) = if deletes {
                    (&mut self.deleted, &mut self.old_lines)
                } else {
                    (&mut self.inserted, &mut self.new_lines)
                };
                let offset = buffer.len();
                buffer.reserve(row - start);
                buffer.extend(lines);
                runs.push(Run {
                    file,
                    hunk,
                    row: start,
                    lines: offset..buffer.len(),
                });
            }
        }
    }

    fn pairs(mut self, mut id: u32, across: bool) -> Vec<Block> {
        if self.deleted.is_empty() || self.inserted.is_empty() {
            return Vec::new();
        }
        if let ([old], [new]) = (self.deleted.as_slice(), self.inserted.as_slice())
            && self.old_lines == self.new_lines
        {
            if across && old.file == new.file {
                return Vec::new();
            }
            return vec![
                old.block(0, old.lines.len(), id, true),
                new.block(0, new.lines.len(), id, false),
            ];
        }
        let count = self
            .inserted
            .iter()
            .map(|run| run.lines.len() + 1 - MIN_MOVED_LINES)
            .sum::<usize>();
        let max_match = count + MIN_MOVED_LINES - 1;
        let mut heads = HashMap::new();
        let mut candidates = Vec::with_capacity(count);
        for (i, run) in self.inserted.iter().enumerate().rev() {
            for at in (0..=run.lines.len() - MIN_MOVED_LINES).rev() {
                let next = heads.insert(self.new_lines[run.lines.start + at], candidates.len());
                candidates.push((i, at, next));
            }
        }
        let mut refined = HashMap::<_, Chain<'_>>::new();
        let mut marks = Vec::new();
        for old in self.deleted {
            let lines = &self.old_lines[old.lines.clone()];
            let mut start = 0;
            let mut window = Window::default();
            while start + MIN_MOVED_LINES <= lines.len() {
                let left = &lines[start..];
                let mut candidate = heads.get(left[0]).copied();
                if candidate.is_none() && refined.is_empty() && start >= window.end {
                    start += 1;
                    continue;
                }
                let Some(mut minimum) = window.minimum(lines, start) else {
                    break;
                };
                if minimum / 2 >= max_match {
                    start += minimum - max_match;
                    window = Window::default();
                    continue;
                }
                let mut head = if candidate.is_none() && !refined.is_empty() {
                    refined.get_mut(&anchor(left, minimum))
                } else {
                    None
                };
                let mut limit = left.len();
                if let Some(chain) = head.as_deref() {
                    if !chain.fourths.is_empty()
                        && let Some(fourth) = left.get(MIN_MOVED_LINES)
                        && chain.fourths.binary_search(fourth).is_err()
                    {
                        limit = MIN_MOVED_LINES;
                    }
                    candidate = chain.first.filter(|_| minimum <= limit);
                }
                let mut best = None;
                let mut probes = 0;
                while let Some(index) = candidate {
                    #[cfg(test)]
                    tests::CANDIDATES.update(|n| n + 1);
                    let (i, at, next) = candidates[index];
                    probes += 1;
                    candidate = next;
                    let new = &self.inserted[i];
                    if let Some(chain) = head.as_deref_mut()
                        && chain.first == Some(index)
                        && self.new_lines[new.lines.start + at].is_empty()
                    {
                        chain.first = next;
                        continue;
                    }
                    if across && old.file == new.file {
                        continue;
                    }
                    let right = &self.new_lines[new.lines.start + at..new.lines.end];
                    if right.len() < minimum || left[minimum - 1] != right[minimum - 1] {
                        continue;
                    }
                    let len = left.iter().zip(right).take_while(|(a, b)| a == b).count();
                    if len >= minimum && (head.is_none() || best.is_none() || len > minimum) {
                        minimum = len;
                        best = Some((i, at, len));
                        if head.is_some() && len == limit {
                            break;
                        }
                    }
                }
                if probes >= REFINE_AFTER && self.old_lines.len() >= REFINE_AFTER {
                    if let Some(chain) = head {
                        if minimum == MIN_MOVED_LINES && chain.fourths.is_empty() {
                            chain.index_fourths(&self.inserted, &self.new_lines, &candidates);
                        }
                    } else if let Some(first) = heads.remove(left[0]) {
                        refine(
                            &self.inserted,
                            &self.new_lines,
                            &mut candidates,
                            first,
                            &mut refined,
                        );
                    }
                }
                if let Some((i, at, len)) = best {
                    let new = &self.inserted[i];
                    marks.push(old.block(start, len, id, true));
                    marks.push(new.block(at, len, id, false));
                    // An insertion already paired with an earlier deletion is the end of that move;
                    // offered again, a second copy of the block pointed at it too and the first move
                    // was left with nothing on the other side.
                    self.new_lines[new.lines.clone()][at..at + len].fill("");
                    id += 1;
                    start += len;
                    window = Window::default();
                } else {
                    start += 1;
                }
            }
        }
        marks
    }
}

/// Gives every move in the batch a number of its own and returns the next free one.
fn renumber(entries: &mut [FileDiffEntry]) -> u32 {
    let mut next: u32 = 0;
    for entry in entries.iter_mut() {
        let FileDiff::Text { hunks, .. } = &mut entry.diff else {
            continue;
        };
        let mut mapping: HashMap<u32, u32> = HashMap::new();
        for hunk in hunks.iter_mut() {
            for row in &mut hunk.rows {
                let (DiffRow::Delete { move_id, .. } | DiffRow::Insert { move_id, .. }) = row
                else {
                    continue;
                };
                let Some(local) = *move_id else { continue };
                let global = *mapping.entry(local).or_insert_with(|| {
                    let id = next;
                    next += 1;
                    id
                });
                *move_id = Some(global);
            }
        }
    }
    next
}

fn letters(text: &str) -> usize {
    #[cfg(test)]
    tests::VISITS.update(|n| n + 1);
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .take(MIN_MOVED_ALNUM)
        .count()
}

fn qualifies<'a>(mut rows: impl Iterator<Item = &'a str>) -> bool {
    let mut count = 0;
    rows.any(|text| {
        count += letters(text);
        count >= MIN_MOVED_ALNUM
    })
}

fn set(row: &mut DiffRow, id: u32, deletes: bool, scope: MoveScope) {
    match row {
        DiffRow::Delete {
            moved,
            move_id,
            move_scope,
            ..
        } if deletes => {
            *moved = true;
            *move_id = Some(id);
            *move_scope = Some(scope);
        }
        DiffRow::Insert {
            moved,
            move_id,
            move_scope,
            ..
        } if !deletes => {
            *moved = true;
            *move_id = Some(id);
            *move_scope = Some(scope);
        }
        _ => {}
    }
}

/// Indentation is ignored, as Git does: moving code usually re-indents it.
fn normalize(text: &str) -> &str {
    text.trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DiffOptions, diff_text};

    thread_local! {
        pub(super) static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub(super) static CANDIDATES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub(super) static TAIL_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn a_shared_long_tail_does_not_get_hashed_for_each_start() {
        let new = format!("{}{}\n", "  }\n".repeat(1600), "x".repeat(262144));
        for count in [4, 64] {
            let old = format!("{}old_function_header_name();\n", "}\n".repeat(count));
            let mut diff = diff_text(&old, &new, &DiffOptions::default());
            TAIL_BYTES.set(0);
            detect_moves(&mut diff);
            let bytes = TAIL_BYTES.get();
            assert!(bytes < new.len(), "{bytes} bytes hashed");
            assert_eq!(bytes == 0, count == 4);
        }
    }

    #[test]
    fn a_later_fourth_line_still_finds_a_longer_match() {
        let triple = "process(input);\nprocess(other);\nflush();\n";
        let earlier = format!("{triple}other_old();\n\n").repeat(8);
        let old = format!("{earlier}{triple}target();\n\n");
        let new = format!(
            "{triple}target();\n\n{}",
            format!("{triple}other();\n\n").repeat(100)
        );
        let new = new.replace('\n', "\n  ");
        let mut diff = diff_text(&old, &format!("  {new}"), &DiffOptions::default());
        detect_moves(&mut diff);
        let FileDiff::Text { hunks, .. } = diff else {
            panic!()
        };
        assert!(hunks.iter().flat_map(|h| &h.rows).any(|row| matches!(
            row, DiffRow::Insert { text, move_id: Some(8), .. } if text.trim() == "target();"
        )));
    }

    #[test]
    fn distinct_fourth_lines_do_not_force_a_full_scan_for_each_triple() {
        let n = 500;
        let old: String = (0..n)
            .map(|i| format!("process(input);\nprocess(other);\nflush();\nold({i});\n\n"))
            .collect();
        let new: String = (0..n)
            .map(|i| format!("  process(input);\n  process(other);\n  flush();\n  new({i});\n\n"))
            .collect();
        let mut diff = diff_text(&old, &new, &DiffOptions::default());
        CANDIDATES.set(0);
        detect_moves(&mut diff);
        let probes = CANDIDATES.get();
        assert!(probes < 12 * n, "{probes} probes");
    }

    #[test]
    fn a_shared_triple_with_a_different_fourth_line_keeps_the_shorter_move() {
        let n = 500;
        let old = "process(input);\nprocess(other);\nflush();\nold_call();\n\n".repeat(n);
        let new = "  process(input);\n  process(other);\n  flush();\n  new_call();\n\n".repeat(n);
        let mut diff = diff_text(&old, &new, &DiffOptions::default());
        CANDIDATES.set(0);
        detect_moves(&mut diff);
        let probes = CANDIDATES.get();
        let FileDiff::Text { hunks, .. } = diff else {
            panic!()
        };
        let ids: Vec<_> = hunks
            .iter()
            .flat_map(|h| &h.rows)
            .filter_map(|row| match row {
                DiffRow::Insert { move_id, .. } => *move_id,
                _ => None,
            })
            .collect();
        assert_eq!(
            ids,
            (0..n as u32).rev().flat_map(|i| [i; 3]).collect::<Vec<_>>()
        );
        assert!(probes < 12 * n, "{probes} probes");
    }

    #[test]
    fn refined_buckets_keep_the_last_longest_unclaimed_insertion() {
        let triple = "process(input);\nprocess(other);\nflush();\n";
        let old = format!("{triple}\n").repeat(100);
        let new = old
            .replace("process", "  process")
            .replace("flush", "  flush");
        let mut batch =
            [("a", old.as_str(), ""), ("b", "", &new)].map(|(path, old, new)| FileDiffEntry {
                path: path.into(),
                diff: diff_text(old, new, &DiffOptions::default()),
            });
        link_moves_across_files(&mut batch);
        let FileDiff::Text { hunks, .. } = &batch[1].diff else {
            panic!()
        };
        let ids: Vec<_> = hunks
            .iter()
            .flat_map(|h| &h.rows)
            .filter_map(|row| match row {
                DiffRow::Insert { move_id, .. } => *move_id,
                _ => None,
            })
            .collect();
        assert_eq!(ids, (0..100).rev().flat_map(|i| [i; 3]).collect::<Vec<_>>());
    }

    #[test]
    fn a_whole_indented_run_needs_no_candidate_search() {
        let old = "process(input);\nprocess(other);\nflush();\n".repeat(100);
        let new = "  process(input);\n  process(other);\n  flush();\n".repeat(100);
        let options = DiffOptions {
            word_diff: false,
            ..DiffOptions::default()
        };
        let mut diff = diff_text(&old, &new, &options);
        CANDIDATES.set(0);
        detect_moves(&mut diff);
        assert_eq!(CANDIDATES.get(), 0);
        let FileDiff::Text { hunks, .. } = diff else {
            panic!()
        };
        assert_eq!(hunks[0].rows.len(), 600);
        assert!(hunks[0].rows.iter().all(|row| matches!(
            row,
            DiffRow::Delete {
                move_id: Some(0),
                ..
            } | DiffRow::Insert {
                move_id: Some(0),
                ..
            }
        )));
    }

    #[test]
    fn repeated_heads_do_not_rescan_every_insertion() {
        let n = 500;
        let options = DiffOptions {
            word_diff: false,
            ..DiffOptions::default()
        };
        let triple = "  process(input);\n  process(other);\n  flush();\n\n";
        for (old, new) in [
            (
                triple.repeat(n),
                triple.replace("other", "none").replace("  ", " ").repeat(n),
            ),
            (triple.repeat(n), triple.replace("  ", " ").repeat(n)),
            (
                format!("{}old_function_header_name();\n", "}\n".repeat(n)),
                format!("{}  new_function_header_name();\n", "  }\n".repeat(n)),
            ),
        ] {
            let mut diff = diff_text(&old, &new, &options);
            CANDIDATES.set(0);
            detect_moves(&mut diff);
            let probes = CANDIDATES.get();
            assert!(probes <= 10 * n, "{probes} probes");
        }
    }

    #[test]
    fn late_letters_need_linear_work_for_absent_and_short_candidates() {
        let n = 2_000;
        let old = format!("{}abcdefghijklmnopqrst\n", "}\n".repeat(n));
        let options = DiffOptions {
            word_diff: false,
            ..DiffOptions::default()
        };
        let entry = |path: &str, old: &str, new: &str| FileDiffEntry {
            path: path.into(),
            diff: diff_text(old, new, &options),
        };
        for prefix in ["", "  }\n"] {
            let new = format!("{prefix}let result = value;\nreturn result;\nnext_step();\n");
            let mut one = diff_text(&old, &new, &options);
            let mut two = [entry("a", &old, ""), entry("b", "", &new)];
            VISITS.set(0);
            CANDIDATES.set(0);
            detect_moves(&mut one);
            let within = VISITS.replace(0);
            link_moves_across_files(&mut two);
            let across = VISITS.get();
            assert!(CANDIDATES.get() <= 8);
            for visits in [within, across] {
                assert!(visits <= 4 * n, "{prefix:?} took {visits} line visits");
            }
        }
    }
}
