// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::{RepoHandle, TodoAction, TodoEntry, render_todo};

fn open(f: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(f.path()).unwrap()
}

fn entry(oid: &str, action: TodoAction) -> TodoEntry {
    TodoEntry {
        oid: oid.to_owned(),
        action,
        message: None,
    }
}

fn subjects(f: &test_fixtures::Fixture) -> Vec<String> {
    f.git(&["log", "--format=%s"])
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_plan_of_picks_renders_one_line_each_in_order() {
    let plan = [
        entry("aaaa", TodoAction::Pick),
        entry("bbbb", TodoAction::Pick),
    ];

    assert_eq!(render_todo(&plan), "pick aaaa\npick bbbb\n");
}

#[test]
fn every_action_has_the_verb_git_expects() {
    let plan = [
        entry("a", TodoAction::Pick),
        entry("b", TodoAction::Reword),
        entry("c", TodoAction::Edit),
        entry("d", TodoAction::Squash),
        entry("e", TodoAction::Fixup),
        entry("f", TodoAction::Drop),
    ];

    let todo = render_todo(&plan);

    assert!(todo.contains("pick a\n"), "{todo}");
    assert!(
        todo.contains("reword b\n") || todo.contains("pick b\n"),
        "{todo}"
    );
    assert!(todo.contains("edit c\n"), "{todo}");
    assert!(todo.contains("squash d\n"), "{todo}");
    assert!(todo.contains("fixup e\n"), "{todo}");
    assert!(todo.contains("drop f\n"), "{todo}");
}

#[test]
fn a_new_message_becomes_an_amend_step_rather_than_an_editor_prompt() {
    let plan = [TodoEntry {
        oid: "aaaa".to_owned(),
        action: TodoAction::Reword,
        message: Some("a better subject".to_owned()),
    }];

    let todo = render_todo(&plan);

    // The encoding too: whoever continues the rebase runs the step, a terminal included.
    assert!(
        todo.contains("exec git -c i18n.commitEncoding=UTF-8 commit --amend"),
        "{todo}"
    );
    assert!(todo.contains("a better subject"), "{todo}");
}

#[test]
fn a_quote_in_a_message_cannot_break_out_of_the_exec_line() {
    let plan = [TodoEntry {
        oid: "aaaa".to_owned(),
        action: TodoAction::Reword,
        message: Some("it's here; rm -rf /".to_owned()),
    }];

    let todo = render_todo(&plan);
    let line = todo.lines().find(|l| l.starts_with("exec")).unwrap();

    assert!(line.ends_with('\''), "{line}");
    assert!(
        !line.contains("' "),
        "an unescaped quote ends the argument: {line}"
    );
}

#[test]
fn reordering_two_commits_changes_their_order() {
    let f = test_fixtures::linear(4).unwrap();
    let base = f.oid("HEAD~2").unwrap();
    let last = f.oid("HEAD").unwrap();
    let first = f.oid("HEAD~1").unwrap();

    open(&f)
        .interactive_rebase(
            &base,
            &[
                entry(&last, TodoAction::Pick),
                entry(&first, TodoAction::Pick),
            ],
        )
        .unwrap();

    assert_eq!(subjects(&f)[0], "commit 2", "{:?}", subjects(&f));
}

#[test]
fn squashing_leaves_one_commit_where_there_were_two() {
    let f = test_fixtures::linear(4).unwrap();
    let base = f.oid("HEAD~2").unwrap();
    let before = f.git(&["rev-list", "--count", "HEAD"]).unwrap();

    open(&f)
        .interactive_rebase(
            &base,
            &[
                entry(&f.oid("HEAD~1").unwrap(), TodoAction::Pick),
                entry(&f.oid("HEAD").unwrap(), TodoAction::Squash),
            ],
        )
        .unwrap();

    let after = f.git(&["rev-list", "--count", "HEAD"]).unwrap();
    assert_eq!(
        after.trim().parse::<u32>().unwrap(),
        before.trim().parse::<u32>().unwrap() - 1
    );
}

#[test]
fn dropping_a_commit_removes_it_from_the_history() {
    let f = test_fixtures::linear(4).unwrap();
    let base = f.oid("HEAD~2").unwrap();

    open(&f)
        .interactive_rebase(
            &base,
            &[
                entry(&f.oid("HEAD~1").unwrap(), TodoAction::Drop),
                entry(&f.oid("HEAD").unwrap(), TodoAction::Pick),
            ],
        )
        .unwrap();

    assert!(
        !subjects(&f).contains(&"commit 2".to_owned()),
        "{:?}",
        subjects(&f)
    );
}

#[test]
fn a_plan_made_before_a_new_commit_is_refused() {
    let f = test_fixtures::linear(3).unwrap();
    let repo = open(&f);
    let base = f.oid("HEAD~2").unwrap();
    let plan = repo.rebase_todo(&base).unwrap();
    f.commit_file(400, "late.txt", "late\n").unwrap();
    let head = f.oid("HEAD").unwrap();

    let result = repo.interactive_rebase(&base, &plan);

    assert!(matches!(result, Err(git_engine::GitError::InvalidState(_))));
    assert_eq!(f.oid("HEAD").unwrap(), head);
    assert!(!f.path().join(".git/rebase-merge").exists());
}

#[test]
fn rewording_replaces_the_subject() {
    let f = test_fixtures::linear(3).unwrap();
    let base = f.oid("HEAD~1").unwrap();

    open(&f)
        .interactive_rebase(
            &base,
            &[TodoEntry {
                oid: f.oid("HEAD").unwrap(),
                action: TodoAction::Reword,
                message: Some("a much better subject".to_owned()),
            }],
        )
        .unwrap();

    assert_eq!(subjects(&f)[0], "a much better subject");
}

// Native `git rebase -i` runs commit-msg on a reword; Cogit's exec line had --no-verify,
// so a Conventional Commits hook never saw the new message and nothing recorded the bypass.
#[test]
fn a_commit_msg_hook_checks_a_reworded_message() {
    let f = test_fixtures::linear(3).unwrap();
    let hooks = f.path().join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("commit-msg");
    std::fs::write(
        &hook,
        "#!/bin/sh\necho 'not a conventional subject' >&2\nexit 1\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut mode = std::fs::metadata(&hook).unwrap().permissions();
        mode.set_mode(0o755);
        std::fs::set_permissions(&hook, mode).unwrap();
    }
    let base = f.oid("HEAD~1").unwrap();

    let result = open(&f).interactive_rebase(
        &base,
        &[TodoEntry {
            oid: f.oid("HEAD").unwrap(),
            action: TodoAction::Reword,
            message: Some("stuff".to_owned()),
        }],
    );

    let Err(git_engine::GitError::Command(failure)) = result else {
        panic!("the hook refused the message, so the rebase must stop: {result:?}");
    };
    assert!(
        failure.stderr.contains("not a conventional subject"),
        "{failure:?}"
    );
}

#[test]
fn an_empty_plan_is_refused() {
    let f = test_fixtures::linear(3).unwrap();
    assert!(
        open(&f)
            .interactive_rebase(&f.oid("HEAD~1").unwrap(), &[])
            .is_err()
    );
}

#[test]
fn a_dirty_working_tree_stops_the_rebase_before_it_starts() {
    let f = test_fixtures::linear(3).unwrap();
    f.write_file("file0.txt", "uncommitted\n").unwrap();

    assert!(
        open(&f)
            .interactive_rebase(
                &f.oid("HEAD~1").unwrap(),
                &[entry(&f.oid("HEAD").unwrap(), TodoAction::Pick)],
            )
            .is_err()
    );
}

#[test]
fn the_default_plan_lists_the_range_oldest_first_as_picks() {
    let f = test_fixtures::linear(4).unwrap();

    let plan = open(&f).rebase_todo(&f.oid("HEAD~2").unwrap()).unwrap();

    assert_eq!(plan.len(), 2);
    assert!(plan.iter().all(|e| matches!(e.action, TodoAction::Pick)));
    assert_eq!(plan[0].oid, f.oid("HEAD~1").unwrap());
}

#[test]
fn the_default_plan_carries_each_commit_subject_for_the_editor() {
    let f = test_fixtures::linear(3).unwrap();

    let plan = open(&f).rebase_todo(&f.oid("HEAD~1").unwrap()).unwrap();

    assert_eq!(plan[0].message.as_deref(), Some("commit 2"));
}

#[test]
fn pausing_after_each_commit_inserts_a_break_between_them() {
    let plan = [
        entry("aaaa", TodoAction::Pick),
        entry("bbbb", TodoAction::Pick),
    ];

    let todo = git_engine::render_todo_paused(&plan);

    assert_eq!(todo, "pick aaaa\nbreak\npick bbbb\nbreak\n");
}

#[test]
fn a_dropped_commit_gets_no_break_because_nothing_was_applied() {
    let plan = [
        entry("aaaa", TodoAction::Drop),
        entry("bbbb", TodoAction::Pick),
    ];

    assert_eq!(
        git_engine::render_todo_paused(&plan),
        "drop aaaa\npick bbbb\nbreak\n"
    );
}

#[test]
fn an_edit_step_gets_no_extra_break_because_it_already_stops() {
    let plan = [entry("aaaa", TodoAction::Edit)];
    assert_eq!(git_engine::render_todo_paused(&plan), "edit aaaa\n");
}

#[test]
fn a_paused_rebase_stops_before_it_has_finished() {
    let f = test_fixtures::linear(4).unwrap();
    let base = f.oid("HEAD~2").unwrap();
    let plan = [
        entry(&f.oid("HEAD~1").unwrap(), TodoAction::Pick),
        entry(&f.oid("HEAD").unwrap(), TodoAction::Pick),
    ];

    open(&f).interactive_rebase_paused(&base, &plan).unwrap();

    assert!(f.path().join(".git/rebase-merge").is_dir());
}

#[test]
fn continuing_a_paused_rebase_reaches_the_end() {
    let f = test_fixtures::linear(4).unwrap();
    let base = f.oid("HEAD~2").unwrap();
    let plan = [
        entry(&f.oid("HEAD~1").unwrap(), TodoAction::Pick),
        entry(&f.oid("HEAD").unwrap(), TodoAction::Pick),
    ];
    let repo = open(&f);
    repo.interactive_rebase_paused(&base, &plan).unwrap();

    while f.path().join(".git/rebase-merge").is_dir() {
        repo.continue_operation().unwrap();
    }

    assert_eq!(subjects(&f)[0], "commit 3", "{:?}", subjects(&f));
}

fn message(f: &test_fixtures::Fixture, rev: &str) -> String {
    f.git(&["log", "-1", "--format=%B", rev])
        .unwrap()
        .trim_end()
        .to_owned()
}

// Edit Message sends the whole message: its line breaks went into the todo as they were,
// git refused the todo, and the repository was left in the middle of a rebase.
#[test]
fn rewording_with_a_message_of_several_lines_keeps_every_line() {
    let f = test_fixtures::linear(2).unwrap();
    let base = f.oid("HEAD~1").unwrap();
    let repo = open(&f);

    repo.interactive_rebase(
        &base,
        &[TodoEntry {
            oid: f.oid("HEAD").unwrap(),
            action: TodoAction::Reword,
            message: Some("Subject\n\nFirst paragraph.\nIt's two lines.".to_owned()),
        }],
    )
    .unwrap();

    assert_eq!(
        message(&f, "HEAD"),
        "Subject\n\nFirst paragraph.\nIt's two lines."
    );
    assert_eq!(repo.state().unwrap(), git_engine::RepoState::Clean);
}

// The editor offers the subject alone to change; the body went with the old subject.
#[test]
fn rewording_the_subject_keeps_the_body() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(
        "worded.txt",
        "w
",
    )
    .unwrap();
    f.git(&["add", "worded.txt"]).unwrap();
    f.git(&["commit", "-q", "-m", "Old subject", "-m", "The body."])
        .unwrap();
    let base = f.oid("HEAD~1").unwrap();
    let repo = open(&f);
    let mut plan = repo.rebase_todo(&base).unwrap();
    plan[0].action = TodoAction::Reword;
    plan[0].message = Some("New subject".to_owned());

    repo.interactive_rebase(&base, &plan).unwrap();

    assert_eq!(message(&f, "HEAD"), "New subject\n\nThe body.");
}

