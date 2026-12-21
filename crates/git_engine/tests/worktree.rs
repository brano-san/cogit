// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::{FileStatus, RepoHandle, WorktreeFiles};

fn open(fixture: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(fixture.path()).unwrap()
}

fn paths(files: &[git_engine::FileEntry]) -> Vec<&str> {
    files.iter().map(|f| f.path.as_str()).collect()
}

fn status_of<'a>(files: &'a WorktreeFiles, section: &str, path: &str) -> &'a FileStatus {
    let list = if section == "staged" {
        &files.staged
    } else {
        &files.unstaged
    };
    &list
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("{path} is not in {section}: {:?}", paths(list)))
        .status
}

#[test]
fn a_clean_repository_has_nothing_to_show() {
    let f = test_fixtures::linear(2).unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert!(files.staged.is_empty());
    assert!(files.unstaged.is_empty());
}

#[test]
fn a_staged_addition_lands_in_the_staged_section() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert_eq!(paths(&files.staged), ["fresh.txt"]);
    assert_eq!(*status_of(&files, "staged", "fresh.txt"), FileStatus::Added);
    assert!(files.unstaged.is_empty());
}

#[test]
fn an_unstaged_edit_lands_in_the_unstaged_section() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "changed\n").unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert!(files.staged.is_empty());
    assert_eq!(
        *status_of(&files, "unstaged", "file0.txt"),
        FileStatus::Modified
    );
}

#[test]
fn a_file_edited_after_staging_appears_in_both_sections() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "staged\n").unwrap();
    f.git(&["add", "--", "file0.txt"]).unwrap();
    std::fs::write(f.path().join("file0.txt"), "staged then edited again\n").unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert_eq!(paths(&files.staged), ["file0.txt"]);
    assert_eq!(paths(&files.unstaged), ["file0.txt"]);
}

#[test]
fn an_untracked_file_is_marked_untracked() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("scratch.txt"), "not added\n").unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert_eq!(
        *status_of(&files, "unstaged", "scratch.txt"),
        FileStatus::Untracked
    );
}

#[test]
fn a_deletion_is_reported_on_the_side_it_happened() {
    let f = test_fixtures::linear(2).unwrap();
    std::fs::remove_file(f.path().join("file0.txt")).unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert_eq!(
        *status_of(&files, "unstaged", "file0.txt"),
        FileStatus::Deleted
    );
}

#[test]
fn a_staged_deletion_is_reported_as_staged() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["rm", "--", "file0.txt"]).unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert_eq!(
        *status_of(&files, "staged", "file0.txt"),
        FileStatus::Deleted
    );
}

#[test]
fn a_conflicted_file_is_marked_conflicted() {
    let f = test_fixtures::conflicted().unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert!(
        files
            .unstaged
            .iter()
            .any(|e| e.status == FileStatus::Conflicted),
        "an interrupted merge must surface its conflicts: {:?}",
        files
    );
}

#[test]
fn nested_paths_use_forward_slashes() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::create_dir_all(f.path().join("src/deep")).unwrap();
    std::fs::write(f.path().join("src/deep/new.rs"), "fn main() {}\n").unwrap();
    f.git(&["add", "--", "src/deep/new.rs"]).unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert_eq!(paths(&files.staged), ["src/deep/new.rs"]);
}

#[test]
fn a_bare_repository_has_no_worktree_files() {
    let f = test_fixtures::bare().unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert!(files.staged.is_empty());
    assert!(files.unstaged.is_empty());
}

#[test]
fn each_section_is_sorted_by_path() {
    let f = test_fixtures::linear(1).unwrap();
    for name in ["zebra.txt", "alpha.txt", "middle.txt"] {
        std::fs::write(f.path().join(name), "x\n").unwrap();
    }
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();
    let listed = paths(&files.unstaged);

    let mut sorted = listed.clone();
    sorted.sort_unstable();
    assert_eq!(listed, sorted);
}

#[test]
fn every_untracked_file_is_a_row_of_its_own() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("generated/a.txt", "x").unwrap();
    f.write_file("generated/deep/b.txt", "x").unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert_eq!(
        paths(&files.unstaged),
        ["generated/a.txt", "generated/deep/b.txt"]
    );
    assert!(
        files
            .unstaged
            .iter()
            .all(|file| file.status == FileStatus::Untracked)
    );
}

