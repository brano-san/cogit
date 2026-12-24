// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::{CommitRequest, RepoHandle};

fn open(fixture: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(fixture.path()).unwrap()
}

fn request(message: &str) -> CommitRequest {
    CommitRequest {
        message: message.to_owned(),
        amend: false,
        no_verify: false,
        strip_comments: false,
        signoff: false,
        only: Vec::new(),
    }
}

#[test]
fn commits_what_is_staged_and_returns_the_new_oid() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    let repo = open(&f);

    let oid = repo.commit(&request("add fresh.txt")).unwrap();

    assert_eq!(oid, f.oid("HEAD").unwrap());
    assert!(repo.worktree_files().unwrap().staged.is_empty());
    assert_eq!(repo.commit_details(&oid).unwrap().summary, "add fresh.txt");
}

#[test]
fn a_multi_line_message_keeps_its_body() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    let repo = open(&f);

    let oid = repo
        .commit(&request("subject line\n\nbody one\nbody two"))
        .unwrap();

    let details = repo.commit_details(&oid).unwrap();
    assert_eq!(details.summary, "subject line");
    assert_eq!(details.body, "body one\nbody two");
}

#[test]
fn the_first_commit_of_an_empty_repository_works() {
    let f = test_fixtures::empty().unwrap();
    std::fs::write(f.path().join("first.txt"), "content\n").unwrap();
    f.git(&["add", "--", "first.txt"]).unwrap();
    let repo = open(&f);

    let oid = repo.commit(&request("first commit")).unwrap();

    assert!(repo.commit_details(&oid).unwrap().parents.is_empty());
}

#[test]
fn nothing_staged_is_refused_with_gits_own_message() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    let err = repo.commit(&request("nothing to say")).unwrap_err();

    match err {
        git_engine::GitError::Command(details) => {
            assert!(
                details.stdout.contains("nothing") || details.stderr.contains("nothing"),
                "INV-05: Git explains this better than we would, got {details:?}"
            );
        }
        other => panic!("expected a command failure, got {other:?}"),
    }
}

#[test]
fn an_empty_message_is_refused_before_git_is_even_started() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    let repo = open(&f);

    assert!(repo.commit(&request("   ")).is_err());
    assert_eq!(
        repo.worktree_files().unwrap().staged.len(),
        1,
        "a refused commit must leave the index alone"
    );
}

/// `commit.template` with two hint lines, and one file staged to commit.
fn with_template() -> test_fixtures::Fixture {
    let f = test_fixtures::linear(1).unwrap();
    let template = f.git_dir().join("cogit-test-template");
    std::fs::write(&template, "\n\n# Explain why, not what\n# Wrap at 72\n").unwrap();
    f.git(&[
        "config",
        "commit.template",
        &template.to_string_lossy().replace('\\', "/"),
    ])
    .unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    f
}

fn last_message(f: &test_fixtures::Fixture) -> String {
    f.git(&["log", "-1", "--format=%B"])
        .unwrap()
        .trim_end()
        .to_owned()
}

// F-103: the template seeds the field hints and all, and `-m` keeps `#` lines, so the
// template's own hints went into the commit. `git commit` with the editor strips them.
#[test]
fn the_hints_of_the_commit_template_stay_out_of_the_commit() {
    let f = with_template();

    open(&f)
        .commit(&request(
            "Fix the parser\n\nIt lost a token.\n# Explain why, not what\n# Wrap at 72\n",
        ))
        .unwrap();

    assert_eq!(last_message(&f), "Fix the parser\n\nIt lost a token.");
}

// `--cleanup=strip` would have taken this one too: an issue number is not a hint.
#[test]
fn a_hash_line_of_the_users_own_is_kept() {
    let f = with_template();

    open(&f)
        .commit(&request("#123 fix the parser\n\n# Explain why, not what\n"))
        .unwrap();

    assert_eq!(last_message(&f), "#123 fix the parser");
}

#[test]
fn the_untouched_template_is_refused_as_an_empty_message() {
    let f = with_template();

    let result = open(&f).commit(&request("\n\n# Explain why, not what\n# Wrap at 72\n"));

    assert!(
        matches!(result, Err(git_engine::GitError::InvalidState(_))),
        "{result:?}"
    );
}

