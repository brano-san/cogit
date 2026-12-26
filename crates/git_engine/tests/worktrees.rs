#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Worktrees as things the user switches between, not as a command they remember (M3 T3.5).

use git_engine::RepoHandle;

fn open(f: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(f.path()).unwrap()
}

#[test]
fn a_plain_repository_has_exactly_one_worktree() {
    let f = test_fixtures::linear(1).unwrap();
    let found = open(&f).worktrees().unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].is_main);
}

#[test]
fn a_linked_worktree_is_listed_beside_the_main_one() {
    let f = test_fixtures::with_worktree().unwrap();
    let found = open(&f).worktrees().unwrap();
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found.iter().filter(|entry| entry.is_main).count(), 1);
}

#[test]
fn each_worktree_names_the_branch_it_has_checked_out() {
    let f = test_fixtures::with_worktree().unwrap();
    let found = open(&f).worktrees().unwrap();
    let branches: Vec<Option<String>> = found.iter().map(|entry| entry.branch.clone()).collect();
    assert!(branches.contains(&Some("main".to_owned())), "{branches:?}");
    assert!(
        branches.contains(&Some("feature-wt".to_owned())),
        "{branches:?}"
    );
}

#[test]
fn the_handles_own_worktree_is_marked_current() {
    let f = test_fixtures::with_worktree().unwrap();
    let found = open(&f).worktrees().unwrap();
    let current: Vec<&str> = found
        .iter()
        .filter(|entry| entry.is_current)
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(current.len(), 1, "{found:?}");
}

#[test]
fn a_worktree_whose_folder_is_gone_is_reported_missing() {
    let f = test_fixtures::with_worktree().unwrap();
    let linked = open(&f)
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|entry| !entry.is_main)
        .unwrap();
    std::fs::remove_dir_all(&linked.path).unwrap();

    let after = open(&f).worktrees().unwrap();
    let gone = after
        .iter()
        .find(|entry| entry.path == linked.path)
        .unwrap();
    assert!(gone.missing, "{after:?}");
}

#[test]
fn a_locked_worktree_reports_its_reason() {
    let f = test_fixtures::with_worktree().unwrap();
    let linked = open(&f)
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|entry| !entry.is_main)
        .unwrap();
    f.git(&[
        "worktree",
        "lock",
        "--reason",
        "on a usb stick",
        &linked.path,
    ])
    .unwrap();

    let after = open(&f).worktrees().unwrap();
    let locked = after
        .iter()
        .find(|entry| entry.path == linked.path)
        .unwrap();
    assert_eq!(locked.locked.as_deref(), Some("on a usb stick"));
}

#[test]
fn an_unlocked_worktree_says_nothing_about_locks() {
    let f = test_fixtures::with_worktree().unwrap();
    assert!(
        open(&f)
            .worktrees()
            .unwrap()
            .iter()
            .all(|entry| entry.locked.is_none())
    );
}

#[test]
fn a_dirty_worktree_is_told_apart_from_a_clean_one() {
    let f = test_fixtures::with_worktree().unwrap();
    std::fs::write(f.path().join("file0.txt"), "edited\n").unwrap();

    let found = open(&f).worktrees().unwrap();
    let main = found.iter().find(|entry| entry.is_main).unwrap();
    let linked = found.iter().find(|entry| !entry.is_main).unwrap();
    assert!(main.dirty, "{found:?}");
    assert!(!linked.dirty, "{found:?}");
}

/// The row shows counts instead of a bare `dirty`: a path staged and edited again is one
/// change, and each new file is one untracked entry, as in Files.
#[test]
fn a_worktree_counts_its_changed_and_untracked_entries() {
    let f = test_fixtures::with_worktree().unwrap();
    std::fs::write(f.path().join("file0.txt"), "staged\n").unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    std::fs::write(f.path().join("file0.txt"), "edited again\n").unwrap();
    std::fs::write(f.path().join("new.txt"), "new\n").unwrap();
    std::fs::create_dir(f.path().join("fresh")).unwrap();
    std::fs::write(f.path().join("fresh").join("a.txt"), "a\n").unwrap();
    std::fs::write(f.path().join("fresh").join("b.txt"), "b\n").unwrap();

    let found = open(&f).worktrees().unwrap();
    let main = found.iter().find(|entry| entry.is_main).unwrap();
    assert_eq!((main.changed, main.untracked), (1, 3), "{main:?}");
    assert!(main.dirty && !main.bare, "{main:?}");
    let linked = linked(&f);
    assert_eq!(
        (linked.changed, linked.untracked, linked.dirty),
        (0, 0, false)
    );
}