#[test]
fn renaming_a_directory_lists_one_change_per_file() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(1, "before/a.txt", "identical contents\n")
        .unwrap();
    f.commit_file(2, "before/deep/b.txt", "identical contents\n")
        .unwrap();
    f.commit_file(3, "before/empty.txt", "").unwrap();
    f.commit_file(4, "before/gone.txt", "gone\n").unwrap();
    std::fs::remove_file(f.path().join("before/gone.txt")).unwrap();
    std::fs::rename(f.path().join("before"), f.path().join("after")).unwrap();
    f.write_file("after/new.txt", "brand new\n").unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();
    assert!(files.staged.is_empty());
    assert_eq!(
        files
            .unstaged
            .iter()
            .map(|file| (file.path.as_str(), file.old_path.as_deref(), file.status))
            .collect::<Vec<_>>(),
        [
            ("after/a.txt", Some("before/a.txt"), FileStatus::Renamed),
            (
                "after/deep/b.txt",
                Some("before/deep/b.txt"),
                FileStatus::Renamed,
            ),
            (
                "after/empty.txt",
                Some("before/empty.txt"),
                FileStatus::Renamed,
            ),
            ("after/new.txt", None, FileStatus::Untracked),
            ("before/gone.txt", None, FileStatus::Deleted),
        ]
    );
    assert_eq!(files.state, repo.working_state().unwrap());
    assert_eq!(files.change_counts(), (4, 1));
    assert_eq!(repo.change_counts().unwrap(), (4, 1));
}

#[test]
fn counters_cover_a_large_untracked_directory_with_and_without_a_move() {
    let f = test_fixtures::linear(1).unwrap();
    let dir = f.path().join("fresh");
    std::fs::create_dir(&dir).unwrap();
    for i in 0..1025 {
        std::fs::write(dir.join(i.to_string()), "other\n").unwrap();
    }
    let repo = open(&f);
    assert_eq!(repo.change_counts().unwrap(), (0, 1025));
    assert_eq!(repo.status().unwrap().untracked, 1025);
    std::fs::rename(f.path().join("file0.txt"), dir.join("moved")).unwrap();
    let files = repo.worktree_files().unwrap();
    assert_eq!(files.change_counts(), (1, 1025));
    assert_eq!(repo.change_counts().unwrap(), files.change_counts());
    assert_eq!(repo.working_state().unwrap(), files.state);
}

// APFS refuses file names that are not UTF-8.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn a_staged_non_utf8_path_removed_from_disk_is_counted_once() {
    use std::os::unix::ffi::OsStrExt;
    let f = test_fixtures::linear(1).unwrap();
    let path = f.path().join(std::ffi::OsStr::from_bytes(b"b\xff.txt"));
    std::fs::write(&path, "staged\n").unwrap();
    f.git(&["add", "-A"]).unwrap();
    std::fs::remove_file(path).unwrap();
    f.write_file("extra.txt", "unrelated\n").unwrap();
    let repo = open(&f);
    assert!(repo.worktree_files().is_err());
    assert_eq!(repo.change_counts().unwrap(), (1, 1));
    assert_eq!(repo.working_state().unwrap().status.untracked, 1);
    f.write_file("b\u{fffd}.txt", "valid\n").unwrap();
    f.git(&["add", "b\u{fffd}.txt"]).unwrap();
    assert_eq!(repo.change_counts().unwrap(), (2, 1));
    for n in 0..1025 {
        f.write_file(&format!("extra{n}"), "unrelated\n").unwrap();
    }
    assert_eq!(repo.change_counts().unwrap(), (2, 1026));
    let status = repo.status().unwrap();
    assert_eq!(
        (status.staged, status.unstaged, status.untracked),
        (2, 1, 1026)
    );
}

#[test]
fn counters_include_the_staged_source_of_an_unstaged_rename() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("file0.txt", "edited before the move\n")
        .unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    std::fs::rename(f.path().join("file0.txt"), f.path().join("after.txt")).unwrap();
    f.write_file("other.txt", "unrelated\n").unwrap();
    let repo = open(&f);
    let files = repo.worktree_files().unwrap();
    assert_eq!(files.change_counts(), (2, 1));
    assert_eq!(files.change_counts(), repo.change_counts().unwrap());
    assert_eq!(files.state, repo.working_state().unwrap());
}

