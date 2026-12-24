// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::{HookSource, HookState, RepoHandle};
use std::path::Path;

fn open(f: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(f.path()).unwrap()
}

fn write_hook(dir: &Path, name: &str, body: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), body).unwrap();
}

#[test]
fn every_git_hook_is_listed_even_when_the_repository_has_none() {
    let f = test_fixtures::linear(1).unwrap();

    let overview = open(&f).hooks().unwrap();

    assert!(overview.hooks.len() >= 10, "{}", overview.hooks.len());
    assert!(
        overview
            .hooks
            .iter()
            .all(|hook| hook.state == HookState::Missing)
    );
}

// githooks(5) of git 2.51. Fourteen of them were missing, pre-merge-commit among them,
// which every Merge from Cogit runs: it could not be seen, opened, turned off or tried.
#[test]
fn the_list_is_the_one_githooks_documents() {
    let f = test_fixtures::linear(1).unwrap();

    let listed: Vec<String> = open(&f)
        .hooks()
        .unwrap()
        .hooks
        .into_iter()
        .map(|hook| hook.name)
        .collect();

    assert_eq!(
        listed,
        [
            "applypatch-msg",
            "pre-applypatch",
            "post-applypatch",
            "pre-commit",
            "pre-merge-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
            "pre-rebase",
            "post-checkout",
            "post-merge",
            "pre-push",
            "pre-receive",
            "update",
            "proc-receive",
            "post-receive",
            "post-update",
            "reference-transaction",
            "push-to-checkout",
            "pre-auto-gc",
            "post-rewrite",
            "sendemail-validate",
            "fsmonitor-watchman",
            "p4-changelist",
            "p4-prepare-changelist",
            "p4-post-changelist",
            "p4-pre-submit",
            "post-index-change",
        ]
    );
}

#[test]
fn a_pre_merge_commit_hook_can_be_opened_and_turned_off() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);
    repo.write_hook("pre-merge-commit", "#!/bin/sh\nexit 1\n")
        .unwrap();

    assert_eq!(
        repo.read_hook("pre-merge-commit").unwrap(),
        "#!/bin/sh\nexit 1\n"
    );
    repo.set_hook_enabled("pre-merge-commit", false).unwrap();
    assert!(
        f.git_dir()
            .join("hooks/pre-merge-commit.disabled")
            .is_file()
    );
}

#[test]
fn every_hook_carries_a_description_of_when_it_runs() {
    let f = test_fixtures::linear(1).unwrap();

    assert!(
        open(&f)
            .hooks()
            .unwrap()
            .hooks
            .iter()
            .all(|hook| !hook.description.is_empty())
    );
}

#[test]
fn a_hook_in_the_git_directory_is_found() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(
        &f.path().join(".git/hooks"),
        "pre-commit",
        "#!/bin/sh\nexit 0\n",
    );

    let overview = open(&f).hooks().unwrap();
    let hook = overview
        .hooks
        .iter()
        .find(|hook| hook.name == "pre-commit")
        .unwrap();

    assert_eq!(hook.state, HookState::Enabled);
    assert_eq!(hook.source, Some(HookSource::GitHooks));
}

#[test]
fn the_sample_hooks_git_installs_are_not_counted_as_present() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(
        &f.path().join(".git/hooks"),
        "pre-commit.sample",
        "#!/bin/sh\n",
    );

    let overview = open(&f).hooks().unwrap();
    let hook = overview
        .hooks
        .iter()
        .find(|hook| hook.name == "pre-commit")
        .unwrap();

    assert_eq!(hook.state, HookState::Missing);
}

#[test]
fn a_configured_hooks_path_wins_over_the_git_directory() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(&f.path().join(".git/hooks"), "pre-commit", "#!/bin/sh\n");
    write_hook(&f.path().join(".githooks"), "pre-commit", "#!/bin/sh\n");
    f.git(&["config", "core.hooksPath", ".githooks"]).unwrap();

    let overview = open(&f).hooks().unwrap();
    let hook = overview
        .hooks
        .iter()
        .find(|hook| hook.name == "pre-commit")
        .unwrap();

    assert_eq!(hook.source, Some(HookSource::HooksPath));
    assert_eq!(overview.configured_path.as_deref(), Some(".githooks"));
}

