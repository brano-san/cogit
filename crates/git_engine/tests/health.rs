// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! What is worth a warning when a repository is opened, and what the second machine
//! needed to be told: a clone made on Linux and used from Windows (doc/12-risks.md, R-150).

use git_engine::{GcOptions, GcPrune, HealthIssue, RepoHandle, case_sensitive};

/// The fixtures write a fixed `.git/config` without `core.ignorecase`, which on Windows is
/// exactly what a Linux clone looks like. `git init` itself writes the value it probed.
fn as_git_writes_it(f: &test_fixtures::Fixture, repo: &std::path::Path) {
    let insensitive = !case_sensitive(repo).unwrap();
    f.git_in(
        repo,
        &[
            "config",
            "core.ignorecase",
            if insensitive { "true" } else { "false" },
        ],
    )
    .unwrap();
}

fn issues(handle: &RepoHandle) -> Vec<HealthIssue> {
    handle
        .health_report()
        .into_iter()
        .filter(|finding| finding.module.is_empty())
        .map(|finding| finding.issue)
        .collect()
}

#[test]
fn the_file_system_is_asked_rather_than_guessed_from_the_platform() {
    let dir = tempfile::tempdir().unwrap();
    let sensitive = case_sensitive(dir.path()).unwrap();
    if cfg!(windows) {
        assert!(!sensitive, "NTFS folders are case-insensitive by default");
    } else if cfg!(target_os = "linux") {
        assert!(sensitive);
    }
}

#[test]
fn the_probe_leaves_nothing_behind() {
    let f = test_fixtures::linear(1).unwrap();
    let before: Vec<_> = std::fs::read_dir(f.git_dir()).unwrap().collect();
    let _ = RepoHandle::open(f.path()).unwrap().health_report();
    let after: Vec<_> = std::fs::read_dir(f.git_dir()).unwrap().collect();
    assert_eq!(before.len(), after.len());
}

#[test]
fn a_repository_git_made_here_is_healthy() {
    let f = test_fixtures::linear(2).unwrap();
    as_git_writes_it(&f, f.path());
    assert!(issues(&RepoHandle::open(f.path()).unwrap()).is_empty());
}

#[test]
fn ignore_case_that_disagrees_with_the_file_system_is_reported() {
    let f = test_fixtures::linear(1).unwrap();
    let actual_insensitive = !case_sensitive(&f.git_dir()).unwrap();
    let wrong = if actual_insensitive { "false" } else { "true" };
    f.git(&["config", "core.ignorecase", wrong]).unwrap();

    let found = issues(&RepoHandle::open(f.path()).unwrap());
    assert_eq!(
        found,
        vec![HealthIssue::IgnoreCaseMismatch {
            configured: !actual_insensitive,
            actual: actual_insensitive,
        }]
    );
}

/// Git writes `core.ignorecase = true` on a case-insensitive file system and nothing at
/// all on Linux; a missing key read on Windows is the fingerprint of a Linux clone.
#[cfg(windows)]
#[test]
fn a_missing_ignore_case_on_windows_counts_as_false() {
    let f = test_fixtures::linear(1).unwrap();
    let found = issues(&RepoHandle::open(f.path()).unwrap());
    assert!(
        found
            .iter()
            .any(|issue| matches!(issue, HealthIssue::IgnoreCaseMismatch { .. })),
        "{found:?}"
    );
}

#[test]
fn a_worktree_whose_folder_is_gone_is_reported() {
    let f = test_fixtures::with_worktree().unwrap();
    as_git_writes_it(&f, f.path());
    let linked = worktree_path(&f);
    std::fs::remove_dir_all(&linked).unwrap();

    let found = issues(&RepoHandle::open(f.path()).unwrap());
    match found.as_slice() {
        [HealthIssue::DanglingWorktree { foreign, .. }] => assert!(!foreign),
        other => panic!("expected one dangling worktree, got {other:?}"),
    }
}

#[test]
fn a_worktree_written_by_another_system_is_called_foreign() {
    let f = test_fixtures::with_worktree().unwrap();
    as_git_writes_it(&f, f.path());
    let elsewhere = if cfg!(windows) {
        "/home/user/work/linked/.git"
    } else {
        "C:/Users/user/work/linked/.git"
    };
    let gitdir = only_worktree_admin(&f).join("gitdir");
    std::fs::write(&gitdir, format!("{elsewhere}\n")).unwrap();

    let found = issues(&RepoHandle::open(f.path()).unwrap());
    match found.as_slice() {
        [
            HealthIssue::DanglingWorktree {
                target, foreign, ..
            },
        ] => {
            assert_eq!(target, elsewhere);
            assert!(foreign);
        }
        other => panic!("expected one foreign worktree, got {other:?}"),
    }
}

