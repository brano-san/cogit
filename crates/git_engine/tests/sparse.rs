// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Repository ▸ Sparse Checkout (F-955).

use git_engine::{DiffSpec, GitError, RepoHandle, SparseChange, SparseFolder, SparseState};

/// `top.txt`, `a/x.txt`, `a/deep/y.txt`, `b/z.txt`, `c/w.txt`: five files, three folders.
fn folders() -> test_fixtures::Fixture {
    let f = test_fixtures::empty().unwrap();
    for name in ["top.txt", "a/x.txt", "a/deep/y.txt", "b/z.txt", "c/w.txt"] {
        f.write_file(name, &format!("{name}\n")).unwrap();
    }
    f.git(&["add", "--all"]).unwrap();
    f.commit_staged(1, "folders").unwrap();
    f
}

fn open(f: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(f.path()).unwrap()
}

fn cone(set: &[&str]) -> SparseChange {
    SparseChange::Set {
        cone: true,
        set: set.iter().map(|each| (*each).to_owned()).collect(),
    }
}

fn here(f: &test_fixtures::Fixture, name: &str) -> bool {
    f.path().join(name).exists()
}

#[test]
fn a_full_checkout_says_sparse_is_off_and_offers_cone() {
    let f = folders();
    assert_eq!(
        open(&f).sparse_state().unwrap(),
        SparseState {
            enabled: false,
            cone: true,
            set: Vec::new()
        }
    );
}

#[test]
fn folders_of_head_are_listed_one_level_at_a_time() {
    let f = folders();
    let repo = open(&f);
    let folder = |path: &str, folders: bool| SparseFolder {
        path: path.to_owned(),
        folders,
    };

    assert_eq!(
        repo.sparse_folders("").unwrap(),
        vec![folder("a", true), folder("b", false), folder("c", false)]
    );
    assert_eq!(
        repo.sparse_folders("a").unwrap(),
        vec![folder("a/deep", false)]
    );
    assert!(repo.sparse_folders("missing").unwrap().is_empty());
}

#[test]
fn enabling_cone_with_two_folders_keeps_them_and_the_top_files() {
    let f = folders();
    let repo = open(&f);

    let preview = repo.sparse_preview(&cone(&["a", "c"])).unwrap();
    assert_eq!(
        (
            preview.tracked,
            preview.present,
            preview.removed,
            preview.appearing
        ),
        (5, 4, 1, 0)
    );
    assert!(preview.blocked.is_empty());

    repo.sparse_apply(&cone(&["a", "c"])).unwrap();

    assert!(here(&f, "top.txt") && here(&f, "a/deep/y.txt") && here(&f, "c/w.txt"));
    assert!(!here(&f, "b/z.txt"));
    assert_eq!(
        repo.sparse_state().unwrap(),
        SparseState {
            enabled: true,
            cone: true,
            set: vec!["a".to_owned(), "c".to_owned()]
        }
    );
    assert_eq!(open(&f).sparse_size(), Some(2));
    assert_eq!(git_engine::pulse(f.path()).sparse, Some(2));
}

#[test]
fn changing_the_set_counts_what_comes_and_goes() {
    let f = folders();
    let repo = open(&f);
    repo.sparse_apply(&cone(&["a"])).unwrap();

    let preview = repo.sparse_preview(&cone(&["b"])).unwrap();
    assert_eq!(
        (preview.present, preview.removed, preview.appearing),
        (2, 2, 1)
    );

    repo.sparse_apply(&cone(&["b"])).unwrap();
    assert!(here(&f, "b/z.txt") && !here(&f, "a/x.txt"));
}

