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

pub(crate) fn hash_bytes(email: &str) -> [u8; 32] {
    hex_digest(digest(email))
}

pub(crate) fn hex_digest(bytes: [u8; 16]) -> [u8; 32] {
    let digits = b"0123456789abcdef";
    let mut out = [0; 32];
    for (pair, b) in out.as_chunks_mut::<2>().0.iter_mut().zip(bytes) {
        pair[0] = digits[usize::from(b >> 4)];
        pair[1] = digits[usize::from(b & 15)];
    }
    out
}

pub fn email_hash(email: &str) -> String {
    String::from_utf8_lossy(&hash_bytes(email)).into_owned()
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
