//! Redaction never panics, keeps every line, and hides a password or token in a URL
//! whatever surrounds it (INV-05; as `crates/git_engine/tests/redaction_properties.rs`).
#![no_main]

use arbitrary::Arbitrary;
use git_engine::output_text::redact_secrets;
use git_engine::{redact_arg, redact_command, redact_words};
use libfuzzer_sys::fuzz_target;

const SECRET: &str = "QZXJ7SECRETW9";

#[derive(Debug, Arbitrary)]
struct Input {
    text: String,
    before: String,
    after: String,
    scheme: String,
    user: Option<String>,
    host: String,
    path: String,
}

/// Keeps what can stand in that part of a URL; drops case so the secret cannot form.
fn part(text: &str, banned: &[char]) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !banned.contains(c) && !c.is_control())
        .collect::<String>()
        .to_lowercase()
}

fuzz_target!(|input: Input| {
    let shown = redact_secrets(&input.text);
    assert_eq!(
        shown.matches('\n').count(),
        input.text.matches('\n').count()
    );
    let words: Vec<&str> = input.text.split(' ').collect();
    let _ = (
        redact_words(&words),
        redact_command(&words),
        redact_arg(&input.text),
    );

    let scheme = part(&input.scheme, &[':', '/', '@', '"', '\'']);
    let host = part(&input.host, &[':', '/', '@', '"', '\'']);
    let path = part(&input.path, &['"', '\'']);
    let url = match input
        .user
        .as_deref()
        .map(|user| part(user, &[':', '/', '@', '"', '\'']))
    {
        Some(user) => format!("{scheme}://{user}:{SECRET}@{host}/{path}"),
        None if scheme.ends_with("http") || scheme.ends_with("https") => {
            format!("{scheme}://{SECRET}@{host}/{path}")
        }
        None => return,
    };
    let before = input.before.replace(['\n', '\r'], " ").to_lowercase();
    let after = input.after.replace(['\n', '\r'], " ").to_lowercase();
    let line = format!("{before} {url} {after}\n");
    let shown = redact_secrets(&line);
    assert!(!shown.contains(SECRET), "{line:?} -> {shown:?}");
    for shown in [
        redact_command(&["clone", &url]),
        redact_words(&["fetch", &url]),
        redact_arg(&url),
    ] {
        assert!(!shown.contains(SECRET), "{url:?} -> {shown:?}");
    }
});
