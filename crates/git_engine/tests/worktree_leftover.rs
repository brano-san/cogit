#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A folder git failed to delete after it dropped the worktree's record (R-184): it may be
//! removed by hand, but never while it is a worktree, a repository, or around one.

use git_engine::RepoHandle;

#[cfg(windows)]
#[test]
fn locked_file_survives_removal_without_a_gitfile() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = test_fixtures::with_worktree().unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let path = repo.worktrees().unwrap().pop().unwrap().path;
    let folder = std::path::Path::new(&path);
    std::fs::write(f.git_dir().join("info/exclude"), "held.log\n").unwrap();
    let file = folder.join("held.log");
    std::fs::write(&file, "x").unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&file)
        .unwrap();
    let held = file.clone();
    let (result, failure) =
        repo.remove_worktree_with_identity(&path, true, Some(held), |held, _| held.is_file());
    assert!(result.is_err());
    let failure = failure.unwrap();
    drop(lock);
    assert!(file.is_file());
    assert!(!folder.join(".git").exists());
    assert!(!repo.worktree_leftover(&path));
    assert!(repo.delete_worktree_leftover(&path).is_err());
    assert!(repo.worktree_leftover_after_failure(&path, &failure));
    let other = test_fixtures::linear(1).unwrap();
    let foreign = RepoHandle::open(other.path()).unwrap();
    assert!(!foreign.worktree_leftover_after_failure(&path, &failure));
    let unrelated = tempfile::tempdir().unwrap();
    let ordinary = unrelated.path().to_str().unwrap();
    std::fs::write(unrelated.path().join("keep.txt"), "mine").unwrap();
    assert!(!repo.worktree_leftover_after_failure(ordinary, &failure));
    assert!(
        repo.delete_worktree_leftover_after_failure(ordinary, &failure)
            .is_err()
    );
    assert!(unrelated.path().join("keep.txt").is_file());
    std::fs::write(folder.join(".git"), "gitdir: ../elsewhere\n").unwrap();
    assert!(
        repo.delete_worktree_leftover_after_failure(&path, &failure)
            .is_err()
    );
    std::fs::remove_file(folder.join(".git")).unwrap();
    repo.delete_worktree_leftover_after_failure(&path, &failure)
        .unwrap();
    assert!(!folder.exists());
    std::fs::create_dir(folder).unwrap();
    assert!(!repo.worktree_leftover_after_failure(&path, &failure));
    assert!(
        repo.delete_worktree_leftover_after_failure(&path, &failure)
            .is_err()
    );
    std::fs::write(&file, "replacement").unwrap();
    assert!(!repo.worktree_leftover(&path));
    assert!(repo.delete_worktree_leftover(&path).is_err());
    assert_eq!(std::fs::read_to_string(file).unwrap(), "replacement");
}

/// The state git 2.51 leaves when a lock keeps `worktree remove --force` from finishing:
/// the record is gone, the folder and its files are not.
fn orphaned() -> (test_fixtures::Fixture, RepoHandle, String) {
    let f = test_fixtures::with_worktree().unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let linked = repo.worktrees().unwrap().pop().unwrap();
    std::fs::write(format!("{}/kept.txt", linked.path), "x").unwrap();
    let records = f.path().join(".git/worktrees");
    std::fs::remove_dir_all(records).unwrap();
    (f, repo, linked.path)
}

#[test]
fn an_unregistered_folder_is_reported_and_deleted() {
    let (_f, repo, path) = orphaned();

    assert!(repo.worktree_leftover(&path));
    repo.delete_worktree_leftover(&path).unwrap();

    assert!(!std::path::Path::new(&path).exists());
    assert!(!repo.worktree_leftover(&path));
}

#[test]
fn an_unrelated_folder_and_another_repositorys_worktree_are_kept() {
    let (_f, repo, _) = orphaned();
    let ordinary = tempfile::tempdir().unwrap();
    let marker = ordinary.path().join("keep.txt");
    std::fs::write(&marker, "mine").unwrap();
    let (result, failure) = repo.remove_worktree_with_identity(
        ordinary.path().to_str().unwrap(),
        false,
        Some(&marker),
        |file, _| file.is_file(),
    );
    assert!(result.is_err());
    assert!(failure.is_none());
    let other = test_fixtures::with_worktree().unwrap();
    let linked = RepoHandle::open(other.path())
        .unwrap()
        .worktrees()
        .unwrap()
        .pop()
        .unwrap();
    for path in [ordinary.path().to_str().unwrap(), &linked.path] {
        assert!(!repo.worktree_leftover(path));
        assert!(repo.delete_worktree_leftover(path).is_err());
    }
    assert!(marker.exists());
    assert!(std::path::Path::new(&linked.path).join(".git").exists());
}

#[test]
fn deletion_rechecks_an_orphans_gitfile() {
    let (_f, repo, path) = orphaned();
    assert!(repo.worktree_leftover(&path));
    std::fs::write(format!("{path}/.git"), "gitdir: ../elsewhere\n").unwrap();
    assert!(repo.delete_worktree_leftover(&path).is_err());
    assert!(std::path::Path::new(&path).join("kept.txt").exists());
}

#[test]
fn only_a_verified_failed_removal_can_have_lost_its_gitfile() {
    let (_f, repo, path) = orphaned();
    std::fs::remove_file(format!("{path}/.git")).unwrap();
    assert!(!repo.worktree_leftover(&path));
    assert!(repo.delete_worktree_leftover(&path).is_err());
    let (result, failure) =
        repo.remove_worktree_with_identity(&path, true, Some(&path), |old, path| *old == path);
    assert!(result.is_err());
    assert!(failure.is_none());
    assert!(std::path::Path::new(&path).join("kept.txt").is_file());
}

#[test]
fn a_registered_worktree_is_not_a_leftover() {
    let f = test_fixtures::with_worktree().unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let path = repo.worktrees().unwrap().pop().unwrap().path;

    assert!(!repo.worktree_leftover(&path));
    assert!(repo.delete_worktree_leftover(&path).is_err());
    assert!(std::path::Path::new(&path).exists());
}

#[test]
fn the_repository_itself_and_its_parents_are_never_deleted() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let root = f
        .path()
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    let parent = f
        .path()
        .parent()
        .unwrap()
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");

    for path in [root, parent] {
        assert!(!repo.worktree_leftover(&path), "{path}");
        assert!(repo.delete_worktree_leftover(&path).is_err(), "{path}");
    }
    assert!(f.path().join(".git").exists());
}

#[test]
fn a_folder_holding_a_repository_is_kept() {
    let (f, repo, _path) = orphaned();
    let nested = f.path().join("nested");
    std::fs::create_dir_all(nested.join(".git")).unwrap();
    let nested = nested
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");

    assert!(repo.delete_worktree_leftover(&nested).is_err());
    assert!(std::path::Path::new(&nested).exists());
}