// Marking a row Squash in the editor left its subject in the entry, and that one line
// replaced the message git had combined from both commits.
#[test]
fn squashing_from_the_default_plan_keeps_both_messages() {
    let f = test_fixtures::linear(3).unwrap();
    let base = f.oid("HEAD~2").unwrap();
    let repo = open(&f);
    let mut plan = repo.rebase_todo(&base).unwrap();
    plan[1].action = TodoAction::Squash;

    repo.interactive_rebase(&base, &plan).unwrap();

    let combined = message(&f, "HEAD");
    assert!(
        combined.contains("commit 1") && combined.contains("commit 2"),
        "{combined}"
    );
}

/// base — before — merge of `side` — after, on the checked-out branch.
fn with_a_merge() -> test_fixtures::Fixture {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, "before.txt", "b\n").unwrap();
    f.git(&["checkout", "-q", "-b", "side"]).unwrap();
    f.commit_file(3, "side.txt", "s\n").unwrap();
    f.git(&["checkout", "-q", "-"]).unwrap();
    f.merge(4, &["side"], "merge side").unwrap();
    f.commit_file(5, "after.txt", "a\n").unwrap();
    f
}

// `pick <merge>` stops with "is a merge but no -m option was given".
#[test]
fn the_default_plan_leaves_merge_commits_out_as_git_does() {
    let f = with_a_merge();
    let merge = f.oid("HEAD~1").unwrap();

    let plan = open(&f).rebase_todo(&f.oid("HEAD~3").unwrap()).unwrap();

    assert!(plan.iter().all(|entry| entry.oid != merge), "{plan:?}");
}

