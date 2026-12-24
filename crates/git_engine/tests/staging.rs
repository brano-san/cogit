// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::{FileStatus, RepoHandle};

fn open(fixture: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(fixture.path()).unwrap()
}

fn staged(repo: &RepoHandle) -> Vec<String> {
    repo.worktree_files()
        .unwrap()
        .staged
        .into_iter()
        .map(|f| f.path)
        .collect()
}

fn unstaged(repo: &RepoHandle) -> Vec<String> {
    repo.worktree_files()
        .unwrap()
        .unstaged
        .into_iter()
        .map(|f| f.path)
        .collect()
}

#[test]
fn staging_moves_a_file_from_unstaged_to_staged() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "edited\n").unwrap();
    let repo = open(&f);

    repo.stage(&["file0.txt".to_owned()]).unwrap();

    assert_eq!(staged(&repo), ["file0.txt"]);
    assert!(unstaged(&repo).is_empty());
}

#[test]
fn staging_an_untracked_file_adds_it() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    let repo = open(&f);

    repo.stage(&["fresh.txt".to_owned()]).unwrap();

    let files = repo.worktree_files().unwrap();
    assert_eq!(files.staged[0].status, FileStatus::Added);
}

#[test]
fn staging_a_deletion_records_the_removal() {
    let f = test_fixtures::linear(2).unwrap();
    std::fs::remove_file(f.path().join("file0.txt")).unwrap();
    let repo = open(&f);

    repo.stage(&["file0.txt".to_owned()]).unwrap();

    let files = repo.worktree_files().unwrap();
    assert_eq!(files.staged[0].status, FileStatus::Deleted);
    assert!(files.unstaged.is_empty());
}

#[test]
fn unstaging_moves_a_file_back() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "edited\n").unwrap();
    f.git(&["add", "--", "file0.txt"]).unwrap();
    let repo = open(&f);

    repo.unstage(&["file0.txt".to_owned()]).unwrap();

    assert!(staged(&repo).is_empty());
    assert_eq!(unstaged(&repo), ["file0.txt"]);
}

#[test]
fn unstaging_a_new_file_leaves_it_untracked_not_deleted() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    let repo = open(&f);

    repo.unstage(&["fresh.txt".to_owned()]).unwrap();

    let files = repo.worktree_files().unwrap();
    assert_eq!(files.unstaged[0].status, FileStatus::Untracked);
    assert!(
        f.path().join("fresh.txt").exists(),
        "unstaging must never touch the file on disk"
    );
}

#[test]
fn unstaging_on_an_unborn_head_still_works() {
    let f = test_fixtures::empty().unwrap();
    std::fs::write(f.path().join("first.txt"), "content\n").unwrap();
    f.git(&["add", "--", "first.txt"]).unwrap();
    let repo = open(&f);

    repo.unstage(&["first.txt".to_owned()]).unwrap();

    assert!(
        staged(&repo).is_empty(),
        "INV-07: no HEAD is a normal state"
    );
}

/// A committed file, then `git mv` of it to `moved.txt`.
fn staged_rename() -> (test_fixtures::Fixture, String) {
    let f = test_fixtures::linear(1).unwrap();
    let old = f
        .git(&["ls-files"])
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned();
    f.git(&["mv", "--", &old, "moved.txt"]).unwrap();
    (f, old)
}

// A staged rename is one row named by its new path; unstaging only that path left the
// deletion of the old one staged.
#[test]
fn unstaging_a_rename_takes_back_both_of_its_sides() {
    let (f, old) = staged_rename();
    let repo = open(&f);

    repo.unstage(&["moved.txt".to_owned()]).unwrap();

    assert_eq!(
        f.git(&["diff", "--cached", "--name-only"]).unwrap().trim(),
        ""
    );
    assert!(f.path().join("moved.txt").exists());
    assert!(
        !f.path().join(&old).exists(),
        "unstaging never touches the disk"
    );
}

