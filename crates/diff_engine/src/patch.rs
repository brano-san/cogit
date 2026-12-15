use crate::{DiffRow, Hunk};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PatchRequest {
    pub path: String,
    pub hunks: Vec<Hunk>,
    pub selected_deletes: Vec<u32>,
    pub selected_inserts: Vec<u32>,
}

/// How the patch goes on, and which sides of the diff exist as files.
///
/// A selection is cut from the diff on screen. Applied forward (Stage) the patch must match
/// the old side, so an unselected deletion stays as context and an unselected insertion is
/// left out. Applied in reverse (Unstage, Discard) it must match the new side, where it is
/// the other way round.
#[derive(Debug, Clone, Copy)]
pub struct PatchShape {
    pub reverse: bool,
    pub old_exists: bool,
    pub new_exists: bool,
    /// Octal mode of the file the patch creates (`0o100755`): written in a `diff --git`
    /// header, since a bare `--- /dev/null` patch makes a regular file.
    pub new_mode: Option<u32>,
}

/// The two files the diff was cut from, as they are now and as git holds them — the working
/// file cleaned as `git add` would store it. The patch is written in their own lines and
/// endings: with whitespace ignored a context line differs between the sides, only the side
/// the patch goes onto has the text `git apply` will look for, and a mixed file has no one
/// ending to put back.
#[derive(Debug, Clone, Copy)]
pub struct PatchSides<'a> {
    pub old: &'a [u8],
    pub new: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchError {
    NothingSelected,
    /// The file is not the one the diff was cut from any more.
    Stale,
    /// A line the patch carries is not UTF-8.
    NotUtf8,
    /// A line holds a lone CR. The diff numbers lines as git does, but a patch that carries
    /// a CR mid-line is not one to trust with the user's file: it is staged whole.
    BareCarriageReturn,
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NothingSelected => "nothing selected",
            Self::Stale => "the file changed since its diff was shown: look at it again first",
            Self::NotUtf8 => "a selected line is not valid UTF-8: stage it whole instead",
            Self::BareCarriageReturn => {
                "a line holds a lone CR, which git does not count as a line break: stage it whole instead"
            }
        })
    }
}

impl std::error::Error for PatchError {}

/// Whether a line of the diff holds bytes that were not UTF-8. The viewer shows each one
/// as a stand-in character (see `text::decode`); a patch would write the stand-in into the
/// file instead of the byte, so such a file is staged whole, never line by line.
#[must_use]
pub fn carries_undecoded_bytes(request: &PatchRequest) -> bool {
    request.hunks.iter().flat_map(|hunk| &hunk.rows).any(|row| {
        let text = match row {
            DiffRow::Context { text, .. }
            | DiffRow::Delete { text, .. }
            | DiffRow::Insert { text, .. } => text,
        };
        text.chars().any(|c| ('\u{F780}'..='\u{F7FF}').contains(&c))
    })
}

/// One line of a side as the diff numbered it; `ending` is empty on a last line without one.
#[derive(Debug, Clone, Copy)]
struct Line<'a>(&'a [u8]);

impl<'a> Line<'a> {
    fn ending(self) -> &'static str {
        if self.0.ends_with(b"\r\n") {
            "\r\n"
        } else if self.0.ends_with(b"\n") {
            "\n"
        } else {
            ""
        }
    }

    fn body(self) -> &'a [u8] {
        &self.0[..self.0.len() - self.ending().len()]
    }
}

/// Split where the diff split, after CRLF and LF; a lone CR is refused.
fn split_lines(bytes: &[u8]) -> Result<Vec<Line<'_>>, PatchError> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, &byte) in bytes.iter().enumerate() {
        if byte == b'\r' && bytes.get(at + 1) != Some(&b'\n') {
            return Err(PatchError::BareCarriageReturn);
        }
        if byte == b'\n' {
            if start == 0 {
                lines.reserve(crate::text::line_capacity(bytes));
            }
            lines.push(Line(&bytes[start..=at]));
            start = at + 1;
        }
    }
    if start < bytes.len() {
        lines.push(Line(&bytes[start..]));
    }
    Ok(lines)
}

