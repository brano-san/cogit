// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use app_state::{AppState, RepoId};
use git_engine::NetworkStop;

fn open(f: &test_fixtures::Fixture) -> (AppState, RepoId) {
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    // Shown, so the tests of the quiet window have a watcher to keep quiet.
    state.show_repository(Some(repo));
    (state, repo)
}

#[test]
fn nothing_to_undo_on_a_fresh_repository() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);

    assert!(state.safety_log().is_empty());
    assert!(state.undo_last(repo).is_err());
}

#[test]
fn discarding_a_file_is_undoable_and_restores_the_exact_content() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    std::fs::write(f.path().join("file0.txt"), "work in progress\n").unwrap();

    state
        .discard_paths(repo, &["file0.txt".to_owned()])
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "content 0\n"
    );

    state.undo_last(repo).unwrap();

    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "work in progress\n"
    );
}

#[test]
fn discarding_an_untracked_file_is_undoable() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    std::fs::write(f.path().join("scratch.txt"), "not added yet\n").unwrap();

    state
        .discard_paths(repo, &["scratch.txt".to_owned()])
        .unwrap();
    assert!(!f.path().join("scratch.txt").exists());

    state.undo_last(repo).unwrap();

    assert_eq!(
        std::fs::read_to_string(f.path().join("scratch.txt")).unwrap(),
        "not added yet\n"
    );
}

#[test]
fn discarding_a_worktree_rename_is_undoable_by_its_new_name() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    let source = f.path().join("file0.txt");
    let target = f.path().join("new-name.txt");
    std::fs::rename(&source, &target).unwrap();

    state
        .discard_paths(repo, &["new-name.txt".to_owned()])
        .unwrap();
    assert!(source.is_file());
    assert!(!target.exists());

    state.undo_last(repo).unwrap();
    assert!(!source.exists());
    assert_eq!(std::fs::read_to_string(target).unwrap(), "content 0\n");
}

#[test]
fn deleting_a_branch_is_undoable_and_restores_the_same_oid() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    let before = f.oid("dev").unwrap();

    state.delete_branch(repo, "dev", true).unwrap();
    assert!(f.oid("dev").is_err());

    state.undo_last(repo).unwrap();

    assert_eq!(f.oid("dev").unwrap(), before);
}

#[test]
fn the_journal_describes_what_happened() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);

    state.delete_branch(repo, "dev", true).unwrap();

    let entry = state.safety_log().into_iter().next().unwrap();
    assert!(entry.description.contains("dev"), "{entry:?}");
    assert!(entry.undoable);
}

#[test]
fn an_operation_that_cannot_be_undone_says_so() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);

    state
        .checkout(
            repo,
            &git_engine::CheckoutTarget::Branch {
                name: "main".to_owned(),
            },
        )
        .unwrap();

    let entry = state.safety_log().into_iter().next().unwrap();
    assert!(
        !entry.undoable,
        "an honest journal marks what it cannot reverse: {entry:?}"
    );
}

#[test]
fn undo_refuses_an_entry_it_cannot_reverse() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);
    state
        .checkout(
            repo,
            &git_engine::CheckoutTarget::Branch {
                name: "main".to_owned(),
            },
        )
        .unwrap();

    assert!(state.undo_last(repo).is_err());
}

#[test]
fn an_undone_entry_is_not_offered_twice() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    state.delete_branch(repo, "dev", true).unwrap();

    state.undo_last(repo).unwrap();

    assert!(
        state.undo_last(repo).is_err(),
        "the same deletion must not be undone twice"
    );
}

#[test]
fn the_newest_entry_is_undone_first() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    std::fs::write(f.path().join("a.txt"), "first\n").unwrap();
    state.discard_paths(repo, &["a.txt".to_owned()]).unwrap();
    std::fs::write(f.path().join("b.txt"), "second\n").unwrap();
    state.discard_paths(repo, &["b.txt".to_owned()]).unwrap();

    state.undo_last(repo).unwrap();

    assert!(f.path().join("b.txt").exists());
    assert!(
        !f.path().join("a.txt").exists(),
        "only the newest is undone"
    );
}

#[test]
fn discarding_nothing_records_nothing() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);

    let _ = state.discard_paths(repo, &[]);

    assert!(state.safety_log().is_empty());
}

#[test]
fn a_mutation_does_not_make_the_watcher_report_our_own_writes() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    let mut events = state.subscribe();
    std::fs::write(f.path().join("file0.txt"), "edited by us\n").unwrap();
    // The control: a watcher that never started would keep quiet through the rest too.
    let deadline =
        std::time::Instant::now() + test_fixtures::scaled(std::time::Duration::from_secs(5));
    let heard = loop {
        match events.try_recv() {
            Ok(app_state::AppEvent::RepoChanged { .. }) => break true,
            Ok(_) => {}
            Err(_) if std::time::Instant::now() > deadline => break false,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    };
    assert!(heard, "an edit made outside Cogit must be heard");
    // Let the edit above settle so only the mutation's own writes are in play.
    std::thread::sleep(std::time::Duration::from_millis(500));
    while events.try_recv().is_ok() {}

    state.stage_paths(repo, &["file0.txt".to_owned()]).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));

    let mut reported = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let app_state::AppEvent::RepoChanged { kind, .. } = event {
            reported.push(kind);
        }
    }
    assert!(
        reported.is_empty(),
        "the UI reloads itself after a mutation; a watcher event on top makes it flicker, got {reported:?}"
    );
}

#[test]
fn an_older_entry_can_be_undone_out_of_order() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    f.git(&["branch", "first"]).unwrap();
    f.git(&["branch", "second"]).unwrap();
    let oid = f.oid("first").unwrap();

    state.delete_branch(repo, "first", false).unwrap();
    state.delete_branch(repo, "second", false).unwrap();

    // The recoveries are independent restores, not a stack, so order is the user's choice.
    let older = state
        .safety_log()
        .into_iter()
        .find(|entry| entry.description.contains("first"))
        .unwrap();
    state.undo_entry(repo, older.id).unwrap();

    assert_eq!(f.oid("first").unwrap(), oid);
    assert!(f.oid("second").is_err(), "the newer entry must still stand");
}

#[test]
fn undoing_an_entry_removes_it_from_the_journal() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    f.git(&["branch", "gone"]).unwrap();
    state.delete_branch(repo, "gone", false).unwrap();

    let entry = state.safety_log().into_iter().next().unwrap();
    state.undo_entry(repo, entry.id).unwrap();

    assert!(state.safety_log().iter().all(|kept| kept.id != entry.id));
}

#[test]
fn an_unknown_entry_id_is_refused() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    assert!(state.undo_entry(repo, 9_999).is_err());
}

#[test]
fn an_entry_belonging_to_another_repository_is_refused() {
    let a = test_fixtures::linear(1).unwrap();
    let b = test_fixtures::linear(1).unwrap();
    let state = AppState::new();
    let first = state.open_repository(a.path()).unwrap().repo;
    let second = state.open_repository(b.path()).unwrap().repo;

    a.git(&["branch", "doomed"]).unwrap();
    state.delete_branch(first, "doomed", false).unwrap();
    let entry = state.safety_log().into_iter().next().unwrap();

    assert!(state.undo_entry(second, entry.id).is_err());
}

#[test]
fn the_journal_does_not_ship_the_recovery_payload_over_ipc() {
    // A line-level discard keeps the whole patch to undo with. It is the size of the
    // change, it is of no use to the panel, and it crosses the boundary on every read.
    let json = serde_json::to_string(&app_state::SafetyEntry {
        id: 1,
        repo: app_state::RepoId(1),
        description: "Discard lines in a.txt".to_owned(),
        undoable: true,
    })
    .unwrap();

    assert!(!json.contains("recovery"), "{json}");
    assert!(json.contains("undoable"), "{json}");
}

#[test]
fn discarding_a_long_list_of_files_is_undoable() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    // Short enough for one command line, too long to repeat in the stash message as well.
    let paths: Vec<String> = (0..400)
        .map(|i| format!("a-file-whose-name-is-long-enough-to-matter-{i:04}.txt"))
        .collect();
    for path in &paths {
        std::fs::write(f.path().join(path), "not added yet\n").unwrap();
    }

    state.discard_paths(repo, &paths).unwrap();
    assert!(!f.path().join(&paths[0]).exists());

    state.undo_last(repo).unwrap();

    assert!(paths.iter().all(|path| f.path().join(path).exists()));
}

#[test]
fn a_mutation_longer_than_the_quiet_window_does_not_echo_either() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    std::fs::write(f.path().join("file0.txt"), "edited by us\n").unwrap();
    state.stage_paths(repo, &["file0.txt".to_owned()]).unwrap();
    // Slower than the window: the commit writes HEAD and the index after it would close.
    slow_pre_commit(&f, 1);
    let mut events = state.subscribe();
    std::thread::sleep(std::time::Duration::from_millis(600));
    while events.try_recv().is_ok() {}

    state
        .commit(
            repo,
            &git_engine::CommitRequest {
                message: "slow hook".to_owned(),
                amend: false,
                no_verify: false,
                strip_comments: false,
                signoff: false,
                only: Vec::new(),
            },
        )
        .unwrap();
    // The window is what the product promises: open through the whole mutation and for
    // DEFAULT_QUIET after its last git process, however long the process took.
    assert!(
        state.watcher_is_quiet(repo),
        "the window must still be open when the mutation returns"
    );
    std::thread::sleep(std::time::Duration::from_millis(150));

    let mut reported = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let app_state::AppEvent::RepoChanged { kind, .. } = event {
            reported.push(kind);
        }
    }
    assert!(
        reported.is_empty(),
        "the commit flow reloads everything itself, got {reported:?}"
    );
}

#[test]
fn a_mutation_that_idles_after_its_last_write_does_not_echo() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    std::fs::write(
        f.path().join("file0.txt"),
        "edited by us
",
    )
    .unwrap();
    state.stage_paths(repo, &["file0.txt".to_owned()]).unwrap();
    // The refs and the reflog are written before this hook runs; git then idles past the
    // window that opened when the mutation began, with the guard still held.
    std::fs::write(
        f.path().join(".git/hooks/post-commit"),
        "#!/bin/sh
sleep 1
",
    )
    .unwrap();
    let mut events = state.subscribe();
    std::thread::sleep(std::time::Duration::from_millis(600));
    while events.try_recv().is_ok() {}

    state
        .commit(
            repo,
            &git_engine::CommitRequest {
                message: "slow after write".to_owned(),
                amend: false,
                no_verify: false,
                strip_comments: false,
                signoff: false,
                only: Vec::new(),
            },
        )
        .unwrap();
    std::thread::sleep(fs_watcher::DEFAULT_QUIET - std::time::Duration::from_millis(50));

    let mut reported = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let app_state::AppEvent::RepoChanged { kind, .. } = event {
            reported.push(kind);
        }
    }
    assert!(
        reported.is_empty(),
        "the window must follow every git process, not only the start of the mutation, got {reported:?}"
    );
}

#[test]
fn a_hard_reset_keeps_the_changes_it_throws_away_for_undo() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);
    std::fs::write(f.path().join("file0.txt"), "work in progress\n").unwrap();
    let target = f.oid("HEAD~1").unwrap();

    state
        .reset_to(repo, &target, git_engine::ResetMode::Hard)
        .unwrap();
    assert_eq!(f.oid("HEAD").unwrap(), target);
    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "content 0\n"
    );

    state.undo_last(repo).unwrap();

    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "work in progress\n"
    );
}

#[test]
fn a_reset_is_journalled_with_where_the_branch_was() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);
    let before = f.oid("HEAD").unwrap();

    state
        .reset_to(
            repo,
            &f.oid("HEAD~2").unwrap(),
            git_engine::ResetMode::Mixed,
        )
        .unwrap();

    let entry = state.safety_log().into_iter().next().unwrap();
    assert!(
        entry.description.contains(&before[..7]),
        "{}",
        entry.description
    );
    assert!(entry.description.contains("mixed"), "{}", entry.description);
}

fn head_oid(state: &AppState, repo: RepoId) -> String {
    match state
        .open_repository(&state.get(repo).unwrap().root)
        .unwrap()
        .head
    {
        git_engine::Head::Branch { oid, .. } => oid,
        other => panic!("expected a branch, got {other:?}"),
    }
}