// Before the first commit unstaging went through `rm --cached`, which refuses a file edited
// after `add`: "staged content different from both the file and the HEAD".
#[test]
fn unstaging_before_the_first_commit_takes_a_file_edited_since_add() {
    let f = test_fixtures::empty().unwrap();
    std::fs::write(f.path().join("first.txt"), "content\n").unwrap();
    f.git(&["add", "--", "first.txt"]).unwrap();
    std::fs::write(f.path().join("first.txt"), "content\nmore\n").unwrap();
    let repo = open(&f);

    repo.unstage(&["first.txt".to_owned()]).unwrap();

    assert!(staged(&repo).is_empty());
    assert_eq!(unstaged(&repo), ["first.txt"]);
    assert_eq!(
        std::fs::read_to_string(f.path().join("first.txt")).unwrap(),
        "content\nmore\n"
    );
}

#[test]
fn discarding_restores_the_file_from_the_index() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "unwanted\n").unwrap();
    let repo = open(&f);

    repo.discard(&["file0.txt".to_owned()]).unwrap();

    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "content 0\n"
    );
    assert!(unstaged(&repo).is_empty());
}

#[test]
fn discarding_deletes_an_untracked_file() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("scratch.txt"), "junk\n").unwrap();
    let repo = open(&f);

    repo.discard(&["scratch.txt".to_owned()]).unwrap();

    assert!(!f.path().join("scratch.txt").exists());
}

#[test]
fn discarding_brings_back_a_file_deleted_from_disk() {
    let f = test_fixtures::linear(2).unwrap();
    std::fs::remove_file(f.path().join("file0.txt")).unwrap();
    let repo = open(&f);

    repo.discard(&["file0.txt".to_owned()]).unwrap();

    assert!(f.path().join("file0.txt").exists());
}

#[test]
fn several_paths_are_handled_in_one_call() {
    let f = test_fixtures::linear(3).unwrap();
    for name in ["file0.txt", "file1.txt", "file2.txt"] {
        std::fs::write(f.path().join(name), "touched\n").unwrap();
    }
    let repo = open(&f);

    repo.stage(&[
        "file0.txt".to_owned(),
        "file1.txt".to_owned(),
        "file2.txt".to_owned(),
    ])
    .unwrap();

    assert_eq!(staged(&repo).len(), 3);
}

#[test]
fn a_path_with_spaces_is_not_split() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("two words.txt"), "body\n").unwrap();
    let repo = open(&f);

    repo.stage(&["two words.txt".to_owned()]).unwrap();

    assert_eq!(staged(&repo), ["two words.txt"]);
}

#[test]
fn an_empty_path_list_is_refused_rather_than_staging_everything() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "edited\n").unwrap();
    let repo = open(&f);

    assert!(repo.stage(&[]).is_err());
    assert!(repo.unstage(&[]).is_err());
    assert!(repo.discard(&[]).is_err());
    assert_eq!(
        unstaged(&repo),
        ["file0.txt"],
        "an empty list must change nothing"
    );
}

#[test]
fn a_path_that_does_not_exist_reports_gits_own_words() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    let err = repo.stage(&["never-existed.txt".to_owned()]).unwrap_err();

    match err {
        git_engine::GitError::Command(details) => {
            assert!(details.stderr.contains("never-existed.txt"), "{details:?}");
        }
        other => panic!("expected a command failure, got {other:?}"),
    }
}

/// Longer together than the 32 767 characters Windows allows a whole command line. At the
/// root: an untracked directory is listed as one entry, never file by file.
fn many_untracked(f: &test_fixtures::Fixture) -> Vec<String> {
    (0..1200)
        .map(|i| {
            let name = format!("a-file-whose-name-is-long-enough-to-matter-{i:04}.txt");
            std::fs::write(f.path().join(&name), "x\n").unwrap();
            name
        })
        .collect()
}

