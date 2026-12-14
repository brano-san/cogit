// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::{DiffSpec, RepoHandle};

fn open(fixture: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(fixture.path()).unwrap()
}

fn text(blob: Option<Vec<u8>>) -> String {
    String::from_utf8(blob.expect("expected the file to exist on this side")).unwrap()
}

#[test]
fn snapshot_reads_follow_each_path_and_keep_the_disk_side_live() {
    let f = test_fixtures::linear(2).unwrap();
    let repo = open(&f);
    let snapshot = repo
        .diff_snapshot(&DiffSpec::CommitVsWorkTree {
            oid: f.oid("HEAD").unwrap(),
        })
        .unwrap();
    for path in ["file0.txt", "absent.txt", "file1.txt", "file0.txt"] {
        let expected = repo.blob_at("HEAD", path).unwrap();
        let size = expected
            .as_ref()
            .map(|bytes| u64::try_from(bytes.len()).unwrap());
        assert_eq!(snapshot.sizes(path, path).unwrap(), (size, size));
        assert_eq!(
            snapshot.ids(path, path).unwrap().0.is_some(),
            expected.is_some()
        );
        assert_eq!(
            snapshot.sides(path, path).unwrap(),
            (expected.clone(), expected)
        );
    }
    f.write_file("file0.txt", "new").unwrap();
    assert_eq!(snapshot.sizes("file0.txt", "file0.txt").unwrap().1, Some(3));
    assert_eq!(
        text(snapshot.sides("file0.txt", "file0.txt").unwrap().1),
        "new"
    );
}

#[test]
fn reads_a_file_as_it_was_in_a_commit() {
    let f = test_fixtures::linear(3).unwrap();
    let repo = open(&f);

    let blob = repo.blob_at("HEAD", "file2.txt").unwrap();

    assert_eq!(text(blob), "content 2\n");
}

#[test]
fn a_path_absent_from_the_tree_reads_as_nothing() {
    let f = test_fixtures::linear(3).unwrap();
    let repo = open(&f);

    assert!(repo.blob_at("HEAD", "never-existed.txt").unwrap().is_none());
}

#[test]
fn an_older_revision_shows_the_older_content() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "rewritten\n").unwrap();
    f.git(&["add", "--", "file0.txt"]).unwrap();
    f.commit_staged(1, "rewrite file0").unwrap();
    let repo = open(&f);

    assert_eq!(
        text(repo.blob_at("HEAD", "file0.txt").unwrap()),
        "rewritten\n"
    );
    assert_eq!(
        text(repo.blob_at("HEAD~1", "file0.txt").unwrap()),
        "content 0\n"
    );
}

#[test]
fn a_nested_path_is_found_through_its_directories() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::create_dir_all(f.path().join("src/deep")).unwrap();
    std::fs::write(f.path().join("src/deep/mod.rs"), "fn main() {}\n").unwrap();
    f.git(&["add", "--", "src/deep/mod.rs"]).unwrap();
    f.commit_staged(1, "add a nested file").unwrap();
    let repo = open(&f);

    assert_eq!(
        text(repo.blob_at("HEAD", "src/deep/mod.rs").unwrap()),
        "fn main() {}\n"
    );
}

#[test]
fn a_commit_is_compared_against_its_first_parent() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "after\n").unwrap();
    f.git(&["add", "--", "file0.txt"]).unwrap();
    f.commit_staged(1, "change it").unwrap();
    let repo = open(&f);

    let spec = DiffSpec::CommitVsParent {
        oid: f.oid("HEAD").unwrap(),
    };
    let (old, new) = repo.diff_sides(&spec, "file0.txt").unwrap();

    assert_eq!(text(old), "content 0\n");
    assert_eq!(text(new), "after\n");
}

#[test]
fn a_root_commit_has_nothing_on_the_parent_side() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    let spec = DiffSpec::CommitVsParent {
        oid: f.oid("HEAD").unwrap(),
    };
    let (old, new) = repo.diff_sides(&spec, "file0.txt").unwrap();

    assert!(old.is_none(), "a root commit adds every file");
    assert_eq!(text(new), "content 0\n");
}

#[test]
fn two_arbitrary_commits_can_be_compared() {
    let f = test_fixtures::linear(3).unwrap();
    let repo = open(&f);

    let spec = DiffSpec::CommitVsCommit {
        a: f.oid("HEAD~2").unwrap(),
        b: f.oid("HEAD").unwrap(),
    };
    let (old, new) = repo.diff_sides(&spec, "file2.txt").unwrap();

    assert!(old.is_none(), "file2 did not exist two commits ago");
    assert_eq!(text(new), "content 2\n");
}