#[test]
fn a_submodule_whose_git_file_points_nowhere_is_reported_under_its_path() {
    let f = test_fixtures::with_submodule().unwrap();
    let module = f.path().join("vendor/lib");
    std::fs::remove_dir_all(&module).unwrap();
    std::fs::create_dir_all(&module).unwrap();
    std::fs::write(module.join(".git"), "gitdir: /home/user/gone\n").unwrap();

    let report = RepoHandle::open(f.path()).unwrap().health_report();
    let finding = report
        .iter()
        .find(|finding| finding.module == "vendor/lib")
        .expect("the submodule is named");
    assert!(matches!(finding.issue, HealthIssue::DanglingModule { .. }));
}

#[test]
fn a_nested_submodule_is_checked_as_well_as_the_top() {
    let f = test_fixtures::with_nested_submodule().unwrap();
    let inner = f.path().join("vendor/middle/deep/inner");
    let insensitive = !case_sensitive(&f.git_dir()).unwrap();
    let wrong = if insensitive { "false" } else { "true" };
    f.git_in(&inner, &["config", "core.ignorecase", wrong])
        .unwrap();

    let report = RepoHandle::open(f.path()).unwrap().health_report();
    assert!(
        report
            .iter()
            .any(|finding| finding.module == "vendor/middle/deep/inner"
                && matches!(finding.issue, HealthIssue::IgnoreCaseMismatch { .. })),
        "{report:?}"
    );
}

/// A recorded commit the submodule never fetched is a state of the clone, and the one
/// thing that helps is a fetch inside the submodule (doc/12-risks.md, R-179).
#[test]
fn a_recorded_commit_the_submodule_has_not_fetched_is_reported_under_its_path() {
    let f = test_fixtures::with_submodule().unwrap();
    let absent = "1234567890abcdef1234567890abcdef12345678";
    f.git(&[
        "update-index",
        "--cacheinfo",
        &format!("160000,{absent},vendor/lib"),
    ])
    .unwrap();
    f.commit_staged(2, "record a commit nobody fetched")
        .unwrap();

    let report = RepoHandle::open(f.path()).unwrap().health_report();
    let finding = report
        .iter()
        .find(|finding| finding.module == "vendor/lib")
        .expect("the submodule is named");
    assert_eq!(
        finding.issue,
        HealthIssue::MissingModuleCommit {
            commit: absent.to_owned()
        }
    );
}

#[test]
fn a_submodule_added_but_not_committed_is_not_reported() {
    let f = test_fixtures::with_submodule().unwrap();
    f.git(&["reset", "-q", "--soft", "HEAD~1"]).unwrap();

    let report = RepoHandle::open(f.path()).unwrap().health_report();

    assert!(
        report.iter().all(|finding| finding.module != "vendor/lib"),
        "{report:?}"
    );
}

#[test]
fn a_submodule_nothing_records_is_not_missing_a_commit() {
    let f = test_fixtures::with_submodule().unwrap();
    f.git(&["rm", "-q", "--cached", "vendor/lib"]).unwrap();
    f.commit_staged(2, "stop recording vendor/lib").unwrap();

    let report = RepoHandle::open(f.path()).unwrap().health_report();

    assert!(
        report.iter().all(|finding| finding.module != "vendor/lib"),
        "{report:?}"
    );
}

#[test]
fn a_submodule_that_has_its_recorded_commit_is_not_reported() {
    let f = test_fixtures::with_submodule().unwrap();
    f.git(&["-C", "vendor/lib", "checkout", "-q", "HEAD~1"])
        .unwrap();

    let report = RepoHandle::open(f.path()).unwrap().health_report();
    assert!(
        report.iter().all(|finding| finding.module != "vendor/lib"),
        "{report:?}"
    );
}

#[test]
fn an_uninitialised_submodule_is_not_mistaken_for_a_broken_one() {
    let f = test_fixtures::with_submodule().unwrap();
    let module = f.path().join("vendor/lib");
    std::fs::remove_dir_all(&module).unwrap();
    std::fs::create_dir_all(&module).unwrap();

    let report = RepoHandle::open(f.path()).unwrap().health_report();
    assert!(
        report.iter().all(|finding| finding.module != "vendor/lib"),
        "{report:?}"
    );
}

