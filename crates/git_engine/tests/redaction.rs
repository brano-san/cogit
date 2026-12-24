use git_engine::redact_command;

#[test]
fn an_ordinary_command_is_untouched() {
    assert_eq!(
        redact_command(&["status", "--porcelain"]),
        "git status --porcelain"
    );
}

#[test]
fn an_authorization_header_is_hidden() {
    let line = redact_command(&[
        "-c",
        "http.extraHeader=Authorization: Basic c2VjcmV0",
        "push",
    ]);

    assert!(!line.contains("c2VjcmV0"), "{line}");
    assert!(line.contains("http.extraHeader="), "{line}");
}

#[test]
fn split_header_settings_hide_only_the_value_and_url_credentials() {
    let args = [
        "config",
        "HTTP.https://token@host/repo.ExtraHeader",
        "Authorization: Bearer synthetic",
        "next",
    ];
    assert_eq!(
        redact_command(&args),
        "git config HTTP.https://<redacted>@host/repo.ExtraHeader <redacted> next"
    );
    assert_eq!(
        redact_command(&["config", "http.extraHeader", "X-Token: synthetic"]),
        "git config http.extraHeader <redacted>"
    );
    assert_eq!(
        redact_command(&["add", "--", "a.extraHeader", "other"]),
        "git add -- a.extraHeader other"
    );
}

#[test]
fn split_config_keys_can_contain_assignment_like_url_paths() {
    let key = "http.https://host/project.proxy=v1.extraHeader";
    let value = "Authorization: Bearer synthetic";
    for args in [
        vec!["config", key, value],
        vec!["config", "--local", "--", key, value],
        vec!["-C", "folder", "config", "set", key, value],
    ] {
        assert!(redact_command(&args).ends_with(&format!("{key} <redacted>")));
    }
    let inline = format!("{key}={value}");
    assert!(!redact_command(&["-c", &inline, "fetch"]).contains("synthetic"));
    let words = ["git", "-c", "a.b=c", "config", "--", key, value];
    assert_eq!(
        git_engine::redact_words(&words),
        format!("git -c a.b=c config -- {key} <redacted>")
    );
}

#[test]
fn config_key_names_in_path_lists_do_not_hide_the_next_path() {
    assert_eq!(
        redact_command(&["add", "--", "http.extraHeader", "invoice.txt"]),
        "git add -- http.extraHeader invoice.txt"
    );
    assert_eq!(
        redact_command(&["add", "--", "config", "http.proxy", "a:b@c"]),
        "git add -- config http.proxy a:b@c"
    );
}

#[test]
fn inline_settings_hide_credentials_in_the_key_as_well_as_the_value() {
    assert_eq!(
        redact_command(&["-c", "http.extraHeader=X: a.extraHeader", "fetch"]),
        "git -c http.extraHeader=<redacted> fetch"
    );
    assert_eq!(
        redact_command(&["-c", "http.https://host/a=b.extraHeader=X: v", "fetch"]),
        "git -c http.https://host/a=b.extraHeader=<redacted> fetch"
    );
    for (setting, expected) in [
        (
            "extraHeader=Authorization: Basic synthetic",
            "extraHeader=<redacted>",
        ),
        ("proxy=user:synthetic@proxy", "proxy=user:<redacted>@proxy"),
    ] {
        let arg = format!("http.https://user:synthetic@host/.{setting}");
        assert_eq!(
            redact_command(&["-c", &arg, "fetch"]),
            format!("git -c http.https://user:<redacted>@host/.{expected} fetch")
        );
    }
}

#[test]
fn a_password_inside_a_remote_url_is_hidden() {
    let line = redact_command(&["push", "https://user:ghp_deadbeef@github.com/o/r.git"]);

    assert!(!line.contains("ghp_deadbeef"), "{line}");
    assert!(line.contains("github.com/o/r.git"), "{line}");
    assert!(line.contains("user"), "{line}");
}

#[test]
fn a_url_without_credentials_is_left_alone() {
    let url = "https://github.com/o/r.git";
    assert!(redact_command(&["push", url]).contains(url));
}

#[test]
fn a_colon_in_a_refspec_is_not_mistaken_for_a_password() {
    let line = redact_command(&["push", "origin", "HEAD:refs/heads/main"]);
    assert!(line.contains("HEAD:refs/heads/main"), "{line}");
}