#[test]
fn adding_a_worktree_puts_a_branch_in_it() {
    let f = test_fixtures::linear(2).unwrap();
    // A folder of this test's own: a shared one outlives a failed run and fails the next.
    let outside = test_fixtures::tempdir().unwrap();
    let path = outside
        .path()
        .join("added-wt")
        .to_string_lossy()
        .replace('\\', "/");

    open(&f).add_worktree(&path, "spare", true).unwrap();

    let found = open(&f).worktrees().unwrap();
    assert!(
        found
            .iter()
            .any(|entry| entry.branch.as_deref() == Some("spare")),
        "{found:?}"
    );
}

#[test]
fn removing_a_worktree_takes_it_off_the_list() {
    let f = test_fixtures::with_worktree().unwrap();
    let linked = open(&f)
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|entry| !entry.is_main)
        .unwrap();

    open(&f).remove_worktree(&linked.path, false).unwrap();
    assert_eq!(open(&f).worktrees().unwrap().len(), 1);
}

#[test]
fn removing_a_worktree_with_changes_is_refused_until_forced() {
    let f = test_fixtures::with_worktree().unwrap();
    let linked = open(&f)
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|entry| !entry.is_main)
        .unwrap();
    std::fs::write(
        std::path::Path::new(&linked.path).join("file0.txt"),
        "work\n",
    )
    .unwrap();

    assert!(open(&f).remove_worktree(&linked.path, false).is_err());
    open(&f).remove_worktree(&linked.path, true).unwrap();
    assert_eq!(open(&f).worktrees().unwrap().len(), 1);
}

#[test]
fn pruning_forgets_a_worktree_whose_folder_vanished() {
    let f = test_fixtures::with_worktree().unwrap();
    let linked = open(&f)
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|entry| !entry.is_main)
        .unwrap();
    std::fs::remove_dir_all(&linked.path).unwrap();

    open(&f).prune_worktrees().unwrap();
    assert_eq!(open(&f).worktrees().unwrap().len(), 1);
}

/// The panel's Prune All count is the missing worktrees that are not locked: git keeps a
/// locked registration whatever happened to its folder, and a plain prune has no expiry.
#[test]
fn pruning_keeps_a_missing_worktree_that_is_locked() {
    let f = test_fixtures::with_worktree().unwrap();
    let path = linked(&f).path;
    open(&f).lock_worktree(&path, None).unwrap();
    std::fs::remove_dir_all(&path).unwrap();

    open(&f).prune_worktrees().unwrap();

    let kept = linked(&f);
    assert!(kept.missing && kept.locked.is_some(), "{kept:?}");
}

#[test]
fn a_moved_worktree_is_listed_at_its_new_folder() {
    let f = test_fixtures::with_worktree().unwrap();
    let from = linked(&f).path;
    let aux = test_fixtures::tempdir().unwrap();
    let to = slashed(&aux.path().join("moved"));

    open(&f).move_worktree(&from, &to).unwrap();

    let moved = linked(&f);
    assert!(!moved.missing, "{moved:?}");
    assert_eq!(moved.name, "moved");
    assert!(!std::path::Path::new(&from).exists());
}

#[test]
fn moving_the_main_worktree_is_refused_by_git() {
    let f = test_fixtures::with_worktree().unwrap();
    let aux = test_fixtures::tempdir().unwrap();
    let main = slashed(f.path());

    let refused = open(&f).move_worktree(&main, &slashed(&aux.path().join("main")));

    assert!(
        matches!(refused, Err(git_engine::GitError::Command(_))),
        "{refused:?}"
    );
}

/// Git wants `--force` twice for a locked worktree; the one force the dialog asks for
/// is that.
#[test]
fn a_locked_worktree_is_removed_only_when_forced() {
    let f = test_fixtures::with_worktree().unwrap();
    let path = linked(&f).path;
    open(&f).lock_worktree(&path, Some("kept")).unwrap();

    assert!(open(&f).remove_worktree(&path, false).is_err());
    open(&f).remove_worktree(&path, true).unwrap();

    assert_eq!(open(&f).worktrees().unwrap().len(), 1);
}

