//! The diff of two arbitrary files never panics, and of two texts quotes every line at the
//! number it gives, in order (as `crates/diff_engine/tests/properties.rs`).
#![no_main]

use arbitrary::Arbitrary;
use diff_engine::{Algorithm, DiffOptions, DiffRow, FileDiff, Whitespace, diff_bytes};
use libfuzzer_sys::fuzz_target;

#[derive(Debug, Arbitrary)]
struct Input<'a> {
    old: &'a [u8],
    new: &'a [u8],
    myers: bool,
    context_lines: u8,
    whitespace: u8,
    word_diff: bool,
    detect_moves: bool,
    text_limit: Option<u16>,
}

fn plain(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    (!text.contains(['\r', '\0']) && (text.is_empty() || text.ends_with('\n'))).then_some(text)
}

fuzz_target!(|input: Input<'_>| {
    let options = DiffOptions {
        algorithm: if input.myers {
            Algorithm::Myers
        } else {
            Algorithm::Histogram
        },
        context_lines: u32::from(input.context_lines),
        ignore_whitespace: match input.whitespace % 3 {
            0 => Whitespace::None,
            1 => Whitespace::Trailing,
            _ => Whitespace::All,
        },
        word_diff: input.word_diff,
        detect_moves: input.detect_moves,
        text_limit: input.text_limit.map(u32::from),
    };
    let diff = diff_bytes(input.old, input.new, &options);
    let FileDiff::Text {
        hunks,
        lossy_encoding: false,
        ..
    } = diff
    else {
        return;
    };
    let (Some(old), Some(new)) = (plain(input.old), plain(input.new)) else {
        return;
    };
    if options.ignore_whitespace != Whitespace::None {
        return;
    }
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let (mut last_old, mut last_new) = (0, 0);
    for row in hunks.iter().flat_map(|hunk| &hunk.rows) {
        let (at_old, at_new, text) = match row {
            DiffRow::Context { old, new, text, .. } => (Some(*old), Some(*new), text),
            DiffRow::Delete { old, text, .. } => (Some(*old), None, text),
            DiffRow::Insert { new, text, .. } => (None, Some(*new), text),
        };
        if let Some(at) = at_old {
            assert!(at > last_old, "old line {at} after {last_old}");
            assert_eq!(old[at as usize - 1], text, "old line {at}");
            last_old = at;
        }
        if let Some(at) = at_new {
            assert!(at > last_new, "new line {at} after {last_new}");
            assert_eq!(new[at as usize - 1], text, "new line {at}");
            last_new = at;
        }
    }
});
