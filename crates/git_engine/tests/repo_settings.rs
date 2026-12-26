// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Repository ▸ Settings (#42): the repository's own values, and what applies without them.

use git_engine::{GitError, REPO_SETTING_KEYS, RepoHandle, RepoSetting, RepoSettingChange};

fn open(f: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(f.path()).unwrap()
}

fn setting(f: &test_fixtures::Fixture, key: &str) -> RepoSetting {
    open(f)
        .repo_settings()
        .into_iter()
        .find(|entry| entry.key == key)
        .unwrap_or_else(|| panic!("{key} is not offered"))
}

fn change(key: &str, value: Option<&str>) -> RepoSettingChange {
    RepoSettingChange {
        key: key.to_owned(),
        value: value.map(str::to_owned),
    }
}

fn local_config(f: &test_fixtures::Fixture, key: &str) -> Option<String> {
    f.git(&["config", "--local", "--get", key])
        .ok()
        .map(|value| value.trim().to_owned())
}

/// What git itself answers outside any repository: the user's and the system's config.
fn global_value(key: &str) -> Option<String> {
    let outside = tempfile::TempDir::new().unwrap();
    let output = test_fixtures::user_git_command(outside.path())
        .env("GIT_CEILING_DIRECTORIES", outside.path().parent().unwrap())
        .args(["config", "--get", key])
        .output()
        .unwrap();
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[test]
fn every_offered_key_is_answered_once() {
    let f = test_fixtures::linear(1).unwrap();
    let keys: Vec<String> = open(&f)
        .repo_settings()
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    assert_eq!(keys, REPO_SETTING_KEYS);
}

#[test]
fn a_value_in_the_repository_config_is_local() {
    let f = test_fixtures::linear(1).unwrap();
    assert_eq!(
        setting(&f, "user.name").local.as_deref(),
        Some(test_fixtures::AUTHOR_NAME)
    );
}

#[test]
fn a_key_the_repository_does_not_set_has_no_local_value() {
    let f = test_fixtures::linear(1).unwrap();
    assert_eq!(setting(&f, "push.default").local, None);
}

/// The inherited value is the one without the repository: the fixture sets `user.name`
/// locally, and that must not be reported as if it came from the user's own config.
#[test]
fn the_inherited_value_is_what_applies_without_the_repository() {
    let f = test_fixtures::linear(1).unwrap();
    assert_eq!(
        setting(&f, "user.name").inherited,
        global_value("user.name")
    );
}

#[test]
fn keys_are_matched_whatever_their_case() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["config", "--local", "commit.gpgSign", "true"])
        .unwrap();
    assert_eq!(setting(&f, "commit.gpgSign").local.as_deref(), Some("true"));
}

#[test]
fn a_change_is_written_to_the_repository_config() {
    let f = test_fixtures::linear(1).unwrap();

    open(&f)
        .write_repo_settings(&[
            change("push.default", Some("simple")),
            change("cogit.tagGroupSeparator", Some("-")),
        ])
        .unwrap();

    assert_eq!(local_config(&f, "push.default").as_deref(), Some("simple"));
    assert_eq!(
        local_config(&f, "cogit.tagGroupSeparator").as_deref(),
        Some("-")
    );
    assert_eq!(setting(&f, "push.default").local.as_deref(), Some("simple"));
}

#[test]
fn no_value_removes_the_key_so_the_inherited_one_applies() {
    let f = test_fixtures::linear(1).unwrap();

    open(&f)
        .write_repo_settings(&[change("user.name", None)])
        .unwrap();

    assert_eq!(local_config(&f, "user.name"), None);
    assert_eq!(setting(&f, "user.name").local, None);
}

#[test]
fn removing_a_key_that_is_not_there_is_not_an_error() {
    let f = test_fixtures::linear(1).unwrap();
    open(&f)
        .write_repo_settings(&[change("push.followTags", None)])
        .unwrap();
}

