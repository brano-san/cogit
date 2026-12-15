// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A command that fails is a `GitCommandError` in the journal, wherever it was spawned.

use std::sync::{Arc, Mutex};

use git_engine::{GitError, GitOutput, RepoHandle};

fn journaled(f: &test_fixtures::Fixture) -> (RepoHandle, Arc<Mutex<Vec<GitOutput>>>) {
    let log: Arc<Mutex<Vec<GitOutput>>> = Arc::default();
    let sink = Arc::clone(&log);
    let repo = RepoHandle::open(f.path())
        .unwrap()
        .with_journal(Arc::new(move |out: GitOutput| {
            sink.lock().unwrap().push(out);
        }));
    (repo, log)
}

#[test]
fn a_failed_command_keeps_all_lines_in_both_the_error_and_the_journal() {
    let f = test_fixtures::linear(1).unwrap();
    let (repo, log) = journaled(&f);
    let lines: String = (0..20_001).map(|i| format!("line{i}\n")).collect();
    std::fs::write(f.path().join("out"), &lines).unwrap();
    std::fs::write(
        f.path().join("err"),
        lines.replace("line9999\n", "API_TOKEN=hidden\n"),
    )
    .unwrap();
    let alias = "alias.probe=!cat out; cat err >&2; exit 1";
    let Err(GitError::Command(error)) = repo.run_git(&["-c", alias, "probe"]) else {
        panic!("expected a command error");
    };
    assert_eq!(error.exit_code, Some(1));
    assert!(error.command.contains("probe"));
    for stream in [&error.stdout, &error.stderr] {
        assert_eq!(stream.lines().count(), 20_001);
        assert!(stream.contains("line10000\n"));
    }
    assert_eq!(error.stdout, lines);
    assert_eq!(error.stderr, lines.replace("line9999\n", "API_TOKEN=***\n"));
    let entries = log.lock().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, error.id);
    assert_eq!(entries[0].stdout, error.stdout);
    assert_eq!(entries[0].stderr, error.stderr);
}

#[test]
fn the_preview_byte_limit_does_not_apply_to_a_failed_process() {
    let text = format!("{}middle{}", "a".repeat(1_100_000), "b".repeat(1_100_000));
    let success = GitOutput::record(
        std::path::Path::new("."),
        "git fetch".into(),
        Some(0),
        &text,
        &text,
        1,
    );
    assert!(!success.stdout.contains("middle"));
    assert!(!success.stderr.contains("middle"));
    for code in [Some(128), None] {
        let output = GitOutput::record(
            std::path::Path::new("."),
            "git fetch".into(),
            code,
            &text,
            &text,
            1,
        );
        let error = git_engine::GitCommandError::from_output(output);
        assert_eq!(error.stdout.len(), text.len());
        assert_eq!(error.stderr.len(), text.len());
        assert!(error.stdout == text && error.stderr == text);
    }
}

#[test]
fn a_failing_textconv_is_a_command_error_with_its_exit_code() {
    let f = test_fixtures::linear(1).unwrap();
    let (repo, log) = journaled(&f);

    let Err(GitError::Command(error)) = repo.textconv("false", "a.bin", b"x") else {
        panic!("expected a command error");
    };

    assert_eq!(error.exit_code, Some(1));
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn a_check_ignore_that_fails_is_a_command_error() {
    let f = test_fixtures::linear(1).unwrap();
    let (repo, log) = journaled(&f);

    let Err(GitError::Command(error)) = repo.ignore_rules(&["../outside".to_owned()]) else {
        panic!("expected a command error");
    };

    assert_eq!(error.exit_code, Some(128));
    assert_eq!(log.lock().unwrap().len(), 1);
}
