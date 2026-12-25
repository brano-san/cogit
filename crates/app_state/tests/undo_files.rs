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

/// `a.txt` and `other.txt` committed, both changed, `other.txt` staged; `a.txt` discarded.
fn discarded_beside_staged() -> (Fixture, AppState, RepoId) {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "a.txt", "a\n").unwrap();
    f.commit_file(3, "other.txt", "other\n").unwrap();
    f.write_file("a.txt", "work\n").unwrap();
    f.write_file("other.txt", "staged\n").unwrap();
    f.git(&["add", "other.txt"]).unwrap();
    let (state, repo) = open(&f);
    discard(&state, repo, "a.txt");
    assert_eq!(status(&f), "M  other.txt\n");
    (f, state, repo)
}

// The stash of `a.txt` records the whole index, and Undo applied all of it.
#[test]
fn undoing_a_discard_leaves_a_file_committed_since_alone() {
    let (f, state, repo) = discarded_beside_staged();
    f.commit_staged(4, "other").unwrap();
    f.commit_file(5, "other.txt", "later\n").unwrap();

    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "a.txt"), "work\n");
    assert_eq!(text(&f, "other.txt"), "later\n");
    assert_eq!(status(&f), " M a.txt\n");
}

#[test]
fn undoing_a_discard_does_not_bring_back_what_was_reverted_since() {
    let (f, state, repo) = discarded_beside_staged();
    f.git(&["restore", "--staged", "--worktree", "other.txt"])
        .unwrap();

    state.undo_last(repo).unwrap();

    assert_eq!(status(&f), " M a.txt\n");
    assert_eq!(text(&f, "a.txt"), "work\n");
}

#[test]
fn undoing_a_discard_works_beside_a_file_unstaged_since() {
    let (f, state, repo) = discarded_beside_staged();
    f.git(&["restore", "--staged", "other.txt"]).unwrap();

    state.undo_last(repo).unwrap();

    assert_eq!(status(&f), " M a.txt\n M other.txt\n");
    assert_eq!(text(&f, "a.txt"), "work\n");
    assert_eq!(text(&f, "other.txt"), "staged\n");
}

// `stash apply --index` could not follow the rename and stopped on a conflict.
#[test]
fn undoing_a_discard_of_an_edit_to_a_renamed_file_keeps_the_rename() {
    for renamed in ["moved.txt", "FILE0.txt"] {
        let f = test_fixtures::linear(1).unwrap();
        let ignorecase = cfg!(any(windows, target_os = "macos")).to_string();
        f.git(&["config", "core.ignorecase", &ignorecase]).unwrap();
        f.git(&["mv", "file0.txt", renamed]).unwrap();
        f.write_file(renamed, "content 0\nmore\n").unwrap();
        let before = status(&f);
        let (state, repo) = open(&f);

        discard(&state, repo, renamed);
        assert_eq!(text(&f, renamed), "content 0\n");
        state.undo_last(repo).unwrap();

        assert_eq!(status(&f), before);
        assert_eq!(text(&f, renamed), "content 0\nmore\n");
    }
}

/// Every kind of change at once: edited, partly staged, staged and deleted on disk, deleted,
/// new, new in a new folder, a file replaced by a folder and a folder by a file.
#[test]
fn an_undo_right_after_puts_every_kind_of_change_back() {
    let f = test_fixtures::linear(1).unwrap();
    for (at, name) in ["edit", "part", "gone", "lost", "swap", "dir/leaf"]
        .into_iter()
        .enumerate()
    {
        f.commit_file(10 + i64::try_from(at).unwrap(), name, "base\n")
            .unwrap();
    }
    let build = || {
        f.write_file("part", "staged\n").unwrap();
        f.write_file("gone", "staged\n").unwrap();
        f.write_file("added", "staged\n").unwrap();
        f.git(&["add", "part", "gone", "added"]).unwrap();
        for name in ["edit", "part", "added", "new", "deep/er/new"] {
            f.write_file(name, "work\n").unwrap();
        }
        for name in ["gone", "lost", "swap", "dir/leaf"] {
            std::fs::remove_file(f.path().join(name)).unwrap();
        }
        std::fs::remove_dir(f.path().join("dir")).unwrap();
        f.write_file("swap/inner", "work\n").unwrap();
        f.write_file("dir", "work\n").unwrap();
    };
    build();
    let paths: Vec<String> = [
        "edit",
        "part",
        "gone",
        "added",
        "lost",
        "swap",
        "swap/inner",
        "dir",
        "dir/leaf",
        "new",
        "deep/er/new",
    ]
    .map(str::to_owned)
    .to_vec();
    let seen = || {
        let all = f
            .git(&["status", "--porcelain", "--untracked-files=all"])
            .unwrap();
        let staged = f.git(&["ls-files", "--stage"]).unwrap();
        let files: Vec<Option<String>> = paths
            .iter()
            .map(|name| std::fs::read_to_string(f.path().join(name)).ok())
            .collect();
        (all, staged, files)
    };
    let before = seen();
    let (state, repo) = open(&f);

    state.discard_paths(repo, &paths).unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(seen(), before);

    // A rollback refuses where a file and a folder traded places; the rest it takes.
    for name in ["swap/inner", "dir"] {
        std::fs::remove_file(f.path().join(name)).unwrap();
    }
    std::fs::remove_dir(f.path().join("swap")).unwrap();
    let before = seen();
    state.rollback_to(repo, "HEAD~1", &[]).unwrap();
    assert_ne!(seen(), before);
    state.undo_last(repo).unwrap();
    assert_eq!(seen(), before);
}