#[test]
fn the_branch_a_worktree_holds_can_be_found_by_name() {
    let f = test_fixtures::with_worktree().unwrap();
    let repo = open(&f);
    assert!(repo.worktree_holding("feature-wt").unwrap().is_some());
    assert!(repo.worktree_holding("no-such-branch").unwrap().is_none());
}

#[test]
fn the_branch_of_the_current_worktree_is_not_reported_as_held_elsewhere() {
    let f = test_fixtures::with_worktree().unwrap();
    assert_eq!(open(&f).worktree_holding("main").unwrap(), None);
}

fn linked(f: &test_fixtures::Fixture) -> git_engine::WorktreeEntry {
    open(f)
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|entry| entry.branch.as_deref() == Some("feature-wt"))
        .unwrap()
}

fn slashed(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Opened on a linked worktree the list used to call that one the main worktree, lose the
/// real main one and show the linked one twice (R-184).
#[test]
fn listed_from_a_linked_worktree_the_main_one_is_still_the_main_one() {
    let f = test_fixtures::with_worktree().unwrap();
    let path = linked(&f).path;

    let found = RepoHandle::open(std::path::Path::new(&path))
        .unwrap()
        .worktrees()
        .unwrap();

    assert_eq!(found.len(), 2, "{found:?}");
    let main = found.iter().find(|entry| entry.is_main).unwrap();
    assert_eq!(main.path, slashed(f.path()));
    assert!(!main.is_current);
    let here = found.iter().find(|entry| entry.path == path).unwrap();
    assert!(here.is_current && !here.is_main, "{here:?}");
}

/// The panel names a worktree by its folder; the full path is the tooltip (R-184).
#[test]
fn every_worktree_is_named_after_its_folder() {
    let f = test_fixtures::with_worktree().unwrap();
    let found = open(&f).worktrees().unwrap();
    let main = found.iter().find(|entry| entry.is_main).unwrap();
    let expected = f.path().file_name().unwrap().to_string_lossy();

    assert_eq!(main.name, expected);
    assert_eq!(linked(&f).name, "linked");
}

#[test]
fn a_worktree_can_be_locked_with_a_reason_and_unlocked_again() {
    let f = test_fixtures::with_worktree().unwrap();
    let path = linked(&f).path;

    open(&f)
        .lock_worktree(&path, Some("on a usb stick"))
        .unwrap();
    assert_eq!(linked(&f).locked.as_deref(), Some("on a usb stick"));

    open(&f).unlock_worktree(&path).unwrap();
    assert_eq!(linked(&f).locked, None);
}

#[test]
fn pruning_one_missing_worktree_leaves_the_other_registrations_alone() {
    let f = test_fixtures::with_worktree().unwrap();
    let aux = test_fixtures::tempdir().unwrap();
    let second = slashed(&aux.path().join("second"));
    open(&f).add_worktree(&second, "second", true).unwrap();
    let first = linked(&f).path;
    std::fs::remove_dir_all(&first).unwrap();
    std::fs::remove_dir_all(&second).unwrap();

    open(&f).prune_worktree(&first).unwrap();

    let left: Vec<String> = open(&f)
        .worktrees()
        .unwrap()
        .into_iter()
        .filter(|entry| !entry.is_main)
        .map(|entry| entry.path)
        .collect();
    assert_eq!(left, [second]);
}

#[test]
fn pruning_a_worktree_whose_folder_is_still_there_is_refused() {
    let f = test_fixtures::with_worktree().unwrap();
    let path = linked(&f).path;

    let refused = open(&f).prune_worktree(&path);

    assert!(
        matches!(refused, Err(git_engine::GitError::InvalidState(_))),
        "{refused:?}"
    );
    assert!(std::path::Path::new(&path).join("file0.txt").exists());
    assert_eq!(open(&f).worktrees().unwrap().len(), 2);
}

#[test]
fn a_moved_worktree_is_found_again_by_repairing_it_with_its_new_folder() {
    let f = test_fixtures::with_worktree().unwrap();
    let old = linked(&f).path;
    let aux = test_fixtures::tempdir().unwrap();
    let moved = aux.path().join("moved");
    std::fs::rename(&old, &moved).unwrap();
    assert!(linked(&f).missing);

    open(&f).repair_worktree(&slashed(&moved)).unwrap();

    let repaired = linked(&f);
    assert!(!repaired.missing, "{repaired:?}");
    assert_eq!(repaired.path, slashed(&moved));
    assert_eq!(repaired.branch.as_deref(), Some("feature-wt"));
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Moved to another disk, a worktree's files are copies: every index entry is off by its
/// stat data, and each status after that reads every file again. The listing that follows
/// a repair runs a status per worktree, which is where `dtv_device` spent its time.
#[test]
fn repairing_a_worktree_moved_to_another_disk_leaves_its_index_fresh() {
    let f = test_fixtures::with_worktree().unwrap();
    let old = linked(&f).path;
    let aux = test_fixtures::tempdir().unwrap();
    let moved = aux.path().join("moved");
    // A fresh checkout is racy — written in the second its index was — and git reads such
    // files whatever their stat says. Backdated, the copies differ from the index by
    // creation time on Windows and by modification time elsewhere, as a real move does.
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for name in ["file0.txt", "file1.txt", "file2.txt"] {
        let times = std::fs::FileTimes::new().set_modified(hour_ago);
        #[cfg(windows)]
        let times = std::os::windows::fs::FileTimesExt::set_created(times, hour_ago);
        std::fs::set_times(std::path::Path::new(&old).join(name), times).unwrap();
    }
    f.git_in(
        std::path::Path::new(&old),
        &["update-index", "-q", "--refresh"],
    )
    .unwrap();
    copy_tree(std::path::Path::new(&old), &moved);
    std::fs::remove_dir_all(&old).unwrap();
    let stale = f.git_in(&moved, &["diff-files", "--name-only"]).unwrap();
    assert!(!stale.trim().is_empty(), "the copy should be stat-dirty");

    open(&f).repair_worktree(&slashed(&moved)).unwrap();

    let after = f.git_in(&moved, &["diff-files", "--name-only"]).unwrap();
    assert_eq!(
        after.trim(),
        "",
        "the index still makes status read every file"
    );
    assert!(!linked(&f).dirty);
}

/// `dtv_device_master`, registered on Linux as `/home/user/work/…`: Windows reads that as
/// `E:\home\user\work\…`, which is nowhere. Repair with the real folder closes it.
#[test]
fn a_worktree_registered_from_another_system_is_repaired_with_its_real_folder() {
    let f = test_fixtures::with_worktree().unwrap();
    let real = linked(&f).path;
    let admin = f.git_dir().join("worktrees").join("linked");
    std::fs::write(admin.join("gitdir"), "/home/user/work/linked/.git\n").unwrap();
    assert!(linked(&f).missing, "{:?}", linked(&f));

    open(&f).repair_worktree(&real).unwrap();

    let repaired = linked(&f);
    assert!(!repaired.missing, "{repaired:?}");
    assert_eq!(repaired.path, real);
}

#[test]
fn a_new_worktree_can_start_its_branch_at_a_chosen_commit() {
    let f = test_fixtures::linear(3).unwrap();
    let first = f.oid("HEAD~2").unwrap();
    let aux = test_fixtures::tempdir().unwrap();
    let path = slashed(&aux.path().join("from-first"));

    open(&f)
        .add_worktree_at(&path, "from-first", true, Some(&first))
        .unwrap();

    let added = open(&f)
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|entry| entry.branch.as_deref() == Some("from-first"))
        .unwrap();
    assert_eq!(added.head, first);
}

#[test]
fn the_changes_in_a_worktree_are_listed_before_it_is_removed() {
    let f = test_fixtures::with_worktree().unwrap();
    let path = linked(&f).path;
    std::fs::write(std::path::Path::new(&path).join("file0.txt"), "work\n").unwrap();
    std::fs::write(std::path::Path::new(&path).join("new.txt"), "new\n").unwrap();

    let changes = open(&f).worktree_scan(&path).unwrap().changes().unwrap();
    let paths: Vec<&str> = changes.iter().map(|file| file.path.as_str()).collect();

    assert!(paths.contains(&"file0.txt"), "{paths:?}");
    assert!(paths.contains(&"new.txt"), "{paths:?}");
}

#[test]
fn the_changes_of_a_worktree_can_be_put_in_a_stash_before_it_goes() {
    let f = test_fixtures::with_worktree().unwrap();
    let path = linked(&f).path;
    std::fs::write(std::path::Path::new(&path).join("file0.txt"), "work\n").unwrap();

    let stashed = open(&f)
        .stash_worktree_changes(&path, "cogit: before removing worktree linked")
        .unwrap();

    assert!(stashed.is_some());
    let scan = open(&f).worktree_scan(&path).unwrap();
    assert!(scan.changes().unwrap().is_empty());
    // Kept for Undo under refs/cogit/backup, out of the stash list (R-514).
    assert!(open(&f).stashes().unwrap().is_empty());
    let kept = f
        .git(&["for-each-ref", "--format=%(subject)", "refs/cogit/backup/"])
        .unwrap();
    assert!(kept.contains("before removing worktree linked"), "{kept}");
}

/// Branches marks a branch whose worktree folder is gone as `missing`, so the branch has to
/// survive the folder: git still refuses to check it out anywhere else.
#[test]
fn a_missing_worktree_still_names_the_branch_it_holds() {
    let f = test_fixtures::with_worktree().unwrap();
    std::fs::remove_dir_all(linked(&f).path).unwrap();

    let gone = linked(&f);
    assert!(gone.missing, "{gone:?}");
    assert_eq!(gone.branch.as_deref(), Some("feature-wt"), "{gone:?}");
    assert!(!gone.head.is_empty(), "{gone:?}");
}

// A bare repository's `.git` is not called `.git`: the main root fell back to the worktree
// asking, which then showed up twice, once as the main one, and the bare one not at all.
#[test]
fn a_worktree_of_a_bare_repository_lists_the_bare_one_as_main() {
    let bare = test_fixtures::bare().unwrap();
    let place = test_fixtures::tempdir().unwrap();
    let linked = place.path().join("wt");
    bare.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "wtb",
        &linked.to_string_lossy(),
    ])
    .unwrap();

    let entries = RepoHandle::open(&linked).unwrap().worktrees().unwrap();

    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(
        entries.iter().filter(|entry| entry.is_current).count(),
        1,
        "{entries:?}"
    );
    let main = entries.iter().find(|entry| entry.is_main).unwrap();
    assert!(!main.is_current, "{entries:?}");
    assert!(main.bare, "{entries:?}");
    assert!(
        entries.iter().filter(|entry| entry.bare).count() == 1,
        "{entries:?}"
    );
}