#[test]
fn a_new_author_under_a_merge_is_refused_before_anything_moves() {
    let f = with_a_merge();
    let repo = open(&f);
    let head = f.oid("HEAD").unwrap();

    let result = repo.edit_author(&f.oid("HEAD~2").unwrap(), "New", "new@example.com");

    assert!(result.is_err());
    assert_eq!(repo.state().unwrap(), git_engine::RepoState::Clean);
    assert_eq!(f.oid("HEAD").unwrap(), head);
}

// `%s` joins the first paragraph into one line: a message with no blank line under its
// subject never matched it, so an untouched Squash row replaced the combined message.
#[test]
fn a_subject_with_no_blank_line_under_it_is_still_left_alone() {
    let f = test_fixtures::linear(2).unwrap();
    f.write_file("fix.txt", "fixed\n").unwrap();
    f.git(&["add", "fix.txt"]).unwrap();
    f.git(&["commit", "-q", "-m", "Fix bug\nMore details"])
        .unwrap();
    let base = f.oid("HEAD~2").unwrap();
    let repo = open(&f);
    let mut plan = repo.rebase_todo(&base).unwrap();
    plan[1].action = TodoAction::Squash;

    repo.interactive_rebase(&base, &plan).unwrap();

    let combined = message(&f, "HEAD");
    assert!(
        combined.contains("commit 1") && combined.contains("More details"),
        "{combined}"
    );
}

