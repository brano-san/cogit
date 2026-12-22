// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Discard and Roll back of chosen files: what the copy for Undo holds, and what Undo
//! touches when it puts it back.

use app_state::{AppState, RepoId};
use test_fixtures::Fixture;

fn open(f: &Fixture) -> (AppState, RepoId) {
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    (state, repo)
}

fn bytes(f: &Fixture, name: &str) -> Vec<u8> {
    std::fs::read(f.path().join(name)).unwrap()
}

fn text(f: &Fixture, name: &str) -> String {
    String::from_utf8(bytes(f, name)).unwrap()
}

fn status(f: &Fixture) -> String {
    f.git(&["status", "--porcelain"]).unwrap()
}

fn discard(state: &AppState, repo: RepoId, name: &str) {
    state.discard_paths(repo, &[name.to_owned()]).unwrap();
}

/// `old.bin` committed through Git LFS; `None` on a machine without it.
fn with_lfs() -> Option<Fixture> {
    let f = test_fixtures::linear(1).unwrap();
    if f.git(&["lfs", "install", "--local"]).is_err() {
        return None;
    }
    f.write_file(
        ".gitattributes",
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    f.write_file("old.bin", "committed\n").unwrap();
    f.git(&["add", "."]).unwrap();
    f.commit_staged(2, "lfs").unwrap();
    f.git(&["branch", "topic"]).unwrap();
    Some(f)
}

#[test]
fn undo_brings_back_a_discarded_edit_of_an_lfs_file() {
    let Some(f) = with_lfs() else { return };
    let (state, repo) = open(&f);
    f.write_file("old.bin", "edited\n").unwrap();

    discard(&state, repo, "old.bin");
    assert_eq!(text(&f, "old.bin"), "committed\n");
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "old.bin"), "edited\n");
}

#[test]
fn undo_brings_back_a_discarded_new_lfs_file() {
    let Some(f) = with_lfs() else { return };
    let (state, repo) = open(&f);
    f.write_file("new.bin", "never committed\n").unwrap();

    discard(&state, repo, "new.bin");
    assert!(!f.path().join("new.bin").exists());
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "new.bin"), "never committed\n");
}

#[test]
fn a_switch_carries_an_lfs_edit_over() {
    let Some(f) = with_lfs() else { return };
    f.git(&["config", "lfs.storage", "elsewhere"]).unwrap();
    std::fs::rename(f.git_dir().join("lfs"), f.git_dir().join("elsewhere")).unwrap();
    let (state, repo) = open(&f);
    f.write_file("old.bin", "edited\n").unwrap();

    state
        .switch_with_autostash(
            repo,
            &git_engine::CheckoutTarget::Branch {
                name: "topic".to_owned(),
            },
            "before switch",
            true,
        )
        .unwrap();

    assert_eq!(text(&f, "old.bin"), "edited\n");
    assert!(f.git_dir().join("elsewhere/objects").is_dir());
}

// The shared part of a split index was written beside the temporary Git directory and went
// with it: every later command failed with "index file open failed".
#[test]
fn a_discard_leaves_a_split_index_readable() {
    for already in [true, false] {
        let f = test_fixtures::linear(2).unwrap();
        if already {
            f.git(&["update-index", "--split-index"]).unwrap();
        } else {
            f.git(&["config", "core.splitIndex", "true"]).unwrap();
        }
        f.write_file("file1.txt", "staged\n").unwrap();
        f.git(&["add", "file1.txt"]).unwrap();
        f.write_file("file0.txt", "edited\n").unwrap();
        let (state, repo) = open(&f);

        discard(&state, repo, "file0.txt");
        assert_eq!(status(&f), "M  file1.txt\n");
        state.undo_last(repo).unwrap();

        assert_eq!(status(&f), " M file0.txt\nM  file1.txt\n");
    }
}

// `extensions.worktreeConfig` is not read from an included file, so the copied
// `config.worktree` had no effect.
#[test]
fn a_discard_follows_the_worktree_config() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["config", "extensions.worktreeConfig", "true"])
        .unwrap();
    f.git(&["config", "--worktree", "core.autocrlf", "true"])
        .unwrap();
    f.write_file("file0.txt", "edited\r\n").unwrap();
    let (state, repo) = open(&f);

    discard(&state, repo, "file0.txt");

    assert_eq!(text(&f, "file0.txt"), "content 0\r\n");
    assert_eq!(status(&f), "");
    state.undo_last(repo).unwrap();
    assert_eq!(text(&f, "file0.txt"), "edited\r\n");
}

// git-crypt keeps its key under the Git directory and fails without it, so nothing could be
// discarded in such a repository.
#[test]
fn a_filter_finds_its_key_during_a_discard() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::create_dir_all(f.git_dir().join("git-crypt/keys")).unwrap();
    std::fs::write(f.git_dir().join("git-crypt/keys/default"), "key").unwrap();
    let filter = r#"cat "$(git rev-parse --git-dir)/git-crypt/keys/default" >/dev/null && cat"#;
    for (name, value) in [("clean", filter), ("smudge", filter), ("required", "true")] {
        f.git(&["config", &format!("filter.sealed.{name}"), value])
            .unwrap();
    }
    f.write_file(".gitattributes", "file0.txt filter=sealed\n")
        .unwrap();
    f.write_file("file0.txt", "edited\n").unwrap();
    let (state, repo) = open(&f);

    discard(&state, repo, "file0.txt");
    assert_eq!(text(&f, "file0.txt"), "content 0\n");
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "file0.txt"), "edited\n");
}