#[test]
fn undoing_a_discard_refuses_once_the_file_changed_and_says_where_the_work_is() {
    for staged in [false, true] {
        let f = test_fixtures::linear(1).unwrap();
        let (state, repo) = open(&f);
        f.write_file("file0.txt", "work\n").unwrap();
        discard(&state, repo, "file0.txt");
        f.write_file("file0.txt", "later\n").unwrap();
        if staged {
            f.git(&["add", "file0.txt"]).unwrap();
            f.write_file("file0.txt", "content 0\n").unwrap();
        }
        let before = (status(&f), text(&f, "file0.txt"));

        let err = state.undo_last(repo).unwrap_err().to_string();

        assert!(err.contains("file0.txt changed"), "{err}");
        let kept = f
            .git(&[
                "for-each-ref",
                "--format=%(objectname)",
                "refs/cogit/backup",
            ])
            .unwrap();
        assert!(err.contains(kept.trim()), "{err}");
        assert_eq!((status(&f), text(&f, "file0.txt")), before);
        assert!(state.safety_log()[0].undoable);
    }
}

// The edits made since went into a backup nobody was told of.
#[test]
fn undoing_a_rollback_refuses_once_the_file_was_edited() {
    for paths in [vec!["a.txt".to_owned()], Vec::new()] {
        let f = test_fixtures::linear(1).unwrap();
        f.commit_file(2, "a.txt", "v1\n").unwrap();
        f.commit_file(3, "a.txt", "v2\n").unwrap();
        let (state, repo) = open(&f);
        state.rollback_to(repo, "HEAD~1", &paths).unwrap();
        f.write_file("a.txt", "an hour of work\n").unwrap();

        let err = state.undo_last(repo).unwrap_err().to_string();
        assert!(err.contains("a.txt changed"), "{err}");
        assert_eq!(text(&f, "a.txt"), "an hour of work\n");

        f.write_file("a.txt", "v1\n").unwrap();
        state.undo_last(repo).unwrap();
        assert_eq!(text(&f, "a.txt"), "v2\n");
        assert_eq!(status(&f), "");
    }
}

#[test]
fn undoing_a_rollback_removes_the_files_it_brought() {
    for paths in [vec!["old.txt".to_owned()], Vec::new()] {
        let f = test_fixtures::linear(1).unwrap();
        f.commit_file(2, "old.txt", "v1\n").unwrap();
        f.git(&["rm", "-q", "old.txt"]).unwrap();
        f.commit_staged(3, "drop").unwrap();
        let (state, repo) = open(&f);

        state.rollback_to(repo, "HEAD~1", &paths).unwrap();
        assert_eq!(text(&f, "old.txt"), "v1\n");
        state.undo_last(repo).unwrap();

        assert!(!f.path().join("old.txt").exists());
        assert_eq!(status(&f), "");
    }
}

// Git replaces a file standing where a folder has to be, and a folder standing where a file
// has to be, without a word.
#[test]
fn undoing_a_discard_never_replaces_what_stands_in_its_way() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("deep/new.txt", "work\n").unwrap();
    let (state, repo) = open(&f);
    discard(&state, repo, "deep/new.txt");
    f.write_file("deep", "a file now\n").unwrap();

    let err = state.undo_last(repo).unwrap_err().to_string();
    assert!(err.contains("deep"), "{err}");
    assert_eq!(text(&f, "deep"), "a file now\n");

    std::fs::remove_file(f.path().join("deep")).unwrap();
    f.write_file("deep/new.txt/inner.txt", "a folder now\n")
        .unwrap();
    assert!(state.undo_last(repo).is_err());
    assert_eq!(text(&f, "deep/new.txt/inner.txt"), "a folder now\n");
}

/// Fails on the way out for `poison`, as a smudge filter that cannot fetch an old version.
fn failing_smudge(f: &Fixture) {
    for (name, value) in [
        ("clean", "cat"),
        ("smudge", "! grep poison"),
        ("required", "true"),
    ] {
        f.git(&["config", &format!("filter.brittle.{name}"), value])
            .unwrap();
    }
    f.write_file(".git/info/attributes", "b.txt filter=brittle\n")
        .unwrap();
}

#[test]
fn a_rollback_that_fails_halfway_can_be_undone() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "b.txt", "poison\n").unwrap();
    f.commit_file(3, "a.txt", "v1\n").unwrap();
    f.commit_file(4, "a.txt", "v2\n").unwrap();
    f.commit_file(5, "b.txt", "fine\n").unwrap();
    f.write_file("a.txt", "work\n").unwrap();
    failing_smudge(&f);
    let (state, repo) = open(&f);
    let paths = ["a.txt".to_owned(), "b.txt".to_owned()];

    assert!(state.rollback_to(repo, "HEAD~2", &paths).is_err());
    assert_eq!(text(&f, "a.txt"), "v1\n");

    f.git(&["config", "filter.brittle.smudge", "cat"]).unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(text(&f, "a.txt"), "work\n");
    assert_eq!(text(&f, "b.txt"), "fine\n");
}

#[test]
fn a_delete_that_fails_halfway_can_be_undone() {
    let f = test_fixtures::linear(2).unwrap();
    f.write_file("file0.txt", "work\n").unwrap();
    let (state, repo) = open(&f);
    let paths = ["file0.txt".to_owned(), "file1.txt".to_owned()];

    let halfway = |paths: &[std::path::PathBuf]| {
        std::fs::remove_file(&paths[0])?;
        Err(std::io::Error::other("the bin is full"))
    };
    assert!(state.move_to_trash(repo, &paths, halfway).is_err());
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "file0.txt"), "work\n");
    assert_eq!(text(&f, "file1.txt"), "content 1\n");
}

