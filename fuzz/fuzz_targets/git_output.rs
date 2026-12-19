//! What Cogit reads from git and from the user's files never panics on arbitrary input:
//! numstat, `git --version`, a mailmap, a tool preset, an SSH prompt, encoded output, an
//! editable file, a remote URL.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let _ = git_engine::parse_numstat(&text);
    let _ = git_engine::parse_git_version(&text);
    let _ = git_engine::Mailmap::parse(data);
    let _ = git_engine::parse_preset(&text);
    let _ = git_engine::read_prompt(&text);
    let _ = git_engine::output_text::decode(data);
    let _ = git_engine::editable::decode(data);
    let _ = hosting::RemoteRef::parse(&text);
});
