// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::{RepoHandle, StashOptions};

fn oid_at(repo: &RepoHandle, index: u32) -> String {
    repo.stashes().unwrap()[index as usize].oid.clone()
}

fn open(f: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(f.path()).unwrap()
}

fn dirty(f: &test_fixtures::Fixture, name: &str, body: &str) {
    std::fs::write(f.path().join(name), body).unwrap();
}

#[test]
fn a_repository_without_stashes_lists_none() {
    let f = test_fixtures::linear(2).unwrap();
    assert!(open(&f).stashes().unwrap().is_empty());
}

#[test]
fn stashes_are_listed_newest_first_with_their_message() {
    let f = test_fixtures::with_stashes(3).unwrap();

    let stashes = open(&f).stashes().unwrap();

    assert_eq!(stashes.len(), 3);
    assert_eq!(stashes[0].index, 0);
    assert!(!stashes[0].message.is_empty());
    assert_eq!(stashes[0].oid.len(), 40);
}

#[test]
fn stashing_everything_cleans_the_working_tree() {
    let f = test_fixtures::linear(2).unwrap();
    dirty(&f, "file0.txt", "work in progress\n");
    let repo = open(&f);

    repo.stash_push(&StashOptions {
        message: "wip".to_owned(),
        include_untracked: false,
        keep_index: false,
    })
    .unwrap();

    assert!(repo.worktree_files().unwrap().unstaged.is_empty());
    assert_eq!(repo.stashes().unwrap().len(), 1);
}

#[test]
fn the_message_is_kept() {
    let f = test_fixtures::linear(2).unwrap();
    dirty(&f, "file0.txt", "wip\n");
    let repo = open(&f);

    repo.stash_push(&StashOptions {
        message: "half of the parser".to_owned(),
        include_untracked: false,
        keep_index: false,
    })
    .unwrap();

    assert!(
        repo.stashes().unwrap()[0]
            .message
            .contains("half of the parser"),
        "{:?}",
        repo.stashes().unwrap()[0]
    );
}

#[test]
fn untracked_files_are_left_alone_unless_asked_for() {
    let f = test_fixtures::linear(2).unwrap();
    dirty(&f, "file0.txt", "tracked edit\n");
    dirty(&f, "fresh.txt", "untracked\n");
    let repo = open(&f);

    repo.stash_push(&StashOptions {
        message: "tracked only".to_owned(),
        include_untracked: false,
        keep_index: false,
    })
    .unwrap();

    assert!(f.path().join("fresh.txt").exists());
}

#[test]
fn untracked_files_are_taken_when_asked_for() {
    let f = test_fixtures::linear(2).unwrap();
    dirty(&f, "fresh.txt", "untracked\n");
    let repo = open(&f);

    repo.stash_push(&StashOptions {
        message: "with untracked".to_owned(),
        include_untracked: true,
        keep_index: false,
    })
    .unwrap();

    assert!(!f.path().join("fresh.txt").exists());
}

#[test]
fn keep_index_leaves_the_staged_part_in_place() {
    let f = test_fixtures::linear(2).unwrap();
    dirty(&f, "file0.txt", "staged\n");
    f.git(&["add", "--", "file0.txt"]).unwrap();
    let repo = open(&f);

    repo.stash_push(&StashOptions {
        message: "keep what is staged".to_owned(),
        include_untracked: false,
        keep_index: true,
    })
    .unwrap();

    assert_eq!(repo.worktree_files().unwrap().staged.len(), 1);
}

#[test]
fn stashing_a_clean_tree_is_refused_rather_than_silently_doing_nothing() {
    let f = test_fixtures::linear(2).unwrap();
    let repo = open(&f);

    assert!(
        repo.stash_push(&StashOptions {
            message: "nothing here".to_owned(),
            include_untracked: false,
            keep_index: false,
        })
        .is_err()
    );
}

#[test]
fn applying_a_stash_keeps_it_in_the_list() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = open(&f);

    repo.stash_apply_index(&oid_at(&repo, 0), false, false)
        .unwrap();

    assert_eq!(repo.stashes().unwrap().len(), 2);
}

#[test]
fn popping_a_stash_removes_it_from_the_list() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = open(&f);

    repo.stash_apply_index(&oid_at(&repo, 0), true, false)
        .unwrap();

    assert_eq!(repo.stashes().unwrap().len(), 1);
}

/// `file0.txt` changed and staged, then stashed: the working tree is clean again.
fn staged_then_stashed() -> test_fixtures::Fixture {
    let f = test_fixtures::linear(2).unwrap();
    dirty(&f, "file0.txt", "staged\n");
    f.git(&["add", "file0.txt"]).unwrap();
    f.git(&["stash", "push"]).unwrap();
    f
}