#[test]
fn amend_replaces_the_previous_commit_instead_of_adding_one() {
    let f = test_fixtures::linear(3).unwrap();
    let before = f.git(&["rev-list", "--count", "HEAD"]).unwrap();
    let repo = open(&f);

    let oid = repo
        .commit(&CommitRequest {
            message: "commit 2, reworded".to_owned(),
            amend: true,
            no_verify: false,
            strip_comments: false,
            signoff: false,
            only: Vec::new(),
        })
        .unwrap();

    let after = f.git(&["rev-list", "--count", "HEAD"]).unwrap();
    assert_eq!(before.trim(), after.trim());
    assert_eq!(
        repo.commit_details(&oid).unwrap().summary,
        "commit 2, reworded"
    );
}

#[test]
fn amend_can_add_staged_changes_to_the_previous_commit() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("extra.txt"), "late\n").unwrap();
    f.git(&["add", "--", "extra.txt"]).unwrap();
    let repo = open(&f);

    let oid = repo
        .commit(&CommitRequest {
            message: "commit 0".to_owned(),
            amend: true,
            no_verify: false,
            strip_comments: false,
            signoff: false,
            only: Vec::new(),
        })
        .unwrap();

    let paths: Vec<String> = repo
        .commit_files(&oid)
        .unwrap()
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert!(paths.contains(&"extra.txt".to_owned()), "{paths:?}");
}

#[test]
fn a_message_that_looks_like_a_flag_is_not_parsed_as_one() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    let repo = open(&f);

    let oid = repo.commit(&request("--amend is not a flag here")).unwrap();

    assert_eq!(
        repo.commit_details(&oid).unwrap().summary,
        "--amend is not a flag here"
    );
    assert_eq!(repo.commit_details(&oid).unwrap().parents.len(), 1);
}

#[test]
fn no_verify_skips_a_hook_that_would_reject_the_commit() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    let repo = open(&f);
    repo.write_hook(
        "pre-commit",
        "#!/bin/sh\necho refused by the hook >&2\nexit 1\n",
    )
    .unwrap();

    assert!(repo.commit(&request("blocked")).is_err());

    let oid = repo
        .commit(&CommitRequest {
            message: "allowed".to_owned(),
            amend: false,
            no_verify: true,
            strip_comments: false,
            signoff: false,
            only: Vec::new(),
        })
        .unwrap();
    assert_eq!(repo.commit_details(&oid).unwrap().summary, "allowed");
}

#[test]
fn committing_only_named_paths_leaves_the_rest_staged() {
    let f = test_fixtures::linear(1).unwrap();
    for name in ["one.txt", "two.txt"] {
        std::fs::write(f.path().join(name), "new\n").unwrap();
    }
    f.git(&["add", "--", "one.txt", "two.txt"]).unwrap();
    let repo = open(&f);

    repo.commit(&CommitRequest {
        message: "only one".to_owned(),
        amend: false,
        no_verify: false,
        strip_comments: false,
        signoff: false,
        only: vec!["one.txt".to_owned()],
    })
    .unwrap();

    let files = repo.worktree_files().unwrap();
    assert_eq!(
        files
            .staged
            .iter()
            .map(|e| e.path.as_str())
            .collect::<Vec<_>>(),
        ["two.txt"],
        "the hidden file must stay staged"
    );
}

fn only(paths: &[&str], message: &str) -> CommitRequest {
    CommitRequest {
        only: paths.iter().map(|path| (*path).to_owned()).collect(),
        ..request(message)
    }
}

// `commit --only` takes the named paths from the working tree: the edit made after
// `git add` went into "Commit 1 shown" although the Staged list showed the older text.
#[test]
fn committing_shown_paths_takes_what_is_staged_not_the_working_tree() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("a.txt"), "staged\n").unwrap();
    std::fs::write(f.path().join("b.txt"), "hidden\n").unwrap();
    f.git(&["add", "--", "a.txt", "b.txt"]).unwrap();
    std::fs::write(f.path().join("a.txt"), "staged\nnot staged\n").unwrap();

    open(&f).commit(&only(&["a.txt"], "a only")).unwrap();

    assert_eq!(f.git(&["show", "HEAD:a.txt"]).unwrap(), "staged\n");
    assert_eq!(f.git(&["show", ":a.txt"]).unwrap(), "staged\n");
    assert_eq!(
        std::fs::read_to_string(f.path().join("a.txt")).unwrap(),
        "staged\nnot staged\n"
    );
    assert_eq!(
        f.git(&["diff", "--cached", "--name-only"]).unwrap().trim(),
        "b.txt"
    );
}