/// `file0.txt` edited behind `flag`, a visible edit in `file1.txt`.
fn hidden_edit(flag: git_engine::IndexFlag) -> (Fixture, AppState, RepoId) {
    let f = test_fixtures::linear(2).unwrap();
    f.commit_file(5, "file0.txt", "second\n").unwrap();
    f.git(&["branch", "topic"]).unwrap();
    let (state, repo) = open(&f);
    state
        .set_index_flag(repo, &["file0.txt".to_owned()], flag, true)
        .unwrap();
    f.write_file("file0.txt", "hidden\n").unwrap();
    f.write_file("file1.txt", "visible\n").unwrap();
    (f, state, repo)
}

fn refused(f: &Fixture, result: Result<(), git_engine::GitError>) {
    let err = result.unwrap_err().to_string();
    assert!(err.contains("file0.txt"), "{err}");
    assert_eq!(text(f, "file0.txt"), "hidden\n");
    assert_eq!(text(f, "file1.txt"), "visible\n");
}

// Status does not list such a file, so nothing was kept of it and nobody was warned.
#[test]
fn edits_behind_assume_unchanged_are_not_overwritten() {
    use git_engine::{IndexFlag, ResetMode};
    let (f, state, repo) = hidden_edit(IndexFlag::AssumeUnchanged);
    let one = ["file0.txt".to_owned()];
    let topic = git_engine::CheckoutTarget::Branch {
        name: "topic".to_owned(),
    };

    refused(&f, state.reset_to(repo, "HEAD", ResetMode::Hard));
    refused(&f, state.rollback_to(repo, "HEAD~1", &[]));
    refused(&f, state.rollback_to(repo, "HEAD~1", &one));
    refused(&f, state.discard_paths(repo, &one));
    refused(
        &f,
        state
            .switch_with_autostash(repo, &topic, "before switch", true)
            .map(drop),
    );
    let head = f.oid("HEAD").unwrap();
    refused(&f, state.cherry_pick(repo, true, &[head]));
}

#[test]
fn edits_behind_skip_worktree_are_not_overwritten() {
    let (f, state, repo) = hidden_edit(git_engine::IndexFlag::SkipWorktree);

    refused(&f, state.rollback_to(repo, "HEAD~1", &[]));
    refused(
        &f,
        state.rollback_to(repo, "HEAD~1", &["file0.txt".to_owned()]),
    );
}

#[test]
fn a_hidden_edit_nothing_would_overwrite_is_no_reason_to_refuse() {
    use git_engine::{IndexFlag, ResetMode};
    let (f, state, repo) = hidden_edit(IndexFlag::AssumeUnchanged);
    discard(&state, repo, "file1.txt");
    state.undo_last(repo).unwrap();
    state
        .rollback_to(repo, "HEAD~1", &["file1.txt".to_owned()])
        .unwrap();
    assert_eq!(text(&f, "file0.txt"), "hidden\n");

    let (f, state, repo) = hidden_edit(IndexFlag::SkipWorktree);
    state.reset_to(repo, "HEAD", ResetMode::Hard).unwrap();
    assert_eq!(text(&f, "file0.txt"), "hidden\n");
    // The same version there and here: git leaves the file alone.
    f.write_file("file1.txt", "visible\n").unwrap();
    state.rollback_to(repo, "topic", &[]).unwrap();
    assert_eq!(text(&f, "file0.txt"), "hidden\n");

    let (f, state, repo) = hidden_edit(IndexFlag::AssumeUnchanged);
    f.write_file("file0.txt", "second\n").unwrap();
    state.reset_to(repo, "HEAD", ResetMode::Hard).unwrap();
    assert_eq!(text(&f, "file1.txt"), "content 1\n");
}

#[test]
fn a_worktree_with_a_hidden_edit_is_not_removed_by_force() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let f = test_fixtures::linear(1).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let dir = outside.path().join("linked");
        f.git(&["worktree", "add", "--detach", dir.to_str().unwrap()])
            .unwrap();
        f.git_in(&dir, &["update-index", flag, "file0.txt"])
            .unwrap();
        std::fs::write(dir.join("file0.txt"), "hidden\n").unwrap();
        let (state, repo) = open(&f);

        let err = state
            .remove_worktree(repo, dir.to_str().unwrap(), true)
            .unwrap_err()
            .to_string();

        assert!(err.contains("file0.txt"), "{err}");
        assert_eq!(
            std::fs::read_to_string(dir.join("file0.txt")).unwrap(),
            "hidden\n"
        );
    }
}

#[test]
fn undoing_a_rollback_works_in_a_sparse_checkout() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(10, "in/a.txt", "v1\n").unwrap();
    f.commit_file(11, "out/b.txt", "v1\n").unwrap();
    f.commit_file(12, "in/a.txt", "v2\n").unwrap();
    f.commit_file(13, "out/new.txt", "v1\n").unwrap();
    f.commit_file(14, "out/b.txt", "v2\n").unwrap();
    f.git(&["sparse-checkout", "set", "in"]).unwrap();
    f.write_file("in/a.txt", "work\n").unwrap();
    let (state, repo) = open(&f);

    state.rollback_to(repo, "HEAD~3", &[]).unwrap();
    assert_eq!(text(&f, "in/a.txt"), "v1\n");
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "in/a.txt"), "work\n");
    assert_eq!(status(&f), " M in/a.txt\n");
}

#[cfg(unix)]
#[test]
fn undoing_a_delete_keeps_the_executable_bit_and_the_links() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(5, "real.txt", "real\n").unwrap();
    f.write_file("run.sh", "#!/bin/sh\n").unwrap();
    let run = f.path().join("run.sh");
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
    symlink("real.txt", f.path().join("link")).unwrap();
    symlink("nowhere", f.path().join("dangling")).unwrap();
    let (state, repo) = open(&f);
    let paths = ["run.sh", "link", "dangling"].map(str::to_owned);

    state
        .move_to_trash(repo, &paths, |files| {
            files.iter().try_for_each(std::fs::remove_file)
        })
        .unwrap();
    state.undo_last(repo).unwrap();

    let mode = std::fs::metadata(&run).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
    let target = |name: &str| std::fs::read_link(f.path().join(name)).unwrap();
    assert_eq!(target("link"), std::path::Path::new("real.txt"));
    assert_eq!(target("dangling"), std::path::Path::new("nowhere"));
    assert_eq!(text(&f, "real.txt"), "real\n");
}