#[test]
fn an_unconfigured_hooks_directory_in_the_tree_is_reported_as_available() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(&f.path().join(".githooks"), "pre-commit", "#!/bin/sh\n");

    let overview = open(&f).hooks().unwrap();

    assert!(overview.configured_path.is_none());
    assert_eq!(overview.available_path.as_deref(), Some(".githooks"));
}

#[test]
fn a_disabled_hook_is_listed_as_disabled_rather_than_missing() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(
        &f.path().join(".git/hooks"),
        "pre-commit.disabled",
        "#!/bin/sh\n",
    );

    let overview = open(&f).hooks().unwrap();
    let hook = overview
        .hooks
        .iter()
        .find(|hook| hook.name == "pre-commit")
        .unwrap();

    assert_eq!(hook.state, HookState::Disabled);
}

#[test]
fn disabling_a_hook_keeps_its_body() {
    let f = test_fixtures::linear(1).unwrap();
    let body = "#!/bin/sh\necho hello\n";
    write_hook(&f.path().join(".git/hooks"), "pre-commit", body);
    let repo = open(&f);

    repo.set_hook_enabled("pre-commit", false).unwrap();

    assert_eq!(repo.read_hook("pre-commit").unwrap(), body);
    assert!(!f.path().join(".git/hooks/pre-commit").exists());
}

#[test]
fn enabling_a_disabled_hook_brings_it_back() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(
        &f.path().join(".git/hooks"),
        "pre-commit.disabled",
        "#!/bin/sh\n",
    );
    let repo = open(&f);

    repo.set_hook_enabled("pre-commit", true).unwrap();

    assert!(f.path().join(".git/hooks/pre-commit").exists());
}

#[test]
fn writing_a_hook_normalises_crlf_so_the_shebang_works() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    repo.write_hook("pre-commit", "#!/bin/sh\r\nexit 0\r\n")
        .unwrap();

    let written = std::fs::read(f.path().join(".git/hooks/pre-commit")).unwrap();
    assert!(!written.contains(&b'\r'), "{written:?}");
}

#[test]
fn a_written_hook_is_executable() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    repo.write_hook("pre-commit", "#!/bin/sh\nexit 0\n")
        .unwrap();

    let hook = repo
        .hooks()
        .unwrap()
        .hooks
        .into_iter()
        .find(|hook| hook.name == "pre-commit")
        .unwrap();
    assert!(hook.executable);
}

#[test]
fn reading_a_hook_that_does_not_exist_is_a_typed_error() {
    let f = test_fixtures::linear(1).unwrap();
    assert!(open(&f).read_hook("pre-commit").is_err());
}

#[test]
fn a_name_that_is_not_a_git_hook_is_refused() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    assert!(repo.write_hook("../../evil.sh", "#!/bin/sh\n").is_err());
    assert!(repo.read_hook("not-a-hook").is_err());
}

#[test]
fn listing_hooks_spawns_no_process() {
    use std::sync::{Arc, Mutex};

    let f = test_fixtures::linear(1).unwrap();
    let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    let repo = RepoHandle::open(f.path()).unwrap().with_journal(Arc::new(
        move |out: git_engine::GitOutput| {
            if let Ok(mut entries) = sink.lock() {
                entries.push(out.command);
            }
        },
    ));

    repo.hooks().unwrap();

    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn a_repository_without_gitattributes_needs_the_eol_rule() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(&f.path().join(".githooks"), "pre-commit", "#!/bin/sh\n");

    assert!(open(&f).needs_eol_rule(".githooks").unwrap());
}