/// The dialog writes what it offers and nothing else: `core.hooksPath` is not a setting.
#[test]
fn a_key_the_dialog_does_not_offer_is_refused_and_nothing_is_written() {
    let f = test_fixtures::linear(1).unwrap();

    let refused = open(&f).write_repo_settings(&[
        change("push.default", Some("simple")),
        change("core.hooksPath", Some("elsewhere")),
    ]);

    assert!(
        matches!(refused, Err(GitError::InvalidState(_))),
        "{refused:?}"
    );
    assert_eq!(local_config(&f, "push.default"), None);
    assert_eq!(local_config(&f, "core.hooksPath"), None);
}

#[test]
fn a_value_that_starts_with_a_dash_is_written_as_a_value() {
    let f = test_fixtures::linear(1).unwrap();
    open(&f)
        .write_repo_settings(&[change("cogit.tagGroupSeparator", Some("-"))])
        .unwrap();
    assert_eq!(
        setting(&f, "cogit.tagGroupSeparator").local.as_deref(),
        Some("-")
    );
}

/// Fetch and Pull ▸ Initialize new submodules is Cogit's own and read before a pull.
#[test]
fn init_new_submodules_is_off_unless_the_repository_says_so() {
    let f = test_fixtures::linear(1).unwrap();
    assert!(!open(&f).wants_new_submodules());

    open(&f)
        .write_repo_settings(&[change("cogit.initNewSubmodules", Some("true"))])
        .unwrap();

    assert!(open(&f).wants_new_submodules());
}

// git prints every key lowercased and matches the pattern case by case: no camelCase key
// (`push.followTags`, `commit.gpgSign`...) ever had a scope to show.
#[test]
fn a_camel_case_setting_says_where_it_comes_from() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["config", "push.followTags", "true"]).unwrap();
    let repo = git_engine::RepoHandle::open(f.path()).unwrap();

    let settings = repo.repo_settings();

    let follow = settings
        .iter()
        .find(|setting| setting.key == "push.followTags")
        .unwrap();
    assert_eq!(follow.scope.as_deref(), Some("local"));
}

// What git itself answers is the measure: an included file and the last of two values too.
#[test]
fn a_setting_names_the_place_git_names() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["config", "user.name", "First"]).unwrap();
    std::fs::write(
        f.path().join(".git/extra.inc"),
        "[fetch]\n\tprune = true\n[user]\n\tname = Included\n",
    )
    .unwrap();
    f.git(&["config", "include.path", "extra.inc"]).unwrap();
    f.git(&["config", "http.https://example.com/.proxy", "http://other"])
        .unwrap();
    let settings = open(&f).repo_settings();
    for key in ["fetch.prune", "user.name", "user.email", "http.proxy"] {
        let asked = f
            .git(&[
                "config",
                "--show-scope",
                "--show-origin",
                "-z",
                "--get",
                key,
            ])
            .unwrap_or_default();
        let mut fields = asked.split('\0');
        let expected = fields.next().filter(|scope| !scope.is_empty());
        let found = settings.iter().find(|each| each.key == key).unwrap();
        assert_eq!(found.scope.as_deref(), expected, "{key}");
        assert_eq!(
            found.origin.as_deref(),
            expected.and(fields.next()),
            "{key}"
        );
    }
}

// F-942: the repository's own proxy and TLS keys, over what the user's config says.
#[test]
fn proxy_and_tls_are_set_and_unset_in_the_repository() {
    let f = test_fixtures::linear(1).unwrap();

    open(&f)
        .write_repo_settings(&[
            change("http.proxy", Some("http://proxy.corp:3128")),
            change("http.sslverify", Some("false")),
            change("http.sslCAInfo", Some("C:/certs/corp.pem")),
        ])
        .unwrap();

    assert_eq!(
        local_config(&f, "http.proxy").as_deref(),
        Some("http://proxy.corp:3128")
    );
    assert_eq!(
        setting(&f, "http.sslVerify").local.as_deref(),
        Some("false")
    );
    assert_eq!(
        setting(&f, "http.sslCAInfo").local.as_deref(),
        Some("C:/certs/corp.pem")
    );

    open(&f)
        .write_repo_settings(&[change("http.proxy", None)])
        .unwrap();
    assert_eq!(local_config(&f, "http.proxy"), None);
}

