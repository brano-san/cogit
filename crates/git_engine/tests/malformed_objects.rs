#![allow(clippy::unwrap_used)]

use git_engine::{DiffSpec, FoundKind, GitError, RepoHandle};
use test_fixtures::Fixture;

fn store(f: &Fixture, kind: &str, data: &[u8]) -> String {
    std::fs::write(f.git_dir().join("input"), data).unwrap();
    f.git(&[
        "hash-object",
        "--literally",
        "-w",
        "-t",
        kind,
        "--",
        ".git/input",
    ])
    .unwrap()
    .trim()
    .to_owned()
}

fn broken_entry(mode_and_name: &[u8], target: &str) -> (Fixture, RepoHandle) {
    let f = Fixture::init().unwrap();
    f.commit_file(1, "a.txt", "line\n").unwrap();
    let mut tree = b"100644 a.txt\0".to_vec();
    tree.extend(
        gix::ObjectId::from_hex(f.oid("HEAD:a.txt").unwrap().as_bytes())
            .unwrap()
            .as_bytes(),
    );
    tree.extend(mode_and_name);
    tree.push(0);
    let id = f.oid(target).unwrap();
    tree.extend(gix::ObjectId::from_hex(id.as_bytes()).unwrap().as_bytes());
    let tree = store(&f, "tree", &tree);
    let head = f.git(&["commit-tree", &tree, "-m", "broken"]).unwrap();
    f.git(&["update-ref", "HEAD", head.trim()]).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    (f, repo)
}

#[test]
fn all_files_reports_missing_and_wrong_kind_head_subtrees() {
    for target in ["1234567890123456789012345678901234567890", "HEAD:a.txt"] {
        let (_f, repo) = broken_entry(b"40000 src", target);
        let error = repo.all_files().unwrap_err();
        assert!(
            matches!(error, GitError::Internal(msg) if msg.starts_with("status failed: Could not create index from tree"))
        );
    }
}

#[test]
fn a_sparse_folder_pointing_to_a_blob_is_a_read_error() {
    let (_f, repo) = broken_entry(b"40000 src", "HEAD:a.txt");
    let error = repo.sparse_folders("src").unwrap_err();
    assert!(matches!(error, GitError::Internal(msg) if msg.contains("tree of HEAD")));
}

#[test]
fn a_conflict_stage_pointing_to_a_tree_is_a_read_error() {
    use std::io::Write;
    use std::process::Stdio;

    let f = Fixture::init().unwrap();
    f.commit_file(1, "a.txt", "line\n").unwrap();
    let tree = f.oid("HEAD^{tree}").unwrap();
    let blob = f.oid("HEAD:a.txt").unwrap();
    let mut child = test_fixtures::git_command_in(f.path())
        .args(["update-index", "--index-info"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let stages = format!("100644 {tree} 2\tbad.txt\n100644 {blob} 3\tbad.txt\n");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stages.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
    let repo = RepoHandle::open(f.path()).unwrap();
    let error = repo.conflict_sides("bad.txt").unwrap_err();
    assert!(matches!(error, GitError::Internal(msg) if msg.contains("bad.txt")));
}

#[test]
fn a_file_pointing_to_a_tree_is_a_read_error() {
    let (_f, repo) = broken_entry(b"100644 bad.txt", "HEAD^{tree}");
    let error = repo.blob_at("HEAD", "bad.txt").unwrap_err();
    assert!(matches!(error, GitError::Internal(msg) if msg.contains("bad.txt")));
    let snapshot = repo
        .diff_snapshot(&DiffSpec::CommitVsParent { oid: "HEAD".into() })
        .unwrap();
    let error = snapshot.sides("bad.txt", "bad.txt").unwrap_err();
    assert!(matches!(error, GitError::Internal(msg) if msg.contains("bad.txt")));
}

#[test]
fn an_index_file_pointing_to_a_tree_is_a_read_error() {
    let f = Fixture::init().unwrap();
    f.commit_file(1, "a.txt", "line\n").unwrap();
    let tree = f.oid("HEAD^{tree}").unwrap();
    f.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        "100644",
        &tree,
        "bad.txt",
    ])
    .unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let snapshot = repo.diff_snapshot(&DiffSpec::IndexVsHead).unwrap();
    let error = snapshot.sides("bad.txt", "bad.txt").unwrap_err();
    assert!(matches!(error, GitError::Internal(msg) if msg.contains("bad.txt from the index")));
}

#[test]
fn undecodable_prefix_candidates_do_not_use_up_the_find_limit() {
    let f = Fixture::init().unwrap();
    f.commit_file(1, "a.txt", "line\n").unwrap();
    f.git(&["branch", "84b5"]).unwrap();
    let tree = "tree e97720a6449ba6b36469a272f7fd611e5a656eb7\n";
    let author = "Review <review@example.org> 1700000000 +0000";
    let invalid = store(&f, "commit", format!("{tree}\ninvalid266\n").as_bytes());
    let valid = store(
        &f,
        "commit",
        format!("{tree}author {author}\ncommitter {author}\n\nvalid902\n").as_bytes(),
    );
    assert!(invalid.starts_with("84b56131") && valid.starts_with("84b57985"));
    let repo = RepoHandle::open(f.path()).unwrap();
    let found = repo.find("84b5", 3).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].kind, FoundKind::Branch);
    assert_eq!(found[1].oid, valid);
    for limit in 1..=2 {
        assert_eq!(repo.find("84b5", limit).unwrap(), found[..limit]);
    }
}

// `git log` dates such a commit 1970 and goes on to its parents.
#[test]
fn a_commit_without_a_date_keeps_its_place_and_its_history() {
    let f = Fixture::init().unwrap();
    let root = f.commit_file(1, "a.txt", "line\n").unwrap();
    let tree = f.oid("HEAD^{tree}").unwrap();
    let undated = store(
        &f,
        "commit",
        format!("tree {tree}\nparent {root}\nauthor A <a@b>\ncommitter A <a@b>\n\nundated\n")
            .as_bytes(),
    );
    f.git(&["update-ref", "HEAD", &undated]).unwrap();
    f.commit_file(2, "b.txt", "line\n").unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();

    let mut rows = Vec::new();
    repo.search_commits(&git_engine::CommitQuery::default(), 10, |chunk| {
        rows.extend(chunk.into_iter().map(|row| row.oid));
        true
    })
    .unwrap();

    assert_eq!(rows, [f.oid("HEAD").unwrap(), undated, root]);
}
