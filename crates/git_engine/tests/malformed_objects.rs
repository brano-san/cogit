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
    let invalid = store(&f, "commit", format!("{tree}broken41195\n").as_bytes());
    let valid = store(
        &f,
        "commit",
        format!("{tree}author {author}\ncommitter {author}\n\nvalid902\n").as_bytes(),
    );
    assert!(invalid.starts_with("84b56ca5") && valid.starts_with("84b57985"));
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

const GOOD: &str = "A <a@b> 1700000000 +0000";

fn commit_by(f: &Fixture, author: &str, committer: &str) -> String {
    let (tree, parent) = (f.oid("HEAD^{tree}").unwrap(), f.oid("HEAD").unwrap());
    let data = format!("tree {tree}\nparent {parent}\n{author}{committer}\nbad\n\nbody\n");
    let bad = store(f, "commit", data.as_bytes());
    f.git(&["update-ref", "HEAD", &bad]).unwrap();
    bad
}

/// Signature lines git reads and gix does not; `git log` keeps every such commit and its
/// history, and shows what it can read of the line.
const ODD: &[&str] = &[
    "A <a@b> 1700000000 UTC",
    "A <a@b> 1700000000.5 +0000",
    "A <a@b> Thu Jan 1 2015 +0000",
    "A <a@b> 1700000000 +0000 x",
    "A <a@b> <a@b> 1700000000 +0000",
    "A <a@b>> 1700000000 +0000",
    "A <a@b>1700000000 +0000",
    "A <a <c>@b> 1700000000 +0100",
    "A <a@b> 99999999999999999999999 +0000",
    "A <a@b> +0000",
    "A <a@b 1700000000 +0000",
    "A a@b 1700000000 +0000",
    "<> 1700000000 -0130",
    "",
];

#[test]
fn an_odd_author_or_committer_line_hides_nothing_and_reads_as_in_git() {
    for odd in ODD {
        for (author, committer) in [(*odd, *odd), (*odd, GOOD), (GOOD, *odd)] {
            let f = test_fixtures::linear(2).unwrap();
            let bad = commit_by(
                &f,
                &format!("author {author}\n"),
                &format!("committer {committer}\n"),
            );
            f.commit_file(7, "top.txt", "top\n").unwrap();
            let repo = RepoHandle::open(f.path()).unwrap();
            let case = format!("{author:?} / {committer:?}");

            let mut rows = Vec::new();
            repo.search_commits(&git_engine::CommitQuery::default(), 100, |chunk| {
                rows.extend(chunk);
                true
            })
            .unwrap();
            assert_eq!(rows.len(), 4, "{case}: {rows:?}");
            let row = rows.iter().find(|row| row.oid == bad).unwrap();
            let shown = repo.commit_details(&bad).unwrap();

            let git = f
                .git(&[
                    "log",
                    "-1",
                    "--format=%an%n%ae%n%at%n%cn%n%ce%n%ct%n%s",
                    &bad,
                ])
                .unwrap();
            let git: Vec<&str> = git.lines().collect();
            let time = |shown: &str| shown.parse::<i64>().unwrap_or(0);
            let ours = |who: &git_engine::Signature| (who.name.clone(), who.email.clone());
            let theirs = |at: usize| (git[at].to_owned(), git[at + 1].to_owned());
            assert_eq!(ours(&shown.author), theirs(0), "{case}");
            assert_eq!(ours(&shown.committer), theirs(3), "{case}");
            assert_eq!(shown.author.timestamp, time(git[2]), "{case}");
            assert_eq!(shown.committer.timestamp, time(git[5]), "{case}");
            assert_eq!((shown.summary.as_str(), git[6]), ("bad", "bad"), "{case}");
            assert_eq!(shown.body, "body", "{case}");
            assert_eq!(row.summary, "bad", "{case}");
        }
    }
}