#[test]
fn no_issue_tracker_anywhere_is_an_empty_list() {
    let f = test_fixtures::linear(1).unwrap();
    assert_eq!(open(&f).issue_trackers(), Vec::new());
}

#[test]
fn tortoisegit_s_file_is_read_with_its_escapes() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(
        ".tgitconfig",
        r#"[bugtraq]
	url = https://tracker.example/issue/%BUGID%
	logregex = "[Ii]ssues?:?(\\s*#\\d+)+\n(\\d+)"
	message = Issue: %BUGID%
"#,
    )
    .unwrap();

    let found = open(&f).issue_trackers();

    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].origin, ".tgitconfig");
    assert_eq!(
        found[0].url.as_deref(),
        Some("https://tracker.example/issue/%BUGID%")
    );
    assert_eq!(
        found[0].log_regex.as_deref(),
        Some("[Ii]ssues?:?(\\s*#\\d+)+\n(\\d+)")
    );
    assert_eq!(found[0].message.as_deref(), Some("Issue: %BUGID%"));
}

#[test]
fn cogit_s_own_rule_comes_before_git_config_and_tortoisegit() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".tgitconfig", "[bugtraq]\n\turl = https://t/%BUGID%\n")
        .unwrap();
    f.git(&["config", "bugtraq.url", "https://c/%BUGID%"])
        .unwrap();
    f.git(&["config", "bugtraq.logregex", r"#(\d+)"]).unwrap();
    let repo = open(&f);
    repo.write_repo_settings(&[
        change("cogit.issuePattern", Some(r"[A-Z]+-\d+")),
        change("cogit.issueUrl", Some("https://jira/browse/%BUGID%")),
    ])
    .unwrap();

    let found = open(&f).issue_trackers();

    let origins: Vec<&str> = found.iter().map(|each| each.origin.as_str()).collect();
    assert_eq!(origins, ["cogit", "config", ".tgitconfig"]);
    assert_eq!(found[0].log_regex.as_deref(), Some(r"[A-Z]+-\d+"));
    assert_eq!(found[0].message, None);
    assert_eq!(found[1].log_regex.as_deref(), Some(r"#(\d+)"));
}

#[test]
fn the_hosting_provider_is_kept_in_the_repository() {
    let f = test_fixtures::linear(1).unwrap();

    open(&f)
        .write_repo_settings(&[change("cogit.hostingProvider", Some("bitbucket-server"))])
        .unwrap();

    assert_eq!(
        setting(&f, "cogit.hostingProvider").local.as_deref(),
        Some("bitbucket-server")
    );
}

#[test]
fn single_tag_patterns_win_over_group_captures() {
    let f = test_fixtures::linear(1).unwrap();
    for tag in ["v1.0", "v2.0", "alpha"] {
        f.git(&["tag", tag]).unwrap();
    }
    open(&f)
        .write_repo_settings(&[
            change("cogit.tagGroupPatterns", Some("^zzz;^v([0-9]+)")),
            change("cogit.tagSinglePatterns", Some("^v2")),
        ])
        .unwrap();
    let tags = open(&f).tags().unwrap();
    let group = |name| {
        tags.iter()
            .find(|t| t.name == name)
            .unwrap()
            .group
            .as_deref()
    };
    assert_eq!(group("v1.0"), Some("1"));
    assert_eq!(group("v2.0"), Some(""));
    assert_eq!(group("alpha"), None);
    assert!(
        open(&f)
            .write_repo_settings(&[change("cogit.tagGroupPatterns", Some("["))])
            .is_err()
    );
}

#[test]
fn warn_only_for_recursive_checkout_across_a_gitmodules_change() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join(".gitmodules"), "").unwrap();
    f.git(&["add", ".gitmodules"]).unwrap();
    f.git(&["commit", "-m", "add modules"]).unwrap();
    f.git(&["config", "submodule.recurse", "false"]).unwrap();
    assert!(!open(&f).checkout_changes_modules("HEAD~1").unwrap());
    f.git(&["config", "submodule.recurse", "true"]).unwrap();
    assert!(open(&f).checkout_changes_modules("HEAD~1").unwrap());
    assert!(!open(&f).checkout_changes_modules("HEAD").unwrap());
}