#[test]
fn an_ssh_url_with_a_colon_is_left_alone() {
    let url = "git@github.com:owner/repo.git";
    assert!(redact_command(&["remote", "add", "origin", url]).contains(url));
}

#[test]
fn only_an_https_remote_gets_a_token() {
    assert!(git_engine::wants_auth("https://github.com/o/r.git"));
    assert!(git_engine::wants_auth("HTTPS://github.com/o/r.git"));
    assert!(!git_engine::wants_auth("git@github.com:o/r.git"));
    assert!(!git_engine::wants_auth("ssh://git@github.com/o/r.git"));
    assert!(!git_engine::wants_auth("/srv/git/r.git"));
}

// Redaction cut at the first `@`, so a password containing one kept its tail in the
// journal, the log file and the error dialog.
#[test]
fn a_password_with_an_at_sign_is_hidden_whole() {
    let line = redact_command(&["push", "https://user:p@ss@github.com/o/r.git"]);

    assert!(!line.contains("ss@"), "{line}");
    assert!(line.contains("user:"), "{line}");
    assert!(line.contains("@github.com/o/r.git"), "{line}");
}

#[test]
fn a_password_with_an_at_sign_is_hidden_whole_in_git_output_too() {
    let text = git_engine::output_text::redact_secrets(
        "fatal: unable to access 'https://user:p@ss@github.com/o/r.git/'",
    );

    assert!(!text.contains("ss@"), "{text}");
    assert!(text.contains("@github.com/o/r.git/"), "{text}");
}

// GitHub's own form for a token in a URL has no user: `https://<token>@github.com/…`.
#[test]
fn a_token_alone_before_the_host_is_hidden() {
    let line = redact_command(&[
        "subtree",
        "push",
        "--prefix=lib",
        "https://ghp_deadbeef@github.com/o/r.git",
        "main",
    ]);

    assert!(!line.contains("ghp_deadbeef"), "{line}");
    assert!(line.contains("@github.com/o/r.git"), "{line}");
}

#[test]
fn a_token_alone_before_the_host_is_hidden_in_git_output_too() {
    let text = git_engine::output_text::redact_secrets(
        "git push using:  https://ghp_deadbeef@github.com/o/r.git main\n",
    );

    assert!(!text.contains("ghp_deadbeef"), "{text}");
    assert!(text.contains("@github.com/o/r.git main"), "{text}");
}

#[test]
fn the_user_of_an_ssh_url_is_not_a_secret() {
    let url = "ssh://git@github.com/o/r.git";
    assert!(redact_command(&["push", url]).contains(url));
    assert!(git_engine::output_text::redact_secrets(url).contains(url));
}

#[test]
fn an_argument_with_spaces_or_a_quote_is_written_as_sh_reads_it() {
    assert_eq!(
        redact_command(&["commit", "-m", "it's ok", "a b", ""]),
        r"git commit -m 'it'\''s ok' 'a b' ''"
    );
}

// F-942: git takes a proxy without a scheme, so its password has no `://` to be found by.
#[test]
fn a_proxy_password_is_hidden_with_or_without_a_scheme() {
    for value in [
        "user:s3cret@proxy.example.com:8080",
        "http://user:s3cret@proxy.example.com:8080",
        "socks5://user:s3cret@proxy.example.com:1080",
    ] {
        for key in [
            "http.proxy",
            "http.https://example.com/.proxy",
            "remote.origin.proxy",
        ] {
            let line = redact_command(&["config", "--global", "--replace-all", "--", key, value]);
            assert!(!line.contains("s3cret"), "{line}");
            assert!(line.contains("user:"), "{line}");
            assert!(line.contains("proxy.example.com"), "{line}");
        }
        let line = redact_command(&["-c", &format!("http.proxy={value}"), "fetch"]);
        assert!(!line.contains("s3cret"), "{line}");
    }
}

#[test]
fn a_proxy_without_credentials_and_other_values_are_left_alone() {
    let line = redact_command(&["config", "http.proxy", "proxy.example.com:8080"]);
    assert!(
        line.ends_with("http.proxy proxy.example.com:8080"),
        "{line}"
    );
    let line = redact_command(&["add", "--", "a.proxy", "b:c@d"]);
    assert!(line.ends_with("b:c@d"), "{line}");
}