// The stash held nothing of `x`: Undo of the rollback then deleted the file.
#[test]
fn a_rollback_of_the_tree_keeps_a_resolution_of_a_file_head_deleted() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(5, "x.txt", "v1\n").unwrap();
    f.git(&["switch", "-qc", "topic"]).unwrap();
    f.commit_file(6, "x.txt", "theirs\n").unwrap();
    f.git(&["switch", "-q", "-"]).unwrap();
    f.git(&["rm", "-q", "x.txt"]).unwrap();
    f.commit_staged(7, "delete x").unwrap();
    assert!(f.git(&["merge", "topic"]).is_err());
    assert_eq!(status(&f), "DU x.txt\n");
    f.write_file("x.txt", "by hand\n").unwrap();
    let (state, repo) = open(&f);

    let err = state
        .rollback_to(repo, "HEAD~1", &[])
        .unwrap_err()
        .to_string();

    assert!(err.contains("x.txt"), "{err}");
    assert_eq!(text(&f, "x.txt"), "by hand\n");
    assert_eq!(status(&f), "DU x.txt\n");
}

// `hash-object` turns CRLF into LF even where the index has CRLF, which status leaves alone.
#[test]
fn a_crlf_file_behind_assume_unchanged_is_no_hidden_edit() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(5, "crlf.txt", "a\r\nb\r\n").unwrap();
    f.commit_file(6, "file0.txt", "second\n").unwrap();
    f.git(&["config", "core.autocrlf", "true"]).unwrap();
    f.git(&["update-index", "--assume-unchanged", "crlf.txt"])
        .unwrap();
    f.write_file("file0.txt", "work\n").unwrap();
    let (state, repo) = open(&f);

    state.rollback_to(repo, "HEAD~1", &[]).unwrap();
    state.undo_last(repo).unwrap();
    state
        .reset_to(repo, "HEAD", git_engine::ResetMode::Hard)
        .unwrap();

    assert_eq!(text(&f, "crlf.txt"), "a\r\nb\r\n");
    f.write_file("crlf.txt", "a\r\nedited\r\n").unwrap();
    assert!(
        state
            .reset_to(repo, "HEAD", git_engine::ResetMode::Hard)
            .is_err()
    );
}

/// The index entry `caf\xe9.txt`, which is not UTF-8, with `contents`.
fn stage_latin1(f: &Fixture, contents: &str) {
    use std::io::Write as _;
    f.write_file("scratch", contents).unwrap();
    let oid = f.git(&["hash-object", "-w", "scratch"]).unwrap();
    std::fs::remove_file(f.path().join("scratch")).unwrap();
    let mut line = format!("100644 {}\tdir/caf", oid.trim()).into_bytes();
    line.extend(b"\xe9.txt\0");
    let mut child = test_fixtures::git_command_in(f.path())
        .args(["update-index", "-z", "--index-info"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&line).unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn a_rollback_of_one_file_ignores_an_unreadable_name_elsewhere() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(5, "a.txt", "v1\n").unwrap();
    stage_latin1(&f, "one\n");
    f.commit_staged(6, "latin").unwrap();
    f.write_file("a.txt", "v2\n").unwrap();
    f.git(&["add", "a.txt"]).unwrap();
    stage_latin1(&f, "two\n");
    f.commit_staged(7, "second").unwrap();
    let (state, repo) = open(&f);
    let one = ["a.txt".to_owned()];

    for flag in ["--no-assume-unchanged", "--assume-unchanged"] {
        let mut names = test_fixtures::git_command_in(f.path());
        names.args(["update-index", flag, "-z", "--stdin"]);
        names.stdin(std::process::Stdio::piped());
        let mut child = names.spawn().unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"dir/caf\xe9.txt\0").unwrap();
        assert!(child.wait().unwrap().success());
        f.write_file("a.txt", "work\n").unwrap();

        state.rollback_to(repo, "HEAD~1", &one).unwrap();
        assert_eq!(text(&f, "a.txt"), "v1\n");
        state.undo_last(repo).unwrap();
        assert_eq!(text(&f, "a.txt"), "work\n");
    }
    assert!(
        state
            .rollback_to(repo, "HEAD~1", &["dir".to_owned()])
            .is_err()
    );
}

// What the rollback left alone is not Undo's to write either.
#[test]
fn undoing_a_rollback_leaves_a_hidden_edit_equal_to_the_old_version() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(5, "same.txt", "v1\n").unwrap();
    f.commit_file(6, "same.txt", "v2\n").unwrap();
    f.commit_file(7, "file0.txt", "v2\n").unwrap();
    f.git(&["update-index", "--assume-unchanged", "same.txt"])
        .unwrap();
    f.write_file("same.txt", "v1\n").unwrap();
    let (state, repo) = open(&f);

    state.rollback_to(repo, "HEAD~2", &[]).unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "file0.txt"), "v2\n");
    assert_eq!(text(&f, "same.txt"), "v1\n");
}