#[test]
fn a_staged_deletion_among_the_shown_paths_is_committed() {
    let f = test_fixtures::linear(2).unwrap();
    let doomed = f
        .git(&["ls-files"])
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned();
    f.git(&["rm", "-q", "--", &doomed]).unwrap();
    std::fs::write(f.path().join("kept.txt"), "kept\n").unwrap();
    f.git(&["add", "--", "kept.txt"]).unwrap();

    open(&f).commit(&only(&[&doomed], "drop one")).unwrap();

    assert!(
        f.git(&["cat-file", "-e", &format!("HEAD:{doomed}")])
            .is_err()
    );
    assert_eq!(
        f.git(&["diff", "--cached", "--name-only"]).unwrap().trim(),
        "kept.txt"
    );
}

// The row of a staged rename carries its new path only: the commit recorded a copy and
// left the deletion of the old name staged.
#[test]
fn committing_a_shown_rename_takes_its_old_name_along() {
    let f = test_fixtures::linear(1).unwrap();
    let old = f
        .git(&["ls-files"])
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned();
    f.git(&["mv", "--", &old, "moved.txt"]).unwrap();
    std::fs::write(f.path().join("hidden.txt"), "hidden\n").unwrap();
    f.git(&["add", "--", "hidden.txt"]).unwrap();

    open(&f).commit(&only(&["moved.txt"], "move")).unwrap();

    assert!(f.git(&["cat-file", "-e", &format!("HEAD:{old}")]).is_err());
    assert!(f.git(&["cat-file", "-e", "HEAD:moved.txt"]).is_ok());
    assert_eq!(
        f.git(&["diff", "--cached", "--name-only"]).unwrap().trim(),
        "hidden.txt"
    );
}

#[test]
fn the_first_commit_can_take_only_the_shown_paths() {
    let f = test_fixtures::Fixture::init().unwrap();
    for name in ["one.txt", "two.txt"] {
        std::fs::write(f.path().join(name), "new\n").unwrap();
    }
    f.git(&["add", "--", "one.txt", "two.txt"]).unwrap();

    open(&f).commit(&only(&["one.txt"], "first")).unwrap();

    assert_eq!(
        f.git(&["ls-tree", "--name-only", "HEAD"]).unwrap().trim(),
        "one.txt"
    );
    assert_eq!(
        f.git(&["diff", "--cached", "--name-only"]).unwrap().trim(),
        "two.txt"
    );
}

#[test]
fn an_empty_path_list_still_commits_everything_staged() {
    let f = test_fixtures::linear(1).unwrap();
    for name in ["one.txt", "two.txt"] {
        std::fs::write(f.path().join(name), "new\n").unwrap();
    }
    f.git(&["add", "--", "one.txt", "two.txt"]).unwrap();
    let repo = open(&f);

    repo.commit(&request("both of them")).unwrap();

    assert!(repo.worktree_files().unwrap().staged.is_empty());
}

// `rev-parse HEAD` after the commit was a second process, 40 ms on Windows (R-313).
#[test]
fn committing_starts_one_process_and_still_returns_the_new_oid() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    let commands = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = std::sync::Arc::clone(&commands);
    let repo = open(&f).with_journal(std::sync::Arc::new(move |out: git_engine::GitOutput| {
        sink.lock().unwrap().push(out.command);
    }));

    let oid = repo.commit(&request("add fresh.txt")).unwrap();

    assert_eq!(oid, f.oid("HEAD").unwrap());
    let commands = commands.lock().unwrap();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert!(commands[0].contains(" commit "), "{commands:?}");
}

#[test]
fn amending_returns_the_oid_of_the_amended_commit() {
    let f = test_fixtures::linear(2).unwrap();
    let before = f.oid("HEAD").unwrap();
    let repo = open(&f);

    let oid = repo
        .commit(&CommitRequest {
            amend: true,
            ..request("reworded")
        })
        .unwrap();

    assert_ne!(oid, before);
    assert_eq!(oid, f.oid("HEAD").unwrap());
}