#[test]
fn a_repository_that_already_pins_lf_for_the_hooks_needs_nothing() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(&f.path().join(".githooks"), "pre-commit", "#!/bin/sh\n");
    f.write_file(".gitattributes", ".githooks/** eol=lf\n")
        .unwrap();

    assert!(!open(&f).needs_eol_rule(".githooks").unwrap());
}

#[test]
fn a_rule_for_another_directory_does_not_count() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(&f.path().join(".githooks"), "pre-commit", "#!/bin/sh\n");
    f.write_file(".gitattributes", "scripts/** eol=lf\n")
        .unwrap();

    assert!(open(&f).needs_eol_rule(".githooks").unwrap());
}

#[test]
fn the_eol_rule_can_be_added_without_losing_what_is_there() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitattributes", "*.png binary\n").unwrap();

    open(&f).add_eol_rule(".githooks").unwrap();

    let text = std::fs::read_to_string(f.path().join(".gitattributes")).unwrap();
    assert!(text.contains("*.png binary"), "{text}");
    assert!(text.contains(".githooks/** eol=lf"), "{text}");
}

// A comment saved in cp1251 made the file unreadable as UTF-8, and the rule was written
// over it: every other attribute the team had was gone.
#[test]
fn a_gitattributes_that_is_not_utf8_keeps_its_bytes() {
    let f = test_fixtures::linear(1).unwrap();
    let mut original = b"# \xcf\xf0\xe8\xec\xe5\xf0\n*.png binary\n".to_vec();
    std::fs::write(f.path().join(".gitattributes"), &original).unwrap();

    open(&f).add_eol_rule(".githooks").unwrap();

    original.extend_from_slice(b".githooks/** eol=lf\n");
    assert_eq!(
        std::fs::read(f.path().join(".gitattributes")).unwrap(),
        original
    );
}

#[test]
fn adding_the_rule_twice_does_not_repeat_it() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    repo.add_eol_rule(".githooks").unwrap();
    repo.add_eol_rule(".githooks").unwrap();

    let text = std::fs::read_to_string(f.path().join(".gitattributes")).unwrap();
    assert_eq!(text.matches(".githooks/** eol=lf").count(), 1, "{text}");
}

#[test]
fn every_hook_in_the_active_directory_is_checked_for_the_execution_bit() {
    let f = test_fixtures::linear(1).unwrap();
    write_hook(&f.path().join(".git/hooks"), "pre-commit", "#!/bin/sh\n");

    let overview = open(&f).hooks().unwrap();
    let present: Vec<_> = overview
        .hooks
        .iter()
        .filter(|hook| hook.state != HookState::Missing)
        .collect();

    assert_eq!(present.len(), 1);
}

// A linked worktree has a private git directory, but git runs the hooks from the common
// one. The panel read `<private>/hooks`, which does not exist, and showed every hook
// missing while git kept running them.
#[test]
fn a_linked_worktree_lists_the_hooks_git_runs_there() {
    let f = test_fixtures::linear(1).unwrap();
    let aux = tempfile::tempdir().unwrap();
    let linked = aux.path().join("linked");
    f.git(&[
        "worktree",
        "add",
        "-b",
        "wt",
        &linked.to_string_lossy().replace('\\', "/"),
    ])
    .unwrap();
    write_hook(
        &f.path().join(".git/hooks"),
        "pre-commit",
        "#!/bin/sh\nexit 0\n",
    );

    let overview = RepoHandle::open(&linked).unwrap().hooks().unwrap();
    let hook = overview
        .hooks
        .iter()
        .find(|hook| hook.name == "pre-commit")
        .unwrap();

    assert_eq!(hook.state, HookState::Enabled);
}

#[test]
fn a_hook_that_is_not_utf8_is_refused_instead_of_opened_damaged() {
    let f = test_fixtures::linear(1).unwrap();
    let script = b"#!/bin/sh\n# \xcf\xf0\xe8\xe2\xe5\xf2\n";
    let hook = f.path().join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, script).unwrap();

    assert!(open(&f).read_hook("pre-commit").is_err());
}