// Undo recorded the branch as if it had been deleted and ran `git branch main <old>`,
// which fails with "a branch named 'main' already exists" — every time.
#[test]
fn undoing_a_merge_puts_the_branch_back_where_it_was() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    let before = head_oid(&state, repo);

    state
        .merge(
            repo,
            false,
            &git_engine::MergeOptions {
                source: "dev".to_owned(),
                no_fast_forward: true,
                squash: false,
                message: None,
            },
        )
        .unwrap();
    assert_ne!(head_oid(&state, repo), before);

    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), before);
}

#[test]
fn undoing_an_octopus_merge_puts_the_branch_back_where_it_was() {
    let f = test_fixtures::linear(2).unwrap();
    for (at, name) in [(30, "a"), (31, "b"), (32, "c")] {
        f.git(&["switch", "-c", name, "main"]).unwrap();
        f.commit_file(at, &format!("{name}.txt"), "x\n").unwrap();
    }
    f.git(&["switch", "main"]).unwrap();
    let (state, repo) = open(&f);
    let before = head_oid(&state, repo);

    state
        .merge_octopus(
            repo,
            false,
            &git_engine::OctopusOptions {
                sources: vec!["a".to_owned(), "b".to_owned(), "c".to_owned()],
                no_fast_forward: true,
                message: None,
            },
        )
        .unwrap();
    assert_ne!(head_oid(&state, repo), before);
    assert!(f.path().join("c.txt").exists());

    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), before);
    assert!(!f.path().join("c.txt").exists());
}

#[test]
fn undoing_a_merge_moves_the_branch_back_after_the_user_left_it() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    let before = head_oid(&state, repo);
    state
        .merge(
            repo,
            false,
            &git_engine::MergeOptions {
                source: "dev".to_owned(),
                no_fast_forward: true,
                squash: false,
                message: None,
            },
        )
        .unwrap();
    let switched = test_fixtures::git_command_in(f.path())
        .args(["switch", "--quiet", "dev"])
        .status()
        .unwrap();
    assert!(switched.success());

    state.undo_last(repo).unwrap();

    let summary = state.open_repository(f.path()).unwrap();
    let main = summary.branches.iter().find(|b| b.name == "main").unwrap();
    assert_eq!(main.oid, before);
}

// A moved submodule counts as a change, but `git stash` saves nothing for it (exit 0), and
// the hard reset stopped with "there is nothing to stash" — though `reset --hard` leaves
// the submodule alone and there was nothing to lose. It goes ahead now, without a backup,
// and the user's older stash is not mistaken for one.
#[test]
fn a_hard_reset_with_only_a_moved_submodule_goes_ahead_without_a_backup() {
    let f = test_fixtures::with_submodule().unwrap();
    let (state, repo) = open(&f);
    std::fs::write(f.path().join("README.md"), "parked earlier\n").unwrap();
    f.git(&["stash", "push", "--message", "the user's own"])
        .unwrap();
    let module = f.path().join("vendor/lib");
    let moved = test_fixtures::git_command_in(&module)
        .args([
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@b",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "moved",
        ])
        .status()
        .unwrap();
    assert!(moved.success());

    state
        .reset_to(repo, "HEAD", git_engine::ResetMode::Hard)
        .unwrap();

    let entry = &state.safety_log()[0];
    assert!(!entry.undoable, "{entry:?}");
}

// The journal kept the commit the tag pointed at, so Undo made a lightweight tag there:
// the message, the tagger and any signature were gone.
#[test]
fn undoing_the_deletion_of_an_annotated_tag_brings_the_annotation_back() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["tag", "--annotate", "v1", "--message", "first release"])
        .unwrap();
    let (state, repo) = open(&f);

    state.delete_tag(repo, "v1").unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(
        f.git(&["cat-file", "-t", "refs/tags/v1"]).unwrap().trim(),
        "tag"
    );
    let message = f
        .git(&["tag", "--list", "--format=%(contents:subject)", "v1"])
        .unwrap();
    assert_eq!(message.trim(), "first release");
}

// `rev-parse feature/login` prefers a tag of the same name to the branch, so the journal
// kept the tag's commit and Undo recreated the finished branch in the wrong place.
#[test]
fn undoing_a_finished_feature_restores_the_branch_not_a_tag_of_that_name() {
    let f = test_fixtures::linear(2).unwrap();
    let (state, repo) = open(&f);
    state
        .flow_init(repo, &git_engine::FlowConfig::default())
        .unwrap();
    f.git(&["tag", "feature/login", "HEAD~1"]).unwrap();
    state
        .flow_start(repo, git_engine::FlowKind::Feature, "login")
        .unwrap();
    std::fs::write(f.path().join("login.rs"), "fn login() {}\n").unwrap();
    f.git(&["add", "--", "login.rs"]).unwrap();
    f.git(&["commit", "-m", "add login"]).unwrap();
    let tip = f.git(&["rev-parse", "refs/heads/feature/login"]).unwrap();

    state
        .flow_finish(repo, git_engine::FlowKind::Feature, "login", None)
        .unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(
        f.git(&["rev-parse", "refs/heads/feature/login"]).unwrap(),
        tip
    );
}

// Dragging a tag onto another commit replaced its object: message, tagger and signature were
// gone, and nothing was in the journal.
#[test]
fn undoing_a_moved_tag_puts_its_object_back() {
    let f = test_fixtures::linear(3).unwrap();
    f.git(&["tag", "--annotate", "v1", "--message", "first", "HEAD~1"])
        .unwrap();
    let tag = || f.git(&["rev-parse", "refs/tags/v1"]).unwrap();
    let was = tag();
    let (state, repo) = open(&f);
    let moved = |target: &str| git_engine::TagRequest {
        name: "v1".to_owned(),
        target: Some(target.to_owned()),
        message: None,
        force: true,
    };

    state.create_tag(repo, &moved("HEAD")).unwrap();
    assert_ne!(tag(), was);
    f.git(&["gc", "--quiet", "--prune=now"]).unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(tag(), was);
    assert!(backups(&f).is_empty());

    state.create_tag(repo, &moved("HEAD")).unwrap();
    f.git(&["tag", "--force", "v1", "HEAD~2"]).unwrap();
    let elsewhere = tag();
    assert!(state.undo_last(repo).is_err());
    assert_eq!(tag(), elsewhere);
}

fn release_ready() -> (test_fixtures::Fixture, AppState, RepoId) {
    let f = test_fixtures::linear(2).unwrap();
    let (state, repo) = open(&f);
    state
        .flow_init(repo, &git_engine::FlowConfig::default())
        .unwrap();
    state
        .flow_start(repo, git_engine::FlowKind::Release, "1.0")
        .unwrap();
    f.commit_file(5, "notes.txt", "1.0\n").unwrap();
    (f, state, repo)
}

fn refs(f: &test_fixtures::Fixture) -> String {
    f.git(&["for-each-ref", "refs/heads", "refs/tags"]).unwrap()
}

// Undo recreated the branch and left the merges and the tag.
#[test]
fn undoing_a_finished_release_takes_back_the_merges_and_the_tag() {
    let (f, state, repo) = release_ready();
    let before = refs(&f);

    state
        .flow_finish(repo, git_engine::FlowKind::Release, "1.0", Some("v1.0"))
        .unwrap();
    assert_ne!(refs(&f), before);
    state.undo_last(repo).unwrap();

    assert_eq!(refs(&f), before);
    assert!(f.git(&["status", "--porcelain"]).unwrap().is_empty());
}

#[test]
fn undoing_a_finished_release_is_refused_once_a_branch_moved_on() {
    let (f, state, repo) = release_ready();
    state
        .flow_finish(repo, git_engine::FlowKind::Release, "1.0", Some("v1.0"))
        .unwrap();
    f.commit_file(6, "next.txt", "next\n").unwrap();
    let before = refs(&f);

    let err = state.undo_last(repo).unwrap_err().to_string();

    assert!(err.contains("develop"), "{err}");
    assert_eq!(refs(&f), before);
}

/// `feature/login` with one commit, finished; the refs as they were before.
fn feature_finished() -> (test_fixtures::Fixture, AppState, RepoId, String) {
    let f = test_fixtures::linear(2).unwrap();
    let (state, repo) = open(&f);
    let feature = git_engine::FlowKind::Feature;
    state
        .flow_init(repo, &git_engine::FlowConfig::default())
        .unwrap();
    state.flow_start(repo, feature, "login").unwrap();
    f.commit_file(6, "login.txt", "work\n").unwrap();
    let before = refs(&f);
    state.flow_finish(repo, feature, "login", None).unwrap();
    (f, state, repo, before)
}

// develop went back, then the branch could not be made: the work was on no branch, and the
// next Undo refused because develop had moved.
#[test]
fn an_undo_of_a_finish_that_a_branch_name_blocks_changes_nothing() {
    let (f, state, repo, before) = feature_finished();
    f.git(&["branch", "feature/login/v2"]).unwrap();
    let finished = refs(&f);

    let err = format!("{:?}", state.undo_last(repo).unwrap_err());
    assert!(err.contains("feature/login/v2"), "{err}");
    assert_eq!(refs(&f), finished);

    f.git(&["branch", "-D", "feature/login/v2"]).unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(refs(&f), before);
    assert!(backups(&f).is_empty());
}

#[test]
fn an_undo_of_a_finish_that_stops_halfway_can_be_repeated() {
    for failing in [1, 2] {
        let (f, state, repo, before) = feature_finished();
        let hook = f.git_dir().join("hooks/reference-transaction");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        let script = format!(
            "#!/bin/sh\ntest \"$1\" = prepared || exit 0\ngrep -q feature/login || exit 0\n\
             echo >> \"$GIT_DIR/seen\"\ntest $(wc -l < \"$GIT_DIR/seen\") -ne {failing}\n"
        );
        std::fs::write(&hook, script).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();

        assert!(state.undo_last(repo).is_err(), "{failing}");
        std::fs::remove_file(&hook).unwrap();
        f.git(&["reflog", "expire", "--expire=now", "--all"])
            .unwrap();
        f.git(&["gc", "--quiet", "--prune=now"]).unwrap();
        state.undo_last(repo).unwrap();

        assert_eq!(refs(&f), before, "{failing}");
        assert!(f.git(&["status", "--porcelain"]).unwrap().is_empty());
        assert!(backups(&f).is_empty());
    }
}

#[test]
fn a_release_that_stops_on_the_way_back_to_develop_can_be_undone() {
    let (f, state, repo) = release_ready();
    f.git(&["switch", "-q", "develop"]).unwrap();
    f.commit_file(6, "notes.txt", "develop\n").unwrap();
    let before = refs(&f);
    assert!(
        state
            .flow_finish(repo, git_engine::FlowKind::Release, "1.0", Some("v1.0"))
            .is_err()
    );
    f.git(&["merge", "--abort"]).unwrap();

    state.undo_last(repo).unwrap();

    assert_eq!(refs(&f), before);
}

/// `main` and `side` both change `c.txt`, so merging `side` stops on a conflict.
fn about_to_conflict() -> test_fixtures::Fixture {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["switch", "-q", "-c", "side"]).unwrap();
    f.commit_file(2, "c.txt", "side\n").unwrap();
    f.git(&["switch", "-q", "main"]).unwrap();
    f.commit_file(3, "c.txt", "main\n").unwrap();
    f
}

// The merge was recorded only when it succeeded. One that stopped on a conflict and was
// finished by a commit after the user resolved it left nothing to undo.
#[test]
fn a_merge_finished_after_its_conflict_can_be_undone() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    let before = head_oid(&state, repo);
    assert!(
        state
            .merge(
                repo,
                false,
                &git_engine::MergeOptions {
                    source: "side".to_owned(),
                    no_fast_forward: false,
                    squash: false,
                    message: None,
                },
            )
            .is_err()
    );
    f.write_file("c.txt", "resolved\n").unwrap();
    f.git(&["add", "c.txt"]).unwrap();
    f.git(&["commit", "-q", "--no-edit"]).unwrap();
    assert_ne!(head_oid(&state, repo), before);

    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), before);
}