fn step(oid: &str, action: &str) -> git_engine::RebaseStep {
    git_engine::RebaseStep {
        action: action.to_owned(),
        oid: oid.to_owned(),
        summary: String::new(),
    }
}

/// The steps a running rebase has left are a plan too: reordered, dropped, squashed there.
#[test]
fn the_steps_left_in_a_running_rebase_can_be_reordered_and_dropped() {
    let f = test_fixtures::linear(5).unwrap();
    let base = f.oid("HEAD~4").unwrap();
    let ids: Vec<String> = (1..=4)
        .map(|n| f.oid(&format!("HEAD~{}", 4 - n)).unwrap())
        .collect();
    let repo = open(&f);
    let mut plan = vec![entry(&ids[0], TodoAction::Edit)];
    plan.extend(ids[1..].iter().map(|id| entry(id, TodoAction::Pick)));
    repo.interactive_rebase(&base, &plan).unwrap();
    let left = repo.rebase_progress().unwrap().unwrap().todo;
    assert_eq!(left.len(), 3);

    repo.edit_rebase_todo(&[
        step(&ids[3], "pick"),
        step(&ids[2], "pick"),
        step(&ids[1], "drop"),
    ])
    .unwrap();
    assert_eq!(repo.rebase_progress().unwrap().unwrap().todo.len(), 3);
    repo.continue_operation().unwrap();

    assert_eq!(
        subjects(&f),
        ["commit 3", "commit 4", "commit 1", "commit 0"]
    );
}