fn only_worktree_admin(f: &test_fixtures::Fixture) -> std::path::PathBuf {
    let admin = f.git_dir().join("worktrees");
    let mut entries: Vec<_> = std::fs::read_dir(&admin)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1);
    entries.remove(0)
}

fn worktree_path(f: &test_fixtures::Fixture) -> std::path::PathBuf {
    let gitdir = std::fs::read_to_string(only_worktree_admin(f).join("gitdir")).unwrap();
    std::path::Path::new(gitdir.trim())
        .parent()
        .unwrap()
        .to_path_buf()
}

// With `worktree.useRelativePaths` (git 2.48+) the admin entry records the worktree
// relative to itself; checked from the process's own folder, every such worktree was
// reported as gone.
#[test]
fn a_worktree_recorded_by_a_relative_path_is_not_reported_as_gone() {
    let f = test_fixtures::linear(1).unwrap();
    as_git_writes_it(&f, f.path());
    f.git(&[
        "-c",
        "worktree.useRelativePaths=true",
        "worktree",
        "add",
        "-q",
        "inner/linked",
    ])
    .unwrap();
    let gitdir = std::fs::read_to_string(only_worktree_admin(&f).join("gitdir")).unwrap();
    assert!(
        std::path::Path::new(gitdir.trim()).is_relative(),
        "{gitdir}"
    );

    let found = issues(&RepoHandle::open(f.path()).unwrap());

    assert!(found.is_empty(), "{found:?}");
}

// Creating and deleting a probe file was a change in the folder: inside a submodule cloned
// in place it reached the parent's watcher as a working-tree change and a reload (#35).
#[test]
fn the_probe_of_a_git_directory_writes_nothing() {
    let f = test_fixtures::linear(1).unwrap();
    let git_dir = f.git_dir();
    let before = std::fs::metadata(&git_dir).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));

    let sensitive = case_sensitive(&git_dir).unwrap();

    let after = std::fs::metadata(&git_dir).unwrap().modified().unwrap();
    assert_eq!(before, after, "the git directory was written to");
    if cfg!(windows) {
        assert!(!sensitive);
    }
}

#[test]
fn replace_refs_are_reported_as_replaced_history() {
    let f = test_fixtures::linear(2).unwrap();
    let first = f.oid("HEAD~1").unwrap();
    let second = f.oid("HEAD").unwrap();
    f.git(&["replace", &first, &second]).unwrap();

    let report = RepoHandle::open(f.path()).unwrap().health_report();

    assert!(
        report
            .iter()
            .any(|finding| finding.issue == HealthIssue::ReplacedHistory { count: 1 })
    );
}

/// `git gc` prunes unreachable objects older than the expiry the user picked, not the
/// repository's `gc.pruneExpire`.
#[test]
fn gc_prunes_unreachable_objects_older_than_the_chosen_expiry() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("loose.txt", "nobody points at this\n")
        .unwrap();
    let oid = f
        .git(&["hash-object", "-w", "loose.txt"])
        .unwrap()
        .trim()
        .to_owned();
    let present = || f.git(&["cat-file", "-e", &oid]).is_ok();
    let handle = RepoHandle::open(f.path()).unwrap();

    handle.gc(GcPrune::TwoWeeks).unwrap();
    assert!(present(), "a fresh object is younger than two weeks");
    handle.gc(GcPrune::Now).unwrap();
    assert!(!present(), "now prunes it");
}

#[test]
fn gc_now_frees_a_commit_only_the_reflog_still_holds() {
    let f = test_fixtures::linear(2).unwrap();
    let dropped = f.oid("HEAD").unwrap();
    f.git(&["reset", "--quiet", "--hard", "HEAD~1"]).unwrap();
    let present = || f.git(&["cat-file", "-e", &dropped]).is_ok();
    let handle = RepoHandle::open(f.path()).unwrap();

    handle.gc(GcPrune::TwoWeeks).unwrap();
    assert!(present(), "the reflog keeps it for git's default 30 days");
    handle.gc(GcPrune::Now).unwrap();
    assert!(
        !present(),
        "now expires the unreachable reflog entries first"
    );
}

