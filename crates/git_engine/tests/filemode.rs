// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::RepoHandle;

fn open(f: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(f.path()).unwrap()
}

fn staged_mode(f: &test_fixtures::Fixture, path: &str) -> String {
    f.git(&["ls-files", "--stage", "--", path])
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn a_mode_can_be_staged_without_the_content() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("script.sh", "#!/bin/sh\necho one\n").unwrap();
    f.git(&["add", "--", "script.sh"]).unwrap();
    f.commit_staged(1, "add a script").unwrap();
    f.write_file("script.sh", "#!/bin/sh\necho two\n").unwrap();

    open(&f).stage_mode("script.sh", true).unwrap();

    assert_eq!(staged_mode(&f, "script.sh"), "100755");
}

#[test]
fn staging_a_mode_leaves_the_content_change_unstaged() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("script.sh", "#!/bin/sh\necho one\n").unwrap();
    f.git(&["add", "--", "script.sh"]).unwrap();
    f.commit_staged(1, "add a script").unwrap();
    f.write_file("script.sh", "#!/bin/sh\necho two\n").unwrap();

    open(&f).stage_mode("script.sh", true).unwrap();

    let files = open(&f).worktree_files().unwrap();
    assert!(
        files.unstaged.iter().any(|entry| entry.path == "script.sh"),
        "{files:?}"
    );
}

#[test]
fn a_mode_can_be_taken_back_off() {
    let f = test_fixtures::filemode_change().unwrap();

    open(&f).stage_mode("script.sh", false).unwrap();

    assert_eq!(staged_mode(&f, "script.sh"), "100644");
}

#[test]
fn staging_the_mode_of_a_path_git_does_not_track_is_an_error() {
    let f = test_fixtures::linear(1).unwrap();
    assert!(open(&f).stage_mode("never-added.sh", true).is_err());
}

fn entry<'a>(list: &'a [git_engine::FileEntry], path: &str) -> &'a git_engine::FileEntry {
    list.iter()
        .find(|entry| entry.path == path)
        .unwrap_or_else(|| panic!("{path} is not listed: {list:?}"))
}

// Files marks a mode change `+x` / `−x`, and its "+x — Stage only the mode change" button
// skips a file without one: the status never said, so neither ever showed or did anything.
#[test]
fn a_staged_mode_change_is_marked_on_its_row() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("script.sh", "#!/bin/sh\necho one\n").unwrap();
    f.git(&["add", "--", "script.sh"]).unwrap();
    f.commit_staged(1, "add a script").unwrap();
    f.git(&["update-index", "--chmod=+x", "--", "script.sh"])
        .unwrap();

    let files = open(&f).worktree_files().unwrap();

    assert_eq!(
        entry(&files.staged, "script.sh").mode_change,
        Some(git_engine::FileMode::Executable)
    );
}

#[test]
fn a_file_whose_mode_stayed_has_no_mark() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("script.sh", "#!/bin/sh\necho one\n").unwrap();
    f.git(&["add", "--", "script.sh"]).unwrap();
    f.commit_staged(1, "add a script").unwrap();
    f.write_file("script.sh", "#!/bin/sh\necho two\n").unwrap();
    f.git(&["add", "--", "script.sh"]).unwrap();

    let files = open(&f).worktree_files().unwrap();

    assert_eq!(entry(&files.staged, "script.sh").mode_change, None);
}

#[cfg(unix)]
#[test]
fn an_unstaged_mode_change_is_marked_on_its_row() {
    use std::os::unix::fs::PermissionsExt as _;
    let f = test_fixtures::linear(1).unwrap();
    // The fixtures run with `core.filemode = false`, as on Windows; a chmod counts only here.
    f.git(&["config", "core.filemode", "true"]).unwrap();
    f.write_file("script.sh", "#!/bin/sh\necho one\n").unwrap();
    f.git(&["add", "--", "script.sh"]).unwrap();
    f.commit_staged(1, "add a script").unwrap();
    let path = f.path().join("script.sh");
    let mut mode = std::fs::metadata(&path).unwrap().permissions();
    mode.set_mode(0o755);
    std::fs::set_permissions(&path, mode).unwrap();

    let files = open(&f).worktree_files().unwrap();

    assert_eq!(
        entry(&files.unstaged, "script.sh").mode_change,
        Some(git_engine::FileMode::Executable)
    );
}

#[test]
fn mode_selection_uses_one_process_and_keeps_staged_content() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let fixture = test_fixtures::linear(1).unwrap();
    let changes: Vec<_> = (0..100).map(|i| (format!("file {i}"), true)).collect();
    for (name, _) in &changes {
        fixture.write_file(name, "staged\n").unwrap();
    }
    fixture.git(&["add", "--all"]).unwrap();
    fixture.write_file("file 0", "later\n").unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let repo = open(&fixture).with_journal(Arc::new(move |_: git_engine::GitOutput| {
        count.fetch_add(1, Ordering::Relaxed);
    }));
    assert!(repo.stage_modes(&changes).unwrap().is_empty());
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(staged_mode(&fixture, "file 99"), "100755");
    assert_eq!(fixture.git(&["show", ":file 0"]).unwrap().trim(), "staged");
    assert_eq!(
        std::fs::read_to_string(fixture.path().join("file 0")).unwrap(),
        "later\n"
    );
}

#[test]
fn mode_batches_report_invalid_paths_in_order() {
    let fixture = test_fixtures::linear(1).unwrap();
    let repo = open(&fixture);
    let diagnostics = repo
        .stage_modes(&[
            ("missing".into(), false),
            ("file0.txt".into(), true),
            ("other".into(), true),
        ])
        .unwrap();
    assert_eq!(
        diagnostics,
        ["missing is not tracked", "other is not tracked"]
    );
    assert_eq!(staged_mode(&fixture, "file0.txt"), "100755");
}

#[test]
#[ignore]
#[allow(clippy::print_stdout)]
fn measure_mode_batches() {
    let fixture = test_fixtures::linear(1).unwrap();
    let mut changes: Vec<_> = (0..100).map(|i| (format!("file {i}"), true)).collect();
    for (name, _) in &changes {
        fixture.write_file(name, "tracked\n").unwrap();
    }
    fixture.git(&["add", "--all"]).unwrap();
    let repo = open(&fixture);
    let mut times = [Vec::new(), Vec::new()];
    for _ in 0..5 {
        for (strategy, samples) in times.iter_mut().enumerate() {
            let start = std::time::Instant::now();
            if strategy == 0 {
                for (name, bit) in &changes {
                    repo.stage_mode(name, *bit).unwrap();
                }
            } else {
                assert!(repo.stage_modes(&changes).unwrap().is_empty());
            }
            samples.push(start.elapsed());
            for (_, bit) in &mut changes {
                *bit = !*bit;
            }
        }
    }
    for (label, mut samples) in ["single", "bulk"].into_iter().zip(times) {
        samples.sort_unstable();
        println!("{label} median {:?}", samples[2]);
    }
}