#[test]
fn a_step_list_that_is_not_the_one_left_is_refused() {
    let f = test_fixtures::linear(4).unwrap();
    let base = f.oid("HEAD~3").unwrap();
    let ids: Vec<String> = (1..=3)
        .map(|n| f.oid(&format!("HEAD~{}", 3 - n)).unwrap())
        .collect();
    let repo = open(&f);
    let plan = [
        entry(&ids[0], TodoAction::Edit),
        entry(&ids[1], TodoAction::Pick),
        entry(&ids[2], TodoAction::Pick),
    ];
    repo.interactive_rebase(&base, &plan).unwrap();

    let stale = repo.edit_rebase_todo(&[step(&ids[2], "pick")]);
    assert!(stale.is_err(), "a step went missing from the list");
    let wrong = repo.edit_rebase_todo(&[step(&ids[2], "exec"), step(&ids[1], "pick")]);
    assert!(wrong.is_err(), "exec is not a step the list offers");
    assert_eq!(repo.rebase_progress().unwrap().unwrap().todo.len(), 2);
}

fn stage_new_file(f: &test_fixtures::Fixture, name: &str) {
    std::fs::write(f.path().join(name), "the fix\n").unwrap();
    f.git(&["add", "--", name]).unwrap();
}

fn files_of(f: &test_fixtures::Fixture, rev: &str) -> String {
    f.git(&["ls-tree", "--name-only", rev]).unwrap()
}

#[test]
fn staged_changes_fold_into_an_older_commit() {
    let f = test_fixtures::linear(3).unwrap();
    stage_new_file(&f, "fix.txt");

    open(&f).fixup_into("HEAD~1").unwrap();

    assert_eq!(subjects(&f), ["commit 2", "commit 1", "commit 0"]);
    assert!(files_of(&f, "HEAD~1").contains("fix.txt"));
    assert!(!files_of(&f, "HEAD~2").contains("fix.txt"));
    assert_eq!(
        f.git(&["diff", "--name-only", "HEAD~1", "HEAD"])
            .unwrap()
            .trim(),
        "file2.txt"
    );
    assert_eq!(f.git(&["status", "--porcelain"]).unwrap(), "");
}

#[test]
fn folding_into_the_first_commit_rewrites_from_the_root() {
    let f = test_fixtures::linear(2).unwrap();
    stage_new_file(&f, "fix.txt");

    open(&f).fixup_into("HEAD~1").unwrap();

    assert_eq!(subjects(&f), ["commit 1", "commit 0"]);
    assert!(files_of(&f, "HEAD~1").contains("fix.txt"));
}

#[test]
fn folding_into_head_amends_it_and_keeps_its_message() {
    let f = test_fixtures::linear(2).unwrap();
    stage_new_file(&f, "fix.txt");

    open(&f).fixup_into("HEAD").unwrap();

    assert_eq!(subjects(&f), ["commit 1", "commit 0"]);
    assert!(files_of(&f, "HEAD").contains("fix.txt"));
}

#[test]
fn nothing_staged_is_refused() {
    let f = test_fixtures::linear(2).unwrap();
    let before = f.oid("HEAD").unwrap();

    let result = open(&f).fixup_into("HEAD~1");

    assert!(
        matches!(result, Err(git_engine::GitError::InvalidState(_))),
        "{result:?}"
    );
    assert_eq!(f.oid("HEAD").unwrap(), before);
}

#[test]
fn unstaged_edits_are_refused_before_anything_is_committed() {
    let f = test_fixtures::linear(2).unwrap();
    stage_new_file(&f, "fix.txt");
    std::fs::write(f.path().join("fix.txt"), "edited after staging\n").unwrap();
    let before = f.oid("HEAD").unwrap();

    let result = open(&f).fixup_into("HEAD~1");

    assert!(
        matches!(result, Err(git_engine::GitError::InvalidState(_))),
        "{result:?}"
    );
    assert_eq!(f.oid("HEAD").unwrap(), before);
    assert!(
        f.git(&["diff", "--cached", "--name-only"])
            .unwrap()
            .contains("fix.txt")
    );
}