// A pull merges or rebases like the toolbar's Merge does, and was not recorded at all.
#[test]
fn a_pull_can_be_undone() {
    let f = test_fixtures::with_remote().unwrap();
    let (state, repo) = open(&f);
    let before = head_oid(&state, repo);
    state
        .pull(repo, "origin", false, &NetworkStop::default(), None, |_| {})
        .unwrap();
    assert_ne!(head_oid(&state, repo), before);

    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), before);
}

#[test]
fn undoing_a_discard_is_refused_once_the_file_was_committed() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    f.write_file("file0.txt", "work in progress\n").unwrap();
    state
        .discard_paths(repo, &["file0.txt".to_owned()])
        .unwrap();
    f.commit_file(5, "file0.txt", "committed meanwhile\n")
        .unwrap();

    let err = state.undo_last(repo).unwrap_err().to_string();

    assert!(err.contains("file0.txt changed"), "{err}");
    assert!(err.contains("git stash apply"), "{err}");
    assert_eq!(text(&f, "file0.txt"), "committed meanwhile\n");
}

fn merge_side(state: &AppState, repo: RepoId) -> Result<(), git_engine::GitError> {
    state.merge(
        repo,
        false,
        &git_engine::MergeOptions {
            source: "side".to_owned(),
            no_fast_forward: false,
            squash: false,
            message: None,
        },
    )
}

// `reset --keep` refuses in the middle of a merge and `branch --force` refuses a branch a
// rebase has checked out: Undo failed with git's refusal and no word of what to do.
#[test]
fn undo_waits_for_a_merge_stopped_on_its_conflict() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    assert!(merge_side(&state, repo).is_err());

    let err = state.undo_last(repo).unwrap_err();

    assert!(
        matches!(&err, git_engine::GitError::InvalidState(why) if why.contains("abort")),
        "{err:?}"
    );
    assert!(
        f.git_dir().join("MERGE_HEAD").exists(),
        "the merge is left alone"
    );
    assert!(
        state.safety_log()[0].undoable,
        "Undo still works once it is over"
    );
}

#[test]
fn undo_waits_for_a_rebase_stopped_on_its_conflict() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    let rebased = state.rebase(
        repo,
        &git_engine::RebaseOptions {
            onto: "side".to_owned(),
            autostash: false,
            upstream: None,
        },
    );
    assert!(rebased.is_err());

    let err = state.undo_last(repo).unwrap_err();

    assert!(
        matches!(&err, git_engine::GitError::InvalidState(why) if why.contains("abort")),
        "{err:?}"
    );
}

fn text(f: &test_fixtures::Fixture, name: &str) -> String {
    std::fs::read_to_string(f.path().join(name)).unwrap()
}

// The rollback leaves the paths changed, so applying the stash of the work it replaced
// was refused with "would be overwritten by merge" every time.
#[test]
fn undoing_a_rollback_brings_back_the_work_it_replaced() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "a.txt", "v1\n").unwrap();
    f.commit_file(3, "a.txt", "v2\n").unwrap();
    let (state, repo) = open(&f);
    f.write_file("a.txt", "work in progress\n").unwrap();

    state
        .rollback_to(repo, "HEAD~1", &["a.txt".to_owned()])
        .unwrap();
    assert_eq!(text(&f, "a.txt"), "v1\n");
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "a.txt"), "work in progress\n");
}

#[test]
fn rolling_back_the_whole_tree_backs_up_and_undo_restores_the_work() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "a.txt", "v1\n").unwrap();
    f.commit_file(3, "a.txt", "v2\n").unwrap();
    let (state, repo) = open(&f);
    f.write_file("a.txt", "work in progress\n").unwrap();

    state.rollback_to(repo, "HEAD~1", &[]).unwrap();
    assert_eq!(text(&f, "a.txt"), "v1\n");
    assert_eq!(backups(&f).len(), 1);
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "a.txt"), "work in progress\n");
}

#[test]
fn a_whole_tree_rollback_of_a_clean_tree_can_be_undone() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "a.txt", "v1\n").unwrap();
    f.commit_file(3, "a.txt", "v2\n").unwrap();
    let (state, repo) = open(&f);

    state.rollback_to(repo, "HEAD~1", &[]).unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "a.txt"), "v2\n");
}

#[test]
fn a_rollback_of_a_clean_file_can_be_undone_too() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "a.txt", "v1\n").unwrap();
    f.commit_file(3, "a.txt", "v2\n").unwrap();
    let (state, repo) = open(&f);

    state
        .rollback_to(repo, "HEAD~1", &["a.txt".to_owned()])
        .unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "a.txt"), "v2\n");
}

// Undo applied the dropped stash to the working tree instead of listing it again.
#[test]
fn undoing_a_stash_drop_lists_the_stash_again_in_its_place() {
    let f = test_fixtures::with_stashes(3).unwrap();
    let (state, repo) = open(&f);
    let before = state.stashes(repo).unwrap();

    let oid = before[1].oid.clone();
    state.stash_drop(repo, &oid).unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(state.stashes(repo).unwrap(), before);
    assert!(
        f.git(&["status", "--porcelain"]).unwrap().is_empty(),
        "the working tree is left alone"
    );
}

// Pop was the one way to lose a stash with nothing to take it back: a dialog asked first.
#[test]
fn undoing_a_pop_lists_the_stash_again_and_keeps_what_it_applied() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let (state, repo) = open(&f);
    let before = state.stashes(repo).unwrap();

    state
        .stash_apply(repo, &before[0].oid, true, false)
        .unwrap();
    assert_eq!(state.stashes(repo).unwrap().len(), 1, "the pop dropped it");
    state.undo_last(repo).unwrap();

    assert_eq!(state.stashes(repo).unwrap(), before);
    assert_eq!(text(&f, "work-in-progress.txt"), "unfinished work 1\n");
}

#[test]
fn a_pop_that_keeps_its_stash_records_nothing_to_undo() {
    let f = test_fixtures::with_stashes(1).unwrap();
    let (state, repo) = open(&f);
    let oid = state.stashes(repo).unwrap()[0].oid.clone();
    // The untracked file is in the way: git refuses and keeps the stash.
    f.write_file("work-in-progress.txt", "in the way\n")
        .unwrap();

    assert!(state.stash_apply(repo, &oid, true, false).is_err());

    assert_eq!(state.stashes(repo).unwrap().len(), 1);
    assert!(state.safety_log().iter().all(|entry| !entry.undoable));
}

// Every amend of an unpublished commit asked first, because none could be undone.
#[test]
fn undoing_an_amend_puts_the_commit_back_and_keeps_the_changes_staged() {
    let f = test_fixtures::linear(2).unwrap();
    let (state, repo) = open(&f);
    let before = head_oid(&state, repo);
    f.write_file("added.txt", "amended in\n").unwrap();
    f.git(&["add", "added.txt"]).unwrap();

    state
        .commit(
            repo,
            &git_engine::CommitRequest {
                message: "amended".to_owned(),
                amend: true,
                no_verify: false,
                strip_comments: false,
                signoff: false,
                only: Vec::new(),
            },
        )
        .unwrap();
    assert_ne!(head_oid(&state, repo), before);
    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), before);
    assert_eq!(
        f.git(&["diff", "--cached", "--name-only"]).unwrap().trim(),
        "added.txt"
    );
    assert_eq!(text(&f, "added.txt"), "amended in\n");
}

// Undo applied the stash taken at the old tip on top of the new one: the branch stayed
// where the reset put it and the file got conflict markers.
#[test]
fn undoing_a_hard_reset_puts_the_branch_back_with_the_work_on_it() {
    let f = test_fixtures::linear(1).unwrap();
    let target = f.commit_file(2, "f.txt", "v1\n").unwrap();
    let tip = f.commit_file(3, "f.txt", "v2\n").unwrap();
    let (state, repo) = open(&f);
    f.write_file("f.txt", "v2 and work\n").unwrap();

    state
        .reset_to(repo, &target, git_engine::ResetMode::Hard)
        .unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), tip);
    assert_eq!(text(&f, "f.txt"), "v2 and work\n");
}

#[test]
fn undoing_a_mixed_reset_puts_the_branch_back() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);
    let tip = head_oid(&state, repo);

    state
        .reset_to(repo, "HEAD~2", git_engine::ResetMode::Mixed)
        .unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), tip);
    assert!(f.git(&["status", "--porcelain"]).unwrap().is_empty());
}

#[test]
fn undoing_a_soft_reset_puts_the_branch_back() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);
    let tip = head_oid(&state, repo);

    state
        .reset_to(repo, "HEAD~2", git_engine::ResetMode::Soft)
        .unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), tip);
    assert!(f.git(&["status", "--porcelain"]).unwrap().is_empty());
}

// The rebase returned early on its conflict, before anything was recorded: once the user
// resolved it and continued, there was nothing to undo.
#[test]
fn an_interactive_rebase_finished_after_its_conflict_can_be_undone() {
    let f = test_fixtures::linear(1).unwrap();
    let base = f.commit_file(2, "c.txt", "a\n").unwrap();
    let middle = f.commit_file(3, "c.txt", "b\n").unwrap();
    let tip = f.commit_file(4, "c.txt", "c\n").unwrap();
    let (state, repo) = open(&f);
    let plan = [
        git_engine::TodoEntry {
            oid: middle,
            action: git_engine::TodoAction::Drop,
            message: None,
        },
        git_engine::TodoEntry {
            oid: tip.clone(),
            action: git_engine::TodoAction::Pick,
            message: None,
        },
    ];
    assert!(state.interactive_rebase(repo, &base, &plan, false).is_err());
    f.write_file("c.txt", "c\n").unwrap();
    f.git(&["add", "c.txt"]).unwrap();
    state.continue_operation(repo).unwrap();
    assert_ne!(head_oid(&state, repo), tip);

    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), tip);
}

// A commit made while the rebase waits (an `edit` stop) is not its end: the branch has not
// moved yet, so the entry kept the old tip as "where it ended" and Undo refused afterwards.
#[test]
fn a_rebase_finished_after_a_commit_made_while_it_waited_can_be_undone() {
    let f = test_fixtures::linear(1).unwrap();
    let base = f.commit_file(2, "a.txt", "a\n").unwrap();
    let middle = f.commit_file(3, "b.txt", "b\n").unwrap();
    let tip = f.commit_file(4, "c.txt", "c\n").unwrap();
    let (state, repo) = open(&f);
    let plan = [
        git_engine::TodoEntry {
            oid: middle,
            action: git_engine::TodoAction::Edit,
            message: None,
        },
        git_engine::TodoEntry {
            oid: tip.clone(),
            action: git_engine::TodoAction::Pick,
            message: None,
        },
    ];
    let _ = state.interactive_rebase(repo, &base, &plan, false);
    f.write_file("extra.txt", "x\n").unwrap();
    f.git(&["add", "extra.txt"]).unwrap();
    state
        .commit(
            repo,
            &git_engine::CommitRequest {
                message: "extra".to_owned(),
                amend: false,
                no_verify: false,
                strip_comments: false,
                signoff: false,
                only: Vec::new(),
            },
        )
        .unwrap();
    state.continue_operation(repo).unwrap();
    assert_ne!(head_oid(&state, repo), tip);

    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), tip);
}

// The branch is not checked out, so it moves with `branch --force`, not `reset --keep`.
#[test]
fn restoring_a_branch_that_is_not_checked_out_can_be_undone() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    let tip = f.git(&["rev-parse", "dev"]).unwrap().trim().to_owned();
    let older = f.git(&["rev-parse", "dev~1"]).unwrap().trim().to_owned();

    state.restore_branch(repo, "dev", &older).unwrap();
    assert_eq!(f.git(&["rev-parse", "dev"]).unwrap().trim(), older);
    state.undo_last(repo).unwrap();

    assert_eq!(f.git(&["rev-parse", "dev"]).unwrap().trim(), tip);
}

#[test]
fn moving_a_branch_onto_another_commit_can_be_undone() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    let tip = f.git(&["rev-parse", "dev"]).unwrap().trim().to_owned();
    let main = f.git(&["rev-parse", "main"]).unwrap().trim().to_owned();

    state.move_branch(repo, "dev", &main).unwrap();
    assert_eq!(f.git(&["rev-parse", "dev"]).unwrap().trim(), main);
    state.undo_last(repo).unwrap();

    assert_eq!(f.git(&["rev-parse", "dev"]).unwrap().trim(), tip);
}

