// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A password, a token or an authorization header never survives redaction (INV-05),
//! whatever text surrounds it: the checks of the `redact` fuzz target (fuzz/), on stable.

use git_engine::output_text::redact_secrets;
use git_engine::{redact_arg, redact_command, redact_words};
use proptest::prelude::*;

/// Upper case and digits only: the surrounding text is lower case, so it never holds one.
fn secret() -> impl Strategy<Value = String> {
    "[A-Z][A-Z0-9]{7,15}"
}

fn words() -> impl Strategy<Value = String> {
    "[a-z0-9 .,:/=@\"'#-]{0,24}"
}

fn url(secret: &str, user: Option<&str>, scheme: &str, host: &str, path: &str) -> String {
    match user {
        Some(user) => format!("{scheme}://{user}:{secret}@{host}/{path}"),
        None => format!("{scheme}://{secret}@{host}/{path}"),
    }
}

fn scheme() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec!["https", "http", "HTTPS", "ssh", "git", "ftp"])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn a_url_password_never_reaches_the_output(
        secret in secret(),
        user in "[a-z][a-z0-9._-]{0,8}",
        scheme in scheme(),
        host in "[a-z][a-z0-9.-]{0,12}(:[0-9]{1,5})?",
        path in "[a-z0-9/._-]{0,16}",
        before in words(),
        after in words(),
    ) {
        let url = url(&secret, Some(&user), scheme, &host, &path);
        let line = format!("{before} {url} {after}\n");
        let shown = redact_secrets(&line);
        prop_assert!(!shown.contains(&secret), "{line:?} -> {shown:?}");
        for shown in [redact_command(&["clone", &url, "dir"]), redact_words(&["fetch", &url]), redact_arg(&url)] {
            prop_assert!(!shown.contains(&secret), "{url:?} -> {shown:?}");
        }
    }

    #[test]
    fn an_http_token_before_the_host_never_reaches_the_output(
        secret in secret(),
        scheme in prop::sample::select(vec!["https", "http", "HTTP"]),
        host in "[a-z][a-z0-9.-]{0,12}",
        path in "[a-z0-9/._-]{0,16}",
        before in words(),
        after in words(),
    ) {
        let url = url(&secret, None, scheme, &host, &path);
        let shown = redact_secrets(&format!("{before} {url} {after}\n"));
        prop_assert!(!shown.contains(&secret), "{url:?} -> {shown:?}");
        prop_assert!(!redact_command(&["push", &url]).contains(&secret));
    }

    #[test]
    fn an_authorization_header_never_reaches_the_output(
        secret in secret(),
        kind in prop::sample::select(vec!["Basic", "Bearer", "token", ""]),
        name in prop::sample::select(vec!["Authorization", "authorization", "AUTHORIZATION", "Proxy-Authorization"]),
        lead in prop::sample::select(vec!["", "> ", "< ", "header: "]),
        before in words(),
    ) {
        let header = format!("{name}: {kind} {secret}");
        let output = format!("{before}\n{lead}{header}\n");
        let shown = redact_secrets(&output);
        prop_assert!(!shown.contains(&secret), "{output:?} -> {shown:?}");
        let shown = redact_command(&["-c", &format!("http.extraHeader={header}"), "fetch"]);
        prop_assert!(!shown.contains(&secret), "{shown:?}");
        let shown = redact_command(&["config", "http.extraHeader", &header]);
        prop_assert!(!shown.contains(&secret), "{shown:?}");
    }

    #[test]
    fn redaction_never_panics_and_keeps_lines(
        text in prop_oneof![
            "\\PC{0,200}",
            "((proxy-)?authorization:|remote:|token=|https://|[a-z@:/= \t\r\n]){0,40}",
        ],
    ) {
        let shown = redact_secrets(&text);
        prop_assert_eq!(shown.matches('\n').count(), text.matches('\n').count());
        let words: Vec<&str> = text.split(' ').collect();
        let _ = redact_words(&words);
    }
}

#[test]
fn an_authorization_header_without_a_value_stays_as_it_is() {
    for text in [
        "authorization:\n",
        "Authorization: \r\n",
        "remote:\r\r\rauthorization:\nut.\n",
        "> Proxy-Authorization: \t",
    ] {
        assert_eq!(redact_secrets(text), text);
    }
}