#[test]
fn a_commit_off_the_branch_is_refused() {
    let f = test_fixtures::branched().unwrap();
    stage_new_file(&f, "fix.txt");
    let before = f.oid("HEAD").unwrap();

    let result = open(&f).fixup_into("dev");

    assert!(
        matches!(result, Err(git_engine::GitError::InvalidState(_))),
        "{result:?}"
    );
    assert_eq!(f.oid("HEAD").unwrap(), before);
}

#[test]
fn locked_orig_head_leaves_no_sequence_file() {
    let f = test_fixtures::linear(3).unwrap();
    let base = f.oid("HEAD~1").unwrap();
    let head = f.oid("HEAD").unwrap();
    std::fs::write(f.git_dir().join("ORIG_HEAD.lock"), []).unwrap();
    assert!(
        open(&f)
            .interactive_rebase(&base, &[entry(&head, TodoAction::Pick)])
            .is_err()
    );
    assert!(!std::fs::read_dir(f.git_dir()).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("cogit-rebase-todo")
    }));
}

/// A commit of one new file with these message bytes, kept as they are.
fn commit_raw(f: &test_fixtures::Fixture, name: &str, encoding: Option<&str>, message: &[u8]) {
    f.write_file(name, "x\n").unwrap();
    f.git(&["add", "--", name]).unwrap();
    let file = f.path().join(".git/raw-message");
    std::fs::write(&file, message).unwrap();
    let encoding = format!("i18n.commitEncoding={}", encoding.unwrap_or("UTF-8"));
    f.git(&[
        "-c",
        &encoding,
        "commit",
        "-q",
        "--cleanup=verbatim",
        "-F",
        &file.to_string_lossy(),
    ])
    .unwrap();
}

// The row's subject is git's `%s`; compared with another idea of a subject, a row nobody
// touched counted as a new message, and the squash lost both bodies.
#[test]
fn an_untouched_squash_row_keeps_both_messages_whatever_their_bytes() {
    let cases: [(Option<&str>, &[u8], &[&str]); 3] = [
        (
            None,
            b"Child\r\n\r\nChild body\r\n",
            &["Child", "Child body"],
        ),
        (None, b"Child\n \nChild body\n", &["Child", "Child body"]),
        (
            Some("windows-1251"),
            b"\xcf\xf0\xe8\xe2\xe5\xf2\n\n\xd2\xe5\xeb\xee\n",
            &["Привет", "Тело"],
        ),
    ];
    for (encoding, child, parts) in cases {
        let f = test_fixtures::linear(1).unwrap();
        let base = f.oid("HEAD").unwrap();
        commit_raw(&f, "a.txt", None, b"Parent\n\nParent body\n");
        commit_raw(&f, "b.txt", encoding, child);
        let repo = open(&f);
        let mut plan = repo.rebase_todo(&base).unwrap();
        plan[1].action = TodoAction::Squash;

        repo.interactive_rebase(&base, &plan).unwrap();

        let combined = message(&f, "HEAD");
        for part in ["Parent", "Parent body"].iter().chain(parts) {
            assert!(combined.contains(part), "{part} is gone from {combined:?}");
        }
    }
}

#[test]
fn rewording_keeps_a_body_written_with_crlf_or_in_another_encoding() {
    let cases: [(Option<&str>, &[u8], &str); 2] = [
        (None, b"Old\r\n\r\nThe body.\r\n", "The body."),
        (Some("windows-1251"), b"Old\n\n\xd2\xe5\xeb\xee\n", "Тело"),
    ];
    for (encoding, raw, body) in cases {
        for (subject, asked) in [("Old", None), ("New", Some("New"))] {
            let f = test_fixtures::linear(1).unwrap();
            let base = f.oid("HEAD").unwrap();
            commit_raw(&f, "a.txt", encoding, raw);
            let repo = open(&f);
            let mut plan = repo.rebase_todo(&base).unwrap();
            plan[0].action = TodoAction::Reword;
            if let Some(asked) = asked {
                plan[0].message = Some(asked.to_owned());
            }

            repo.interactive_rebase(&base, &plan).unwrap();

            let lines = message(&f, "HEAD").replace('\r', "");
            assert_eq!(lines, format!("{subject}\n\n{body}"));
        }
    }
}

