//! An address in, a Gravatar URL out: trimmed and lowercased first, or one author
//! becomes two, and with `d=404` so that a miss is a miss and not a generated picture.

use md5::{Digest, Md5};

pub(crate) fn digest(email: &str) -> [u8; 16] {
    let email = email.trim();
    let normalised = if email.is_ascii() && !email.bytes().any(|b| b.is_ascii_uppercase()) {
        std::borrow::Cow::Borrowed(email)
    } else {
        std::borrow::Cow::Owned(email.to_lowercase())
    };
    Md5::digest(normalised.as_bytes()).into()
}

pub fn email_hash(email: &str) -> String {
    let digits = b"0123456789abcdef";
    let mut out = String::with_capacity(32);
    for b in digest(email) {
        out.push(char::from(digits[usize::from(b >> 4)]));
        out.push(char::from(digits[usize::from(b & 15)]));
    }
    out
}

pub fn gravatar_url(email: &str, size: u32) -> String {
    format!(
        "https://www.gravatar.com/avatar/{}?s={size}&d=404",
        email_hash(email)
    )
}

pub fn is_noreply(email: &str) -> bool {
    email.rsplit_once('@').is_some_and(|(_, domain)| {
        if domain.is_ascii() {
            domain
                .as_bytes()
                .windows(7)
                .any(|s| s.eq_ignore_ascii_case(b"noreply"))
        } else {
            domain.to_lowercase().contains("noreply")
        }
    })
}