#[test]
fn every_reader_takes_a_commit_with_an_odd_or_missing_line() {
    let lines = |who: &str| (format!("author {who}\n"), format!("committer {who}\n"));
    for (author, committer) in [
        lines(ODD[0]),
        lines(ODD[11]),
        (String::new(), String::new()),
    ] {
        let f = test_fixtures::linear(2).unwrap();
        f.write_file("lib/x", "x\n").unwrap();
        f.git(&["add", "lib"]).unwrap();
        f.git(&[
            "commit",
            "-q",
            "-m",
            "Add lib",
            "-m",
            "git-subtree-dir: lib",
        ])
        .unwrap();
        let root = f.oid("HEAD~1").unwrap();
        f.git(&["remote", "add", "origin", "https://example.org/x"])
            .unwrap();
        f.git(&["update-ref", "refs/remotes/origin/main", "HEAD~1"])
            .unwrap();
        f.git(&["branch", "side", "HEAD~1"]).unwrap();
        let bad = commit_by(&f, &author, &committer);
        f.git(&["tag", "odd"]).unwrap();
        f.git(&["config", "branch.main.remote", "origin"]).unwrap();
        f.git(&["config", "branch.main.merge", "refs/heads/main"])
            .unwrap();
        let repo = RepoHandle::open(f.path()).unwrap();

        assert_eq!(repo.commit_message(&bad).unwrap().trim_end(), "bad\n\nbody");
        let whole = repo.commit_messages(std::slice::from_ref(&bad)).unwrap();
        assert_eq!(whole, ["bad\n\nbody"]);
        let signed = repo.commit_signatures(std::slice::from_ref(&bad)).unwrap();
        assert_eq!(signed[0].status, "N");
        assert_eq!(repo.unpushed().unwrap().len(), 2);
        let main = repo.branches().unwrap();
        let main = main.iter().find(|branch| branch.is_head).unwrap();
        assert_eq!((main.ahead, main.behind), (2, 0));
        let review = repo.branch_review("side", "main").unwrap();
        assert_eq!((review.ahead, &review.merge_base), (2, &root));
        assert_eq!(review.commits[0].summary, "bad");
        assert!(repo.is_published(&root).unwrap());
        assert!(!repo.is_published(&bad).unwrap());
        assert_eq!(repo.subtree_prefixes().unwrap(), ["lib"]);
        assert!(repo.is_merged_into_head("side").unwrap());
        let tips = [gix::ObjectId::from_hex(root.as_bytes()).unwrap()];
        let head = gix::ObjectId::from_hex(f.oid("HEAD").unwrap().as_bytes()).unwrap();
        let kinds = repo
            .merge_kinds(head, &tips, 100, &mut Default::default(), &|| false)
            .unwrap();
        assert_eq!(kinds, [Some(git_engine::MergeKind::Merged)]);
        assert!(repo.lost_commits(10).unwrap().is_empty());

        f.git(&["update-ref", "HEAD", "HEAD~2"]).unwrap();
        f.git(&["tag", "-d", "odd"]).unwrap();
        let lost = RepoHandle::open(f.path())
            .unwrap()
            .lost_commits(10)
            .unwrap();
        assert!(lost.iter().any(|row| row.oid == bad), "{lost:?}");
    }
}

// No blank line after the header: an empty message.
#[test]
fn a_commit_that_ends_with_its_header_is_shown() {
    let f = test_fixtures::linear(1).unwrap();
    let tree = f.oid("HEAD^{tree}").unwrap();
    let data = format!("tree {tree}\nauthor {GOOD}\ncommitter {GOOD}\n");
    let bare = store(&f, "commit", data.as_bytes());
    let details = RepoHandle::open(f.path())
        .unwrap()
        .commit_details(&bare)
        .unwrap();
    assert_eq!(
        (details.summary, details.author.name),
        (String::new(), "A".to_owned())
    );
}

/// `HEAD` two commits above one whose committer line has a zone gix cannot read, and that
/// one above another; `old` is a branch at the bottom.
fn odd_commit_in_the_middle() -> Fixture {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["branch", "old"]).unwrap();
    let (tree, parent) = (f.oid("HEAD^{tree}").unwrap(), f.oid("HEAD").unwrap());
    let who = "Ada <ada@example.com>";
    let data = format!(
        "tree {tree}\nparent {parent}\nauthor {who} 1700000000 +0000\ncommitter {who} 1700000000 UTC\n\nodd\n"
    );
    let odd = store(&f, "commit", data.as_bytes());
    f.git(&["reset", "-q", "--hard", &odd]).unwrap();
    f.commit_file(20, "a.txt", "a\n").unwrap();
    f.commit_file(21, "b.txt", "b\n").unwrap();
    f
}

// Fast-forward was refused: "old has commits that ... does not".
#[test]
fn what_lies_behind_an_odd_commit_is_still_an_ancestor() {
    let f = odd_commit_in_the_middle();
    let repo = RepoHandle::open(f.path()).unwrap();

    assert!(repo.is_ancestor("old", "HEAD").unwrap());
    assert!(!repo.is_ancestor("HEAD", "old").unwrap());
    let recent = repo.recent_commits(10).unwrap();
    let subjects: Vec<_> = recent
        .iter()
        .map(|commit| commit.summary.as_str())
        .collect();
    assert_eq!(subjects.len(), 4, "{subjects:?}");
    assert_eq!(subjects[2], "odd");
}

// Git takes the header wherever it stands; it writes it before the signature itself.
#[test]
fn an_encoding_after_the_signature_counts() {
    let f = test_fixtures::linear(1).unwrap();
    let tree = f.oid("HEAD^{tree}").unwrap();
    let who = "Ada <ada@example.com> 1700000000 +0000";
    let mut data = format!(
        "tree {tree}\nauthor {who}\ncommitter {who}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n encoding none\n -----END PGP SIGNATURE-----\nencoding windows-1251\n\n"
    )
    .into_bytes();
    data.extend([0xd2, 0xe5, 0xec, 0xe0, b'\n']);
    let id = store(&f, "commit", &data);

    let details = RepoHandle::open(f.path())
        .unwrap()
        .commit_details(&id)
        .unwrap();

    assert_eq!(details.summary, "Тема");
}