// Status lists the staged side only, and git notices the edit by size and time alone: with
// both as they were, the stash of the path wrote over it and did not hold it either.
#[test]
fn a_hidden_edit_over_a_staged_change_is_not_overwritten() {
    for (whole, unnoticed) in [(false, false), (false, true), (true, false), (true, true)] {
        let f = test_fixtures::linear(1).unwrap();
        // The change time cannot be set back.
        f.git(&["config", "core.trustctime", "false"]).unwrap();
        f.commit_file(5, "file0.txt", "v2\n").unwrap();
        let hour = std::time::Duration::from_secs(3_600);
        let write = |text: &str, ago: u32| {
            f.write_file("file0.txt", text).unwrap();
            let file = std::fs::File::options()
                .write(true)
                .open(f.path().join("file0.txt"))
                .unwrap();
            let base = std::time::UNIX_EPOCH + hour * 400_000;
            file.set_modified(base - hour * ago).unwrap();
        };
        write("staged\n", 5);
        f.git(&["add", "file0.txt"]).unwrap();
        f.git(&["update-index", "--assume-unchanged", "file0.txt"])
            .unwrap();
        write("hidden\n", if unnoticed { 5 } else { 1 });
        let (state, repo) = open(&f);

        let result = if whole {
            state.rollback_to(repo, "HEAD~1", &[])
        } else {
            state.discard_paths(repo, &["file0.txt".to_owned()])
        };

        let err = format!("{:?}", result.unwrap_err());
        assert!(
            err.contains("assume-unchanged"),
            "{whole} {unnoticed}: {err}"
        );
        assert_eq!(text(&f, "file0.txt"), "hidden\n");
        assert_eq!(f.git(&["show", ":file0.txt"]).unwrap(), "staged\n");
        assert_eq!(kept(&f), "");
    }
}

fn kept(f: &Fixture) -> String {
    f.git(&["for-each-ref", "refs/stash", "refs/cogit/backup"])
        .unwrap()
}

// Git put the committed version over the edit, without it in the stash, and reported success.
#[test]
fn a_stash_never_drops_a_hidden_edit() {
    for untracked in [false, true] {
        let f = test_fixtures::linear(1).unwrap();
        f.commit_file(5, "other.txt", "v1\n").unwrap();
        f.git(&["update-index", "--assume-unchanged", "file0.txt"])
            .unwrap();
        f.write_file("file0.txt", "hidden\n").unwrap();
        let changed = if untracked { "new.txt" } else { "other.txt" };
        f.write_file(changed, "work\n").unwrap();
        let (state, repo) = open(&f);
        let options = git_engine::StashOptions {
            message: String::new(),
            include_untracked: untracked,
            keep_index: false,
        };

        let err = state.stash_push(repo, &options).unwrap_err().to_string();

        assert!(err.contains("file0.txt"), "{err}");
        assert_eq!(text(&f, "file0.txt"), "hidden\n");
        assert_eq!(text(&f, changed), "work\n");
        assert_eq!(kept(&f), "");
        // Chosen files leave the hidden one alone.
        state
            .stash_selection(repo, &[changed.to_owned()], "")
            .unwrap();
        assert_eq!(text(&f, "file0.txt"), "hidden\n");
        assert_ne!(kept(&f), "");
    }
}

#[test]
fn a_stash_of_a_staged_file_does_not_drop_the_hidden_edit_over_it() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("file0.txt", "staged\n").unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    f.git(&["update-index", "--assume-unchanged", "file0.txt"])
        .unwrap();
    f.write_file("file0.txt", "hidden\n").unwrap();
    let (state, repo) = open(&f);

    let stashed = state.stash_selection(repo, &["file0.txt".to_owned()], "");

    assert!(
        format!("{stashed:?}").contains("assume-unchanged"),
        "{stashed:?}"
    );
    assert_eq!(text(&f, "file0.txt"), "hidden\n");
    assert_eq!(kept(&f), "");
}

/// A sparse checkout of `in`, and a file outside it that something put on disk and edited.
fn edited_outside_the_cone() -> (Fixture, AppState, RepoId) {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(10, "in/a.txt", "v1\n").unwrap();
    f.commit_file(11, "out/b.txt", "v1\n").unwrap();
    f.commit_file(12, "out/b.txt", "v2\n").unwrap();
    f.git(&["branch", "topic"]).unwrap();
    f.commit_file(13, "in/a.txt", "v2\n").unwrap();
    f.git(&["sparse-checkout", "set", "in"]).unwrap();
    assert!(!f.path().join("out").exists());
    std::fs::create_dir(f.path().join("out")).unwrap();
    f.write_file("out/b.txt", "work\n").unwrap();
    let (state, repo) = open(&f);
    (f, state, repo)
}

// Git drops skip-worktree from a file it finds on disk; gix does not, so status was clean.
#[test]
fn a_hard_reset_keeps_an_edit_outside_a_sparse_checkout_for_undo() {
    for rev in ["HEAD", "HEAD~2"] {
        let (f, state, repo) = edited_outside_the_cone();

        state
            .reset_to(repo, rev, git_engine::ResetMode::Hard)
            .unwrap();
        state.undo_last(repo).unwrap();

        assert_eq!(text(&f, "out/b.txt"), "work\n", "{rev}");
        assert_eq!(status(&f), " M out/b.txt\n", "{rev}");
    }
}

#[test]
fn a_discard_keeps_an_edit_outside_a_sparse_checkout_for_undo() {
    let (f, state, repo) = edited_outside_the_cone();

    discard(&state, repo, "out/b.txt");
    assert_eq!(status(&f), "");
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "out/b.txt"), "work\n");
}

#[test]
fn a_rollback_keeps_an_edit_outside_a_sparse_checkout_for_undo() {
    for paths in [&[][..], &["out/b.txt".to_owned()]] {
        for rev in ["HEAD", "HEAD~2"] {
            let (f, state, repo) = edited_outside_the_cone();

            state.rollback_to(repo, rev, paths).unwrap();
            state.undo_last(repo).unwrap();

            assert_eq!(text(&f, "out/b.txt"), "work\n", "{rev} {paths:?}");
        }
    }
}