#[test]
fn undoing_the_restore_of_a_branch_is_refused_once_it_moved_on() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    let older = f.git(&["rev-parse", "dev~1"]).unwrap().trim().to_owned();
    state.restore_branch(repo, "dev", &older).unwrap();
    f.git(&["branch", "--force", "dev", "main"]).unwrap();

    assert!(state.undo_last(repo).is_err());

    assert_eq!(
        f.git(&["rev-parse", "dev"]).unwrap().trim(),
        f.git(&["rev-parse", "main"]).unwrap().trim()
    );
}

#[test]
fn an_author_edit_can_be_undone() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);
    let tip = head_oid(&state, repo);

    state
        .edit_author(repo, "HEAD~1", "Someone Else", "else@example.com")
        .unwrap();
    assert_ne!(head_oid(&state, repo), tip);
    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), tip);
}

fn staged(f: &test_fixtures::Fixture, name: &str) -> String {
    f.git(&["show", &format!(":{name}")]).unwrap()
}

// A stash with paths takes their staged side with it: Discard in Unstaged threw away the
// staged edit too, which the confirmation promises to keep.
#[test]
fn discarding_keeps_the_staged_part_of_a_file_and_undo_brings_back_the_rest() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("file0.txt", "content 0\nstaged\n").unwrap();
    f.write_file("fresh.txt", "new\n").unwrap();
    f.git(&["add", "--", "file0.txt", "fresh.txt"]).unwrap();
    f.write_file("file0.txt", "content 0\nstaged\nunstaged\n")
        .unwrap();
    f.write_file("fresh.txt", "new\nmore\n").unwrap();
    let (state, repo) = open(&f);
    let paths = ["file0.txt".to_owned(), "fresh.txt".to_owned()];

    state.discard_paths(repo, &paths).unwrap();

    assert_eq!(text(&f, "file0.txt"), "content 0\nstaged\n");
    assert_eq!(staged(&f, "file0.txt"), "content 0\nstaged\n");
    assert_eq!(text(&f, "fresh.txt"), "new\n");
    assert_eq!(staged(&f, "fresh.txt"), "new\n");

    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "file0.txt"), "content 0\nstaged\nunstaged\n");
    assert_eq!(staged(&f, "file0.txt"), "content 0\nstaged\n");
    assert_eq!(text(&f, "fresh.txt"), "new\nmore\n");
    assert_eq!(staged(&f, "fresh.txt"), "new\n");
}

// A staged deletion is in neither the index nor the folder, and a stash of paths cannot
// take it (R-486): the edit beside it goes, the deletion stays staged.
#[test]
fn discarding_an_edit_beside_a_staged_deletion_keeps_the_deletion() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["rm", "-q", "file0.txt"]).unwrap();
    f.write_file("file1.txt", "wip\n").unwrap();
    let (state, repo) = open(&f);
    let paths = ["file0.txt".to_owned(), "file1.txt".to_owned()];

    state.discard_paths(repo, &paths).unwrap();

    assert_eq!(text(&f, "file1.txt"), "content 1\n");
    assert!(!f.path().join("file0.txt").exists());
    assert_eq!(f.git(&["ls-files", "--", "file0.txt"]).unwrap().trim(), "");

    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "file1.txt"), "wip\n");
}

/// Stopped on the conflict in `c.txt`, with `d.txt` merged cleanly and staged beside it.
fn stopped_beside_a_clean_merge() -> (test_fixtures::Fixture, AppState, RepoId) {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["switch", "-q", "-c", "side"]).unwrap();
    f.commit_file(2, "c.txt", "side\n").unwrap();
    f.commit_file(3, "d.txt", "from side\n").unwrap();
    f.git(&["switch", "-q", "main"]).unwrap();
    f.commit_file(4, "c.txt", "main\n").unwrap();
    let (state, repo) = open(&f);
    assert!(merge_side(&state, repo).is_err());
    (f, state, repo)
}

// `git stash push` refuses while any index entry is unmerged ("needs merge"), so the
// backup failed and the main way out of a failed merge did nothing.
#[test]
fn a_hard_reset_goes_ahead_while_a_merge_is_stopped_on_its_conflict() {
    let (f, state, repo) = stopped_beside_a_clean_merge();
    let head = head_oid(&state, repo);

    state
        .reset_to(repo, &head, git_engine::ResetMode::Hard)
        .unwrap();

    assert_eq!(text(&f, "c.txt"), "main\n");
    assert!(!f.path().join("d.txt").exists());
    assert!(state.working_state(repo).unwrap().conflicted.is_empty());
}

#[test]
fn discarding_beside_a_conflict_keeps_the_conflict() {
    let (f, state, repo) = stopped_beside_a_clean_merge();
    f.write_file("file0.txt", "work in progress\n").unwrap();

    state
        .discard_paths(repo, &["file0.txt".to_owned()])
        .unwrap();

    assert_eq!(text(&f, "file0.txt"), "content 0\n");
    assert!(text(&f, "c.txt").contains("<<<<<<<"));
    assert_eq!(state.working_state(repo).unwrap().conflicted, ["c.txt"]);
}

#[test]
fn a_rollback_beside_a_conflict_goes_ahead() {
    let (f, state, repo) = stopped_beside_a_clean_merge();
    f.write_file("file0.txt", "work in progress\n").unwrap();

    state
        .rollback_to(repo, "HEAD", &["file0.txt".to_owned()])
        .unwrap();

    assert_eq!(text(&f, "file0.txt"), "content 0\n");
    assert_eq!(state.working_state(repo).unwrap().conflicted, ["c.txt"]);
}

// Take Ours wrote the stage over the file and staged it with no journal entry: hand edits
// made in an editor during the conflict were gone, with nothing to undo (INV-12).
#[test]
fn taking_one_side_of_a_conflict_can_be_undone_hand_edits_and_all() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    assert!(merge_side(&state, repo).is_err());
    f.write_file("c.txt", "half resolved by hand\n").unwrap();

    state
        .resolve_conflict(repo, "c.txt", git_engine::ConflictSide::Ours, None)
        .unwrap();
    assert_eq!(text(&f, "c.txt"), "main\n");
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "c.txt"), "half resolved by hand\n");
    assert_eq!(state.working_state(repo).unwrap().conflicted, ["c.txt"]);
}

#[test]
fn saving_a_merge_over_hand_edits_can_be_undone() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    assert!(merge_side(&state, repo).is_err());
    f.write_file("c.txt", "half resolved by hand\n").unwrap();

    state
        .resolve_conflict_text(repo, "c.txt", "merged\n", None)
        .unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "c.txt"), "half resolved by hand\n");
}

// The checkout after staging failed (a smudge filter that refuses): the conflict was
// resolved in the index already, and Save answered with an error and no way back.
#[test]
fn a_save_that_fails_after_staging_can_still_be_undone() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    assert!(merge_side(&state, repo).is_err());
    f.write_file("c.txt", "half resolved by hand\n").unwrap();
    f.git(&["config", "filter.fail.clean", "cat"]).unwrap();
    f.git(&["config", "filter.fail.smudge", "false"]).unwrap();
    f.git(&["config", "filter.fail.required", "true"]).unwrap();
    f.write_file(".gitattributes", "c.txt filter=fail\n")
        .unwrap();

    let saved = state.resolve_conflict_text(repo, "c.txt", "merged\n", None);

    assert!(saved.is_err());
    assert!(state.working_state(repo).unwrap().conflicted.is_empty());
    f.write_file(".gitattributes", "").unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(state.working_state(repo).unwrap().conflicted, ["c.txt"]);
    assert_eq!(text(&f, "c.txt"), "half resolved by hand\n");
}

/// Stands in for the Recycle Bin: the shell's own move is tested in `src-tauri`.
fn thrown_away(paths: &[std::path::PathBuf]) -> std::io::Result<()> {
    paths.iter().try_for_each(|path| {
        if path.is_dir() {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        }
    })
}

// Delete moved a changed tracked file to the bin with nothing in the journal: its edits
// were only in the bin, and Undo knew nothing of them (F-071).
#[test]
fn deleting_a_changed_file_can_be_undone() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("file0.txt", "work in progress\n").unwrap();
    f.write_file("scratch.txt", "not added yet\n").unwrap();
    let (state, repo) = open(&f);
    let paths = ["file0.txt".to_owned(), "scratch.txt".to_owned()];

    state.move_to_trash(repo, &paths, thrown_away).unwrap();
    assert!(!f.path().join("file0.txt").exists());
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "file0.txt"), "work in progress\n");
    assert_eq!(text(&f, "scratch.txt"), "not added yet\n");
}

#[test]
fn undoing_a_delete_never_writes_over_a_file_made_since() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("scratch.txt", "first\n").unwrap();
    let (state, repo) = open(&f);
    state
        .move_to_trash(repo, &["scratch.txt".to_owned()], thrown_away)
        .unwrap();
    f.write_file("scratch.txt", "made again\n").unwrap();

    assert!(state.undo_last(repo).is_err());
    assert_eq!(text(&f, "scratch.txt"), "made again\n");
}

// `git branch -d` drops the branch's section from the config, and Undo recreated only the
// name and the commit: ahead/behind and Pull were gone from it.
#[test]
fn undoing_a_branch_delete_brings_its_upstream_back() {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["branch", "--track", "topic", "origin/main"])
        .unwrap();
    let (state, repo) = open(&f);

    state.delete_branch(repo, "topic", true).unwrap();
    state.undo_last(repo).unwrap();

    let upstream = f.git(&["config", "--get", "branch.topic.merge"]).ok();
    assert_eq!(upstream.as_deref().map(str::trim), Some("refs/heads/main"));
}

fn backups(f: &test_fixtures::Fixture) -> Vec<String> {
    f.git(&["for-each-ref", "--format=%(refname)", "refs/cogit/backup/"])
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

// After a drop or a delete the oid lived only in the journal: `gc` took the objects and
// Undo failed.
#[test]
fn a_dropped_stash_survives_gc_until_undo() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let (state, repo) = open(&f);
    let before = state.stashes(repo).unwrap();
    let oid = before[0].oid.clone();

    state.stash_drop(repo, &oid).unwrap();
    assert_eq!(backups(&f), [format!("refs/cogit/backup/{oid}")]);
    f.git(&["gc", "--prune=now"]).unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(state.stashes(repo).unwrap(), before);
    assert!(backups(&f).is_empty());
}

#[test]
fn a_deleted_annotated_tag_survives_gc_until_undo() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["tag", "--annotate", "v1", "--message", "first release"])
        .unwrap();
    let (state, repo) = open(&f);

    state.delete_tag(repo, "v1").unwrap();
    assert_eq!(backups(&f).len(), 1);
    f.git(&["gc", "--prune=now"]).unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(
        f.git(&["cat-file", "-t", "refs/tags/v1"]).unwrap().trim(),
        "tag"
    );
    assert!(backups(&f).is_empty());
}

#[test]
fn a_deleted_branch_survives_gc_until_undo() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    let tip = f.oid("dev").unwrap();

    state.delete_branch(repo, "dev", true).unwrap();
    assert_eq!(backups(&f), [format!("refs/cogit/backup/{tip}")]);
    f.git(&["reflog", "expire", "--expire-unreachable=now", "--all"])
        .unwrap();
    f.git(&["gc", "--prune=now"]).unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(f.oid("dev").unwrap(), tip);
    assert!(backups(&f).is_empty());
}

#[test]
fn a_branch_refused_as_unmerged_leaves_no_backup() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);

    let outcome = state.delete_branch(repo, "dev", false).unwrap();

    assert_eq!(outcome, git_engine::BranchDeletion::NotFullyMerged);
    assert!(backups(&f).is_empty());
}

#[test]
fn a_backup_two_entries_share_stays_until_both_are_undone() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    f.git(&["branch", "first"]).unwrap();
    f.git(&["branch", "second"]).unwrap();
    state.delete_branch(repo, "first", false).unwrap();
    state.delete_branch(repo, "second", false).unwrap();

    state.undo_last(repo).unwrap();
    assert_eq!(backups(&f).len(), 1, "the other entry still needs it");
    state.undo_last(repo).unwrap();

    assert!(backups(&f).is_empty());
}