#[test]
fn binary_content_comes_back_untouched() {
    let f = test_fixtures::linear(1).unwrap();
    let bytes: Vec<u8> = vec![0, 1, 2, 255, 0, 10];
    std::fs::write(f.path().join("blob.bin"), &bytes).unwrap();
    f.git(&["add", "--", "blob.bin"]).unwrap();
    f.commit_staged(1, "add a binary file").unwrap();
    let repo = open(&f);

    assert_eq!(repo.blob_at("HEAD", "blob.bin").unwrap().unwrap(), bytes);
}

#[test]
fn an_unknown_revision_is_a_typed_error() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    assert!(repo.blob_at("no-such-rev", "file0.txt").is_err());
}

#[test]
fn a_directory_is_not_mistaken_for_a_file() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::create_dir_all(f.path().join("src")).unwrap();
    std::fs::write(f.path().join("src/one.txt"), "one\n").unwrap();
    f.git(&["add", "--", "src/one.txt"]).unwrap();
    f.commit_staged(1, "add src").unwrap();
    let repo = open(&f);

    assert!(repo.blob_at("HEAD", "src").unwrap().is_none());
}

// A file another program holds open without sharing (an editor mid-save, a scanner) read
// as absent: the diff showed it deleted, and discarding hunks from that diff acted on a
// deletion nobody made.
#[cfg(windows)]
#[test]
fn a_working_file_that_cannot_be_read_is_an_error_not_a_deletion() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let f = test_fixtures::linear(1).unwrap();
    let path = f.path().join("file0.txt");
    std::fs::write(&path, "changed\n").unwrap();
    let _held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&path)
        .unwrap();

    assert!(
        open(&f)
            .diff_sides(&DiffSpec::WorkTreeVsIndex, "file0.txt")
            .is_err()
    );
}

#[test]
fn a_directory_on_the_working_side_still_reads_as_nothing() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::create_dir_all(f.path().join("folder")).unwrap();

    let (_, worktree) = open(&f)
        .diff_sides(&DiffSpec::WorkTreeVsIndex, "folder")
        .unwrap();

    assert!(worktree.is_none());
}

// Sparse checkout, or Skip worktree from the file menu: the file is clean for git though it
// is not on disk. Read from disk it looked deleted, and a Stage of that "deletion" took it
// out of the index for the next commit to delete.
#[test]
fn a_skip_worktree_file_missing_from_disk_is_unchanged() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["update-index", "--skip-worktree", "--", "file0.txt"])
        .unwrap();
    std::fs::remove_file(f.path().join("file0.txt")).unwrap();

    let (old, new) = open(&f)
        .diff_sides(&DiffSpec::WorkTreeVsIndex, "file0.txt")
        .unwrap();

    assert_eq!(text(new.clone()), "content 0\n");
    assert_eq!(old, new);
}

#[test]
fn an_assume_unchanged_file_is_compared_as_git_compares_it() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["update-index", "--assume-unchanged", "--", "file0.txt"])
        .unwrap();
    std::fs::write(f.path().join("file0.txt"), "edited\n").unwrap();

    let (old, new) = open(&f)
        .diff_sides(&DiffSpec::WorkTreeVsIndex, "file0.txt")
        .unwrap();

    assert_eq!(old, new);
}

/// A link written through the index: no `core.symlinks` or privilege needed.
fn point_link(f: &test_fixtures::Fixture, target: &str) {
    f.write_file("target.tmp", target).unwrap();
    let id = f.git(&["hash-object", "-w", "target.tmp"]).unwrap();
    std::fs::remove_file(f.path().join("target.tmp")).unwrap();
    f.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("120000,{},link", id.trim()),
    ])
    .unwrap();
}

// A symlink's entry is mode 120000, which `is_blob` leaves out: the diff of a commit that
// moved a link said it was "absent from both sides".
#[test]
fn a_symlink_in_a_commit_has_both_sides() {
    let f = test_fixtures::linear(1).unwrap();
    point_link(&f, "old/place");
    f.commit_staged(10, "add the link").unwrap();
    point_link(&f, "new/place");
    let moved = f.commit_staged(11, "move the link").unwrap();
    let repo = git_engine::RepoHandle::open(f.path()).unwrap();

    let (old, new) = repo
        .diff_sides(&git_engine::DiffSpec::CommitVsParent { oid: moved }, "link")
        .unwrap();

    assert_eq!(old.as_deref(), Some(&b"old/place"[..]));
    assert_eq!(new.as_deref(), Some(&b"new/place"[..]));
}