fn packs(f: &test_fixtures::Fixture) -> usize {
    std::fs::read_dir(f.git_dir().join("objects/pack"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "pack"))
        .count()
}

/// Two packs and a limit of one: the next `maintenance run --auto` consolidates them. The
/// fixtures turn `gc.auto` off; any other value lets the pack limit count.
fn due_for_maintenance() -> test_fixtures::Fixture {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["config", "gc.auto", "6700"]).unwrap();
    f.git(&["config", "gc.autoPackLimit", "1"]).unwrap();
    // Newer gits pick another auto strategy by default, and the pack limit is the gc one.
    f.git(&["config", "maintenance.strategy", "gc"]).unwrap();
    f.git(&["config", "gc.autoDetach", "false"]).unwrap();
    f.git(&["config", "maintenance.autoDetach", "false"])
        .unwrap();
    f.git(&["repack", "-q"]).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["-c", "core.bigFileThreshold=1", "add", "--", "fresh.txt"])
        .unwrap();
    assert!(packs(&f) >= 2, "{} packs", packs(&f));
    f
}

fn packs_after(f: &test_fixtures::Fixture, wait: std::time::Duration) -> usize {
    let deadline = std::time::Instant::now() + wait;
    while packs(f) > 1 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    packs(f)
}

// Started from a thread of its own after the commit, gc went on beside the next write in
// the repository's queue, unseen by the exit dialog (R-444).
#[test]
fn a_commit_leaves_maintenance_to_a_turn_of_its_own() {
    let f = due_for_maintenance();
    let repo = open(&f);

    repo.commit(&request("add fresh.txt")).unwrap();

    assert!(packs_after(&f, std::time::Duration::from_secs(3)) >= 2);
}

// Git waited for its own `maintenance run --auto` before `commit` returned, 44 ms of every
// commit; it now runs after the commit, off the user's wait (R-314).
#[test]
fn auto_maintenance_still_runs_after_a_commit() {
    let f = due_for_maintenance();
    let repo = open(&f);

    repo.commit(&request("add fresh.txt")).unwrap();
    repo.maintain_after_commit();

    assert_eq!(
        packs_after(
            &f,
            test_fixtures::scaled(std::time::Duration::from_secs(30))
        ),
        1
    );
}

#[test]
fn a_repository_with_auto_maintenance_off_gets_none() {
    let f = due_for_maintenance();
    f.git(&["config", "maintenance.auto", "false"]).unwrap();
    let repo = open(&f);

    repo.commit(&request("add fresh.txt")).unwrap();
    assert!(!repo.wants_maintenance());
    repo.maintain_after_commit();

    assert!(packs_after(&f, std::time::Duration::from_secs(2)) >= 2);
}

#[test]
fn the_commit_itself_skips_the_maintenance_it_would_wait_for() {
    let f = due_for_maintenance();
    let commands = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = std::sync::Arc::clone(&commands);
    let repo = open(&f).with_journal(std::sync::Arc::new(move |out: git_engine::GitOutput| {
        sink.lock().unwrap().push(out.command);
    }));

    repo.commit(&request("add fresh.txt")).unwrap();
    repo.maintain_after_commit();

    let first = commands.lock().unwrap()[0].clone();
    assert!(
        first.starts_with("git -c maintenance.auto=false commit "),
        "{first}"
    );
    assert_eq!(
        packs_after(
            &f,
            test_fixtures::scaled(std::time::Duration::from_secs(30))
        ),
        1
    );
}

#[test]
fn signoff_appends_a_signed_off_by_trailer() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("fresh.txt"), "new\n").unwrap();
    f.git(&["add", "--", "fresh.txt"]).unwrap();
    let repo = open(&f);

    let oid = repo
        .commit(&CommitRequest {
            signoff: true,
            ..request("signed")
        })
        .unwrap();

    let details = repo.commit_details(&oid).unwrap();
    assert!(
        details.trailers.iter().any(|t| t.key == "Signed-off-by"),
        "{:?}",
        details.trailers
    );
}

#[test]
fn recent_commits_lists_the_newest_messages_first_up_to_the_limit() {
    let f = test_fixtures::linear(3).unwrap();
    let repo = open(&f);

    let recent = repo.recent_commits(2).unwrap();

    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].oid, f.oid("HEAD").unwrap());
    assert_eq!(recent[1].oid, f.oid("HEAD~1").unwrap());
}