// The copies Undo puts back were ordinary stashes: they pushed the user's own down the
// list, `git stash pop` in a terminal took one of them, and after an Undo the same change
// stayed listed to be applied a second time (BE-039).
#[test]
fn the_copies_undo_keeps_stay_out_of_the_stash_list() {
    let f = test_fixtures::with_stashes(1).unwrap();
    let (state, repo) = open(&f);
    let theirs = state.stashes(repo).unwrap();
    std::fs::write(f.path().join("file0.txt"), "work in progress\n").unwrap();

    state
        .discard_paths(repo, &["file0.txt".to_owned()])
        .unwrap();

    assert_eq!(
        state.stashes(repo).unwrap(),
        theirs,
        "the user's list is theirs"
    );
    assert_eq!(backups(&f).len(), 1, "the copy is kept all the same");

    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "file0.txt"), "work in progress\n");
    assert_eq!(state.stashes(repo).unwrap(), theirs);
    assert!(backups(&f).is_empty(), "put back, so no longer kept");
}

#[test]
fn a_hard_reset_keeps_its_copy_out_of_the_stash_list() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);
    std::fs::write(f.path().join("file0.txt"), "work in progress\n").unwrap();
    let target = f.oid("HEAD~1").unwrap();

    state
        .reset_to(repo, &target, git_engine::ResetMode::Hard)
        .unwrap();
    assert!(state.stashes(repo).unwrap().is_empty());
    assert_eq!(backups(&f).len(), 1);

    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "file0.txt"), "work in progress\n");
    assert!(state.stashes(repo).unwrap().is_empty());
}

// Undoing a rollback listed one more stash — the version it took away — on top of the one
// the rollback had made.
#[test]
fn undoing_a_rollback_adds_nothing_to_the_stash_list() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "a.txt", "v1\n").unwrap();
    f.commit_file(3, "a.txt", "v2\n").unwrap();
    let (state, repo) = open(&f);
    f.write_file("a.txt", "work in progress\n").unwrap();

    state
        .rollback_to(repo, "HEAD~1", &["a.txt".to_owned()])
        .unwrap();
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "a.txt"), "work in progress\n");
    assert!(state.stashes(repo).unwrap().is_empty());
}

#[test]
fn a_copy_kept_for_undo_writes_no_reflog_of_its_own() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    std::fs::write(f.path().join("file0.txt"), "work in progress\n").unwrap();

    state
        .discard_paths(repo, &["file0.txt".to_owned()])
        .unwrap();

    assert_eq!(backups(&f).len(), 1);
    assert!(!f.git_dir().join("logs/refs/cogit").exists());
}

fn merge_dev(state: &AppState, repo: RepoId) {
    state
        .merge(
            repo,
            false,
            &git_engine::MergeOptions {
                source: "dev".to_owned(),
                no_fast_forward: true,
                squash: false,
                message: None,
            },
        )
        .unwrap();
}

// Commits are not journaled, so the newest entry was still the merge: Undo reset the branch
// to before it and took the later commits off with it.
#[test]
fn undoing_a_merge_is_refused_once_commits_were_made_on_the_branch() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    merge_dev(&state, repo);
    f.commit_file(50, "later.txt", "later\n").unwrap();
    let tip = head_oid(&state, repo);

    let err = state.undo_last(repo).unwrap_err();

    assert!(
        matches!(&err, git_engine::GitError::InvalidState(why) if why.contains("1 commit")),
        "{err:?}"
    );
    assert_eq!(head_oid(&state, repo), tip);
}

#[test]
fn undoing_a_reset_is_refused_once_commits_were_made_after_it() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);
    state
        .reset_to(repo, "HEAD~1", git_engine::ResetMode::Mixed)
        .unwrap();
    f.commit_file(50, "later.txt", "later\n").unwrap();
    let tip = head_oid(&state, repo);

    assert!(state.undo_last(repo).is_err());
    assert_eq!(head_oid(&state, repo), tip);
}

#[test]
fn undoing_a_move_is_itself_undoable() {
    let f = test_fixtures::branched().unwrap();
    let (state, repo) = open(&f);
    let before = head_oid(&state, repo);
    merge_dev(&state, repo);
    let merged = head_oid(&state, repo);

    state.undo_last(repo).unwrap();
    assert_eq!(head_oid(&state, repo), before);
    state.undo_last(repo).unwrap();

    assert_eq!(head_oid(&state, repo), merged);
}

#[test]
fn a_merge_finished_by_cogit_is_checked_like_any_other() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    assert!(
        state
            .merge(
                repo,
                false,
                &git_engine::MergeOptions {
                    source: "side".to_owned(),
                    no_fast_forward: false,
                    squash: false,
                    message: None,
                },
            )
            .is_err()
    );
    f.write_file("c.txt", "resolved\n").unwrap();
    f.git(&["add", "c.txt"]).unwrap();
    state
        .commit(
            repo,
            &git_engine::CommitRequest {
                message: "merge".to_owned(),
                amend: false,
                no_verify: false,
                strip_comments: false,
                signoff: false,
                only: Vec::new(),
            },
        )
        .unwrap();
    f.commit_file(60, "later.txt", "later\n").unwrap();

    assert!(state.undo_last(repo).is_err());
}

fn drop_then_hold(f: &test_fixtures::Fixture, ignored: bool) -> String {
    f.commit_file(2, "s.json", "tracked\n").unwrap();
    let first = f.oid("HEAD").unwrap();
    f.git(&["rm", "-q", "s.json"]).unwrap();
    if ignored {
        f.write_file(".gitignore", "s.json\n").unwrap();
        f.git(&["add", ".gitignore"]).unwrap();
    }
    f.commit_staged(3, "drop s.json").unwrap();
    f.write_file("s.json", "PRECIOUS\n").unwrap();
    first
}

#[test]
fn a_hard_reset_keeps_an_untracked_file_it_would_overwrite_for_undo() {
    for ignored in [false, true] {
        let f = test_fixtures::linear(1).unwrap();
        let first = drop_then_hold(&f, ignored);
        let tip = f.oid("HEAD").unwrap();
        let (state, repo) = open(&f);

        state
            .reset_to(repo, &first, git_engine::ResetMode::Hard)
            .unwrap();
        assert_eq!(text(&f, "s.json"), "tracked\n");
        state.undo_last(repo).unwrap();

        assert_eq!(text(&f, "s.json"), "PRECIOUS\n", "ignored: {ignored}");
        assert_eq!(f.oid("HEAD").unwrap(), tip);
    }
}

#[test]
fn a_hard_reset_with_no_collision_records_nothing_to_keep() {
    let f = test_fixtures::linear(3).unwrap();
    f.write_file("other.txt", "untouched\n").unwrap();
    let (state, repo) = open(&f);

    state
        .reset_to(repo, &f.oid("HEAD~1").unwrap(), git_engine::ResetMode::Hard)
        .unwrap();

    assert_eq!(text(&f, "other.txt"), "untouched\n");
    assert_eq!(backups(&f).len(), 0);
}

#[test]
fn a_rollback_refuses_to_overwrite_an_untracked_file() {
    let f = test_fixtures::linear(1).unwrap();
    let first = drop_then_hold(&f, false);
    let (state, repo) = open(&f);

    for paths in [vec![], vec!["s.json".to_owned()]] {
        let err = state.rollback_to(repo, &first, &paths).unwrap_err();
        assert!(err.to_string().contains("s.json"), "{err}");
        assert_eq!(text(&f, "s.json"), "PRECIOUS\n");
    }
}

// The quiet window lived in the watcher: switching to another repository and back during a
// long mutation started a new watcher that knew nothing of it, and the panels reloaded on
// every write of the git process still running.
#[test]
fn a_mutation_stays_quiet_across_a_switch_and_back() {
    let f = test_fixtures::linear(1).unwrap();
    let other = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    let elsewhere = state.open_repository(other.path()).unwrap().repo;
    std::fs::write(f.path().join("file0.txt"), "edited by us\n").unwrap();
    state.stage_paths(repo, &["file0.txt".to_owned()]).unwrap();
    slow_pre_commit(&f, 2);

    std::thread::scope(|scope| {
        let committing = scope.spawn(|| {
            state.commit(
                repo,
                &git_engine::CommitRequest {
                    message: "slow hook".to_owned(),
                    amend: false,
                    no_verify: false,
                    strip_comments: false,
                    signoff: false,
                    only: Vec::new(),
                },
            )
        });
        std::thread::sleep(std::time::Duration::from_millis(500));
        state.show_repository(Some(elsewhere));
        state.show_repository(Some(repo));

        assert!(
            state.watcher_is_quiet(repo),
            "the watcher started again must know the commit is still running"
        );
        committing.join().unwrap().unwrap();
    });
}

/// Executable: git on Linux skips a hook without the bit, and the commit ran at full speed.
fn slow_pre_commit(f: &test_fixtures::Fixture, seconds: u32) {
    let hook = f.path().join(".git/hooks/pre-commit");
    std::fs::write(&hook, format!("#!/bin/sh\nsleep {seconds}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn a_hard_reset_keeps_a_conflict_fixed_by_hand_for_undo() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    let head = head_oid(&state, repo);
    let _ = state.merge(
        repo,
        false,
        &git_engine::MergeOptions {
            source: "side".to_owned(),
            no_fast_forward: false,
            squash: false,
            message: None,
        },
    );
    f.write_file("c.txt", "fixed by hand\n").unwrap();

    state
        .reset_to(repo, &head, git_engine::ResetMode::Hard)
        .unwrap();
    assert_eq!(text(&f, "c.txt"), "main\n");
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "c.txt"), "fixed by hand\n");
}

#[test]
fn a_discard_before_the_first_commit_can_be_undone() {
    let f = test_fixtures::empty().unwrap();
    f.write_file("added.txt", "staged\n").unwrap();
    f.git(&["add", "--", "added.txt"]).unwrap();
    f.write_file("added.txt", "staged and edited\n").unwrap();
    f.write_file("loose.txt", "untracked\n").unwrap();
    let (state, repo) = open(&f);
    let paths = ["added.txt".to_owned(), "loose.txt".to_owned()];

    state.discard_paths(repo, &paths).unwrap();
    assert_eq!(text(&f, "added.txt"), "staged\n");
    assert!(!f.path().join("loose.txt").exists());
    state.undo_last(repo).unwrap();

    assert_eq!(text(&f, "added.txt"), "staged and edited\n");
    assert_eq!(text(&f, "loose.txt"), "untracked\n");
}

#[test]
fn an_unstaged_rename_before_the_first_commit_can_be_discarded_and_undone() {
    let f = test_fixtures::empty().unwrap();
    f.write_file("source.txt", "staged\n").unwrap();
    f.git(&["add", "--", "source.txt"]).unwrap();
    let source = f.path().join("source.txt");
    let target = f.path().join("target.txt");
    std::fs::rename(&source, &target).unwrap();
    let (state, repo) = open(&f);

    state
        .discard_paths(repo, &["target.txt".to_owned()])
        .unwrap();
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "staged\n");
    assert!(!target.exists());

    state.undo_last(repo).unwrap();
    assert!(!source.exists());
    assert_eq!(std::fs::read_to_string(target).unwrap(), "staged\n");
}

