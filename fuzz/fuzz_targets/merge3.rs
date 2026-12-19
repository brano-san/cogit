//! The three-way merge of arbitrary texts never panics, with or without a grammar; a side
//! nobody changed merges to the other, cleanly (as `crates/diff_engine/tests/properties.rs`).
#![no_main]

use arbitrary::Arbitrary;
use diff_engine::{Region, merge3, merge3_sides};
use libfuzzer_sys::fuzz_target;

#[derive(Debug, Arbitrary)]
struct Input {
    base: String,
    ours: String,
    theirs: String,
    grammar: u8,
}

fn clean(regions: &[Region]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for region in regions {
        match region {
            Region::Clean { lines, .. } => out.extend(lines.iter().cloned()),
            Region::Conflict { .. } => return None,
        }
    }
    Some(out)
}

fn lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n")
        .split_inclusive('\n')
        .map(|line| line.trim_end_matches('\n').to_owned())
        .collect()
}

fuzz_target!(|input: Input| {
    let language = [
        None,
        Some("cpp"),
        Some("c"),
        Some("typescript"),
        Some("tsx"),
    ][usize::from(input.grammar) % 5];
    let _ = merge3_sides(&input.base, &input.ours, &input.theirs, language);
    let _ = merge3(&input.base, &input.ours, &input.theirs);
    if input.ours.contains('\r') || input.base.contains('\r') {
        return;
    }
    let side = &input.ours;
    assert_eq!(
        clean(&merge3(&input.base, side, &input.base)),
        Some(lines(side))
    );
    assert_eq!(
        clean(&merge3(&input.base, &input.base, side)),
        Some(lines(side))
    );
    assert_eq!(clean(&merge3(&input.base, side, side)), Some(lines(side)));
});