fn staged_paths(repo: &RepoHandle) -> Vec<String> {
    let files = repo.worktree_files().unwrap();
    files.staged.into_iter().map(|entry| entry.path).collect()
}

// Apply Stash's Restore Index (item 40 of 25.09): `stash apply --index`.
#[test]
fn restore_index_brings_staged_changes_back_staged() {
    let f = staged_then_stashed();
    let repo = open(&f);

    repo.stash_apply_index(&oid_at(&repo, 0), false, true)
        .unwrap();

    assert_eq!(staged_paths(&repo), ["file0.txt"]);
    assert_eq!(repo.stashes().unwrap().len(), 1);
}

#[test]
fn without_restore_index_staged_changes_come_back_unstaged() {
    let f = staged_then_stashed();
    let repo = open(&f);

    repo.stash_apply_index(&oid_at(&repo, 0), false, false)
        .unwrap();

    assert!(staged_paths(&repo).is_empty());
    let unstaged = repo.worktree_files().unwrap().unstaged;
    assert!(
        unstaged.iter().any(|entry| entry.path == "file0.txt"),
        "{unstaged:?}"
    );
}

#[test]
fn apply_and_drop_restoring_the_index_removes_the_stash() {
    let f = staged_then_stashed();
    let repo = open(&f);

    repo.stash_apply_index(&oid_at(&repo, 0), true, true)
        .unwrap();

    assert_eq!(staged_paths(&repo), ["file0.txt"]);
    assert!(repo.stashes().unwrap().is_empty());
}

#[test]
fn dropping_a_stash_removes_it_without_touching_the_working_tree() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = open(&f);
    let before = repo.worktree_files().unwrap();

    repo.stash_drop(&oid_at(&repo, 0)).unwrap();

    assert_eq!(repo.stashes().unwrap().len(), 1);
    let after = repo.worktree_files().unwrap();
    assert_eq!(before.unstaged.len(), after.unstaged.len());
}

#[test]
fn dropping_reports_the_entry_so_undo_can_bring_it_back() {
    let f = test_fixtures::with_stashes(1).unwrap();
    let repo = open(&f);
    let entry = repo.stashes().unwrap()[0].clone();

    let dropped = repo.stash_drop(&oid_at(&repo, 0)).unwrap();

    assert_eq!(dropped, entry);
}

#[test]
fn a_dropped_stash_goes_back_to_its_place_in_the_list() {
    let f = test_fixtures::with_stashes(3).unwrap();
    let repo = open(&f);
    let before = repo.stashes().unwrap();

    let dropped = repo.stash_drop(&oid_at(&repo, 1)).unwrap();
    repo.restore_stash(&dropped).unwrap();

    assert_eq!(repo.stashes().unwrap(), before);
}

#[test]
fn an_index_that_does_not_exist_is_a_typed_error() {
    let f = test_fixtures::with_stashes(1).unwrap();
    let repo = open(&f);

    let missing = "0".repeat(40);
    assert!(matches!(
        repo.stash_drop(&missing),
        Err(git_engine::GitError::InvalidState(_))
    ));
    assert!(repo.stash_apply_index(&missing, false, false).is_err());
    assert_eq!(repo.stashes().unwrap().len(), 1);
}

#[test]
fn a_stash_made_after_the_list_was_read_does_not_shift_the_target() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = open(&f);
    let old = repo.stashes().unwrap()[0].clone();
    dirty(&f, "late.txt", "late\n");
    repo.stash_push(&StashOptions {
        message: "late".to_owned(),
        include_untracked: true,
        keep_index: false,
    })
    .unwrap();

    repo.stash_drop(&old.oid).unwrap();

    let left: Vec<String> = repo
        .stashes()
        .unwrap()
        .into_iter()
        .map(|e| e.message)
        .collect();
    assert_eq!(left.len(), 2);
    assert!(!left.contains(&old.message), "{left:?}");
    assert!(left[0].contains("late"), "{left:?}");
}