#[test]
fn a_rename_can_be_diffed_staged_and_discarded_by_its_new_name() {
    let f = test_fixtures::linear(1).unwrap();
    let source = "file0.txt";
    let target = "elsewhere/renamed.txt";
    f.write_file("elsewhere/keep.txt", "unrelated\n").unwrap();
    std::fs::rename(f.path().join(source), f.path().join(target)).unwrap();
    let repo = open(&f);
    let picked = [target.to_owned()];

    let (old, new) = repo
        .diff_sides(&git_engine::DiffSpec::WorkTreeVsIndex, target)
        .unwrap();
    assert_eq!(old.as_deref(), Some(b"content 0\n".as_slice()));
    assert_eq!(old, new);

    repo.stage(&picked).unwrap();
    let files = repo.worktree_files().unwrap();
    assert_eq!(paths(&files.staged), [target]);
    assert_eq!(files.staged[0].status, FileStatus::Renamed);
    assert_eq!(files.staged[0].old_path.as_deref(), Some(source));

    repo.unstage(&picked).unwrap();
    repo.discard(&picked).unwrap();
    assert!(f.path().join(source).is_file());
    assert!(!f.path().join(target).exists());
    assert!(f.path().join("elsewhere/keep.txt").is_file());
}

#[test]
fn a_directory_at_the_old_name_is_not_touched_by_staging_the_new_name() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::rename(f.path().join("file0.txt"), f.path().join("moved.txt")).unwrap();
    f.write_file("file0.txt/keep.txt", "unrelated data\n")
        .unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();
    assert_eq!(
        *status_of(&files, "unstaged", "moved.txt"),
        FileStatus::Untracked
    );
    repo.stage(&["moved.txt".to_owned()]).unwrap();

    assert_eq!(paths(&repo.worktree_files().unwrap().staged), ["moved.txt"]);
    assert!(f.path().join("file0.txt/keep.txt").is_file());
}

#[test]
fn a_single_untracked_file_is_listed_by_its_name() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("loose.txt"), "x").unwrap();
    let repo = open(&f);

    assert_eq!(
        paths(&repo.worktree_files().unwrap().unstaged),
        ["loose.txt"]
    );
}

#[test]
fn tracked_changes_inside_a_directory_are_never_collapsed() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::create_dir_all(f.path().join("src")).unwrap();
    std::fs::write(f.path().join("src/kept.txt"), "one\n").unwrap();
    f.git(&["add", "--", "src/kept.txt"]).unwrap();
    f.commit_staged(1, "add src/kept.txt").unwrap();
    std::fs::write(f.path().join("src/kept.txt"), "two\n").unwrap();
    std::fs::write(f.path().join("src/new.txt"), "x").unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert!(
        paths(&files.unstaged).contains(&"src/kept.txt"),
        "a tracked edit must stay visible: {:?}",
        paths(&files.unstaged)
    );
}

#[test]
fn ignoring_a_path_writes_it_to_gitignore() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("secret.env"), "TOKEN=1\n").unwrap();
    let repo = open(&f);

    repo.add_to_gitignore(&["secret.env".to_owned()]).unwrap();

    let ignore = std::fs::read_to_string(f.path().join(".gitignore")).unwrap();
    assert!(ignore.contains("secret.env"), "{ignore:?}");
    assert!(
        !repo
            .worktree_files()
            .unwrap()
            .unstaged
            .iter()
            .any(|e| e.path == "secret.env"),
        "an ignored file leaves the list"
    );
}

#[test]
fn ignoring_appends_without_losing_what_was_there() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitignore", "already-here\n").unwrap();
    let repo = open(&f);

    repo.add_to_gitignore(&["and-this".to_owned()]).unwrap();

    let ignore = std::fs::read_to_string(f.path().join(".gitignore")).unwrap();
    assert!(ignore.contains("already-here"));
    assert!(ignore.contains("and-this"));
}