#[test]
fn recent_commits_of_a_branch_with_no_commit_is_empty() {
    let f = test_fixtures::empty().unwrap();
    assert!(open(&f).recent_commits(10).unwrap().is_empty());
}

#[test]
fn a_merge_in_progress_is_not_committed_in_part() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["switch", "-c", "side"]).unwrap();
    std::fs::write(f.path().join("a.txt"), "a\n").unwrap();
    std::fs::write(f.path().join("b.txt"), "b\n").unwrap();
    f.git(&["add", "--", "a.txt", "b.txt"]).unwrap();
    f.git(&["commit", "-m", "side"]).unwrap();
    f.git(&["switch", "-"]).unwrap();
    f.git(&["merge", "--no-commit", "--no-ff", "side"]).unwrap();
    let repo = open(&f);

    let partial = CommitRequest {
        only: vec!["a.txt".to_owned()],
        ..request("merge side")
    };

    assert!(repo.commit(&partial).is_err());
    assert!(repo.merge_head().is_some());
}

#[test]
fn strip_comments_uses_the_repository_prefix_at_the_start_of_a_line() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["config", "core.commentChar", ";"]).unwrap();
    std::fs::write(f.path().join("new.txt"), "new\n").unwrap();
    f.git(&["add", "new.txt"]).unwrap();

    let repo = open(&f);
    let oid = repo
        .commit(&CommitRequest {
            strip_comments: true,
            ..request("Subject\r\n\r\n; omit\r\n#123 keep\r\n  ; keep indentation\r\n")
        })
        .unwrap();
    assert_eq!(
        repo.commit_message(&oid).unwrap(),
        "Subject\n\n#123 keep\n  ; keep indentation\n"
    );
}

#[test]
fn strip_comments_refuses_an_empty_message_without_committing() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("new.txt"), "new\n").unwrap();
    f.git(&["add", "new.txt"]).unwrap();
    let result = open(&f).commit(&CommitRequest {
        strip_comments: true,
        ..request("# omit\n# omit this too\n")
    });

    assert!(matches!(result, Err(git_engine::GitError::InvalidState(_))));
}

#[test]
fn a_request_from_an_older_client_keeps_comments() {
    let request: CommitRequest =
        serde_json::from_str(r#"{"message":"Subject","amend":false,"noVerify":false}"#).unwrap();
    assert!(!request.strip_comments);
}

// git only records `i18n.commitEncoding`; the text it gets from Cogit is UTF-8.
#[test]
fn a_legacy_commit_encoding_does_not_garble_what_is_written() {
    let f = test_fixtures::branched().unwrap();
    f.git(&["config", "i18n.commitEncoding", "windows-1251"])
        .unwrap();
    let check = |rev: &str, summary: &str| {
        let details = open(&f).commit_details(rev).unwrap();
        assert_eq!(
            (details.summary.as_str(), details.encoding),
            (summary, None)
        );
        let git = f.git(&["log", "-1", "--encoding=UTF-8", "--format=%s", rev]);
        assert_eq!(git.unwrap().trim_end(), summary);
    };
    let repo = open(&f);

    f.write_file("x", "x").unwrap();
    f.git(&["add", "x"]).unwrap();
    repo.commit(&request("Привет\n\nтело")).unwrap();
    check("HEAD", "Привет");
    let amend = CommitRequest {
        amend: true,
        ..request("Другой")
    };
    repo.commit(&amend).unwrap();
    check("HEAD", "Другой");
    repo.revert(&[f.oid("HEAD").unwrap()]).unwrap();
    check("HEAD", "Revert \"Другой\"");
    repo.cherry_pick(&[f.oid("HEAD~1").unwrap()]).unwrap();
    check("HEAD", "Другой");
    repo.merge(&git_engine::MergeOptions {
        source: "dev".to_owned(),
        no_fast_forward: true,
        squash: false,
        message: Some("Слияние".to_owned()),
    })
    .unwrap();
    check("HEAD", "Слияние");
    f.write_file("x", "y").unwrap();
    repo.stash_push(&git_engine::StashOptions {
        message: "Запас".to_owned(),
        include_untracked: false,
        keep_index: false,
    })
    .unwrap();
    check("stash@{0}", "On main: Запас");
}