#[test]
fn a_list_longer_than_a_command_line_is_staged_and_unstaged_whole() {
    let f = test_fixtures::linear(1).unwrap();
    let paths = many_untracked(&f);
    let repo = open(&f);

    repo.stage(&paths).unwrap();
    assert_eq!(staged(&repo).len(), paths.len());

    repo.unstage(&paths).unwrap();
    assert!(staged(&repo).is_empty());
}

#[test]
fn a_list_longer_than_a_command_line_is_discarded_whole() {
    let f = test_fixtures::linear(1).unwrap();
    let paths = many_untracked(&f);
    let repo = open(&f);

    repo.discard(&paths).unwrap();

    assert!(unstaged(&repo).is_empty());
}

#[test]
fn a_list_too_long_to_stash_is_refused_before_anything_changes() {
    let f = test_fixtures::linear(1).unwrap();
    let paths = many_untracked(&f);
    let repo = open(&f);

    assert!(repo.stash_paths(&paths, "many").is_err());

    assert!(repo.stashes().unwrap().is_empty());
    assert_eq!(unstaged(&repo).len(), paths.len());
}

// Paths went to git as pathspecs, where `[1]` is a character class: discarding
// `test[1].txt` also deleted the untracked `test1.txt` beside it.
#[test]
fn discarding_a_name_with_brackets_touches_only_that_file() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("test[1].txt"), "chosen\n").unwrap();
    std::fs::write(f.path().join("test1.txt"), "not chosen\n").unwrap();

    open(&f).discard(&["test[1].txt".to_owned()]).unwrap();

    assert!(!f.path().join("test[1].txt").exists());
    assert_eq!(
        std::fs::read_to_string(f.path().join("test1.txt")).unwrap(),
        "not chosen\n"
    );
}

#[test]
fn staging_a_name_with_brackets_stages_only_that_file() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("test[1].txt"), "chosen\n").unwrap();
    std::fs::write(f.path().join("test1.txt"), "not chosen\n").unwrap();
    let repo = open(&f);

    repo.stage(&["test[1].txt".to_owned()]).unwrap();

    let staged = f.git(&["diff", "--cached", "--name-only"]).unwrap();
    assert_eq!(staged.trim(), "test[1].txt");
}

// Stage all is one `git add --all`: no pathspec for git to match against every entry.
#[test]
fn staging_everything_takes_edits_deletions_and_new_files() {
    let f = test_fixtures::linear(3).unwrap();
    std::fs::write(f.path().join("file0.txt"), "edited\n").unwrap();
    std::fs::remove_file(f.path().join("file1.txt")).unwrap();
    std::fs::create_dir_all(f.path().join("new dir")).unwrap();
    for name in ["new dir/two words.txt", "-leading.txt", "ünïcødé.txt"] {
        std::fs::write(f.path().join(name), "fresh\n").unwrap();
    }
    let repo = open(&f);

    repo.stage_all(5).unwrap();

    assert_eq!(
        staged(&repo),
        [
            "-leading.txt",
            "file0.txt",
            "file1.txt",
            "new dir/two words.txt",
            "ünïcødé.txt"
        ]
    );
    assert!(unstaged(&repo).is_empty(), "{:?}", unstaged(&repo));
}

#[test]
fn staging_everything_leaves_ignored_files_alone() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, ".gitignore", "*.log\n").unwrap();
    std::fs::write(f.path().join("build.log"), "noise\n").unwrap();
    std::fs::write(f.path().join("file0.txt"), "edited\n").unwrap();
    let repo = open(&f);

    repo.stage_all(5).unwrap();

    assert_eq!(staged(&repo), ["file0.txt"]);
}

#[test]
fn staging_everything_reaches_into_nested_folders() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::create_dir_all(f.path().join("deep/er")).unwrap();
    std::fs::write(f.path().join("deep/er/inner.txt"), "in\n").unwrap();
    std::fs::write(f.path().join("file0.txt"), "edited\n").unwrap();
    let repo = open(&f);

    repo.stage_all(5).unwrap();

    assert_eq!(staged(&repo), ["deep/er/inner.txt", "file0.txt"]);
}