#[test]
fn a_switch_carries_an_edit_outside_a_sparse_checkout_over() {
    let (f, state, repo) = edited_outside_the_cone();
    let topic = git_engine::CheckoutTarget::Branch {
        name: "topic".to_owned(),
    };

    state
        .switch_with_autostash(repo, &topic, "before switch", true)
        .unwrap();

    assert_eq!(text(&f, "in/a.txt"), "v1\n");
    assert_eq!(text(&f, "out/b.txt"), "work\n");
}

#[test]
fn a_split_waits_for_an_edit_outside_a_sparse_checkout() {
    let (f, state, repo) = edited_outside_the_cone();
    let head = f.oid("HEAD").unwrap();
    f.git(&["commit", "-q", "--allow-empty", "-m", "on top"])
        .unwrap();
    let before = f.oid("HEAD").unwrap();

    let split = state.split_off(repo, &head, &["in/a.txt".to_owned()], "part", true);

    assert!(split.is_err());
    assert_eq!(f.oid("HEAD").unwrap(), before);
    assert_eq!(text(&f, "out/b.txt"), "work\n");
}

#[test]
fn a_removed_worktree_keeps_an_edit_outside_its_sparse_checkout_for_undo() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(10, "in/a.txt", "v1\n").unwrap();
    f.commit_file(11, "out/b.txt", "v1\n").unwrap();
    let outside = tempfile::tempdir().unwrap();
    let dir = outside.path().join("linked");
    let path = dir.to_str().unwrap();
    f.git(&["worktree", "add", "-q", "--detach", path]).unwrap();
    f.git_in(&dir, &["sparse-checkout", "set", "in"]).unwrap();
    std::fs::create_dir(dir.join("out")).unwrap();
    std::fs::write(dir.join("out/b.txt"), "work\n").unwrap();
    let (state, repo) = open(&f);

    state.remove_worktree(repo, path, true).unwrap();
    assert!(!dir.exists());
    state.undo_last(repo).unwrap();

    let back = std::fs::read_to_string(dir.join("out/b.txt")).unwrap();
    assert_eq!(back, "work\n");
}

#[test]
fn an_undo_of_a_delete_that_fails_halfway_can_be_repeated() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("a.txt", "a\n").unwrap();
    std::fs::create_dir(f.path().join("sub")).unwrap();
    f.write_file("sub/b.txt", "b\n").unwrap();
    let (state, repo) = open(&f);
    let paths = ["a.txt".to_owned(), "sub/b.txt".to_owned()];
    state
        .move_to_trash(repo, &paths, |files| {
            files.iter().try_for_each(std::fs::remove_file)?;
            std::fs::remove_dir(f.path().join("sub"))
        })
        .unwrap();
    f.write_file("sub", "in the way\n").unwrap();

    let err = state.undo_last(repo).unwrap_err().to_string();
    assert!(err.contains("git cat-file blob"), "{err}");
    std::fs::remove_file(f.path().join("sub")).unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "a.txt"), "a\n");
    assert_eq!(text(&f, "sub/b.txt"), "b\n");
}

/// Two staged new files with edits on top, no commit yet, both discarded.
fn discarded_before_the_first_commit() -> (Fixture, AppState, RepoId) {
    let f = test_fixtures::empty().unwrap();
    for name in ["a.txt", "b.txt"] {
        f.write_file(name, "staged\n").unwrap();
        f.git(&["add", name]).unwrap();
        f.write_file(name, "work\n").unwrap();
    }
    let (state, repo) = open(&f);
    let paths = ["a.txt".to_owned(), "b.txt".to_owned()];
    state.discard_paths(repo, &paths).unwrap();
    assert_eq!(text(&f, "b.txt"), "staged\n");
    (f, state, repo)
}

fn read_only(f: &Fixture, name: &str, on: bool) {
    let file = f.path().join(name);
    let mut permissions = std::fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(on);
    std::fs::set_permissions(&file, permissions).unwrap();
}

#[test]
fn an_undo_of_a_discard_that_fails_halfway_can_be_repeated() {
    let (f, state, repo) = discarded_before_the_first_commit();
    read_only(&f, "b.txt", true);

    let err = state.undo_last(repo).unwrap_err().to_string();
    assert!(err.contains("git cat-file blob"), "{err}");
    assert_eq!(text(&f, "a.txt"), "work\n");
    read_only(&f, "b.txt", false);
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "a.txt"), "work\n");
    assert_eq!(text(&f, "b.txt"), "work\n");
}

#[test]
fn a_repeated_undo_still_refuses_over_a_later_edit() {
    let (f, state, repo) = discarded_before_the_first_commit();
    read_only(&f, "b.txt", true);
    assert!(state.undo_last(repo).is_err());
    read_only(&f, "b.txt", false);
    f.write_file("a.txt", "later\n").unwrap();

    for _ in 0..2 {
        assert!(state.undo_last(repo).is_err());
        assert_eq!(text(&f, "a.txt"), "later\n");
        assert_eq!(text(&f, "b.txt"), "staged\n");
    }
}

// The worktree was back, its changes were not, and the next Undo found the folder taken.
#[test]
fn an_undo_of_a_removed_worktree_that_fails_halfway_can_be_repeated() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["branch", "side"]).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let dir = outside.path().join("linked");
    let path = dir.to_str().unwrap();
    f.git(&["worktree", "add", "-q", path, "side"]).unwrap();
    std::fs::write(dir.join("file0.txt"), "work\n").unwrap();
    let (state, repo) = open(&f);
    state.remove_worktree(repo, path, true).unwrap();
    f.commit_file(5, "file0.txt", "conflicting\n").unwrap();
    f.git(&["branch", "--force", "side"]).unwrap();

    assert!(state.undo_last(repo).is_err());
    f.git_in(&dir, &["reset", "-q", "--hard", "HEAD~1"])
        .unwrap();
    state.undo_last(repo).unwrap();

    let back = std::fs::read_to_string(dir.join("file0.txt")).unwrap();
    assert_eq!(back, "work\n");
}