// Entries whose commit is gone are left out of the list, and the rest were numbered after
// that: from there on the list's numbers were not git's `stash@{n}`, and Drop removed a
// different stash from the one shown.
#[test]
fn a_stash_keeps_git_s_number_when_an_entry_above_it_is_unreadable() {
    let f = test_fixtures::linear(1).unwrap();
    for text in ["first", "second"] {
        f.write_file("file0.txt", &format!("{text}\n")).unwrap();
        f.git(&["stash", "push", "-q", "-m", text]).unwrap();
    }
    let log = f.git_dir().join("logs/refs/stash");
    let lines: Vec<String> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    // A chain git itself accepts: each entry starts where the one before it ended.
    let missing = "1234567890".repeat(4);
    let first_new = lines[0].split(' ').nth(1).unwrap().to_owned();
    let gone = format!(
        "{first_new} {missing} T <t@example.com> 1700000000 +0000\tOn main: a stash whose commit is gone"
    );
    let (_, second_rest) = lines[1].split_once(' ').unwrap();
    std::fs::write(
        &log,
        format!("{}\n{gone}\n{missing} {second_rest}\n", lines[0]),
    )
    .unwrap();

    let listed = git_engine::RepoHandle::open(f.path())
        .unwrap()
        .stashes()
        .unwrap();

    let first = listed
        .iter()
        .find(|entry| entry.message.contains("first"))
        .unwrap();
    assert_eq!(first.index, 2, "{listed:?}");
    assert_eq!(
        first.oid,
        f.git(&["rev-parse", "stash@{2}"]).unwrap().trim()
    );
}

fn journalled(
    f: &test_fixtures::Fixture,
) -> (RepoHandle, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let commands = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = std::sync::Arc::clone(&commands);
    let repo = open(f).with_journal(std::sync::Arc::new(move |out: git_engine::GitOutput| {
        sink.lock().unwrap().push(out.command);
    }));
    (repo, commands)
}

fn with_untracked(message: &str) -> StashOptions {
    StashOptions {
        message: message.to_owned(),
        include_untracked: true,
        keep_index: false,
    }
}

// With nothing untracked, `--include-untracked` only made `stash` start two more processes
// of its own, ≈100 ms (doc/12-risks.md, R-315).
#[test]
fn asked_for_untracked_with_none_there_the_edits_go_in_a_plain_push() {
    let f = test_fixtures::linear(2).unwrap();
    dirty(&f, "file0.txt", "work in progress\n");
    let (repo, commands) = journalled(&f);

    repo.stash_push(&with_untracked("wip")).unwrap();

    assert_eq!(*commands.lock().unwrap(), ["git stash push --message wip"]);
    assert!(repo.worktree_files().unwrap().unstaged.is_empty());
    repo.stash_apply_index(&oid_at(&repo, 0), true, false)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "work in progress\n"
    );
}

#[test]
fn an_untracked_file_deep_in_a_new_folder_is_still_taken() {
    let f = test_fixtures::linear(2).unwrap();
    dirty(&f, "file0.txt", "edit\n");
    std::fs::create_dir_all(f.path().join("new/deeper")).unwrap();
    dirty(&f, "new/deeper/fresh.txt", "untracked\n");
    let (repo, commands) = journalled(&f);

    repo.stash_push(&with_untracked("both")).unwrap();

    assert_eq!(
        *commands.lock().unwrap(),
        ["git stash push --include-untracked --message both"]
    );
    assert!(!f.path().join("new/deeper/fresh.txt").exists());
}

#[test]
fn an_ignored_file_is_not_an_untracked_one() {
    let f = test_fixtures::linear(2).unwrap();
    f.commit_file(3, ".gitignore", "*.log\n").unwrap();
    dirty(&f, "build.log", "noise\n");
    dirty(&f, "file0.txt", "edit\n");
    let (repo, commands) = journalled(&f);

    repo.stash_push(&with_untracked("edit")).unwrap();

    assert_eq!(*commands.lock().unwrap(), ["git stash push --message edit"]);
    assert!(f.path().join("build.log").exists());
}

#[test]
fn a_clean_tree_is_still_refused_when_untracked_files_are_asked_for() {
    let f = test_fixtures::linear(2).unwrap();

    assert!(open(&f).stash_push(&with_untracked("nothing")).is_err());
}

// `stash apply --index` stopped on the conflict and wrote its markers; the retry without
// `--index` then failed with "needs merge", and that was all the user saw.
#[test]
fn applying_over_a_conflicting_commit_shows_the_conflict() {
    let f = test_fixtures::linear(1).unwrap();
    dirty(&f, "file0.txt", "work in progress\n");
    f.git(&["stash", "push"]).unwrap();
    f.commit_file(5, "file0.txt", "committed meanwhile\n")
        .unwrap();
    let repo = open(&f);

    let err = repo.stash_apply(&oid_at(&repo, 0)).unwrap_err();

    let git_engine::GitError::Command(command) = &err else {
        panic!("expected git's own output, got {err:?}");
    };
    assert!(command.stdout.contains("CONFLICT"), "{err:?}");
}
