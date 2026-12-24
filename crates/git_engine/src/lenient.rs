//! Commits git reads and gix refuses: an author or committer line is odd or missing. And
//! those whose `encoding` gix does not see: it looks only right after the committer.

use gix::ObjectId;
use gix::bstr::ByteSlice as _;
use gix::objs::commit::ref_iter::Token;

/// `Repository::find_commit` for whoever reads more than the tree and the parents.
pub(crate) fn find_commit(
    repo: &gix::Repository,
    id: impl Into<ObjectId>,
) -> gix::Result<gix::Commit<'_>> {
    repo.find_commit(id).map(mended)
}

/// The commit as git shows it. Under its own id still, though the bytes may differ.
pub(crate) fn mended(mut commit: gix::Commit<'_>) -> gix::Commit<'_> {
    if !is_plain(&commit)
        && let Some(data) = mend(&commit.data)
    {
        tracing::debug!(commit = %commit.id, "an odd header, read as git reads it");
        commit.data = data;
    }
    commit
}

fn is_plain(commit: &gix::Commit<'_>) -> bool {
    let mut tokens = commit
        .iter()
        .skip_while(|token| matches!(token, Ok(Token::Tree { .. } | Token::Parent { .. })));
    let signed = |line: Option<gix::Result<Token<'_>>>| {
        matches!(
            line,
            Some(Ok(Token::Author { signature } | Token::Committer { signature }))
                if !signature.email.contains(&b'>')
        )
    };
    signed(tokens.next())
        && signed(tokens.next())
        && commit.data.contains_str("\n\n")
        && !tokens
            .any(|token| matches!(token, Ok(Token::ExtraHeader((name, _))) if name == "encoding"))
}

/// `None` for what is no commit header at all.
fn mend(data: &[u8]) -> Option<Vec<u8>> {
    let end = data.find("\n\n").map_or(data.len(), |at| at + 1);
    let (header, message) = data.split_at(end);
    let header = header.strip_suffix(b"\n").unwrap_or(header);
    let lines: Vec<&[u8]> = header.split_str("\n").collect();
    if lines.iter().any(|line| !line.contains(&b' ')) {
        return None;
    }
    let is = |line: &[u8], key: &str| line.starts_with(key.as_bytes());
    let mut out = Vec::with_capacity(data.len() + 64);
    let mut push = |line: &[u8]| {
        out.extend_from_slice(line);
        out.push(b'\n');
    };
    let links = |line: &&&[u8]| is(line, "tree ") || is(line, "parent ");
    lines.iter().take_while(links).for_each(|line| push(line));
    for key in ["author ", "committer "] {
        let line = lines
            .iter()
            .find_map(|line| line.strip_prefix(key.as_bytes()));
        push(&[key.as_bytes(), &signature(line.unwrap_or_default())].concat());
    }
    let (encoding, rest): (Vec<&[u8]>, Vec<&[u8]>) = lines
        .iter()
        .skip_while(links)
        .filter(|line| !is(line, "author ") && !is(line, "committer "))
        .partition(|line| is(line, "encoding "));
    encoding
        .iter()
        .take(1)
        .chain(&rest)
        .for_each(|line| push(line));
    out.extend_from_slice(if message.is_empty() { b"\n" } else { message });
    Some(out)
}

/// As git's `split_ident_line`: the email ends at the first `>`, the date starts after the
/// last one, and a date without a zone is none, shown as 1970.
fn signature(line: &[u8]) -> Vec<u8> {
    let person = line.split_once_str("<").and_then(|(name, rest)| {
        let (email, _) = rest.split_once_str(">")?;
        Some((name.trim(), email))
    });
    let Some((name, email)) = person else {
        return b" <> 0 +0000".to_vec();
    };
    let tail = line.rsplit_once_str(">").map_or(&b""[..], |(_, tail)| tail);
    let (seconds, zone) = date(&tail.to_str_lossy()).unwrap_or((0, "+0000".to_owned()));
    let mut out = [name, b" <", email].concat();
    out.extend(format!("> {seconds} {zone}").into_bytes());
    out
}

fn date(text: &str) -> Option<(i64, String)> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let text = text.trim_start();
    let (seconds, rest) = text.split_at(digits(text));
    let zone = rest.trim_start();
    let width = digits(zone.strip_prefix(['+', '-'])?);
    let zone = match width {
        0 => return None,
        4 => &zone[..5],
        _ => "+0000",
    };
    Some((seconds.parse().ok()?, zone.to_owned()))
}