#[test]
fn discarding_a_moved_submodule_checks_out_the_commit_the_parent_records() {
    let f = test_fixtures::with_submodule().unwrap();
    let (state, repo) = open(&f);
    let module = f.path().join("vendor/lib");
    let head = |dir: &std::path::Path| {
        let out = test_fixtures::git_command_in(dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let recorded = head(&module);
    let moved = test_fixtures::git_command_in(&module)
        .args(["checkout", "--quiet", "HEAD~1"])
        .status()
        .unwrap();
    assert!(moved.success());

    state
        .discard_paths(repo, &["vendor/lib".to_owned()])
        .unwrap();

    assert_eq!(head(&module), recorded);
}

/// `top.txt`, `a/x.txt`, `b/y.txt`.
fn two_folders() -> test_fixtures::Fixture {
    let f = test_fixtures::empty().unwrap();
    for name in ["top.txt", "a/x.txt", "b/y.txt"] {
        f.write_file(name, "x\n").unwrap();
    }
    f.git(&["add", "--all"]).unwrap();
    f.commit_staged(1, "folders").unwrap();
    f
}

fn cone(set: &[&str]) -> git_engine::SparseChange {
    git_engine::SparseChange::Set {
        cone: true,
        set: set.iter().map(|each| (*each).to_owned()).collect(),
    }
}

#[test]
fn undoing_a_sparse_change_sets_the_previous_set_back() {
    let f = two_folders();
    let (state, repo) = open(&f);
    let stop = NetworkStop::default();
    state.sparse_apply(repo, &cone(&["a"]), &stop).unwrap();
    state.sparse_apply(repo, &cone(&["b"]), &stop).unwrap();
    assert!(!f.path().join("a/x.txt").exists());

    state.undo_last(repo).unwrap();

    assert_eq!(state.sparse_state(repo).unwrap().set, vec!["a".to_owned()]);
    assert!(f.path().join("a/x.txt").exists());
    assert!(!f.path().join("b/y.txt").exists());

    state.undo_last(repo).unwrap();

    assert!(!state.sparse_state(repo).unwrap().enabled);
    assert!(f.path().join("b/y.txt").exists());
}

#[test]
fn undoing_a_sparse_change_refuses_while_a_leaving_file_has_local_changes() {
    let f = two_folders();
    let (state, repo) = open(&f);
    let stop = NetworkStop::default();
    state.sparse_apply(repo, &cone(&["a"]), &stop).unwrap();
    state.sparse_apply(repo, &cone(&["a", "b"]), &stop).unwrap();
    std::fs::write(f.path().join("b/y.txt"), "edited\n").unwrap();

    let err = state.undo_last(repo).unwrap_err();

    assert!(err.to_string().contains("b/y.txt"), "{err}");
    assert_eq!(
        state.sparse_state(repo).unwrap().set,
        vec!["a".to_owned(), "b".to_owned()]
    );
    assert_eq!(
        std::fs::read_to_string(f.path().join("b/y.txt")).unwrap(),
        "edited\n"
    );
}

#[test]
fn review_pick_keeps_undo_when_index_restore_fails() {
    let f = test_fixtures::linear(1).unwrap();
    let before = f.oid("HEAD").unwrap();
    f.git(&["switch", "-c", "pick-this"]).unwrap();
    f.commit_file(1, "file0.txt", "incoming\n").unwrap();
    f.git(&["switch", "-"]).unwrap();
    f.write_file("file0.txt", "staged work\n").unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    let (state, repo) = open(&f);
    let error = state
        .cherry_pick(repo, true, &["pick-this".into()])
        .unwrap_err();
    assert!(error.to_string().contains("stash"), "{error:?}");
    assert_ne!(before, f.oid("HEAD").unwrap());
    assert_eq!(
        f.git(&["show", "stash@{0}:file0.txt"]).unwrap().trim(),
        "staged work"
    );
    assert!(state.safety_log().iter().any(|entry| entry.undoable));
    state.undo_last(repo).unwrap();
    assert_eq!(before, f.oid("HEAD").unwrap());
}

#[test]
fn hard_reset_keeps_file_blocking_directory() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "assets/icon", "tracked").unwrap();
    f.git(&["rm", "assets/icon"]).unwrap();
    f.commit_staged(3, "remove").unwrap();
    f.write_file("assets", "local").unwrap();
    let (state, repo) = open(&f);
    state
        .reset_to(repo, "HEAD~1", git_engine::ResetMode::Hard)
        .unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(text(&f, "assets"), "local");
}

#[test]
fn aborted_merge_never_removes_later_commit() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    assert!(merge_side(&state, repo).is_err());
    let id = state.safety_log()[0].id;
    state.abort_operation(repo).unwrap();
    let later = f.commit_file(5, "new", "later").unwrap();
    assert!(state.undo_entry(repo, id).is_err());
    assert_eq!(head_oid(&state, repo), later);
}

fn stopped_rebase(state: &AppState, repo: RepoId) {
    assert!(
        state
            .rebase(
                repo,
                &git_engine::RebaseOptions {
                    onto: "side".to_owned(),
                    autostash: false,
                    upstream: None
                }
            )
            .is_err()
    );
}

#[test]
fn final_skip_seals_the_rebase_tip() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    stopped_rebase(&state, repo);
    state.skip_operation(repo).unwrap();
    let later = f.commit_file(5, "new", "later").unwrap();
    assert!(state.undo_last(repo).is_err());
    assert_eq!(head_oid(&state, repo), later);
}

#[test]
fn unrelated_branch_during_rebase_stays_moved() {
    let f = about_to_conflict();
    f.git(&["branch", "release", "HEAD~1"]).unwrap();
    let (state, repo) = open(&f);
    stopped_rebase(&state, repo);
    f.git(&["branch", "-f", "release", "side"]).unwrap();
    f.write_file("c.txt", "resolved").unwrap();
    f.git(&["add", "c.txt"]).unwrap();
    state.continue_operation(repo).unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(f.oid("release").unwrap(), f.oid("side").unwrap());
}

#[test]
fn undo_resolution_protects_later_work_and_index() {
    for stage in [false, true] {
        let f = about_to_conflict();
        let (state, repo) = open(&f);
        assert!(merge_side(&state, repo).is_err());
        state
            .resolve_conflict_text(repo, "c.txt", "resolved\n", None)
            .unwrap();
        f.write_file("c.txt", "later\n").unwrap();
        if stage {
            f.git(&["add", "c.txt"]).unwrap();
            f.write_file("c.txt", "resolved\n").unwrap();
        }
        assert!(state.undo_last(repo).is_err());
        assert!(state.working_state(repo).unwrap().conflicted.is_empty());
    }
}

#[test]
fn reset_preflight_keeps_edits_on_directory_collision() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "build", "file").unwrap();
    f.git(&["rm", "build"]).unwrap();
    f.commit_staged(3, "remove").unwrap();
    f.write_file("build/data", "local").unwrap();
    f.write_file("file0.txt", "my work").unwrap();
    let (state, repo) = open(&f);
    assert!(
        state
            .reset_to(repo, "HEAD~1", git_engine::ResetMode::Hard)
            .is_err()
    );
    assert_eq!(text(&f, "file0.txt"), "my work");
    assert_eq!(text(&f, "build/data"), "local");
}

#[test]
fn reset_protects_delete_modify_resolution() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "c.txt", "original").unwrap();
    f.git(&["switch", "-c", "side"]).unwrap();
    f.commit_file(3, "c.txt", "modified").unwrap();
    f.git(&["switch", "main"]).unwrap();
    f.git(&["rm", "c.txt"]).unwrap();
    f.commit_staged(4, "delete").unwrap();
    let (state, repo) = open(&f);
    assert!(merge_side(&state, repo).is_err());
    f.write_file("c.txt", "resolution").unwrap();
    if state
        .reset_to(repo, "HEAD", git_engine::ResetMode::Hard)
        .is_ok()
    {
        state.undo_last(repo).unwrap();
    }
    assert_eq!(text(&f, "c.txt"), "resolution");
}

#[test]
fn merge_reset_restores_staged_work() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    f.write_file("file0.txt", "staged").unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    state
        .reset_to(repo, "HEAD", git_engine::ResetMode::Merge)
        .unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(text(&f, "file0.txt"), "staged");
    assert_eq!(
        state
            .index_editor_sides(repo, "file0.txt")
            .unwrap()
            .index
            .as_deref(),
        Some("staged")
    );
}

#[test]
fn split_off_protects_ignored_parent_file() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "local.ini", "tracked").unwrap();
    f.git(&["rm", "local.ini"]).unwrap();
    f.write_file(".gitignore", "local.ini\n").unwrap();
    f.git(&["add", ".gitignore"]).unwrap();
    let tip = f.commit_file(3, "a", "change").unwrap();
    f.write_file("local.ini", "local").unwrap();
    let (state, repo) = open(&f);
    let result = state.split_off(repo, &tip, &["a".to_owned()], "first", true);
    assert_eq!(text(&f, "local.ini"), "local");
    assert!(result.is_err());
    assert_eq!(head_oid(&state, repo), tip);
}

#[test]
fn mixed_and_keep_protect_index_only_work() {
    for mode in [git_engine::ResetMode::Mixed, git_engine::ResetMode::Keep] {
        let f = test_fixtures::linear(2).unwrap();
        let (state, repo) = open(&f);
        state
            .write_index_editor(repo, "file0.txt", Some("index only"), None)
            .unwrap();
        state.reset_to(repo, "HEAD", mode).unwrap();
        state.undo_last(repo).unwrap();
        assert_eq!(
            state
                .index_editor_sides(repo, "file0.txt")
                .unwrap()
                .index
                .as_deref(),
            Some("index only")
        );
        assert_eq!(text(&f, "file0.txt"), "content 0\n");
    }
}

#[test]
fn undo_reset_refuses_a_new_index() {
    for mode in [
        git_engine::ResetMode::Mixed,
        git_engine::ResetMode::Keep,
        git_engine::ResetMode::Hard,
        git_engine::ResetMode::Merge,
    ] {
        let f = test_fixtures::linear(2).unwrap();
        let (state, repo) = open(&f);
        state.reset_to(repo, "HEAD~1", mode).unwrap();
        state
            .write_index_editor(repo, "file0.txt", Some("later"), None)
            .unwrap();
        assert!(state.undo_last(repo).is_err());
        assert_eq!(
            state
                .index_editor_sides(repo, "file0.txt")
                .unwrap()
                .index
                .as_deref(),
            Some("later")
        );
    }
}

#[test]
fn stale_solver_does_not_claim_another_resolution() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    assert!(merge_side(&state, repo).is_err());
    let stages = state.conflict_text(repo, "c.txt").unwrap().stages;
    f.write_file("c.txt", "external").unwrap();
    f.git(&["add", "c.txt"]).unwrap();
    let count = state.safety_log().len();
    assert!(
        state
            .resolve_conflict_text(repo, "c.txt", "stale", Some(&stages))
            .is_err()
    );
    assert_eq!(state.safety_log().len(), count);
}