// Edit Message sends the whole message, marked by its line break: the body it leaves out
// stayed, and the rewrite counted as done.
#[test]
fn rewording_with_a_whole_message_of_one_line_drops_the_body() {
    for root in [false, true] {
        for subject in ["Old", "New"] {
            let f = if root {
                test_fixtures::Fixture::init().unwrap()
            } else {
                test_fixtures::linear(1).unwrap()
            };
            let base = if root {
                "--root".to_owned()
            } else {
                f.oid("HEAD").unwrap()
            };
            commit_raw(&f, "a.txt", None, b"Old\n\npassword: hunter2\n");
            f.commit_file(9, "after.txt", "after\n").unwrap();
            let repo = open(&f);
            let mut plan = repo.rebase_todo(&base).unwrap();
            plan[0].action = TodoAction::Reword;
            plan[0].message = Some(format!("{subject}\n"));

            repo.interactive_rebase(&base, &plan).unwrap();

            assert_eq!(message(&f, "HEAD~1"), subject, "root: {root}");
        }
    }
}

#[test]
fn rewording_a_merge_is_refused_before_anything_moves() {
    let f = with_a_merge();
    let repo = open(&f);
    let head = f.oid("HEAD").unwrap();
    let merge = f.oid("HEAD~1").unwrap();
    let base = f.oid("HEAD~2").unwrap();
    let mut plan = repo.rebase_todo(&base).unwrap();
    plan.push(TodoEntry {
        message: Some("New\n".to_owned()),
        ..entry(&merge, TodoAction::Reword)
    });

    assert!(repo.interactive_rebase(&base, &plan).is_err());
    assert_eq!(repo.state().unwrap(), git_engine::RepoState::Clean);
    assert_eq!(f.oid("HEAD").unwrap(), head);
}

#[test]
fn a_reword_is_not_garbled_by_a_legacy_commit_encoding() {
    let f = test_fixtures::linear(1).unwrap();
    let base = f.oid("HEAD").unwrap();
    commit_raw(&f, "a.txt", None, "Старая\n\nТело\n".as_bytes());
    commit_raw(&f, "b.txt", None, "Другая\n".as_bytes());
    f.git(&["config", "i18n.commitEncoding", "windows-1251"])
        .unwrap();
    let repo = open(&f);
    let mut plan = repo.rebase_todo(&base).unwrap();
    plan[0].action = TodoAction::Reword;
    plan[0].message = Some("Новая".to_owned());

    repo.interactive_rebase(&base, &plan).unwrap();

    let read = |rev: &str| {
        let details = open(&f).commit_details(rev).unwrap();
        (details.summary, details.body)
    };
    assert_eq!(read("HEAD~1"), ("Новая".to_owned(), "Тело".to_owned()));
    assert_eq!(read("HEAD"), ("Другая".to_owned(), String::new()));
    let git = f.git(&["log", "-2", "--encoding=UTF-8", "--format=%s"]);
    assert_eq!(git.unwrap(), "Другая\nНовая\n");
}

// Git refuses to amend a commit that changes nothing, and the rebase stayed stopped on it.
#[test]
fn a_commit_without_changes_can_be_reworded_and_given_another_author() {
    let f = test_fixtures::linear(1).unwrap();
    let base = f.oid("HEAD").unwrap();
    f.git(&["commit", "-q", "--allow-empty", "-m", "old"])
        .unwrap();
    let repo = open(&f);
    let mut plan = repo.rebase_todo(&base).unwrap();
    plan[0].action = TodoAction::Reword;
    plan[0].message = Some("new\n".to_owned());

    repo.interactive_rebase(&base, &plan).unwrap();
    let commit = f.oid("HEAD").unwrap();
    repo.edit_author(&commit, "Ada", "ada@example.com").unwrap();

    let shown = f.git(&["log", "-1", "--format=%s by %an"]).unwrap();
    assert_eq!(shown.trim(), "new by Ada");
    assert_eq!(open(&f).state().unwrap(), git_engine::RepoState::Clean);
}