#[test]
fn ignoring_the_same_path_twice_does_not_duplicate_it() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);
    repo.add_to_gitignore(&["once".to_owned()]).unwrap();

    repo.add_to_gitignore(&["once".to_owned()]).unwrap();

    let ignore = std::fs::read_to_string(f.path().join(".gitignore")).unwrap();
    assert_eq!(ignore.matches("once").count(), 1, "{ignore:?}");
}

#[test]
fn an_empty_ignore_list_is_refused() {
    let f = test_fixtures::linear(1).unwrap();
    assert!(open(&f).add_to_gitignore(&[]).is_err());
}

#[test]
fn deleting_an_untracked_file_removes_it_from_disk() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("junk.txt"), "x").unwrap();
    let repo = open(&f);

    repo.delete_untracked(&["junk.txt".to_owned()]).unwrap();

    assert!(!f.path().join("junk.txt").exists());
}

#[test]
fn deleting_refuses_a_tracked_file() {
    let f = test_fixtures::linear(2).unwrap();
    let repo = open(&f);

    assert!(repo.delete_untracked(&["file0.txt".to_owned()]).is_err());
    assert!(
        f.path().join("file0.txt").exists(),
        "a tracked file must survive a refused delete"
    );
}

// A `.gitignore` that is not UTF-8 read as empty, and was written back as the one new line.
#[test]
fn ignoring_keeps_a_gitignore_that_is_not_utf8() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join(".gitignore"), b"# \xe9t\xe9\nbuild/\n").unwrap();

    open(&f).add_to_gitignore(&["x.log".to_owned()]).unwrap();

    let bytes = std::fs::read(f.path().join(".gitignore")).unwrap();
    assert!(bytes.starts_with(b"# \xe9t\xe9\nbuild/\n"), "{bytes:?}");
}

fn untracked(repo: &RepoHandle) -> Vec<String> {
    repo.worktree_files()
        .unwrap()
        .unstaged
        .into_iter()
        .filter(|entry| entry.status == git_engine::FileStatus::Untracked)
        .map(|entry| entry.path)
        .collect()
}

// Written as a pattern, `test[1].txt` ignored `test1.txt` and not itself.
#[test]
fn ignoring_a_name_with_brackets_ignores_that_file_only() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("test[1].txt"), "chosen\n").unwrap();
    std::fs::write(f.path().join("test1.txt"), "not chosen\n").unwrap();
    let repo = open(&f);

    repo.add_to_gitignore(&["test[1].txt".to_owned()]).unwrap();

    let left = untracked(&repo);
    assert!(!left.contains(&"test[1].txt".to_owned()), "{left:?}");
    assert!(left.contains(&"test1.txt".to_owned()), "{left:?}");
}

#[test]
fn ignoring_a_file_at_the_top_leaves_its_namesakes_in_folders_alone() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::create_dir_all(f.path().join("sub")).unwrap();
    std::fs::write(f.path().join("secret.env"), "top\n").unwrap();
    std::fs::write(f.path().join("sub/secret.env"), "nested\n").unwrap();
    let repo = open(&f);

    repo.add_to_gitignore(&["secret.env".to_owned()]).unwrap();

    let left = untracked(&repo);
    assert!(left.iter().any(|path| path.starts_with("sub/")), "{left:?}");
}

// `git add -N` leaves an entry gix's tree-to-index diff skips and its index-to-worktree
// status calls IntentToAdd: the file was in neither section, so Cogit could not stage it.
#[test]
fn an_intent_to_add_file_is_an_addition_waiting_to_be_staged() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("planned.txt", "soon\n").unwrap();
    f.git(&["add", "-N", "--", "planned.txt"]).unwrap();

    let files = open(&f).worktree_files().unwrap();

    assert_eq!(
        status_of(&files, "unstaged", "planned.txt"),
        &FileStatus::Added
    );
    assert!(paths(&files.staged).is_empty(), "{:?}", files.staged);
}

fn inside_submodule(f: &test_fixtures::Fixture, edit: impl FnOnce(&std::path::Path)) {
    let module = f.path().join("vendor/lib");
    f.git(&["-C", "vendor/lib", "config", "user.name", "t"])
        .unwrap();
    edit(&module);
}