fn packs(f: &test_fixtures::Fixture) -> usize {
    std::fs::read_dir(f.git_dir().join("objects/pack"))
        .map(|dir| {
            dir.filter(|entry| {
                entry
                    .as_ref()
                    .is_ok_and(|entry| entry.path().extension().is_some_and(|ext| ext == "pack"))
            })
            .count()
        })
        .unwrap_or(0)
}

fn loose(f: &test_fixtures::Fixture) -> usize {
    std::fs::read_dir(f.git_dir().join("objects"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().len() == 2)
        .map(|entry| std::fs::read_dir(entry.path()).unwrap().count())
        .sum()
}

fn bulk_files(f: &test_fixtures::Fixture, count: usize) -> Vec<String> {
    std::fs::create_dir_all(f.path().join("bulk")).unwrap();
    (0..count)
        .map(|i| {
            let name = format!("bulk/file {i:04}.txt");
            std::fs::write(f.path().join(&name), format!("line {i}\n")).unwrap();
            name
        })
        .collect()
}

fn assert_same_blobs_as_git(f: &test_fixtures::Fixture, paths: &[String]) {
    for path in [&paths[0], &paths[paths.len() - 1]] {
        assert_eq!(
            f.git(&["rev-parse", &format!(":{path}")]).unwrap(),
            f.git(&["hash-object", "--", path]).unwrap()
        );
    }
    f.git(&["fsck", "--no-dangling", "--no-progress"]).unwrap();
}

// Two thousand loose objects are two thousand files for the disk and the antivirus; one
// pack is one (doc/12-risks.md, R-312).
#[test]
fn a_large_stage_writes_its_blobs_into_one_pack() {
    let f = test_fixtures::linear(1).unwrap();
    let paths = bulk_files(&f, 250);
    let (packs_before, loose_before) = (packs(&f), loose(&f));
    let repo = open(&f);

    repo.stage(&paths).unwrap();

    assert_eq!(staged(&repo).len(), 250);
    assert_eq!(packs(&f), packs_before + 1);
    assert_eq!(loose(&f), loose_before);
    assert_same_blobs_as_git(&f, &paths);
}

#[test]
fn staging_everything_of_many_files_writes_one_pack() {
    let f = test_fixtures::linear(1).unwrap();
    let paths = bulk_files(&f, 250);
    let packs_before = packs(&f);
    let repo = open(&f);

    repo.stage_all(paths.len()).unwrap();

    assert_eq!(staged(&repo).len(), 250);
    assert_eq!(packs(&f), packs_before + 1);
    assert_same_blobs_as_git(&f, &paths);
}

// A pack per click of Stage would reach `gc.autoPackLimit` long before loose objects
// reach `gc.auto`.
#[test]
fn a_small_stage_writes_loose_objects_as_before() {
    let f = test_fixtures::linear(1).unwrap();
    let paths = bulk_files(&f, 3);
    let (packs_before, loose_before) = (packs(&f), loose(&f));
    let repo = open(&f);

    repo.stage(&paths).unwrap();
    repo.stage_all(3).unwrap();

    assert_eq!(packs(&f), packs_before);
    assert_eq!(loose(&f), loose_before + 3);
}

// Only content git stores as it is goes straight into the pack; a file it converts on the
// way in takes the usual road and comes out converted.
#[test]
fn a_large_stage_still_converts_line_endings() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["config", "core.autocrlf", "true"]).unwrap();
    let paths = bulk_files(&f, 250);
    std::fs::write(f.path().join(&paths[0]), "one\r\ntwo\r\n").unwrap();
    let repo = open(&f);

    repo.stage(&paths).unwrap();

    assert_eq!(
        f.git(&["cat-file", "-p", &format!(":{}", paths[0])])
            .unwrap(),
        "one\ntwo\n"
    );
    assert_same_blobs_as_git(&f, &paths);
}