// The folder was looked for as it was spelled, not as git lists it, and Undo had nothing.
#[test]
fn a_worktree_removed_under_another_spelling_of_its_path_can_be_brought_back() {
    let f = test_fixtures::linear(1).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let dir = outside.path().join("linked");
    f.git(&["worktree", "add", "-q", "--detach", dir.to_str().unwrap()])
        .unwrap();
    std::fs::write(dir.join("file0.txt"), "work\n").unwrap();
    let (state, repo) = open(&f);
    let spelled = format!("{}/./linked", outside.path().display());

    state.remove_worktree(repo, &spelled, true).unwrap();
    assert!(!dir.exists());
    state.undo_last(repo).unwrap();

    let back = std::fs::read_to_string(dir.join("file0.txt")).unwrap();
    assert_eq!(back, "work\n");
}

fn removed_worktree(f: &Fixture, dir: &std::path::Path) -> (AppState, RepoId) {
    let path = dir.to_str().unwrap();
    f.git(&["branch", "side"]).unwrap();
    f.git(&["branch", "other"]).unwrap();
    f.git(&["worktree", "add", "-q", path, "side"]).unwrap();
    std::fs::write(dir.join("file0.txt"), "side work\n").unwrap();
    let (state, repo) = open(f);
    state.remove_worktree(repo, path, true).unwrap();
    (state, repo)
}

// The changes of `side` landed on the work in whatever worktree had taken the folder.
#[test]
fn an_undo_of_a_removed_worktree_leaves_another_one_at_its_path_alone() {
    let f = test_fixtures::linear(2).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let dir = outside.path().join("linked");
    let path = dir.to_str().unwrap();
    let (state, repo) = removed_worktree(&f, &dir);
    f.git(&["worktree", "add", "-q", path, "other"]).unwrap();
    std::fs::write(dir.join("file1.txt"), "other work\n").unwrap();

    assert!(state.undo_last(repo).is_err());

    let status = f.git_in(&dir, &["status", "--porcelain"]).unwrap();
    assert_eq!(status, " M file1.txt\n");
    f.git(&["worktree", "remove", "--force", path]).unwrap();
    state.undo_last(repo).unwrap();
    let back = std::fs::read_to_string(dir.join("file0.txt")).unwrap();
    assert_eq!(back, "side work\n");
}

#[test]
fn a_repeated_undo_of_a_removed_worktree_wants_the_branch_it_was_on() {
    let f = test_fixtures::linear(1).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let dir = outside.path().join("linked");
    let (state, repo) = removed_worktree(&f, &dir);
    f.commit_file(5, "file0.txt", "conflicting\n").unwrap();
    f.git(&["branch", "--force", "side"]).unwrap();
    assert!(state.undo_last(repo).is_err());
    f.git_in(&dir, &["reset", "-q", "--hard"]).unwrap();
    f.git_in(&dir, &["switch", "-q", "other"]).unwrap();

    let err = state.undo_last(repo).unwrap_err().to_string();

    assert!(err.contains("side"), "{err}");
    let status = f.git_in(&dir, &["status", "--porcelain"]).unwrap();
    assert_eq!(status, "");
}

/// `file0.txt` edited behind `flag` so that its size and time are the ones git knows.
fn unnoticed_edit(f: &Fixture, flag: &str, listed: &str, text: &str) {
    assert_eq!(listed.len(), text.len());
    f.git(&["config", "core.trustctime", "false"]).unwrap();
    let write = |text: &str| {
        f.write_file("file0.txt", text).unwrap();
        let path = f.path().join("file0.txt");
        let file = std::fs::File::options().write(true).open(path).unwrap();
        let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_400_000_000);
        file.set_modified(then).unwrap();
    };
    write(listed);
    f.git(&["add", "file0.txt"]).unwrap();
    f.git(&["update-index", flag, "file0.txt"]).unwrap();
    write(text);
}

#[test]
fn a_stash_of_everything_never_drops_a_skip_worktree_edit() {
    let f = test_fixtures::linear(1).unwrap();
    unnoticed_edit(&f, "--skip-worktree", "staged\n", "hidden\n");
    let (state, repo) = open(&f);
    let options = git_engine::StashOptions {
        message: String::new(),
        include_untracked: false,
        keep_index: false,
    };

    let stashed = state.stash_push(repo, &options);

    assert!(
        format!("{stashed:?}").contains("skip-worktree"),
        "{stashed:?}"
    );
    assert_eq!(text(&f, "file0.txt"), "hidden\n");
    assert_eq!(kept(&f), "");
}

// Git deletes the file without a word when the target has none.
#[test]
fn a_hard_reset_never_drops_a_skip_worktree_edit() {
    for gone in [false, true] {
        let f = test_fixtures::linear(1).unwrap();
        f.git(&["switch", "-q", "-c", "target"]).unwrap();
        if gone {
            f.git(&["rm", "-q", "file0.txt"]).unwrap();
            f.git(&["commit", "-q", "-m", "gone"]).unwrap();
        } else {
            f.commit_file(5, "file0.txt", "target\n").unwrap();
        }
        f.git(&["switch", "-q", "main"]).unwrap();
        let listed = text(&f, "file0.txt");
        let hidden = "h".repeat(listed.len() - 1) + "\n";
        unnoticed_edit(&f, "--skip-worktree", &listed, &hidden);
        let (state, repo) = open(&f);

        let reset = state.reset_to(repo, "target", git_engine::ResetMode::Hard);

        assert!(
            format!("{reset:?}").contains("skip-worktree"),
            "{gone} {reset:?}"
        );
        assert_eq!(text(&f, "file0.txt"), hidden, "{gone}");
        // Where the file stays as it is, the reset has nothing to take.
        state
            .reset_to(repo, "HEAD", git_engine::ResetMode::Hard)
            .unwrap();
        assert_eq!(text(&f, "file0.txt"), hidden, "{gone}");
    }
}