#[test]
fn a_submodule_with_a_new_commit_is_listed_modified() {
    let f = test_fixtures::with_submodule().unwrap();
    f.git(&[
        "-C",
        "vendor/lib",
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "--allow-empty",
        "-m",
        "x",
    ])
    .unwrap();

    let files = open(&f).worktree_files().unwrap();

    assert_eq!(
        status_of(&files, "unstaged", "vendor/lib"),
        &FileStatus::Modified
    );
}

#[test]
fn staging_a_dirty_submodule_records_its_commit_and_unstaging_reverts_it() {
    let f = test_fixtures::with_submodule().unwrap();
    let tracked = f.git(&["-C", "vendor/lib", "ls-files"]).unwrap();
    let tracked = tracked.lines().next().unwrap().to_owned();
    inside_submodule(&f, |m| std::fs::write(m.join(&tracked), "dirty\n").unwrap());
    let repo = open(&f);

    repo.stage(&["vendor/lib".to_owned()]).unwrap();
    repo.unstage(&["vendor/lib".to_owned()]).unwrap();

    let files = repo.worktree_files().unwrap();
    assert!(files.staged.is_empty(), "{:?}", files.staged);
}

fn submodule_row(f: &test_fixtures::Fixture) -> git_engine::FileEntry {
    let files = open(f).worktree_files().unwrap();
    files
        .unstaged
        .into_iter()
        .find(|e| e.path == "vendor/lib")
        .unwrap()
}

#[test]
fn a_submodule_with_only_changes_inside_is_not_listed() {
    let f = test_fixtures::with_submodule().unwrap();
    let tracked = f.git(&["-C", "vendor/lib", "ls-files"]).unwrap();
    let tracked = tracked.lines().next().unwrap().to_owned();
    inside_submodule(&f, |m| {
        std::fs::write(
            m.join(&tracked),
            "dirty
",
        )
        .unwrap()
    });
    inside_submodule(&f, |m| {
        std::fs::write(
            m.join("new.txt"),
            "x
",
        )
        .unwrap()
    });
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();

    assert!(
        files.unstaged.iter().all(|e| e.path != "vendor/lib"),
        "{:?}",
        files.unstaged
    );
    assert_eq!(repo.change_counts().unwrap(), (0, 0));
    assert!(!repo.has_changes().unwrap());
}

#[test]
fn a_moved_submodule_row_also_says_what_changed_inside() {
    let f = test_fixtures::with_submodule().unwrap();
    f.git(&[
        "-C",
        "vendor/lib",
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "--allow-empty",
        "-m",
        "x",
    ])
    .unwrap();
    let tracked = f.git(&["-C", "vendor/lib", "ls-files"]).unwrap();
    let tracked = tracked.lines().next().unwrap().to_owned();
    inside_submodule(&f, |m| {
        std::fs::write(
            m.join(&tracked),
            "dirty
",
        )
        .unwrap()
    });
    inside_submodule(&f, |m| {
        std::fs::write(
            m.join("new.txt"),
            "x
",
        )
        .unwrap()
    });

    let change = submodule_row(&f).submodule.unwrap();

    assert!(
        change.new_commits && change.modified && change.untracked,
        "{change:?}"
    );
}

#[test]
fn a_repository_nested_without_a_gitlink_is_not_listed() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(
        "nested/a.txt",
        "x
",
    )
    .unwrap();
    f.git(&[
        "-C",
        "nested",
        "init",
        "--object-format=sha1",
        "--ref-format=files",
        "-q",
    ])
    .unwrap();
    f.write_file(
        "other.txt",
        "x
",
    )
    .unwrap();

    let files = open(&f).worktree_files().unwrap();

    let paths: Vec<&str> = files.unstaged.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, ["other.txt"]);
}

#[test]
fn staging_a_moved_submodule_records_its_commit() {
    let f = test_fixtures::with_submodule().unwrap();
    f.git(&[
        "-C",
        "vendor/lib",
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "--allow-empty",
        "-m",
        "x",
    ])
    .unwrap();
    let repo = open(&f);

    repo.stage(&["vendor/lib".to_owned()]).unwrap();

    let files = repo.worktree_files().unwrap();
    assert_eq!(
        status_of(&files, "staged", "vendor/lib"),
        &FileStatus::Modified
    );
    assert!(files.unstaged.iter().all(|e| e.path != "vendor/lib"));
}