/// Its `core.bare = true` is the bare repository's: the linked worktree still has files,
/// and their changes count.
#[test]
fn a_worktree_of_a_bare_repository_counts_its_changes() {
    let bare = test_fixtures::bare().unwrap();
    let place = test_fixtures::tempdir().unwrap();
    let linked = place.path().join("wt");
    bare.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "wtb",
        &linked.to_string_lossy(),
    ])
    .unwrap();
    std::fs::write(linked.join("new.txt"), "new\n").unwrap();

    let entries = RepoHandle::open(&linked).unwrap().worktrees().unwrap();

    let here = entries.iter().find(|entry| entry.is_current).unwrap();
    assert_eq!(
        (here.untracked, here.dirty, here.bare),
        (1, true, false),
        "{here:?}"
    );
}

/// A worktree of `with_submodule` with its submodule checked out, as `submodule update
/// --init` inside it leaves it.
fn worktree_with_a_submodule() -> (test_fixtures::Fixture, tempfile::TempDir, String) {
    let f = test_fixtures::with_submodule().unwrap();
    let aux = test_fixtures::tempdir().unwrap();
    let path = slashed(&aux.path().join("modules-wt"));
    f.git(&["worktree", "add", "-b", "modules-wt", &path])
        .unwrap();
    f.git_in(
        aux.path().join("modules-wt").as_path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
        ],
    )
    .unwrap();
    (f, aux, path)
}