/// The commands git was given while `act` ran.
fn commands_of(f: &test_fixtures::Fixture, act: impl FnOnce(&RepoHandle)) -> Vec<String> {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = log.clone();
    let repo = open(f).with_journal(std::sync::Arc::new(move |out: git_engine::GitOutput| {
        sink.lock().unwrap().push(out.command);
    }));
    act(&repo);
    let log = log.lock().unwrap();
    log.clone()
}

/// A list long enough to be compared with the status before git gets it.
fn long_list(f: &test_fixtures::Fixture) -> Vec<String> {
    bulk_files(f, 1200)
}

fn indexed(f: &test_fixtures::Fixture) -> String {
    let cached = ["diff", "--cached", "--name-only", "--no-renames"];
    f.git(&[&cached[..], &["--ignore-submodules=none"]].concat())
        .unwrap()
}

// Git matches every entry against every path: 32 000 files took half a minute (R-311).
#[test]
fn a_whole_long_list_is_staged_and_unstaged_without_naming_its_files() {
    let f = test_fixtures::linear(2).unwrap();
    let mut paths = long_list(&f);
    std::fs::write(f.path().join("file0.txt"), "edited\n").unwrap();
    std::fs::remove_file(f.path().join("file1.txt")).unwrap();
    paths.extend(["file0.txt".to_owned(), "file1.txt".to_owned()]);

    let commands = commands_of(&f, |repo| {
        repo.stage_snapshot(&paths).unwrap();
        assert_eq!(staged(repo).len(), paths.len());
        repo.unstage(&paths).unwrap();
        assert!(staged(repo).is_empty());
    });

    assert_eq!(
        commands,
        [
            "git -c core.bigFileThreshold=1 add --all",
            "git restore --staged -- ."
        ]
    );
    assert_eq!(unstaged(&open(&f)).len(), paths.len());
}

#[test]
fn a_whole_long_list_is_unstaged_before_the_first_commit() {
    let f = test_fixtures::empty().unwrap();
    let paths = long_list(&f);

    let commands = commands_of(&f, |repo| {
        repo.stage_snapshot(&paths).unwrap();
        repo.unstage(&paths).unwrap();
    });

    assert_eq!(commands[1], "git rm --cached -r -f -- .");
    assert_eq!(f.git(&["ls-files"]).unwrap(), "");
    assert_eq!(unstaged(&open(&f)).len(), paths.len());
}

// R-1042: the list was read before this file was written.
#[test]
fn a_file_that_appears_after_a_long_list_was_read_is_not_staged() {
    let f = test_fixtures::linear(1).unwrap();
    let paths = long_list(&f);
    std::fs::write(f.path().join("later.txt"), "later\n").unwrap();
    let repo = open(&f);

    repo.stage_snapshot(&paths).unwrap();

    assert_eq!(staged(&repo).len(), paths.len());
    assert_eq!(unstaged(&repo), ["later.txt"]);
}

#[test]
fn a_file_staged_after_a_long_list_was_read_stays_staged() {
    let f = test_fixtures::linear(1).unwrap();
    let paths = long_list(&f);
    std::fs::write(f.path().join("later.txt"), "later\n").unwrap();
    f.git(&["add", "--all"]).unwrap();
    let repo = open(&f);

    repo.unstage(&paths).unwrap();

    assert_eq!(staged(&repo), ["later.txt"]);
}

// The panel lists none of these, and `git add --all` would take every one.
#[test]
fn a_long_stage_leaves_what_the_list_does_not_show() {
    let f = test_fixtures::linear(1).unwrap();
    let module = test_fixtures::linear(2).unwrap();
    let url = module.path().to_string_lossy().into_owned();
    f.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        &url,
        "sub",
    ])
    .unwrap();
    f.git(&["commit", "-q", "-m", "submodule"]).unwrap();
    f.git(&["config", "submodule.sub.ignore", "all"]).unwrap();
    f.git(&["-C", "sub", "checkout", "-q", "HEAD~1"]).unwrap();
    let paths = long_list(&f);
    let repo = open(&f);
    assert_eq!(
        unstaged(&repo).len(),
        paths.len(),
        "the submodule is hidden"
    );

    repo.stage_snapshot(&paths).unwrap();

    assert_eq!(indexed(&f).lines().count(), paths.len());
}