/// Whether the hunks are a diff of these very sides: each line a row names is that line,
/// and the lines between the rows pair up one to one. A selection cut from an older diff
/// otherwise lands on other lines, silently where the patch has no context to miss.
struct Walk<'s, 'a> {
    old: &'s [Line<'a>],
    new: &'s [Line<'a>],
    o: usize,
    n: usize,
}

impl Walk<'_, '_> {
    /// Lines no row names: the same on both sides, as a whitespace option compared them.
    fn unchanged(&mut self, count: usize) -> Option<()> {
        for _ in 0..count {
            let (a, b) = (self.old.get(self.o)?, self.new.get(self.n)?);
            (a.0 == b.0 || alike(a.body(), b.body())).then_some(())?;
            self.o += 1;
            self.n += 1;
        }
        Some(())
    }

    fn row(&mut self, row: &DiffRow) -> Option<()> {
        match row {
            DiffRow::Context { old, new, text, .. } => {
                let gap = (*old as usize).checked_sub(1 + self.o)?;
                ((*new as usize).checked_sub(1 + self.n)? == gap).then_some(())?;
                self.unchanged(gap)?;
                (self.old.get(self.o)?.body() == text.as_bytes()).then_some(())?;
                alike(self.new.get(self.n)?.body(), text.as_bytes()).then_some(())?;
                self.o += 1;
                self.n += 1;
            }
            DiffRow::Delete { old, text, .. } => {
                self.unchanged((*old as usize).checked_sub(1 + self.o)?)?;
                (self.old.get(self.o)?.body() == text.as_bytes()).then_some(())?;
                self.o += 1;
            }
            DiffRow::Insert { new, text, .. } => {
                self.unchanged((*new as usize).checked_sub(1 + self.n)?)?;
                (self.new.get(self.n)?.body() == text.as_bytes()).then_some(())?;
                self.n += 1;
            }
        }
        Some(())
    }

    fn rest(&mut self) -> Option<()> {
        let left = self.old.len() - self.o;
        (self.new.len() - self.n == left).then_some(())?;
        self.unchanged(left)
    }
}

fn alike(a: &[u8], b: &[u8]) -> bool {
    if a == b {
        return true;
    }
    let a = String::from_utf8_lossy(a);
    let b = String::from_utf8_lossy(b);
    let visible = |c: &char| !c.is_whitespace();
    a.chars().filter(visible).eq(b.chars().filter(visible))
}

/// Line `number` (from 1) of a side: its text and its ending.
fn line<'a>(side: &[Line<'a>], number: u32) -> Result<(&'a str, &'a str), PatchError> {
    let line = number
        .checked_sub(1)
        .and_then(|index| side.get(index as usize))
        .ok_or(PatchError::Stale)?;
    let text = std::str::from_utf8(line.body()).map_err(|_| PatchError::NotUtf8)?;
    Ok((text, line.ending()))
}