// `worktree remove` refuses one with submodules checked out unless forced, however clean
// it is, and the dialog offered --force only for uncommitted changes.
#[test]
fn a_worktree_with_its_submodules_checked_out_says_so() {
    let (f, _aux, path) = worktree_with_a_submodule();

    let entry = open(&f)
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|entry| entry.path == path)
        .unwrap();

    assert!(entry.has_submodules, "{entry:?}");
    assert!(!entry.dirty, "{entry:?}");
    assert!(open(&f).remove_worktree(&path, false).is_err());
    open(&f).remove_worktree(&path, true).unwrap();
}

#[test]
fn a_worktree_without_submodules_says_so_too() {
    let f = test_fixtures::with_worktree().unwrap();
    assert!(!linked(&f).has_submodules);
}

// Asked before every switch, so the list behind it reads no status (R-487); the one entry
// it finds is still described in full.
#[test]
fn the_worktree_holding_a_branch_comes_with_its_changes() {
    let f = test_fixtures::with_worktree().unwrap();
    let path = linked(&f).path;
    std::fs::write(std::path::Path::new(&path).join("file0.txt"), "edited\n").unwrap();

    let held = open(&f).worktree_holding("feature-wt").unwrap().unwrap();

    assert_eq!(held.path, path);
    assert!(held.dirty, "{held:?}");
}