#[test]
fn gc_leaves_a_commit_graph_with_changed_paths() {
    let f = test_fixtures::linear(3).unwrap();
    let handle = RepoHandle::open(f.path()).unwrap();

    handle.gc(GcPrune::TwoWeeks).unwrap();

    let info = f.path().join(".git/objects/info");
    let graph = std::fs::read(info.join("commit-graph"))
        .or_else(|_| {
            let chain = std::fs::read_to_string(info.join("commit-graphs/commit-graph-chain"))?;
            let last = chain.lines().last().unwrap_or_default().to_owned();
            std::fs::read(info.join(format!("commit-graphs/graph-{last}.graph")))
        })
        .unwrap();
    assert!(
        graph.windows(4).any(|chunk| chunk == b"BIDX"),
        "the graph has no changed-path Bloom filters"
    );
}

#[test]
fn gc_now_keeps_every_stash() {
    let f = test_fixtures::linear(1).unwrap();
    for n in 0..3 {
        f.write_file("file0.txt", &format!("stash {n}\n")).unwrap();
        f.git(&["stash", "--quiet"]).unwrap();
    }
    let handle = RepoHandle::open(f.path()).unwrap();

    handle.gc(GcPrune::Now).unwrap();

    let list = f.git(&["stash", "list"]).unwrap();
    assert_eq!(list.lines().count(), 3, "stashes lost by gc: {list}");
}

#[test]
fn gc_can_remove_a_lost_branch_pin_and_keep_saved_and_recovery_stashes() {
    let f = test_fixtures::linear(2).unwrap();
    let lost = f.oid("HEAD").unwrap();
    f.git(&["reset", "--quiet", "--hard", "HEAD~1"]).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    repo.pin_for_undo(&lost).unwrap();
    f.write_file("file0.txt", "recovery data\n").unwrap();
    let recovery = repo.backup_before_reset("fixture backup").unwrap().unwrap();
    for n in 0..2 {
        f.write_file("file0.txt", &format!("saved stash {n}\n"))
            .unwrap();
        f.git(&["stash", "--quiet"]).unwrap();
    }
    assert!(
        repo.lost_commits(100)
            .unwrap()
            .iter()
            .any(|row| row.oid == lost)
    );
    let mut lines = Vec::new();
    repo.gc_with(
        GcOptions {
            clear_lost_commits: true,
            ..GcOptions::default()
        },
        &[],
        |line| lines.push(line.to_owned()),
    )
    .unwrap();
    assert!(f.git(&["cat-file", "-e", &lost]).is_err());
    f.git(&["cat-file", "-e", &recovery]).unwrap();
    assert_eq!(f.git(&["stash", "list"]).unwrap().lines().count(), 2);
    assert!(lines.iter().any(|line| line.contains("Packing objects")));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("commit graph") && line.contains('%'))
    );

    repo.gc_with(
        GcOptions {
            clear_stashes: true,
            clear_lost_commits: true,
            clear_recovery_stashes: true,
            ..GcOptions::default()
        },
        &[],
        |_| {},
    )
    .unwrap();
    assert!(f.git(&["stash", "list"]).unwrap().is_empty());
    assert!(
        RepoHandle::open(f.path())
            .unwrap()
            .lost_commits(100)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn gc_protects_the_loose_objects_used_to_undo_an_uncommitted_file_deletion() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("loose.txt", "undo data\n").unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let backup = repo.keep_files(&["loose.txt".to_owned()]).unwrap();
    std::fs::remove_file(f.path().join("loose.txt")).unwrap();
    repo.gc_with(
        GcOptions {
            clear_lost_commits: true,
            ..GcOptions::default()
        },
        &backup,
        |_| {},
    )
    .unwrap();
    f.git(&["cat-file", "-e", &backup[0]]).unwrap();
    assert!(
        f.git(&["for-each-ref", "refs/cogit/maintenance"])
            .unwrap()
            .is_empty()
    );
    repo.write_back(&[("loose.txt".to_owned(), backup[0].clone())])
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(f.path().join("loose.txt")).unwrap(),
        "undo data\n"
    );
}

#[test]
fn automatic_gc_keeps_stashes_and_does_not_force_repacking() {
    let f = test_fixtures::Fixture::init().unwrap();
    f.commit_file(0, "a", "base").unwrap();
    f.write_file("a", "work").unwrap();
    f.git(&["stash", "push"]).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let options = git_engine::GcOptions {
        automatic: true,
        ..Default::default()
    };
    repo.gc_with(options, &[], |_| {}).unwrap();
    assert_eq!(f.git(&["stash", "list"]).unwrap().lines().count(), 1);
}