#[test]
fn mixed_discard_preflights_before_submodule_reset() {
    let f = test_fixtures::with_submodule().unwrap();
    let (state, repo) = open(&f);
    let module = f.path().join("vendor/lib");
    let head = |dir: &std::path::Path| {
        let out = test_fixtures::git_command_in(dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let recorded = head(&module);
    let moved = test_fixtures::git_command_in(&module)
        .args(["checkout", "--quiet", "HEAD~1"])
        .status()
        .unwrap();
    assert!(moved.success());
    let before = head(&module);
    assert_ne!(before, recorded);
    let mut paths = vec!["vendor/lib".to_owned()];
    paths.extend((0..400).map(|i| format!("{}-{i}", "a".repeat(75))));
    assert!(state.discard_paths(repo, &paths).is_err());
    assert_eq!(head(&module), before);
}

#[test]
fn undo_solver_save_only_restores_worktree() {
    let f = about_to_conflict();
    let (state, repo) = open(&f);
    assert!(merge_side(&state, repo).is_err());
    let stages = state.conflict_text(repo, "c.txt").unwrap().stages;
    f.write_file("c.txt", "manual").unwrap();
    state
        .save_conflict_text(repo, "c.txt", "draft", Some(&stages))
        .unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(text(&f, "c.txt"), "manual");
    assert_eq!(state.conflict_text(repo, "c.txt").unwrap().stages, stages);
}

#[test]
fn mixed_reset_restores_index_only_work_after_moving_head() {
    let f = test_fixtures::linear(2).unwrap();
    let (state, repo) = open(&f);
    state
        .write_index_editor(repo, "file0.txt", Some("draft"), None)
        .unwrap();
    state
        .reset_to(repo, "HEAD~1", git_engine::ResetMode::Mixed)
        .unwrap();
    f.write_file("file0.txt", "external").unwrap();
    state.undo_last(repo).unwrap();
    let after = state.index_editor_sides(repo, "file0.txt").unwrap();
    assert_eq!(after.index.as_deref(), Some("draft"));
    assert_eq!(after.worktree.as_deref(), Some("external"));
}

#[test]
fn undo_reset_of_another_branch_checks_the_expected_tip() {
    let f = test_fixtures::linear(3).unwrap();
    let (state, repo) = open(&f);
    let tip = head_oid(&state, repo);
    state
        .reset_to(repo, "HEAD~1", git_engine::ResetMode::Hard)
        .unwrap();
    f.git(&["switch", "-c", "elsewhere"]).unwrap();
    let elsewhere = f.oid("HEAD").unwrap();
    state.clear_command_log();
    state.undo_last(repo).unwrap();
    assert_eq!(f.oid("main").unwrap(), tip);
    assert_eq!(f.oid("HEAD").unwrap(), elsewhere);
    assert!(state.command_log().iter().any(|entry| {
        entry.command.starts_with("git update-ref ")
            && entry
                .command
                .ends_with(&format!("refs/heads/main {tip} {elsewhere}"))
    }));
}

#[test]
fn cr2_same_tip_blocker() {
    for ignored in [false, true] {
        let f = test_fixtures::linear(1).unwrap();
        f.commit_file(2, "assets/icon", "tracked").unwrap();
        if ignored {
            f.commit_file(3, ".gitignore", "/assets\n").unwrap();
        }
        std::fs::remove_file(f.path().join("assets/icon")).unwrap();
        std::fs::remove_dir(f.path().join("assets")).unwrap();
        f.write_file("assets", "local").unwrap();
        let (state, repo) = open(&f);
        state
            .reset_to(repo, "HEAD", git_engine::ResetMode::Hard)
            .unwrap();
        assert_eq!(text(&f, "assets/icon"), "tracked");
        state.undo_last(repo).unwrap();
        assert_eq!(text(&f, "assets"), "local");
    }
}

#[test]
fn cr2_late_reset_failure() {
    for mode in [git_engine::ResetMode::Hard, git_engine::ResetMode::Mixed] {
        let f = test_fixtures::linear(1).unwrap();
        f.commit_file(2, "assets/icon", "tracked").unwrap();
        f.git(&["rm", "assets/icon"]).unwrap();
        let original = f.commit_staged(3, "remove").unwrap();
        f.write_file("assets", "local").unwrap();
        let (state, repo) = open(&f);
        state
            .write_index_editor(repo, "file0.txt", Some("draft"), None)
            .unwrap();
        let lock = f.path().join(".git/refs/heads/main.lock");
        std::fs::write(&lock, "").unwrap();
        let err = state.reset_to(repo, "HEAD~1", mode).unwrap_err();
        std::fs::remove_file(lock).unwrap();
        assert!(matches!(err, git_engine::GitError::Command(_)), "{err:?}");
        assert_eq!(head_oid(&state, repo), original);
        assert!(
            f.git(&["ls-files", "assets/icon"])
                .unwrap()
                .contains("icon")
        );
        state.undo_last(repo).unwrap();
        assert_eq!(text(&f, "assets"), "local");
        assert_eq!(f.git(&["show", ":file0.txt"]).unwrap().trim(), "draft");
    }
}

#[test]
fn cr2_other_worktree_rebase() {
    let f = about_to_conflict();
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path().join("other");
    let path = wt.to_str().unwrap();
    f.git(&["worktree", "add", "-b", "other", path, "HEAD~1"])
        .unwrap();
    std::fs::write(wt.join("other.txt"), "one").unwrap();
    f.git(&["-C", path, "add", "other.txt"]).unwrap();
    f.git(&["-C", path, "commit", "-m", "other"]).unwrap();
    f.git(&["-C", path, "branch", "release"]).unwrap();
    std::fs::write(wt.join("other.txt"), "two").unwrap();
    f.git(&["-C", path, "commit", "-am", "two"]).unwrap();
    let old = f.oid("release").unwrap();
    let (state, repo) = open(&f);
    stopped_rebase(&state, repo);
    f.git(&["-C", path, "rebase", "--update-refs", "side"])
        .unwrap();
    let other = f.oid("release").unwrap();
    assert_ne!(old, other);
    f.write_file("c.txt", "resolved").unwrap();
    f.git(&["add", "c.txt"]).unwrap();
    state.continue_operation(repo).unwrap();
    let info = state.undo_rewrite_info(repo).unwrap().unwrap();
    state.undo_last(repo).unwrap();
    assert_eq!(f.oid("release").unwrap(), other);
    assert!(!info.stacked.contains(&"release".into()));
}

#[test]
fn cr2_other_operation_cannot_seal_main() {
    let f = about_to_conflict();
    f.git(&["branch", "second"]).unwrap();
    let (state, repo) = open(&f);
    stopped_rebase(&state, repo);
    let id = state.safety_log()[0].id;
    f.git(&["rebase", "--abort"]).unwrap();
    let later = f.commit_file(6, "later", "later").unwrap();
    f.git(&["switch", "second"]).unwrap();
    assert!(f.git(&["rebase", "side"]).is_err());
    f.write_file("c.txt", "resolved").unwrap();
    f.git(&["add", "c.txt"]).unwrap();
    state.continue_operation(repo).unwrap();
    assert!(state.undo_entry(repo, id).is_err());
    assert_eq!(f.oid("main").unwrap(), later);
}

#[test]
fn cr2_clean_directory_transition() {
    let f = test_fixtures::linear(1).unwrap();
    let target = f.commit_file(2, "build", "file").unwrap();
    f.git(&["rm", "build"]).unwrap();
    let dir = f.commit_file(3, "build/config", "config").unwrap();
    let (state, repo) = open(&f);
    state
        .reset_to(repo, &target, git_engine::ResetMode::Hard)
        .unwrap();
    assert_eq!(text(&f, "build"), "file");
    state
        .reset_to(repo, &dir, git_engine::ResetMode::Hard)
        .unwrap();
    assert_eq!(text(&f, "build/config"), "config");
}

#[test]
fn cr2_same_tip_undo_ends() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    state
        .write_index_editor(repo, "file0.txt", Some("draft"), None)
        .unwrap();
    state
        .reset_to(repo, "HEAD", git_engine::ResetMode::Mixed)
        .unwrap();
    state.undo_last(repo).unwrap();
    assert!(!state.safety_log().iter().any(|e| e.undoable));
}

#[test]
fn cr2_gitlink_resolution() {
    check_gitlink_resolution(false);
}

#[cfg(not(feature = "loopback"))]
#[test]
fn int_gitlink_take_and_mark() {
    check_gitlink_resolution(true);
}

fn check_gitlink_resolution(fail: bool) {
    let f = test_fixtures::with_submodule().unwrap();
    let path = "vendor/lib";
    let point = |digit: &str| {
        f.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},{}", digit.repeat(40), path),
        ])
        .unwrap();
    };
    f.git(&["switch", "-c", "theirs"]).unwrap();
    point("2");
    f.commit_staged(20, "theirs").unwrap();
    f.git(&["switch", "main"]).unwrap();
    point("3");
    f.commit_staged(21, "ours").unwrap();
    assert!(f.git(&["merge", "--no-edit", "theirs"]).is_err());
    let before = f.git(&["ls-files", "-u"]).unwrap();
    let child = || f.git(&["-C", path, "rev-parse", "HEAD"]).unwrap();
    let tip = child();
    let (state, repo) = open(&f);
    if fail {
        git_engine::children::fail_pipe_for(&["update-index", "--add"], true);
    }
    let result = state.resolve_conflict(repo, path, git_engine::ConflictSide::Theirs, None);
    result.unwrap();
    if fail {
        warned(&state, "update-index --add");
    }
    assert!(
        f.git(&["ls-files", "-s", path])
            .unwrap()
            .contains(&"2".repeat(40))
    );
    state.undo_last(repo).unwrap();
    assert_eq!(f.git(&["ls-files", "-u"]).unwrap(), before);
    if fail {
        git_engine::children::fail_pipe_for(&["update-index", "--add"], true);
    }
    let result = state.mark_conflict_resolved(repo, path);
    result.unwrap();
    if fail {
        warned(&state, "update-index --add");
    }
    state.undo_last(repo).unwrap();
    assert_eq!(f.git(&["ls-files", "-u"]).unwrap(), before);
    assert_eq!(child(), tip);
}

fn warned(state: &AppState, command: &str) -> String {
    let log = state.command_log();
    let mut matching = log
        .iter()
        .filter(|e| e.summary.contains("Incomplete stderr"));
    let entry = matching.next().unwrap();
    assert!(matching.next().is_none());
    assert!(entry.command.contains(command), "{entry:?}");
    assert_eq!(entry.exit_code, Some(0));
    assert_eq!(entry.severity, git_engine::Severity::Warning);
    assert!(entry.stderr.contains("Incomplete stderr"));
    assert!(
        state
            .command_rows()
            .iter()
            .any(|e| e.id == entry.id && e.warned)
    );
    state.clear_command_log();
    entry.command.clone()
}

#[cfg(not(feature = "loopback"))]
mod integration_faults {
    use super::*;
    use git_engine::children::fail_pipe_for;