fn patch_path(prefix: char, path: &str) -> String {
    if !path.contains(['\t', '\n', '\r']) {
        return format!("{prefix}/{path}");
    }
    let mut quoted = String::with_capacity(path.len() + 5);
    quoted.extend(['"', prefix, '/']);
    for ch in path.chars() {
        match ch {
            '\t' => quoted.push_str("\\t"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '"' | '\\' => quoted.extend(['\\', ch]),
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

/// Only the selected lines. The envelope stays LF; each content line keeps the ending it
/// has on its own side, or `git apply` rewrites every line (INV-08).
pub fn build_patch(
    request: &PatchRequest,
    shape: PatchShape,
    sides: PatchSides<'_>,
) -> Result<String, PatchError> {
    if request.selected_deletes.is_empty() && request.selected_inserts.is_empty() {
        return Err(PatchError::NothingSelected);
    }
    let old_lines = split_lines(sides.old)?;
    let new_lines = split_lines(sides.new)?;
    let request = &unfold_open_end(request, &old_lines, &new_lines);
    let deletes: HashSet<u32> = request.selected_deletes.iter().copied().collect();
    let inserts: HashSet<u32> = request.selected_inserts.iter().copied().collect();
    let mut walk = Walk {
        old: &old_lines,
        new: &new_lines,
        o: 0,
        n: 0,
    };
    let fits =
        (request.hunks.iter().flat_map(|hunk| &hunk.rows)).all(|row| walk.row(row).is_some());
    if !fits || walk.rest().is_none() {
        return Err(PatchError::Stale);
    }

    let mut body = String::new();
    let (mut pre_total, mut post_total) = (0_u32, 0_u32);
    // New minus old line numbers past every hunk so far, carried or not: it places a hunk
    // on the side it has no lines on.
    let mut offset = 0_i64;
    // Post minus pre over the hunks this patch carries so far: how far the side being
    // written has moved by the time the next hunk lands.
    let mut applied = 0_i64;

    for hunk in &request.hunks {
        let (old_from, new_from) = if hunk.old_lines > 0 {
            let old = i64::from(hunk.old_start) - 1;
            (old, old + offset)
        } else {
            let new = i64::from(hunk.new_start.max(1)) - 1;
            (new - offset, new)
        };
        offset += i64::from(hunk.new_lines) - i64::from(hunk.old_lines);

        let mut lines: Vec<(char, &str, &str)> = Vec::with_capacity(hunk.rows.len());
        let (mut pre, mut post) = (0_u32, 0_u32);
        let mut changed = false;
        for row in &hunk.rows {
            let (marker, (text, ending)) = match row {
                // The side the patch goes onto: its text is what `git apply` matches.
                DiffRow::Context { old, new, .. } => (
                    ' ',
                    if shape.reverse {
                        line(&new_lines, *new)?
                    } else {
                        line(&old_lines, *old)?
                    },
                ),
                DiffRow::Delete { old, .. } => {
                    if deletes.contains(old) {
                        changed = true;
                        ('-', line(&old_lines, *old)?)
                    } else if shape.reverse {
                        continue;
                    } else {
                        (' ', line(&old_lines, *old)?)
                    }
                }
                DiffRow::Insert { new, .. } => {
                    if inserts.contains(new) {
                        changed = true;
                        ('+', line(&new_lines, *new)?)
                    } else if shape.reverse {
                        (' ', line(&new_lines, *new)?)
                    } else {
                        continue;
                    }
                }
            };
            if marker != '+' {
                pre += 1;
            }
            if marker != '-' {
                post += 1;
            }
            lines.push((marker, text, ending));
        }
        if !changed {
            continue;
        }
        let lines = close_open_ends(lines);

        let (pre_from, post_from) = if shape.reverse {
            (new_from - applied, new_from)
        } else {
            (old_from, old_from + applied)
        };
        // A side with no lines names the line it comes after, as git writes it.
        let pre_start = pre_from + i64::from(pre > 0);
        let post_start = post_from + i64::from(post > 0);
        use std::fmt::Write;
        let _ = writeln!(body, "@@ -{pre_start},{pre} +{post_start},{post} @@");
        for (marker, text, ending) in lines {
            body.push(marker);
            body.push_str(text);
            if ending.is_empty() {
                body.push_str("\n\\ No newline at end of file\n");
            } else {
                body.push_str(ending);
            }
        }
        applied += i64::from(post) - i64::from(pre);
        pre_total += pre;
        post_total += post;
    }

    if body.is_empty() {
        return Err(PatchError::NothingSelected);
    }
    // `/dev/null` means the file is not there on that side: not before the patch when it
    // does not exist yet, not after it when every one of its lines goes.
    let from = patch_path('a', &request.path);
    let to = patch_path('b', &request.path);
    let created = !shape.old_exists && pre_total == 0;
    let header = match shape.new_mode {
        Some(mode) if created && !shape.reverse => {
            format!("diff --git {from} {to}\nnew file mode {mode:o}\n")
        }
        _ => String::new(),
    };
    let from = if created { "/dev/null" } else { &from };
    let to = if !shape.new_exists && post_total == 0 {
        "/dev/null"
    } else {
        &to
    };
    Ok(format!("{header}--- {from}\n+++ {to}\n{body}"))
}

/// The diff shows a missing final newline as an empty row past the end of the side that
/// has the newline. The patch needs it as git sees it. With the open line as context, that
/// line is deleted and inserted again with the other ending, selected with the empty row.
/// With the open line changed anyway, its own row carries its ending and the empty row goes.
fn unfold_open_end<'a>(
    request: &'a PatchRequest,
    old: &[Line<'_>],
    new: &[Line<'_>],
) -> std::borrow::Cow<'a, PatchRequest> {
    let request = std::borrow::Cow::Borrowed(request);
    let open = |side: &[Line<'_>]| side.last().is_some_and(|line| line.ending().is_empty());
    let (old_len, new_len) = (old.len() as u32, new.len() as u32);
    let Some(hunk) = request.hunks.last() else {
        return request;
    };
    // Not always the last row: the insertions of the same change come after it.
    let phantom = hunk.rows.iter().position(|row| match row {
        DiffRow::Insert { new, text, .. } => text.is_empty() && *new == new_len + 1 && open(old),
        DiffRow::Delete { old, text, .. } => text.is_empty() && *old == old_len + 1 && open(new),
        DiffRow::Context { .. } => false,
    });
    let Some(index) = phantom else {
        return request;
    };
    let mut owned = request.into_owned();
    let Some(hunk) = owned.hunks.last_mut() else {
        return std::borrow::Cow::Owned(owned);
    };
    let (on_old, number) = match hunk.rows.remove(index) {
        DiffRow::Delete { old, .. } => (true, old),
        DiffRow::Insert { new, .. } => (false, new),
        DiffRow::Context { .. } => unreachable!(),
    };
    let selected = if on_old {
        hunk.old_lines = hunk.old_lines.saturating_sub(1);
        owned.selected_deletes.contains(&number)
    } else {
        hunk.new_lines = hunk.new_lines.saturating_sub(1);
        owned.selected_inserts.contains(&number)
    };
    if on_old {
        owned.selected_deletes.retain(|&n| n != number);
    } else {
        owned.selected_inserts.retain(|&n| n != number);
    }
    let at = hunk.rows.iter().position(|row| match row {
        DiffRow::Context { old, new, .. } => {
            if on_old {
                *new == new_len
            } else {
                *old == old_len
            }
        }
        _ => false,
    });
    let Some(at) = at else {
        return std::borrow::Cow::Owned(owned);
    };
    let DiffRow::Context { old, new, text, .. } = hunk.rows.remove(at) else {
        unreachable!()
    };
    hunk.rows.insert(
        at,
        DiffRow::Delete {
            old,
            text: text.clone(),
            inline: Vec::new(),
            moved: false,
            move_id: None,
            move_scope: None,
            no_newline: !on_old,
        },
    );
    hunk.rows.insert(
        at + 1,
        DiffRow::Insert {
            new,
            text,
            inline: Vec::new(),
            moved: false,
            move_id: None,
            move_scope: None,
            no_newline: on_old,
        },
    );
    if selected {
        owned.selected_deletes.push(old);
        owned.selected_inserts.push(new);
    }
    std::borrow::Cow::Owned(owned)
}

/// A line without a final newline can only be the last one of its side. Cutting a selection
/// can put lines after it — the insertions after an unselected last line, the context after
/// a selected one in reverse — and git then glues the next line onto it. There the line
/// gains its newline, as git-gui writes it: a context line splits into `-` and `+`. The
/// ending is the one of the line before it.
fn close_open_ends<'a>(lines: Vec<(char, &'a str, &'a str)>) -> Vec<(char, &'a str, &'a str)> {
    if lines.iter().all(|(_, _, ending)| !ending.is_empty()) {
        return lines;
    }
    let mut out: Vec<(char, &str, &str)> = Vec::with_capacity(lines.len() + 1);
    for (at, &(marker, text, ending)) in lines.iter().enumerate() {
        if !ending.is_empty() {
            out.push((marker, text, ending));
            continue;
        }
        let rest = &lines[at + 1..];
        let old_goes_on = rest.iter().any(|(m, ..)| *m != '+');
        let new_goes_on = rest.iter().any(|(m, ..)| *m != '-');
        let closed = lines[..at]
            .iter()
            .rev()
            .map(|(_, _, ending)| *ending)
            .find(|ending| !ending.is_empty())
            .unwrap_or("\n");
        let end = |goes_on: bool| if goes_on { closed } else { "" };
        match marker {
            ' ' if old_goes_on || new_goes_on => {
                out.push(('-', text, end(old_goes_on)));
                out.push(('+', text, end(new_goes_on)));
            }
            '-' => out.push((marker, text, end(old_goes_on))),
            '+' => out.push((marker, text, end(new_goes_on))),
            _ => out.push((marker, text, "")),
        }
    }
    out
}