#[test]
fn a_branch_of_the_main_worktree_is_found_from_a_linked_one() {
    let f = test_fixtures::with_worktree().unwrap();
    let from = RepoHandle::open(std::path::Path::new(&linked(&f).path)).unwrap();

    let held = from.worktree_holding("main").unwrap().unwrap();

    assert!(held.is_main, "{held:?}");
    assert!(!held.missing, "{held:?}");
}

#[test]
fn a_branch_of_a_missing_worktree_is_found_as_missing() {
    let f = test_fixtures::with_worktree().unwrap();
    std::fs::remove_dir_all(linked(&f).path).unwrap();

    let held = open(&f).worktree_holding("feature-wt").unwrap().unwrap();

    assert!(held.missing, "{held:?}");
}

#[test]
fn the_list_without_changes_names_what_the_full_one_names() {
    let f = test_fixtures::with_worktree().unwrap();
    let repo = open(&f);
    let shape = |entries: Vec<git_engine::WorktreeEntry>| -> Vec<_> {
        entries
            .into_iter()
            .map(|e| (e.path, e.branch, e.head, e.is_main, e.is_current, e.missing))
            .collect()
    };

    assert_eq!(
        shape(repo.worktree_heads().unwrap()),
        shape(repo.worktrees().unwrap())
    );
    std::fs::remove_dir_all(linked(&f).path).unwrap();
    assert_eq!(
        shape(repo.worktree_heads().unwrap()),
        shape(repo.worktrees().unwrap())
    );
}

#[test]
fn the_list_without_changes_reads_the_branch_of_a_bare_main_one() {
    let bare = test_fixtures::bare().unwrap();
    let place = test_fixtures::tempdir().unwrap();
    let linked = place.path().join("wt");
    bare.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "wtb",
        &linked.to_string_lossy(),
    ])
    .unwrap();
    let repo = RepoHandle::open(&linked).unwrap();
    let branches = |entries: Vec<git_engine::WorktreeEntry>| -> Vec<_> {
        entries.into_iter().map(|e| (e.is_main, e.branch)).collect()
    };

    assert_eq!(
        branches(repo.worktree_heads().unwrap()),
        branches(repo.worktrees().unwrap())
    );
}

/// Git lists worktrees by their real paths (a Windows 8.3 folder name is a second spelling
/// of the same kind), so the folder a repository was opened by must be read the same way.
#[cfg(unix)]
#[test]
fn a_repository_opened_through_a_symlink_is_listed_by_its_real_path() {
    let f = test_fixtures::with_worktree().unwrap();
    let aux = test_fixtures::tempdir().unwrap();
    let link = aux.path().join("link");
    std::os::unix::fs::symlink(f.path(), &link).unwrap();

    let found = RepoHandle::open(&link).unwrap().worktrees().unwrap();

    let real = slashed(&std::fs::canonicalize(f.path()).unwrap());
    let main = found.iter().find(|entry| entry.is_main).unwrap();
    assert_eq!(main.path, real);
    assert!(main.is_current, "{found:?}");
}

// 0.15.1: `worktrees` took 1.6–20 s over 29 worktrees, and the log could not say whether one
// tree or all of them were slow, nor how many were walked rather than remembered (R-1016).
#[test]
fn listing_logs_how_many_trees_it_walked_and_the_slowest() {
    let f = test_fixtures::with_worktree().unwrap();
    let repo = git_engine::RepoHandle::open(f.path()).unwrap();
    let main = git_engine::slash_path(&portable::real_path(repo.root()));
    let text = test_fixtures::captured_debug_logs(|| {
        repo.worktrees_known(&|path| (path == main).then_some((0, 0)))
            .unwrap();
    });
    let line = text
        .lines()
        .find(|line| line.contains("worktrees walked"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(
        line.contains("listed=2") && line.contains("walked=1"),
        "{line}"
    );
    assert!(
        line.contains("slowest_ms=") && line.contains("slowest="),
        "{line}"
    );
}
