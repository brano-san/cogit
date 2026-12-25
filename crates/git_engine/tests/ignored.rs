// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::RepoHandle;
use std::path::Path;

fn covered(f: &test_fixtures::Fixture, paths: &[&str]) -> Vec<bool> {
    let mut ignored = RepoHandle::open(f.path()).unwrap().ignored_paths().unwrap();
    // Twice: the second answer comes from what the first one kept.
    let first: Vec<bool> = paths
        .iter()
        .map(|path| ignored.covers(Path::new(path)))
        .collect();
    let again: Vec<bool> = paths
        .iter()
        .map(|path| ignored.covers(Path::new(path)))
        .collect();
    assert_eq!(first, again, "{paths:?}");
    first
}

#[test]
fn a_build_folder_of_any_name_is_covered_by_its_rule() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitignore", "build_*/\n*.log\n!keep.log\n")
        .unwrap();

    assert_eq!(
        covered(
            &f,
            &[
                "build_release/bin/prizma",
                "build_release/.ninja_log",
                "src/deep/trace.log",
                "src/keep.log",
                "src/main.cpp",
                "file0.txt",
            ]
        ),
        [true, true, true, false, false, false]
    );
}

#[test]
fn a_tracked_file_in_an_ignored_folder_is_not_covered() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("build_x/kept/config.json", "{}\n").unwrap();
    f.git(&["add", "build_x/kept/config.json"]).unwrap();
    f.write_file(".gitignore", "build_x/\n").unwrap();

    assert_eq!(
        covered(
            &f,
            &[
                "build_x/kept/config.json",
                "build_x/kept/out.o",
                "build_x/obj/a.o",
            ]
        ),
        [false, true, true]
    );
}

#[test]
fn files_that_hold_the_rules_are_never_covered() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitignore", ".*\n").unwrap();

    assert_eq!(
        covered(&f, &[".gitignore", "src/.gitignore", ".mailmap", ".env"]),
        [false, false, false, true]
    );
}

#[test]
fn a_nested_rule_and_info_exclude_count() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("sub/.gitignore", "gen/\n").unwrap();
    std::fs::create_dir_all(f.git_dir().join("info")).unwrap();
    std::fs::write(f.git_dir().join("info/exclude"), "scratch/\n").unwrap();

    assert_eq!(
        covered(&f, &["sub/gen/a", "gen/a", "scratch/a"]),
        [true, false, true]
    );
}

#[test]
fn a_change_inside_a_submodule_is_left_to_its_own_rules() {
    let f = test_fixtures::with_submodule().unwrap();
    let module = f
        .git(&["config", "-f", ".gitmodules", "--get-regexp", "path"])
        .unwrap();
    let module = module.split_whitespace().last().unwrap().to_owned();
    f.write_file(".gitignore", "*.o\n").unwrap();

    assert_eq!(
        covered(&f, &[&format!("{module}/a.o"), "a.o"]),
        [false, true]
    );
}

#[cfg(windows)]
#[test]
fn a_tracked_path_is_found_whatever_its_case_on_windows() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["config", "core.ignoreCase", "true"]).unwrap();
    f.write_file("build_x/Kept.txt", "a\n").unwrap();
    f.git(&["add", "build_x/Kept.txt"]).unwrap();
    f.write_file(".gitignore", "build_x/\n").unwrap();

    assert_eq!(
        covered(&f, &["Build_X/kept.txt", "Build_X/new.txt"]),
        [false, true]
    );
}