#[test]
fn a_submodule_row_with_a_moved_commit_says_so() {
    let f = test_fixtures::with_submodule().unwrap();
    f.git(&[
        "-C",
        "vendor/lib",
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "--allow-empty",
        "-m",
        "x",
    ])
    .unwrap();
    let change = submodule_row(&f).submodule.unwrap();
    assert!(
        change.new_commits && !change.modified && !change.untracked,
        "{change:?}"
    );
}

#[test]
fn a_plain_file_row_has_no_submodule_state() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("a.txt", "x\n").unwrap();
    let files = open(&f).worktree_files().unwrap();
    assert!(files.unstaged.iter().all(|e| e.submodule.is_none()));
}

fn conflict_row(f: &test_fixtures::Fixture, path: &str) -> git_engine::FileEntry {
    open(f)
        .worktree_files()
        .unwrap()
        .unstaged
        .into_iter()
        .find(|e| e.path == path)
        .unwrap()
}

#[test]
fn both_modified_conflict_says_both_modified() {
    let f = test_fixtures::conflicted().unwrap();
    let row = conflict_row(&f, "conflict.txt");
    assert_eq!(row.conflict, Some(git_engine::ConflictKind::BothModified));
}

#[test]
fn a_file_deleted_by_us_says_deleted_by_us() {
    let f = test_fixtures::empty().unwrap();
    f.write_file("f.txt", "base\n").unwrap();
    f.git(&["add", "--", "f.txt"]).unwrap();
    f.commit_staged(10, "base").unwrap();
    f.git(&["switch", "-c", "theirs"]).unwrap();
    f.write_file("f.txt", "theirs\n").unwrap();
    f.git(&["add", "--", "f.txt"]).unwrap();
    f.commit_staged(11, "theirs").unwrap();
    f.git(&["switch", "main"]).unwrap();
    f.git(&["rm", "--", "f.txt"]).unwrap();
    f.commit_staged(12, "ours deletes").unwrap();
    let _ = f.git(&["merge", "theirs"]);
    let rows = open(&f).worktree_files().unwrap().unstaged;
    assert_eq!(rows.len(), 1, "the conflict is listed once: {rows:?}");
    assert_eq!(
        conflict_row(&f, "f.txt").conflict,
        Some(git_engine::ConflictKind::DeletedByUs)
    );
}

#[test]
fn a_file_added_on_both_sides_says_both_added() {
    let f = test_fixtures::empty().unwrap();
    f.write_file("base.txt", "x\n").unwrap();
    f.git(&["add", "--", "base.txt"]).unwrap();
    f.commit_staged(10, "base").unwrap();
    f.git(&["switch", "-c", "theirs"]).unwrap();
    f.write_file("n.txt", "theirs\n").unwrap();
    f.git(&["add", "--", "n.txt"]).unwrap();
    f.commit_staged(11, "theirs").unwrap();
    f.git(&["switch", "main"]).unwrap();
    f.write_file("n.txt", "ours\n").unwrap();
    f.git(&["add", "--", "n.txt"]).unwrap();
    f.commit_staged(12, "ours").unwrap();
    let _ = f.git(&["merge", "theirs"]);
    assert_eq!(
        conflict_row(&f, "n.txt").conflict,
        Some(git_engine::ConflictKind::BothAdded)
    );
}

#[test]
fn a_plain_change_has_no_conflict_kind() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("file0.txt", "changed\n").unwrap();
    assert_eq!(conflict_row(&f, "file0.txt").conflict, None);
}

#[test]
fn a_broken_submodule_leaves_the_rest_of_the_status_readable() {
    let f = test_fixtures::with_submodule().unwrap();
    let module = f.path().join("vendor/lib");
    std::fs::remove_dir_all(module.join(".git")).ok();
    std::fs::remove_file(module.join(".git")).ok();
    std::fs::write(module.join(".git"), "gitdir: ../../.git/modules/gone\n").unwrap();
    f.write_file("loose.txt", "new\n").unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();

    let listed = repo.worktree_files().unwrap();
    assert!(
        listed.unstaged.iter().any(|file| file.path == "loose.txt"),
        "{listed:?}"
    );
    assert!(repo.status().unwrap().untracked >= 1);
    assert!(repo.has_changes().unwrap());
    assert!(repo.change_counts().unwrap().1 >= 1);
}