#[test]
fn a_long_stage_leaves_a_nested_repository() {
    let f = test_fixtures::linear(1).unwrap();
    let nested = f.path().join("nested").to_string_lossy().into_owned();
    f.git(&["clone", "-q", ".", &nested]).unwrap();
    let paths = long_list(&f);
    let repo = open(&f);
    assert_eq!(unstaged(&repo).len(), paths.len(), "the panel hides it");

    repo.stage_snapshot(&paths).unwrap();

    assert_eq!(indexed(&f).lines().count(), paths.len());
}

#[test]
fn a_long_unstage_keeps_a_conflict_and_a_file_added_by_name_only() {
    let f = test_fixtures::conflicted().unwrap();
    let conflicts = f.git(&["ls-files", "--unmerged"]).unwrap();
    assert!(!conflicts.is_empty());
    let paths = long_list(&f);
    f.git(&["add", "--", "bulk"]).unwrap();
    std::fs::write(f.path().join("planned.txt"), "planned\n").unwrap();
    f.git(&["add", "-N", "--", "planned.txt"]).unwrap();

    open(&f).unstage(&paths).unwrap();

    assert_eq!(f.git(&["ls-files", "--unmerged"]).unwrap(), conflicts);
    assert_eq!(f.git(&["ls-files", "bulk"]).unwrap(), "");
    assert_eq!(
        f.git(&["ls-files", "planned.txt"]).unwrap().trim(),
        "planned.txt"
    );
}

// Rows of the list are only the new names; the source comes from the desktop's snapshot.
#[test]
fn a_long_stage_takes_a_rename_only_with_the_source_it_was_shown_with() {
    let f = test_fixtures::linear(2).unwrap();
    std::fs::rename(f.path().join("file0.txt"), f.path().join("moved.txt")).unwrap();
    let mut paths = long_list(&f);
    paths.push("moved.txt".to_owned());
    let repo = open(&f);

    repo.stage_snapshot(&paths).unwrap();
    assert!(indexed(&f).lines().all(|line| line != "file0.txt"));

    f.git(&["reset", "-q"]).unwrap();
    paths.push("file0.txt".to_owned());
    let commands = commands_of(&f, |repo| repo.stage_snapshot(&paths).unwrap());
    assert_eq!(commands, ["git -c core.bigFileThreshold=1 add --all"]);
    assert_eq!(indexed(&f).lines().count(), paths.len());
}

#[test]
fn an_ignored_file_in_a_long_list_is_still_refused_by_name() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, ".gitignore", "*.log\n").unwrap();
    std::fs::write(f.path().join("build.log"), "noise\n").unwrap();
    let mut paths = long_list(&f);
    paths.push("build.log".to_owned());

    let err = open(&f).stage_snapshot(&paths).unwrap_err();

    assert!(matches!(err, git_engine::GitError::Command(_)), "{err:?}");
}

// Git clears the mark of a file present in a sparse checkout, and `add --all` takes its edit.
// The panel lists it as git does; the selection is without it.
#[test]
fn a_long_stage_leaves_an_unasked_edit_in_a_sparse_checkout() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["config", "core.sparseCheckout", "true"]).unwrap();
    std::fs::create_dir_all(f.git_dir().join("info")).unwrap();
    std::fs::write(f.git_dir().join("info/sparse-checkout"), "/*\n").unwrap();
    f.git(&["update-index", "--skip-worktree", "file0.txt"])
        .unwrap();
    std::fs::write(f.path().join("file0.txt"), "marked edit\n").unwrap();
    let paths = long_list(&f);
    let repo = open(&f);
    assert_eq!(unstaged(&repo).len(), paths.len() + 1);

    repo.stage_snapshot(&paths).unwrap();

    assert_eq!(indexed(&f).lines().count(), paths.len());
}
