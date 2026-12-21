//! What git and its hooks actually print, made fit to show and to paste into a bug
//! report: no colour codes, no hundred redraws of one progress line, no credentials.
//!
//! Everything else is left byte for byte. The output of a compiler or a test runner is
//! only readable with its own indentation and blank lines (INV-05).

/// `ESC [ … final-byte`, plus the two-character sequences git occasionally emits.
#[must_use]
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    visible_chars(text, |_, c| out.push(c));
    out
}

fn visible_chars(text: &str, mut emit: impl FnMut(usize, char)) {
    let mut chars = text.char_indices().peekable();

    while let Some((at, ch)) = chars.next() {
        if ch != '\u{1b}' {
            emit(at, ch);
            continue;
        }
        match chars.next().map(|(_, ch)| ch) {
            // CSI: parameters and intermediates, then one byte in @..~ ends it.
            Some('[') => {
                for (_, next) in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            // OSC: runs until BEL or ESC \.
            Some(']') => {
                while let Some((_, next)) = chars.next() {
                    if next == '\u{7}' {
                        break;
                    }
                    if next == '\u{1b}' && matches!(chars.peek(), Some((_, '\\'))) {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

/// A progress line is rewritten in place with `\r`; only its last state is worth keeping.
#[must_use]
pub fn collapse_progress(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_owned();
    }

    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (body, ending) = match line.strip_suffix('\n') {
            Some(body) => (body, "\n"),
            None => (line, ""),
        };
        // `\r\n` is a line ending, not a redraw: keep the body whole.
        let body = body.strip_suffix('\r').unwrap_or(body);
        let last = body.rsplit('\r').next().unwrap_or(body);
        out.push_str(last);
        out.push_str(ending);
    }
    out
}

const HIDDEN: &str = "***";

/// Credentials that turn up in what git prints back: the remote URL it could not read,
/// a header it echoed, an environment dump from a hook.
#[must_use]
pub fn redact_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let safe;
        let line = if line.contains("://") {
            safe = redact_urls(line);
            &safe
        } else {
            line
        };
        if let Some((start, end)) = header_value_at(line) {
            out.push_str(&line[..start]);
            out.push_str(HIDDEN);
            out.push_str(&line[end..]);
        } else if let Some(name) = secret_assignment(line) {
            out.push_str(name);
            out.push('=');
            out.push_str(HIDDEN);
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

/// Whether the scheme (or what ends in it, `url=https`) is HTTP, where a user alone before
/// the host is a token.
fn is_http(scheme: &str) -> bool {
    let lower = scheme.to_ascii_lowercase();
    lower.ends_with("http") || lower.ends_with("https")
}

/// What follows `scheme://`, its password (over HTTP also a lone token, GitHub's form) as
/// `hidden`; an SSH user is no secret. One rule for command lines and output (INV-05).
pub(crate) fn redact_authority(scheme: &str, address: &str, hidden: &str) -> Option<String> {
    let (start, end) = authority_secret(scheme, address)?;
    Some(format!("{}{hidden}{}", &address[..start], &address[end..]))
}

fn authority_secret(scheme: &str, address: &str) -> Option<(usize, usize)> {
    // The host follows the last `@` before the path: a password may contain one.
    let (authority, _) = address.split_at(address.find('/').unwrap_or(address.len()));
    let (credentials, _) = authority.rsplit_once('@')?;
    match credentials.split_once(':') {
        Some((user, _)) => Some((user.len() + 1, credentials.len())),
        None if is_http(scheme) => Some((0, credentials.len())),
        None => None,
    }
}

/// `scheme://user:secret@host` and `http(s)://token@host`, anywhere in the line.
fn redact_urls(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;

    while let Some(at) = rest.find("://") {
        let (before, tail) = rest.split_at(at + 3);
        let end = tail
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
            .unwrap_or(tail.len());
        let (address, after) = tail.split_at(end);

        out.push_str(before);
        match redact_authority(&before[..at], address, HIDDEN) {
            Some(safe) => out.push_str(&safe),
            None => out.push_str(address),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// What an echoed header follows: git's `remote:`, curl's `>`/`<`, a trace's `Send
/// header:`, an `http.extraHeader` setting. After anything else it is a word in a sentence.
const HEADER_LEADS: &[&str] = &["remote:", ">", "<", "header:", "extraheader="];

/// The byte range of the value after an `Authorization:` or `Proxy-Authorization:` header.
fn header_value_at(line: &str) -> Option<(usize, usize)> {
    if !line.contains(':') || !line.contains(['z', 'Z']) {
        return None;
    }
    let lower = line.to_ascii_lowercase();
    let (at, _) = lower.match_indices("authorization:").find(|(at, _)| {
        let name = lower[..*at].strip_suffix("proxy-").unwrap_or(&lower[..*at]);
        let lead = name.trim_end();
        lead.is_empty() || HEADER_LEADS.iter().any(|mark| lead.ends_with(mark))
    })?;
    let value = at + "authorization:".len();
    let end = line.len() - line[value..].len() + line[value..].trim_end().len();
    Some((
        value + (line[value..].len() - line[value..].trim_start().len()),
        end,
    ))
}

const SECRET_WORDS: &[&str] = &[
    "token",
    "password",
    "passwd",
    "passphrase",
    "secret",
    "apikey",
    "api_key",
];

/// `NAME=value` in an environment or config dump, where the name says the value is a
/// secret. A name with spaces or a `/` is a sentence or a URL, not a variable.
fn secret_assignment(line: &str) -> Option<&str> {
    let (name, _) = line.split_once('=')?;
    let bare = name.trim_start();
    let bare = bare.strip_prefix("remote:").unwrap_or(bare).trim_start();
    let bare = ["export ", "declare -x "]
        .iter()
        .find_map(|prefix| bare.strip_prefix(prefix))
        .unwrap_or(bare);
    let is_variable = bare.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && bare
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    if !is_variable {
        return None;
    }
    let lower = bare.to_ascii_lowercase();
    SECRET_WORDS
        .iter()
        .any(|word| lower.contains(word))
        .then_some(name)
}

pub(crate) fn capture(text: &str) -> String {
    if !text.contains(['\r', '\x1b']) {
        return redact_secrets(text);
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive(['\r', '\n']) {
        let body = line.trim_end_matches(['\r', '\n']);
        if body.contains('\x1b') {
            let raw = redact_urls(body);
            let plain = strip_ansi(&raw);
            let mut hidden = Vec::new();
            if let Some(range) = header_value_at(&plain) {
                hidden.push(range);
            } else if let Some(name) = secret_assignment(&plain) {
                hidden.push((name.len() + 1, plain.len()));
            } else {
                for (i, _) in plain.match_indices("://") {
                    let start = i + 3;
                    let address = plain[start..]
                        .split(['/', ' ', '\t', '"', '\''])
                        .next()
                        .unwrap_or_default();
                    if let Some((a, b)) = authority_secret(&plain[..i], address) {
                        hidden.push((start + a, start + b));
                    }
                }
            }
            let mut ranges = hidden.into_iter().filter(|(a, b)| a < b).peekable();
            let (mut cursor, mut offset) = (0, 0);
            visible_chars(&raw, |at, ch| {
                if let Some(&(start, end)) = ranges.peek() {
                    if offset == start {
                        out.push_str(&raw[cursor..at]);
                        out.push_str(HIDDEN);
                    }
                    if offset + ch.len_utf8() == end {
                        cursor = at + ch.len_utf8();
                        ranges.next();
                    }
                }
                offset += ch.len_utf8();
            });
            out.push_str(&raw[cursor..]);
        } else {
            out.push_str(&redact_secrets(body));
        }
        out.push_str(&line[body.len()..]);
    }
    out
}

/// Colour off, redraws collapsed, credentials hidden. Everything else untouched.
#[must_use]
pub fn normalise(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let plain = text.contains('\u{1b}').then(|| strip_ansi(text));
    let text = plain.as_deref().unwrap_or(text);
    let last = text.contains('\r').then(|| collapse_progress(text));
    redact_secrets(last.as_deref().unwrap_or(text))
}

/// What a renderer may be handed. A test log of a hundred thousand lines is a real thing
/// to hit — the whole point of the window is that a hook printed it — and handing it to
/// the DOM whole is how the webview runs out of memory. The full text stays in the log
/// file; the window shows the beginning, the end, and how much it is not showing.
pub const MAX_LINES: usize = 20_000;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const HEAD_LINES: usize = 2_000;
const TAIL_LINES: usize = 5_000;

/// Both limits, in that order. Text under either one comes back byte for byte.
#[must_use]
pub fn trim(text: &str) -> String {
    shortened(text).unwrap_or_else(|| text.to_owned())
}

pub(crate) fn shortened(text: &str) -> Option<String> {
    match by_lines(text) {
        Some(short) => Some(by_bytes(&short).unwrap_or(short)),
        None => by_bytes(text),
    }
}

/// `None` when the text is already short enough to pass through untouched.
fn by_lines(text: &str) -> Option<String> {
    let total = text.split_inclusive('\n').count();
    if total <= MAX_LINES {
        return None;
    }

    let mut lines = text.split_inclusive('\n');
    let mut out = String::new();
    for line in lines.by_ref().take(HEAD_LINES) {
        out.push_str(line);
    }

    let tail = total - HEAD_LINES - TAIL_LINES;
    out.push_str(&format!("… {tail} lines omitted, see log …\n"));
    let bytes = lines.rev().take(TAIL_LINES).map(str::len).sum::<usize>();
    out.push_str(&text[text.len() - bytes..]);
    Some(out)
}

/// The backstop for output that is few lines and enormous anyway — a minified bundle in
/// a diff, a base64 blob a hook echoed.
fn by_bytes(text: &str) -> Option<String> {
    if text.len() <= MAX_BYTES {
        return None;
    }
    let half = MAX_BYTES / 2;
    let mut head = half;
    while head > 0 && !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - half;
    while tail < text.len() && !text.is_char_boundary(tail) {
        tail += 1;
    }
    let omitted = tail - head;
    Some(format!(
        "{}\n… {omitted} bytes omitted, see log …\n{}",
        &text[..head],
        &text[tail..]
    ))
}

/// Everything a stream goes through before anyone can see it: cleaned up, then cut down.
#[must_use]
pub fn shown(text: &str) -> String {
    trim(&normalise(text))
}

/// Text of a process's output: UTF-8 as is, otherwise the console code page of Windows
/// (a hook run under `CREATE_NO_WINDOW` writes OEM bytes), otherwise lossy.
#[must_use]
pub fn decode(bytes: &[u8]) -> String {
    decoded(bytes).into_owned()
}

pub(crate) fn decoded(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    decode_with(bytes, oem_code_page())
}

fn decode_with(bytes: &[u8], code_page: Option<u32>) -> std::borrow::Cow<'_, str> {
    // A cut inside a character at the very end is still UTF-8 (the head of a trimmed hook output).
    match std::str::from_utf8(bytes) {
        Ok(text) => return std::borrow::Cow::Borrowed(text),
        Err(err) if err.error_len().is_none() => return String::from_utf8_lossy(bytes),
        Err(_) => {}
    }
    if let Some(page) = code_page {
        if let Some(encoding) = encoding_rs::Encoding::for_label(format!("cp{page}").as_bytes()) {
            return encoding.decode_without_bom_handling(bytes).0;
        }
        #[cfg(windows)]
        if let Some(text) = native_decode(bytes, page) {
            return std::borrow::Cow::Owned(text);
        }
    }
    String::from_utf8_lossy(bytes)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn native_decode(bytes: &[u8], page: u32) -> Option<String> {
    use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
    i32::try_from(bytes.len()).ok()?;
    let convert =
        |out| unsafe { MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, out) };
    let size = convert(None);
    if size <= 0 {
        return None;
    }
    let mut buffer = vec![0; size as usize];
    (convert(Some(&mut buffer)) == size).then(|| String::from_utf16_lossy(&buffer))
}

#[cfg(windows)]
fn oem_code_page() -> Option<u32> {
    static PAGE: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *PAGE.get_or_init(|| {
        let key = windows_registry::LOCAL_MACHINE
            .open(r"SYSTEM\CurrentControlSet\Control\Nls\CodePage")
            .ok()?;
        key.get_string("OEMCP").ok()?.parse().ok()
    })
}

#[cfg(not(windows))]
fn oem_code_page() -> Option<u32> {
    None
}

#[cfg(windows)]
#[test]
fn native_oem_pages_preserve_diagnostics() {
    for (page, bytes, expected) in [
        (936, &[0xd6, 0xd0][..], "中"),
        (949, &[0xb0, 0xa1], "가"),
        (850, &[0x82], "é"),
    ] {
        assert_eq!(decode_with(bytes, Some(page)), expected);
    }
    assert_eq!(decode_with(&[0x82], Some(99999)), "�");
}

#[cfg(test)]
mod tests {
    use super::{decode_with, redact_authority};

    #[test]
    fn output_that_is_not_utf8_is_read_in_the_console_code_page() {
        assert_eq!(
            decode_with(&[0x8E, 0xE8, 0xA8, 0xA1, 0xAA, 0xA0], Some(866)),
            "Ошибка"
        );
        assert_eq!(decode_with("Ошибка".as_bytes(), Some(1251)), "Ошибка");
        assert_eq!(decode_with(&[0x8E, 0x41], None), "\u{fffd}A");
    }

    #[test]
    fn redact_authority_hides_only_secrets() {
        let cases = [
            ("https", "user:pw@host/o/r.git", Some("user:#@host/o/r.git")),
            ("https", "ghp_token@host/o/r.git", Some("#@host/o/r.git")),
            ("url=http", "token@host", Some("#@host")),
            ("ssh", "git@host/o/r.git", None),
            (
                "https",
                "user:p@ss@host/o/r.git",
                Some("user:#@host/o/r.git"),
            ),
            ("https", "host/o/r.git", None),
            ("https", "host/a@b", None),
        ];
        for (scheme, address, expected) in cases {
            assert_eq!(
                redact_authority(scheme, address, "#").as_deref(),
                expected,
                "{scheme}://{address}"
            );
        }
    }
}

#[test]
fn progress_borrows_valid_bytes() {
    let bytes = b"Receiving objects 25%";
    let decoded = decode_with(bytes, Some(866));
    assert_eq!(decoded.as_ptr(), bytes.as_ptr());
}
