//! Line staging never panics on an arbitrary selection of an arbitrary diff, forward or in
//! reverse. Whether `git apply` takes the patch is checked by the property test
//! `staging_some_lines_leaves_exactly_those_changed`, which can afford to run git.
#![no_main]

use arbitrary::Arbitrary;
use diff_engine::{
    DiffOptions, DiffRow, FileDiff, PatchRequest, PatchShape, PatchSides, build_patch,
    carries_undecoded_bytes, diff_bytes,
};
use libfuzzer_sys::fuzz_target;

#[derive(Debug, Arbitrary)]
struct Input<'a> {
    old: &'a [u8],
    new: &'a [u8],
    context_lines: u8,
    picks: Vec<bool>,
    stale: Option<&'a [u8]>,
    old_exists: bool,
    new_exists: bool,
    executable: bool,
}

fuzz_target!(|input: Input<'_>| {
    let options = DiffOptions {
        context_lines: u32::from(input.context_lines % 8),
        ..DiffOptions::default()
    };
    let FileDiff::Text { hunks, .. } = diff_bytes(input.old, input.new, &options) else {
        return;
    };
    let pick = |n: u32| {
        input
            .picks
            .get(n as usize % input.picks.len().max(1))
            .copied()
            .unwrap_or(true)
    };
    let rows = || hunks.iter().flat_map(|hunk| &hunk.rows);
    let request = PatchRequest {
        path: "dir/f".to_owned(),
        selected_deletes: rows()
            .filter_map(|row| match row {
                DiffRow::Delete { old, .. } if pick(*old) => Some(*old),
                _ => None,
            })
            .collect(),
        selected_inserts: rows()
            .filter_map(|row| match row {
                DiffRow::Insert { new, .. } if !pick(*new) => Some(*new),
                _ => None,
            })
            .collect(),
        hunks: hunks.clone(),
    };
    let _ = carries_undecoded_bytes(&request);
    // A file that changed since the diff was cut: staging must refuse it, not panic.
    let old = input.stale.unwrap_or(input.old);
    for reverse in [false, true] {
        let shape = PatchShape {
            reverse,
            old_exists: input.old_exists,
            new_exists: input.new_exists,
            new_mode: input.executable.then_some(0o100_755),
        };
        if let Ok(patch) = build_patch(
            &request,
            shape,
            PatchSides {
                old,
                new: input.new,
            },
        ) {
            assert!(patch.contains("@@ -"), "a patch without a hunk:\n{patch}");
        }
    }
});