#[test]
fn the_files_list_counts_changes_as_the_worktree_count_does() {
    let f = test_fixtures::linear(4).unwrap();
    f.write_file("file0.txt", "staged edit\n").unwrap();
    f.git(&["add", "--", "file0.txt"]).unwrap();
    f.write_file("file0.txt", "staged, then edited again\n")
        .unwrap();
    f.git(&["rm", "-q", "--", "file1.txt"]).unwrap();
    f.write_file("file2.txt", "unstaged edit\n").unwrap();
    f.write_file("loose.txt", "new\n").unwrap();
    f.write_file("fresh/a.txt", "new\n").unwrap();
    f.write_file("fresh/b.txt", "new\n").unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();

    assert_eq!(
        repo.worktree_files().unwrap().change_counts(),
        repo.change_counts().unwrap()
    );
}

fn commit_inside_submodule(f: &test_fixtures::Fixture) {
    f.git(&[
        "-C",
        "vendor/lib",
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "--allow-empty",
        "-m",
        "x",
    ])
    .unwrap();
}

#[test]
fn a_repaired_gitdir_file_brings_the_submodule_back_into_the_status() {
    let f = test_fixtures::with_submodule().unwrap();
    let link = f.path().join("vendor/lib/.git");
    let original = std::fs::read(&link).unwrap();
    std::fs::write(&link, "gitdir: ../../.git/modules/gone\n").unwrap();
    let repo = open(&f);
    assert!(
        !repo
            .worktree_files()
            .unwrap()
            .unstaged
            .iter()
            .any(|file| file.path == "vendor/lib")
    );

    std::fs::write(&link, original).unwrap();
    commit_inside_submodule(&f);

    assert_eq!(
        status_of(&repo.worktree_files().unwrap(), "unstaged", "vendor/lib"),
        &FileStatus::Modified
    );
    assert_eq!(repo.status().unwrap().unstaged, 1);
}

#[test]
fn a_restored_submodule_repository_brings_the_submodule_back_into_the_status() {
    let f = test_fixtures::with_submodule().unwrap();
    let gitdir = f.path().join(".git/modules/vendor/lib");
    let aside = f.path().join(".git/aside");
    std::fs::rename(&gitdir, &aside).unwrap();
    let repo = open(&f);
    assert_eq!(repo.status().unwrap().unstaged, 0);

    std::fs::rename(&aside, &gitdir).unwrap();
    commit_inside_submodule(&f);

    assert_eq!(repo.status().unwrap().unstaged, 1);
}

#[test]
fn unchanged_expansion_borrows_the_selected_paths() {
    let fixture = test_fixtures::linear(1).unwrap();
    let repo = open(&fixture);
    for count in [1, 200, 5000] {
        let paths = vec!["file0.txt".to_owned(); count];
        let result = repo.with_unstaged_rename_sources(&paths).unwrap();
        assert_eq!(result.as_ptr(), paths.as_ptr());
    }
    std::fs::rename(fixture.path().join("file0.txt"), fixture.path().join("new")).unwrap();
    let renamed = ["new".to_owned()];
    let result = repo.with_unstaged_rename_sources(&renamed).unwrap();
    assert_eq!(&result[..], ["new", "file0.txt"]);
}

#[test]
#[ignore]
#[allow(clippy::print_stdout)]
fn measure_unchanged_selection_expansion() {
    let fixture = test_fixtures::linear(1).unwrap();
    let repo = open(&fixture);
    for count in [1, 200, 5000] {
        let paths = vec!["file0.txt".to_owned(); count];
        let mut times = [Vec::new(), Vec::new()];
        for _ in 0..5 {
            for (strategy, samples) in times.iter_mut().enumerate() {
                let start = std::time::Instant::now();
                let expanded = repo.with_unstaged_rename_sources(&paths).unwrap();
                if strategy == 0 {
                    std::hint::black_box(expanded.into_owned());
                } else {
                    std::hint::black_box(expanded);
                }
                samples.push(start.elapsed());
            }
        }
        for (label, mut samples) in ["owned", "borrowed"].into_iter().zip(times) {
            samples.sort_unstable();
            println!("{count} {label} median {:?}", samples[2]);
        }
    }
}