#[test]
fn a_leaving_file_with_local_changes_refuses_and_changes_nothing() {
    let f = folders();
    let repo = open(&f);
    f.write_file("b/z.txt", "edited\n").unwrap();

    let preview = repo.sparse_preview(&cone(&["a"])).unwrap();
    assert_eq!(preview.blocked, vec!["b/z.txt".to_owned()]);

    let err = repo.sparse_apply(&cone(&["a"])).unwrap_err();
    assert!(
        matches!(&err, GitError::InvalidState(text) if text.contains("b/z.txt")),
        "{err:?}"
    );
    assert!(!repo.sparse_state().unwrap().enabled);
    assert!(here(&f, "c/w.txt"));
    assert_eq!(
        std::fs::read_to_string(f.path().join("b/z.txt")).unwrap(),
        "edited\n"
    );
}

#[test]
fn disabling_brings_every_file_back() {
    let f = folders();
    let repo = open(&f);
    repo.sparse_apply(&cone(&[])).unwrap();
    assert!(!here(&f, "a/x.txt"));

    let preview = repo.sparse_preview(&SparseChange::Disable).unwrap();
    assert_eq!(
        (preview.present, preview.appearing, preview.removed),
        (5, 4, 0)
    );

    repo.sparse_apply(&SparseChange::Disable).unwrap();
    for name in ["top.txt", "a/x.txt", "a/deep/y.txt", "b/z.txt", "c/w.txt"] {
        assert!(here(&f, name), "{name}");
    }
    assert!(!repo.sparse_state().unwrap().enabled);
}

#[test]
fn a_non_cone_repository_shows_its_patterns() {
    let f = folders();
    f.git(&["sparse-checkout", "set", "--no-cone", "/*.txt", "/b/"])
        .unwrap();
    let repo = open(&f);

    assert_eq!(
        repo.sparse_state().unwrap(),
        SparseState {
            enabled: true,
            cone: false,
            set: vec!["/*.txt".to_owned(), "/b/".to_owned()]
        }
    );
    let preview = repo
        .sparse_preview(&SparseChange::Set {
            cone: false,
            set: vec!["/*.txt".to_owned(), "/c/".to_owned()],
        })
        .unwrap();
    assert_eq!(
        (preview.present, preview.removed, preview.appearing),
        (2, 1, 1)
    );
}

#[cfg(unix)]
#[test]
fn cone_control_names_survive_restore() {
    let fixture = folders();
    let name = "\x0cdir\x0b";
    fixture
        .write_file(&format!("{name}/file"), "text\n")
        .unwrap();
    fixture.git(&["add", "--all"]).unwrap();
    fixture.commit_staged(20, "control names").unwrap();
    let repo = open(&fixture);
    repo.sparse_apply(&cone(&[name])).unwrap();
    let listed = repo.sparse_state().unwrap();
    assert_eq!(listed.set, [name]);
    repo.sparse_apply(&cone(&["another"])).unwrap();
    repo.sparse_apply(&cone(&[&listed.set[0]])).unwrap();
    assert!(here(&fixture, &format!("{name}/file")));
}

// Git drops skip-worktree from a file it finds on disk, and so its status lists the edit.
#[test]
fn an_edit_outside_the_cone_is_a_change_like_any_other() {
    let f = folders();
    f.git(&["sparse-checkout", "set", "b"]).unwrap();
    assert!(!open(&f).has_tracked_changes().unwrap());
    std::fs::create_dir(f.path().join("a")).unwrap();
    f.write_file("a/x.txt", "edited\n").unwrap();
    let repo = open(&f);

    let files = repo.worktree_files().unwrap();
    let rows: Vec<&str> = files.unstaged.iter().map(|row| row.path.as_str()).collect();
    assert_eq!(rows, ["a/x.txt"]);
    assert!(repo.has_tracked_changes().unwrap());
    let sides = repo.diff_sides(&DiffSpec::WorkTreeVsIndex, "a/x.txt");
    assert_eq!(sides.unwrap().1.unwrap(), b"edited\n");

    f.git(&["config", "sparse.expectFilesOutsideOfPatterns", "true"])
        .unwrap();
    assert!(!open(&f).has_tracked_changes().unwrap());
    assert!(f.git(&["status", "--porcelain"]).unwrap().is_empty());
}