#[test]
fn a_hook_changed_since_it_was_opened_is_not_overwritten() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);
    let hook = f.path().join(".git/hooks/pre-commit");
    repo.save_hook("pre-commit", "one\n", Some("")).unwrap();
    assert!(repo.save_hook("pre-commit", "mine\n", Some("")).is_err());
    std::fs::write(&hook, "other\n").unwrap();

    assert!(
        repo.save_hook("pre-commit", "mine\n", Some("one\n"))
            .is_err()
    );
    assert_eq!(std::fs::read(&hook).unwrap(), b"other\n");
    repo.save_hook("pre-commit", "mine\n", Some("other\n"))
        .unwrap();
    assert_eq!(std::fs::read(&hook).unwrap(), b"mine\n");
}

#[test]
fn saving_a_disabled_hook_checks_the_script_the_editor_opened() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);
    repo.write_hook("pre-commit", "one\n").unwrap();
    repo.set_hook_enabled("pre-commit", false).unwrap();
    let disabled = f.path().join(".git/hooks/pre-commit.disabled");

    assert!(
        repo.save_hook("pre-commit", "mine\n", Some("zero\n"))
            .is_err()
    );
    assert_eq!(std::fs::read(&disabled).unwrap(), b"one\n");

    repo.save_hook("pre-commit", "mine\n", Some("one\n"))
        .unwrap();
    assert!(!disabled.exists());
    assert_eq!(repo.read_hook("pre-commit").unwrap(), "mine\n");
}

#[cfg(windows)]
#[test]
fn a_hidden_hook_is_saved_and_stays_hidden() {
    use std::os::windows::fs::MetadataExt as _;
    const HIDDEN: u32 = 0x2;
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);
    repo.save_hook("pre-commit", "one, and longer\n", Some(""))
        .unwrap();
    let hook = f.path().join(".git/hooks/pre-commit");
    let hidden = std::process::Command::new("attrib")
        .arg("+H")
        .arg(&hook)
        .status()
        .unwrap();
    assert!(hidden.success());

    repo.save_hook("pre-commit", "two\n", Some("one, and longer\n"))
        .unwrap();

    assert_eq!(std::fs::read(&hook).unwrap(), b"two\n");
    assert_ne!(hook.metadata().unwrap().file_attributes() & HIDDEN, 0);
}

#[test]
fn a_hook_linked_under_another_name_is_saved_there_too() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);
    repo.save_hook("pre-commit", "one\n", Some("")).unwrap();
    let shared = f.path().join("shared-hook");
    std::fs::hard_link(f.path().join(".git/hooks/pre-commit"), &shared).unwrap();

    repo.save_hook("pre-commit", "two\n", Some("one\n"))
        .unwrap();

    assert_eq!(std::fs::read(&shared).unwrap(), b"two\n");
}

// A tool installs its own hook after the user had turned theirs off.
#[test]
fn a_hook_that_exists_twice_loses_neither_script() {
    let f = test_fixtures::linear(1).unwrap();
    let on = f.path().join(".git/hooks/pre-commit");
    let off = f.path().join(".git/hooks/pre-commit.disabled");
    std::fs::create_dir_all(on.parent().unwrap()).unwrap();
    std::fs::write(&on, "tool\n").unwrap();
    std::fs::write(&off, "mine\n").unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let read = |path: &std::path::Path| std::fs::read_to_string(path).unwrap();

    for enabled in [false, true] {
        let err = repo.set_hook_enabled("pre-commit", enabled).unwrap_err();
        assert!(err.to_string().contains("pre-commit.disabled"), "{err}");
        assert_eq!((read(&on), read(&off)), ("tool\n".into(), "mine\n".into()));
    }
    repo.save_hook("pre-commit", "edited\n", Some("tool\n"))
        .unwrap();
    assert_eq!(
        (read(&on), read(&off)),
        ("edited\n".into(), "mine\n".into())
    );
}