    #[test]
    fn committed_restack_warns_on_drop_and_undo() {
        let f = test_fixtures::with_stashes(2).unwrap();
        let (state, repo) = open(&f);
        let original = state.stashes(repo).unwrap();
        let args = &["update-ref", "--no-deref", "--stdin"];
        fail_pipe_for(args, true);
        state.stash_drop(repo, &original[0].oid).unwrap();
        warned(&state, "update-ref --no-deref");
        let live = state.stashes(repo).unwrap();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].oid, original[1].oid);
        let id = state.safety_log()[0].id;
        fail_pipe_for(args, true);
        state.undo_entry(repo, id).unwrap();
        warned(&state, "update-ref --no-deref");
        assert_eq!(state.stashes(repo).unwrap(), original);
        assert!(!state.safety_log().iter().any(|e| e.id == id));
    }

    #[test]
    fn int_drop_and_restore_follow_actual_list() {
        for at in [0, 1] {
            let f = test_fixtures::with_stashes(2).unwrap();
            let (state, repo) = open(&f);
            let original = state.stashes(repo).unwrap();
            fail_pipe_for(&["stash", "store"], true);
            state.stash_drop(repo, &original[at].oid).unwrap();
            assert!(warned(&state, "stash store").ends_with(&original[1 - at].oid));
            let id = state.safety_log()[0].id;
            fail_pipe_for(&["stash", "store"], true);
            state.undo_entry(repo, id).unwrap();
            assert!(warned(&state, "stash store").ends_with(&original[1].oid));
            let restored = state.stashes(repo).unwrap();
            assert!(
                original
                    .iter()
                    .map(|e| (&e.oid, &e.message, e.index))
                    .eq(restored.iter().map(|e| (&e.oid, &e.message, e.index)))
            );
            assert!(!state.safety_log().iter().any(|e| e.id == id));
        }
    }

    #[test]
    fn int_duplicate_drop_refused_before_mutation() {
        let f = test_fixtures::with_stashes(2).unwrap();
        let (state, repo) = open(&f);
        let repeated = state.stashes(repo).unwrap()[1].oid.clone();
        f.git(&["stash", "store", "-m", "another name", &repeated])
            .unwrap();
        let original = state.stashes(repo).unwrap();
        assert_eq!(original.len(), 3);
        assert!(state.stash_drop(repo, &repeated).is_err());
        assert!(state.stash_apply(repo, &repeated, true, false).is_err());
        assert!(!f.path().join("work-in-progress.txt").exists());
        assert_eq!(state.stashes(repo).unwrap(), original);
        assert!(state.safety_log().is_empty());
        assert!(backups(&f).is_empty());
    }

    #[test]
    fn int_sparse_disable_retires_undo() {
        let f = two_folders();
        let (state, repo) = open(&f);
        state
            .sparse_apply(repo, &cone(&["a"]), &NetworkStop::default())
            .unwrap();
        let id = state.safety_log()[0].id;
        fail_pipe_for(&["sparse-checkout", "disable"], true);
        state.undo_entry(repo, id).unwrap();
        warned(&state, "sparse-checkout disable");
        assert!(!state.sparse_state(repo).unwrap().enabled);
        assert!(!state.safety_log().iter().any(|e| e.id == id));
    }

    #[test]
    fn int_post_write_hash_keeps_manual_bytes() {
        for conflict in [true, false] {
            let f = if conflict {
                about_to_conflict()
            } else {
                test_fixtures::Fixture::init().unwrap()
            };
            let (state, repo) = open(&f);
            if conflict {
                assert!(merge_side(&state, repo).is_err());
            } else {
                f.write_file("c.txt", "staged").unwrap();
                f.git(&["add", "c.txt"]).unwrap();
            }
            f.write_file("c.txt", "manual").unwrap();
            let oid = f.git(&["hash-object", "c.txt"]).unwrap();
            fail_pipe_for(&["hash-object", "--no-filters", "--"], true);
            let result = if conflict {
                state.resolve_conflict(repo, "c.txt", git_engine::ConflictSide::Theirs, None)
            } else {
                state.discard_paths(repo, &["c.txt".into()])
            };
            let Err(git_engine::GitError::Command(err)) = result else {
                panic!("{result:?}")
            };
            assert!(err.stderr.contains("Incomplete stderr"));
            assert!(
                err.summary
                    .contains(&format!("c.txt: git cat-file blob {}", oid.trim())),
                "{err:?}"
            );
            assert!(backups(&f).iter().any(|id| id.contains(oid.trim())));
            assert_eq!(f.git(&["cat-file", "blob", oid.trim()]).unwrap(), "manual");
        }
    }

    #[test]
    fn int_final_writes_are_not_repeated() {
        for (mode, command) in [
            (git_engine::ResetMode::Mixed, &["read-tree"][..]),
            (
                git_engine::ResetMode::Hard,
                &["stash", "apply", "--index"][..],
            ),
        ] {
            let f = test_fixtures::linear(2).unwrap();
            let (state, repo) = open(&f);
            f.write_file("file0.txt", "stage\n").unwrap();
            f.git(&["add", "file0.txt"]).unwrap();
            f.write_file("file0.txt", "work\n").unwrap();
            let tree = f.git(&["write-tree"]).unwrap();
            state.reset_to(repo, "HEAD~1", mode).unwrap();
            let entry = state.safety_log()[0].id;
            fail_pipe_for(command, true);
            state.undo_entry(repo, entry).unwrap();
            warned(&state, command[0]);
            assert_eq!(f.git(&["write-tree"]).unwrap(), tree);
            assert_eq!(text(&f, "file0.txt"), "work\n");
            assert!(!state.safety_log().iter().any(|e| e.id == entry));
        }
    }

    #[test]
    fn int_rollback_restores_both_layers() {
        let f = test_fixtures::linear(1).unwrap();
        f.commit_file(2, "file0.txt", "newer\n").unwrap();
        let (state, repo) = open(&f);
        f.write_file("file0.txt", "stage\n").unwrap();
        f.git(&["add", "file0.txt"]).unwrap();
        f.write_file("file0.txt", "work\n").unwrap();
        fail_pipe_for(&["restore", "--source=HEAD~1"], true);
        state
            .rollback_to(repo, "HEAD~1", &["file0.txt".into()])
            .unwrap();
        warned(&state, "restore --source=HEAD~1");
        assert_eq!(text(&f, "file0.txt"), "content 0\n");
        state.undo_last(repo).unwrap();
        assert_eq!(text(&f, "file0.txt"), "work\n");
        assert_eq!(f.git(&["show", ":file0.txt"]).unwrap().trim(), "stage");
    }

    #[test]
    fn int_index_only_stash_pick() {
        let f = test_fixtures::linear(1).unwrap();
        f.write_file("file0.txt", "stage\n").unwrap();
        f.git(&["add", "file0.txt"]).unwrap();
        f.write_file("file0.txt", "content 0\n").unwrap();
        f.git(&["stash", "push"]).unwrap();
        let (state, repo) = open(&f);
        let oid = state.stashes(repo).unwrap()[0].oid.clone();
        fail_pipe_for(&["stash", "apply", "--index"], true);
        state
            .stash_apply_paths(repo, &oid, &["file0.txt".into()], true)
            .unwrap();
        warned(&state, "stash apply --index");
        assert_eq!(f.git(&["show", ":file0.txt"]).unwrap().trim(), "stage");
        assert_eq!(text(&f, "file0.txt"), "content 0\n");
        let id = state.safety_log()[0].id;
        fail_pipe_for(&["reset", "-q"], true);
        state.undo_entry(repo, id).unwrap();
        warned(&state, "reset -q");
        assert!(f.git(&["status", "--porcelain"]).unwrap().is_empty());
        assert!(!state.safety_log().iter().any(|e| e.id == id));
    }

    #[test]
    fn int_reverse_reset() {
        let f = test_fixtures::linear(2).unwrap();
        let (state, repo) = open(&f);
        let tip = f.oid("HEAD").unwrap();
        state
            .write_index_editor(repo, "file0.txt", Some("draft"), None)
            .unwrap();
        let tree = f.git(&["write-tree"]).unwrap();
        fail_pipe_for(&["reset", "--mixed"], true);
        state
            .reset_to(repo, "HEAD~1", git_engine::ResetMode::Mixed)
            .unwrap();
        warned(&state, "reset --mixed");
        let id = state.safety_log()[0].id;
        assert_ne!(f.oid("HEAD").unwrap(), tip);
        fail_pipe_for(&["reset", "--mixed"], true);
        state.undo_entry(repo, id).unwrap();
        warned(&state, "reset --mixed");
        assert_eq!(f.oid("HEAD").unwrap(), tip);
        assert_eq!(f.git(&["write-tree"]).unwrap(), tree);
        assert!(!state.safety_log().iter().any(|e| e.id == id));
    }

    #[test]
    fn int_mark_file() {
        let f = about_to_conflict();
        let (state, repo) = open(&f);
        assert!(merge_side(&state, repo).is_err());
        f.write_file("c.txt", "manual\n").unwrap();
        let before = f.git(&["ls-files", "-u"]).unwrap();
        fail_pipe_for(&["add", "--"], true);
        state.mark_conflict_resolved(repo, "c.txt").unwrap();
        warned(&state, "add --");
        let id = state.safety_log()[0].id;
        fail_pipe_for(&["checkout", "-m"], true);
        state.undo_entry(repo, id).unwrap();
        warned(&state, "checkout -m");
        assert!(!state.safety_log().iter().any(|e| e.id == id));
        assert_eq!(f.git(&["ls-files", "-u"]).unwrap(), before);
        assert_eq!(text(&f, "c.txt"), "manual\n");
    }

    #[test]
    fn int_unborn_discard() {
        let f = test_fixtures::Fixture::init().unwrap();
        let (state, repo) = open(&f);
        f.write_file("scratch", "draft").unwrap();
        fail_pipe_for(&["clean", "-fd"], true);
        state.discard_paths(repo, &["scratch".into()]).unwrap();
        warned(&state, "clean -fd");
        assert!(!f.path().join("scratch").exists());
        state.undo_last(repo).unwrap();
        assert_eq!(text(&f, "scratch"), "draft");
    }

    #[test]
    fn int_private_discard() {
        let f = test_fixtures::linear(1).unwrap();
        let (state, repo) = open(&f);
        f.write_file("file0.txt", "stage\n").unwrap();
        f.git(&["add", "file0.txt"]).unwrap();
        f.write_file("file0.txt", "work\n").unwrap();
        fail_pipe_for(&["stash", "push"], true);
        state.discard_paths(repo, &["file0.txt".into()]).unwrap();
        warned(&state, "stash push");
        assert!(state.stashes(repo).unwrap().is_empty());
        state.undo_last(repo).unwrap();
        assert_eq!(f.git(&["show", ":file0.txt"]).unwrap().trim(), "stage");
        assert_eq!(text(&f, "file0.txt"), "work\n");
    }
}

#[test]
fn cr2_index_backup_lifecycle() {
    let f = test_fixtures::linear(1).unwrap();
    let (state, repo) = open(&f);
    state
        .write_index_editor(repo, "file0.txt", Some("draft"), None)
        .unwrap();
    state
        .reset_to(repo, "HEAD", git_engine::ResetMode::Mixed)
        .unwrap();
    let gc = |repo| {
        state
            .run_maintenance_with(
                repo,
                git_engine::MaintenanceTask::Gc,
                git_engine::GcOptions {
                    clear_recovery_stashes: true,
                    ..Default::default()
                },
                |_| {},
            )
            .unwrap()
    };
    let linked = tempfile::tempdir().unwrap();
    let dir = linked.path().join("child");
    f.git(&["worktree", "add", "--detach", dir.to_str().unwrap()])
        .unwrap();
    let related = state.open_repository(&dir).unwrap().repo;
    gc(related);
    assert_eq!(backups(&f).len(), 1);
    state.close_repository(repo);
    let reopened = state.open_repository(f.path()).unwrap().repo;
    gc(reopened);
    assert!(backups(&f).is_empty());
}

#[test]
fn cr2_private_stash_preserves_log() {
    let f = test_fixtures::with_stashes(6).unwrap();
    let log = || std::fs::read(f.git_dir().join("logs/refs/stash")).unwrap();
    let before = log();
    let (state, repo) = open(&f);
    f.write_file("file0.txt", "my work").unwrap();
    state.clear_command_log();
    state.discard_paths(repo, &["file0.txt".into()]).unwrap();
    assert!(state.command_log().len() <= 2);
    assert_eq!(log(), before);
    state.undo_last(repo).unwrap();
    assert_eq!(text(&f, "file0.txt"), "my work");
}

#[test]
fn cr2_retry_failed_read_tree() {
    let f = test_fixtures::linear(2).unwrap();
    let (state, repo) = open(&f);
    state
        .write_index_editor(repo, "file0.txt", Some("draft"), None)
        .unwrap();
    let tree = f.git(&["write-tree"]).unwrap();
    state
        .reset_to(repo, "HEAD~1", git_engine::ResetMode::Mixed)
        .unwrap();
    let hook = f.git_dir().join("hooks/reference-transaction");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(
        &hook,
        r#"#!/bin/sh
if test "$1" = committed && grep -q 'refs/heads/main' ; then
    touch .git/index.lock
fi
exit 0
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let err = state.undo_last(repo).unwrap_err();
    std::fs::remove_file(hook).unwrap();
    std::fs::remove_file(f.git_dir().join("index.lock")).unwrap();
    assert!(matches!(err, git_engine::GitError::Command(_)));
    state.clear_command_log();
    state.undo_last(repo).unwrap();
    assert_eq!(f.git(&["write-tree"]).unwrap(), tree);
    assert!(
        !state
            .command_log()
            .iter()
            .any(|e| e.command.contains("git reset"))
    );
}

fn check_refused_reset(f: &test_fixtures::Fixture, target: &str) {
    let (state, repo) = open(f);
    let head = f.oid("HEAD").unwrap();
    f.write_file("file0.txt", "staged\n").unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    f.write_file("file0.txt", "dirty\n").unwrap();
    assert!(
        state
            .reset_to(repo, target, git_engine::ResetMode::Hard)
            .is_err()
    );
    assert_eq!(f.oid("HEAD").unwrap(), head);
    assert_eq!(f.git(&["show", ":file0.txt"]).unwrap().trim(), "staged");
    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "dirty\n"
    );
    assert!(f.git(&["stash", "list"]).unwrap().is_empty());
}

#[test]
fn refused_hard_reset_keeps_both_layers() {
    check_refused_reset(&test_fixtures::linear(1).unwrap(), "absent-revision");
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn non_utf8_reset_target_leaves_edits_visible() {
    use std::os::unix::ffi::OsStrExt;
    let f = test_fixtures::linear(1).unwrap();
    let path = f.path().join(std::ffi::OsStr::from_bytes(b"b\xff"));
    std::fs::write(&path, "other\n").unwrap();
    f.git(&["add", "-A"]).unwrap();
    let target = f.commit_staged(10, "raw path").unwrap();
    std::fs::remove_file(path).unwrap();
    f.git(&["add", "-A"]).unwrap();
    f.commit_staged(11, "remove").unwrap();
    check_refused_reset(&f, &target);
}

#[test]
fn collision_backup_failure_restores_both_layers_after_stashing() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("collision", "tracked\n").unwrap();
    f.git(&["add", "collision"]).unwrap();
    let target = f.commit_staged(10, "track a file").unwrap();
    f.git(&["rm", "collision"]).unwrap();
    f.commit_staged(11, "remove it").unwrap();
    std::fs::create_dir(f.path().join("collision")).unwrap();
    f.write_file("collision/child", "local\n").unwrap();
    check_refused_reset(&f, &target);
    assert_eq!(
        std::fs::read_to_string(f.path().join("collision/child")).unwrap(),
        "local\n"
    );
}
