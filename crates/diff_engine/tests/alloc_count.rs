// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// A counting `#[global_allocator]` cannot be written without `unsafe`; test-only.
#![allow(unsafe_code)]

//! Heap allocations of the diff and merge paths, counted rather than timed: a shared
//! machine moves timings by a third, a count does not move (doc/15-benchmark.md §10).
//!
//! `cargo test --release -p diff_engine --test alloc_count -- --ignored --nocapture`
//! Prints allocations, bytes, the median time and a hash of the answer, which must not
//! change when only the allocations do.

use diff_engine::{
    DiffOptions, FileInput, Whitespace, diff_many, diff_one, merge3_sides, merge3_with_syntax,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::hash::{Hash as _, Hasher as _};
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

struct Counting;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call is forwarded to `System` unchanged; only counters are added.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(layout.size() as u64, Relaxed);
        // SAFETY: the caller's contract is passed on as is.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(new_size as u64, Relaxed);
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

const RUNS: usize = 15;

#[test]
fn diff_allocation_limits() {
    a_single_word_edit_needs_no_token_arrays();
    a_single_line_replacement_needs_no_interner();
    count_and_stage_a_sparse_edit();
    count_batches_reuse_tokens_without_leaking_keys();
    merge_reuses_the_base();
    adjacent_edits_do_not_allocate_two_node_lists_per_region();
    short_moves_share_storage_across_blank_lines();
    repeated_starts_do_not_reindex_unrelated_insertions();
    short_headers_do_not_size_the_whole_line_table();
    an_initial_bare_cr_rejects_a_large_patch_before_allocation();
    ignoring_spaces_borrows_clean_lines();
}

fn repeated_starts_do_not_reindex_unrelated_insertions() {
    let old = "}\n}\nold_function_header_name();\n\n".repeat(120);
    let mut new = "  }\n  }\n  new_function_header_name();\n\n".repeat(100);
    for i in 0..8000 {
        new.push_str(&format!("let item{i} = {i};\n"));
    }
    let mut diff = diff_engine::diff_text(
        &old,
        &new,
        &DiffOptions {
            word_diff: false,
            ..DiffOptions::default()
        },
    );
    let before = BYTES.load(Relaxed);
    diff_engine::detect_moves(&mut diff);
    let bytes = BYTES.load(Relaxed) - before;
    assert!(bytes < 1_500_000, "{bytes} bytes");
}

fn count_batches_reuse_tokens_without_leaking_keys() {
    let pairs = [
        (b"x\ny\nz\n".as_slice(), b"x\nz\ny\n".as_slice()),
        (b"a\nb\n", b"a\nc\n"),
        (b"a\nb\n", b"a\na\n"),
    ];
    let sides: Vec<_> = pairs
        .iter()
        .cycle()
        .take(1000)
        .map(|(old, new)| Some((Some(old.to_vec()), Some(new.to_vec()))))
        .collect();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let before = ALLOCS.load(Relaxed);
    let counts = pool.install(|| diff_engine::line_counts_of(&sides));
    let allocations = ALLOCS.load(Relaxed) - before;
    for (count, (old, new)) in counts.iter().zip(pairs.iter().cycle()) {
        assert_eq!(*count, diff_engine::line_counts(old, new));
    }
    assert!(allocations < 3500, "{allocations} allocations");
}

fn adjacent_edits_do_not_allocate_two_node_lists_per_region() {
    let side = |changed| -> String {
        (0..900)
            .map(|i| format!("const p{i} = {};\n", u8::from(i % 3 == changed)))
            .collect()
    };
    let (base, ours, theirs) = (side(3), side(0), side(1));
    let before = ALLOCS.load(Relaxed);
    let merged = merge3_with_syntax(&base, &ours, &theirs, Some("typescript"));
    let allocations = ALLOCS.load(Relaxed) - before;
    assert_eq!(merged.len(), 600);
    assert!(merged.iter().all(|region| !region.is_conflict()));
    assert!(allocations < 3000, "{allocations} allocations");
}

fn count_and_stage_a_sparse_edit() {
    let old = "shared line\n".repeat(20000);
    let new = old.replacen("shared", "changed", 1);
    let before = BYTES.load(Relaxed);
    let counts = diff_engine::line_counts(old.as_bytes(), new.as_bytes());
    let bytes = BYTES.load(Relaxed) - before;
    assert_eq!(counts, Some((1, 1)));
    assert!(bytes < 20000, "{bytes} bytes for counts");
    let diff_engine::FileDiff::Text { hunks, .. } =
        diff_engine::diff_text(&old, &new, &DiffOptions::default())
    else {
        panic!()
    };
    let request = diff_engine::PatchRequest {
        path: "x".into(),
        hunks,
        selected_deletes: vec![1],
        selected_inserts: vec![1],
    };
    let shape = diff_engine::PatchShape {
        reverse: false,
        old_exists: true,
        new_exists: true,
        new_mode: None,
    };
    let sides = diff_engine::PatchSides {
        old: old.as_bytes(),
        new: new.as_bytes(),
    };
    let before = BYTES.load(Relaxed);
    let patch = diff_engine::build_patch(&request, shape, sides).unwrap();
    let bytes = BYTES.load(Relaxed) - before;
    assert!(patch.contains("-shared line\n+changed line\n"));
    assert!(bytes < 800000, "{bytes} bytes for patch");
}

fn merge_reuses_the_base() {
    let base: String = (0..20000).map(|n| format!("line {n:05}\n")).collect();
    let ours = base.replace("00020", "ours");
    let theirs = base.replace("00030", "theirs");
    let before = BYTES.load(Relaxed);
    let merged = diff_engine::merge3(&base, &ours, &theirs);
    let bytes = BYTES.load(Relaxed) - before;
    assert_eq!(merged.len(), 5);
    assert!(bytes < 3500000, "{bytes} bytes for merge");
}

fn a_single_line_replacement_needs_no_interner() {
    let old = "    repeated_call();\n".repeat(20000);
    let new = old.replacen("call", "move", 1);
    let before = BYTES.load(Relaxed);
    let diff = diff_engine::diff_text(&old, &new, &DiffOptions::default());
    let bytes = BYTES.load(Relaxed) - before;
    assert!(matches!(diff, diff_engine::FileDiff::Text { .. }));
    assert!(bytes < 800000, "{bytes} bytes");
}

fn a_single_word_edit_needs_no_token_arrays() {
    let repeated = "if (a) { b(); } ".repeat(10000);
    let left = format!("{repeated}🙂 x{repeated}");
    let right = format!("{repeated}🙂 other{repeated}");
    let before = BYTES.load(Relaxed);
    let spans = diff_engine::inline_spans(&left, &right);
    let bytes = BYTES.load(Relaxed) - before;
    let at = repeated.len() as u32 + 3;
    assert_eq!(spans.0, [(at, at + 3)]);
    assert_eq!(spans.1, [(at, at + 7)]);
    assert!(bytes < 1024, "{bytes} bytes");
}

fn short_moves_share_storage_across_blank_lines() {
    let old = "    process(input);\n    process(other);\n    flush();\n\n".repeat(4_000);
    let new = "    publish(input);\n    publish(other);\n    reset();\n\n".repeat(4_000);
    let mut diff = diff_engine::diff_text(
        &old,
        &new,
        &DiffOptions {
            word_diff: false,
            ..DiffOptions::default()
        },
    );
    let before = ALLOCS.load(Relaxed);
    diff_engine::detect_moves(&mut diff);
    let allocations = ALLOCS.load(Relaxed) - before;
    assert!(allocations < 100, "{allocations} allocations");
}

fn short_headers_do_not_size_the_whole_line_table() {
    let large = "abcdefgh".repeat(95_000);
    let old = format!("{}\n{large}\nend\n", "LICENSE TEXT\n".repeat(20));
    let new = old.replace("end\n", "changed\n");
    let options = DiffOptions {
        word_diff: false,
        ..DiffOptions::default()
    };
    for mode in [Whitespace::None, Whitespace::All] {
        let options = DiffOptions {
            ignore_whitespace: mode,
            ..options.clone()
        };
        let before = BYTES.load(Relaxed);
        let diff = diff_engine::diff_text(&old, &new, &options);
        let bytes = BYTES.load(Relaxed) - before;
        assert!(matches!(diff, diff_engine::FileDiff::Text { .. }));
        assert!(bytes < 800_000, "{mode:?} allocated {bytes} bytes");
    }
}

fn ignoring_spaces_borrows_clean_lines() {
    let old: String = (0..20_000)
        .map(|i| format!("item_{i:06}_long_name_in_sorted_table,\n"))
        .collect();
    let new = old.replace("item_001234", "item_00123x");
    let options = DiffOptions {
        ignore_whitespace: Whitespace::All,
        word_diff: false,
        ..DiffOptions::default()
    };
    let before = BYTES.load(Relaxed);
    let diff = diff_engine::diff_text(&old, &new, &options);
    let bytes = BYTES.load(Relaxed) - before;
    assert!(matches!(diff, diff_engine::FileDiff::Text { .. }));
    assert!(bytes < 3_200_000, "{bytes} bytes");
}

fn an_initial_bare_cr_rejects_a_large_patch_before_allocation() {
    let old = format!("\r{}\n", "abcdefgh".repeat(95_000));
    let request = diff_engine::PatchRequest {
        path: "file.txt".into(),
        hunks: vec![],
        selected_deletes: vec![1],
        selected_inserts: vec![],
    };
    let shape = diff_engine::PatchShape {
        reverse: false,
        old_exists: true,
        new_exists: true,
        new_mode: None,
    };
    let sides = diff_engine::PatchSides {
        old: old.as_bytes(),
        new: b"",
    };
    let before = ALLOCS.load(Relaxed);
    let result = diff_engine::build_patch(&request, shape, sides);
    let allocations = ALLOCS.load(Relaxed) - before;
    assert_eq!(result, Err(diff_engine::PatchError::BareCarriageReturn));
    assert_eq!(allocations, 0);
}

fn measure<T: std::fmt::Debug>(what: &str, mut work: impl FnMut() -> T) {
    let (allocs, bytes) = (ALLOCS.load(Relaxed), BYTES.load(Relaxed));
    let answer = std::hint::black_box(work());
    let (allocs, bytes) = (ALLOCS.load(Relaxed) - allocs, BYTES.load(Relaxed) - bytes);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{answer:?}").hash(&mut hasher);
    drop(answer);
    let mut samples: Vec<f64> = (0..RUNS)
        .map(|_| {
            let started = Instant::now();
            std::hint::black_box(work());
            started.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    samples.sort_by(f64::total_cmp);
    let line = format!(
        "{what:<28} allocs {allocs:>9}  bytes {bytes:>11}  median {:>8.2} ms  hash {:016x}\n",
        samples[RUNS / 2],
        hasher.finish()
    );
    std::io::stderr().write_all(line.as_bytes()).unwrap();
}

/// Code-like lines: every 10th changed in a word, a block of 40 moved, some deleted and added.
fn source(lines: usize, seed: usize) -> (String, String) {
    let line = |i: usize| format!("    let value_{seed}_{i} = compute(input_{i}, {i}) + offset;\n");
    let old: String = (0..lines).map(line).collect();
    let mut new = String::new();
    for i in 0..lines {
        if (200..240).contains(&i) {
            continue;
        }
        if i == lines - 200 {
            for moved in 200..240 {
                new.push_str(&line(moved));
            }
        }
        match i % 10 {
            3 => new.push_str(&format!(
                "    let value_{seed}_{i} = compute(output_{i}, {i}) - offset;\n"
            )),
            7 if i % 70 == 7 => {}
            9 if i % 90 == 9 => {
                new.push_str(&line(i));
                new.push_str(&format!("    log(\"added after {i}\");\n"));
            }
            _ => new.push_str(&line(i)),
        }
    }
    (old, new)
}

fn merge_sides(lines: usize) -> (String, String, String) {
    let base: String = (0..lines)
        .map(|i| format!("line {i} of the base\n"))
        .collect();
    let side = |every: usize, tag: &str| -> String {
        (0..lines)
            .map(|i| {
                if i % every == 0 {
                    format!("line {i} changed by {tag}\n")
                } else {
                    format!("line {i} of the base\n")
                }
            })
            .collect()
    };
    (base, side(20, "ours"), side(30, "theirs"))
}

#[test]
#[ignore = "a measurement: run by hand with --release --nocapture"]
fn allocations_of_the_diff_and_merge_paths() {
    let options = DiffOptions::default();
    let (old, new) = source(5_000, 0);
    measure("diff_one 5k lines", || {
        diff_one("src/lib.rs", old.as_bytes(), new.as_bytes(), &options)
    });
    let crlf_old = old.replace('\n', "\r\n");
    let crlf_new = new.replace('\n', "\r\n");
    measure("diff_one 5k lines CRLF", || {
        diff_one(
            "src/lib.rs",
            crlf_old.as_bytes(),
            crlf_new.as_bytes(),
            &options,
        )
    });
    let plain = DiffOptions {
        word_diff: false,
        detect_moves: false,
        ..DiffOptions::default()
    };
    measure("diff_one 5k no words/moves", || {
        diff_one("src/lib.txt", old.as_bytes(), new.as_bytes(), &plain)
    });
    let blanks = DiffOptions {
        ignore_whitespace: Whitespace::All,
        ..DiffOptions::default()
    };
    measure("diff_one 5k ignore ws", || {
        diff_one("src/lib.rs", old.as_bytes(), new.as_bytes(), &blanks)
    });

    let files: Vec<FileInput> = (0..60)
        .map(|n| {
            let (old, new) = source(400, n);
            FileInput {
                path: format!("src/file{n}.rs"),
                old: old.into_bytes(),
                new: new.into_bytes(),
                content: diff_engine::Content::Detect,
            }
        })
        .collect();
    measure("diff_many 60 x 400 lines", || {
        diff_many(files.clone(), &options)
    });

    let (base, ours, theirs) = merge_sides(5_000);
    measure("merge3 5k lines", || {
        merge3_with_syntax(&base, &ours, &theirs, None)
    });
    measure("merge3_sides 5k lines", || {
        merge3_sides(&base, &ours, &theirs, None)
    });
}

/// What a diff costs on the IPC: its JSON, as the frontend receives it. The whole file is the
/// Diff panel's default, so nearly every row there is a context row.
#[test]
#[ignore = "a measurement: run by hand with --release --nocapture"]
fn json_size_of_a_diff() {
    let (old, new) = source(5_000, 0);
    for (what, context) in [("hunks", 3), ("whole file", 100_000)] {
        let options = DiffOptions {
            context_lines: context,
            ..DiffOptions::default()
        };
        let diff = diff_one("src/lib.rs", old.as_bytes(), new.as_bytes(), &options);
        let json = serde_json::to_vec(&diff).unwrap();
        let line = format!(
            "json 5k lines, {what:<12} {:>9} bytes
",
            json.len()
        );
        std::io::stdout().write_all(line.as_bytes()).ok();
    }
}
