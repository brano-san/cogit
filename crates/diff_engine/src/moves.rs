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
        let count = self
            .inserted
            .iter()
            .map(|run| run.lines.len() + 1 - MIN_MOVED_LINES)
            .sum();
        let mut heads = HashMap::new();
        let mut candidates = Vec::with_capacity(count);
        for (i, run) in self.inserted.iter().enumerate().rev() {
            for at in (0..=run.lines.len() - MIN_MOVED_LINES).rev() {
                let next = heads.insert(self.new_lines[run.lines.start + at], candidates.len());
                candidates.push((i, at, next));
            }
        }
        let mut marks = Vec::new();
        for old in self.deleted {
            let lines = &self.old_lines[old.lines.clone()];
            let mut start = 0;
            let mut end = 0;
            let mut alnum = 0;
            'starts: while start + MIN_MOVED_LINES <= lines.len() {
                let left = &lines[start..];
                let mut candidate = heads.get(left[0]).copied();
                let mut best = None;
                if candidate.is_some() {
                    end = end.max(start);
                    while alnum < MIN_MOVED_ALNUM {
                        let Some(text) = lines.get(end) else {
                            break 'starts;
                        };
                        alnum += letters(text);
                        end += 1;
                    }
                }
                let mut minimum = end.saturating_sub(start).max(MIN_MOVED_LINES);
                while let Some(index) = candidate {
                    let (i, at, next) = candidates[index];
                    candidate = next;
                    let new = &self.inserted[i];
                    if across && old.file == new.file {
                        continue;
                    }
                    let right = &self.new_lines[new.lines.start + at..new.lines.end];
                    if right.len() < minimum || left[minimum - 1] != right[minimum - 1] {
                        continue;
                    }
                    let len = left.iter().zip(right).take_while(|(a, b)| a == b).count();
                    if len >= minimum {
                        minimum = len;
                        best = Some((i, at, len));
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
                    alnum = 0;
                } else {
                    if start < end {
                        alnum -= letters(left[0]);
                    }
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
            detect_moves(&mut one);
            let within = VISITS.replace(0);
            link_moves_across_files(&mut two);
            let across = VISITS.get();
            for visits in [within, across] {
                assert!(visits <= 4 * n, "{prefix:?} took {visits} line visits");
            }
        }
    }
}