// A stash takes no moved submodule, so it would have reset nothing here.
#[test]
fn a_moved_submodule_is_nothing_to_stash_over_a_hidden_edit() {
    let f = test_fixtures::linear(1).unwrap();
    let module = test_fixtures::linear(2).unwrap();
    let url = module.path().to_string_lossy().into_owned();
    let add = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
    f.git(&[&add[..], &[&url, "sub"]].concat()).unwrap();
    f.git(&["commit", "-q", "-m", "submodule"]).unwrap();
    f.git(&["branch", "topic"]).unwrap();
    f.git(&["-C", "sub", "checkout", "-q", "HEAD~1"]).unwrap();
    f.git(&["update-index", "--assume-unchanged", "file0.txt"])
        .unwrap();
    f.write_file("file0.txt", "hidden\n").unwrap();
    let (state, repo) = open(&f);
    let options = git_engine::StashOptions {
        message: String::new(),
        include_untracked: false,
        keep_index: false,
    };

    let err = state.stash_push(repo, &options).unwrap_err().to_string();

    assert!(err.ends_with("there is nothing to stash"), "{err}");
    assert_eq!(text(&f, "file0.txt"), "hidden\n");
}

#[cfg(unix)]
#[test]
fn a_stash_never_drops_a_hidden_change_of_a_link() {
    let f = test_fixtures::linear(1).unwrap();
    let link = f.path().join("link");
    std::os::unix::fs::symlink("file0.txt", &link).unwrap();
    f.git(&["add", "link"]).unwrap();
    f.git(&["commit", "-q", "-m", "link"]).unwrap();
    f.git(&["update-index", "--assume-unchanged", "link"])
        .unwrap();
    f.write_file("file0.txt", "work\n").unwrap();
    let (state, repo) = open(&f);
    let options = git_engine::StashOptions {
        message: String::new(),
        include_untracked: false,
        keep_index: false,
    };
    state.stash_push(repo, &options).unwrap();

    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink("elsewhere", &link).unwrap();
    f.write_file("file0.txt", "more work\n").unwrap();

    assert!(state.stash_push(repo, &options).is_err());
    assert_eq!(
        std::fs::read_link(link).unwrap().to_str(),
        Some("elsewhere")
    );
}

// Git made the stash, refused to clean the file up, and said it had failed.
#[test]
fn a_chosen_file_outside_a_sparse_checkout_is_stashed() {
    let (f, state, repo) = edited_outside_the_cone();

    state
        .stash_selection(repo, &["out/b.txt".to_owned()], "")
        .unwrap();

    assert_eq!(status(&f), "");
    let stashed = f.git(&["show", "stash@{0}:out/b.txt"]).unwrap();
    assert_eq!(stashed, "work\n");
}

// `git stash push -- <path>` saves the stash and then fails with "No valid patches in input"
// when the file is as in HEAD: Discard reported an error, listed a stash nobody asked for
// and dropped the staged side.
#[test]
fn discarding_a_file_put_back_to_head_keeps_its_staged_edit() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("file0.txt", "staged\n").unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    f.write_file("file0.txt", "content 0\n").unwrap();
    let (state, repo) = open(&f);

    discard(&state, repo, "file0.txt");

    assert_eq!(status(&f), "M  file0.txt\n");
    assert_eq!(text(&f, "file0.txt"), "staged\n");
    assert_eq!(f.git(&["stash", "list"]).unwrap(), "");

    state.undo_last(repo).unwrap();
    assert_eq!(text(&f, "file0.txt"), "content 0\n");
    assert_eq!(status(&f), "MM file0.txt\n");
}

#[test]
fn discarding_the_file_left_by_a_staged_deletion_keeps_the_deletion() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["rm", "-q", "--cached", "file0.txt"]).unwrap();
    let (state, repo) = open(&f);

    discard(&state, repo, "file0.txt");

    assert_eq!(status(&f), "D  file0.txt\n");
    assert!(!f.path().join("file0.txt").exists());
    assert_eq!(f.git(&["stash", "list"]).unwrap(), "");

    state.undo_last(repo).unwrap();
    assert_eq!(text(&f, "file0.txt"), "content 0\n");
}

#[test]
fn discarding_a_change_of_line_endings_only_clears_the_row() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitattributes", "*.txt text\n").unwrap();
    f.git(&["add", ".gitattributes"]).unwrap();
    f.commit_staged(1, "attributes").unwrap();
    f.write_file("file0.txt", "content 0\r\n").unwrap();
    assert_eq!(status(&f), " M file0.txt\n");
    let (state, repo) = open(&f);

    discard(&state, repo, "file0.txt");

    assert_eq!(status(&f), "");
    assert_eq!(f.git(&["stash", "list"]).unwrap(), "");
}

#[test]
fn a_file_at_head_does_not_stop_the_discard_of_others() {
    let f = test_fixtures::linear(2).unwrap();
    f.write_file("file0.txt", "staged\n").unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    f.write_file("file0.txt", "content 0\n").unwrap();
    f.write_file("file1.txt", "edited\n").unwrap();
    let (state, repo) = open(&f);

    state
        .discard_paths(repo, &["file0.txt".to_owned(), "file1.txt".to_owned()])
        .unwrap();

    assert_eq!(status(&f), "M  file0.txt\n");
    assert_eq!(text(&f, "file1.txt"), "content 1\n");
}
