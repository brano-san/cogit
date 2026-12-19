// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Properties of the diff, the three-way merge and line staging over arbitrary texts: the
//! checks of the `diff`, `merge3` and `patch` fuzz targets (fuzz/), on stable in every run.
//! Staging is checked by `git apply` itself.

use diff_engine::{
    Algorithm, DiffOptions, DiffRow, FileDiff, PatchRequest, PatchShape, PatchSides, Region,
    Whitespace, build_patch, diff_text, merge3,
};
use proptest::prelude::*;

const WORDS: &[&str] = &["a", "b", "c", "", "a b", "fn x() {", "}", "  b", "tail"];

/// Whole lines from a small vocabulary, so the same line recurs and the diff has to choose.
fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(0..WORDS.len(), 0..24)
        .prop_map(|picks| picks.iter().map(|&i| format!("{}\n", WORDS[i])).collect())
}

fn options() -> impl Strategy<Value = DiffOptions> {
    (any::<bool>(), 0u32..5, any::<bool>(), any::<bool>()).prop_map(
        |(myers, context_lines, word_diff, detect_moves)| DiffOptions {
            algorithm: if myers {
                Algorithm::Myers
            } else {
                Algorithm::Histogram
            },
            context_lines,
            ignore_whitespace: Whitespace::None,
            word_diff,
            detect_moves,
            text_limit: None,
        },
    )
}

fn rows(old: &str, new: &str, options: &DiffOptions) -> Option<Vec<DiffRow>> {
    match diff_text(old, new, options) {
        FileDiff::Text { hunks, .. } => {
            Some(hunks.into_iter().flat_map(|hunk| hunk.rows).collect())
        }
        FileDiff::Unchanged => None,
        other => panic!("a text diff of text, got {other:?}"),
    }
}

fn whole_file(old: &str, new: &str) -> Vec<DiffRow> {
    let options = DiffOptions {
        context_lines: u32::MAX,
        ..DiffOptions::default()
    };
    rows(old, new, &options).unwrap_or_default()
}

fn flatten(regions: &[Region]) -> Option<Vec<String>> {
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
    text.lines().map(str::to_owned).collect()
}

/// What staging `selected` rows must leave: forward onto the old side, or in reverse
/// (unstage, discard) onto the new side.
fn expected(rows: &[DiffRow], selected: &dyn Fn(&DiffRow) -> bool, reverse: bool) -> String {
    let mut out = String::new();
    for row in rows {
        let (text, keep) = match row {
            DiffRow::Context { text, .. } => (text, true),
            DiffRow::Delete { text, .. } => (text, selected(row) == reverse),
            DiffRow::Insert { text, .. } => (text, selected(row) != reverse),
        };
        if keep {
            out.push_str(text);
            out.push('\n');
        }
    }
    out
}

fn git_apply(base: &str, patch: &str, reverse: bool) -> Result<String, String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("f"), base).unwrap();
    std::fs::write(dir.path().join("p.diff"), patch).unwrap();
    let mut git = test_fixtures::git_command_in(dir.path());
    git.args([
        "-c",
        "core.autocrlf=false",
        "apply",
        "--unidiff-zero",
        "--whitespace=nowarn",
    ]);
    if reverse {
        git.arg("-R");
    }
    let out = git.arg("p.diff").output().unwrap();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(std::fs::read_to_string(dir.path().join("f")).unwrap())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn every_row_quotes_its_line_and_the_lines_go_down(
        old in text(), new in text(), options in options(),
    ) {
        let Some(rows) = rows(&old, &new, &options) else {
            prop_assert_eq!(&old, &new);
            return Ok(());
        };
        let (old_lines, new_lines) = (lines(&old), lines(&new));
        let (mut last_old, mut last_new) = (0, 0);
        for row in &rows {
            let (at_old, at_new, text) = match row {
                DiffRow::Context { old, new, text, .. } => (Some(*old), Some(*new), text),
                DiffRow::Delete { old, text, .. } => (Some(*old), None, text),
                DiffRow::Insert { new, text, .. } => (None, Some(*new), text),
            };
            if let Some(at) = at_old {
                prop_assert!(at > last_old, "old line {at} after {last_old}");
                prop_assert_eq!(&old_lines[at as usize - 1], text);
                last_old = at;
            }
            if let Some(at) = at_new {
                prop_assert!(at > last_new, "new line {at} after {last_new}");
                prop_assert_eq!(&new_lines[at as usize - 1], text);
                last_new = at;
            }
        }
    }

    #[test]
    fn a_whole_file_diff_holds_both_sides(old in text(), new in text()) {
        let rows = whole_file(&old, &new);
        let all = |_: &DiffRow| true;
        let none = |_: &DiffRow| false;
        if old != new {
            prop_assert_eq!(expected(&rows, &none, false), old.clone());
            prop_assert_eq!(expected(&rows, &all, false), new.clone());
        }
    }

    #[test]
    fn a_side_nobody_changed_merges_to_the_other(base in text(), side in text()) {
        prop_assert_eq!(flatten(&merge3(&base, &side, &base)), Some(lines(&side)));
        prop_assert_eq!(flatten(&merge3(&base, &base, &side)), Some(lines(&side)));
        prop_assert_eq!(flatten(&merge3(&base, &side, &side)), Some(lines(&side)));
    }

    #[test]
    fn a_merge_never_loses_a_side_in_a_conflict(base in text(), ours in text(), theirs in text()) {
        for region in merge3(&base, &ours, &theirs) {
            if let Region::Conflict { ours: mine, theirs: yours, .. } = region {
                prop_assert_ne!(mine, yours, "a conflict between equal sides");
            }
        }
    }
}

proptest! {
    // Each case runs git twice.
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn staging_some_lines_leaves_exactly_those_changed(
        old in text(),
        new in text(),
        picks in prop::collection::vec(any::<bool>(), 48),
        context_lines in 0u32..4,
    ) {
        prop_assume!(old != new);
        let shown = DiffOptions { context_lines, ..DiffOptions::default() };
        let FileDiff::Text { hunks, .. } = diff_text(&old, &new, &shown) else { unreachable!() };
        let pick = |row: &DiffRow| match row {
            DiffRow::Delete { old, .. } => picks[*old as usize % picks.len()],
            DiffRow::Insert { new, .. } => !picks[*new as usize % picks.len()],
            DiffRow::Context { .. } => false,
        };
        let changed: Vec<&DiffRow> = hunks.iter().flat_map(|hunk| &hunk.rows).filter(|row| pick(row)).collect();
        prop_assume!(!changed.is_empty());
        let request = PatchRequest {
            path: "f".to_owned(),
            selected_deletes: changed.iter().filter_map(|row| match row {
                DiffRow::Delete { old, .. } => Some(*old),
                _ => None,
            }).collect(),
            selected_inserts: changed.iter().filter_map(|row| match row {
                DiffRow::Insert { new, .. } => Some(*new),
                _ => None,
            }).collect(),
            hunks: hunks.clone(),
        };
        let sides = PatchSides { old: old.as_bytes(), new: new.as_bytes() };
        let rows = whole_file(&old, &new);
        for reverse in [false, true] {
            let shape = PatchShape { reverse, old_exists: true, new_exists: true, new_mode: None };
            let patch = build_patch(&request, shape, sides).unwrap();
            let base = if reverse { &new } else { &old };
            let applied = git_apply(base, &patch, reverse);
            prop_assert_eq!(applied, Ok(expected(&rows, &pick, reverse)), "patch:\n{}", patch);
        }
    }
}
