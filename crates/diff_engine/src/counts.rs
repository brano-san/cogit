use imara_diff::{Algorithm, Diff, InternedInput, sources::byte_lines};
use rayon::prelude::*;
use std::borrow::Cow;

pub type Sides = (Option<Vec<u8>>, Option<Vec<u8>>);

#[must_use]
pub fn line_counts_of(sides: &[Option<Sides>]) -> Vec<Option<(u32, u32)>> {
    sides
        .par_iter()
        .map_init(InternedInput::default, |input, sides| match sides {
            None | Some((None, None)) => None,
            Some((old, new)) => counts_in(
                old.as_deref().unwrap_or_default(),
                new.as_deref().unwrap_or_default(),
                input,
            ),
        })
        .collect()
}

#[must_use]
pub fn line_counts(old: &[u8], new: &[u8]) -> Option<(u32, u32)> {
    counts_in(old, new, &mut InternedInput::default())
}

fn counts_in<'a>(
    old: &'a [u8],
    new: &'a [u8],
    scratch: &mut InternedInput<&'a [u8]>,
) -> Option<(u32, u32)> {
    let size = old.len().max(new.len()) as u64;
    if size >= crate::MAX_TEXT_BYTES || crate::binary::cause(old, new).is_some() {
        return None;
    }
    if old == new {
        return Some((0, 0));
    }
    if old.is_empty() || new.is_empty() {
        let count = |bytes: &[u8]| {
            let lines = bytes.iter().filter(|&&b| b == b'\n').count()
                + usize::from(!bytes.is_empty() && !bytes.ends_with(b"\n"));
            u32::try_from(lines).unwrap_or(u32::MAX)
        };
        return Some((count(new), count(old)));
    }
    let (old, new) = (unix_endings(old), unix_endings(new));
    if old == new {
        return Some((0, 0));
    }
    let local;
    let input = if let (Cow::Borrowed(a), Cow::Borrowed(b)) = (&old, &new)
        && size < 4096
    {
        scratch.clear();
        let (a, b) = changed_lines(a, b);
        let (a, b) = (byte_lines(a), byte_lines(b));
        scratch.reserve_for_token_source(&a, &b);
        scratch.update_before(a);
        scratch.update_after(b);
        &*scratch
    } else {
        let (a, b) = changed_lines(&old, &new);
        local = InternedInput::new(byte_lines(a), byte_lines(b));
        &local
    };
    if let Some(count) = crate::changes::aligned_replacements(input) {
        return Some((count, count));
    }
    let diff = Diff::compute(Algorithm::Histogram, input);
    Some((diff.count_additions(), diff.count_removals()))
}

fn changed_lines<'a>(old: &'a [u8], new: &'a [u8]) -> (&'a [u8], &'a [u8]) {
    const BLOCK: usize = 64;
    let prefix = old
        .as_chunks::<BLOCK>()
        .0
        .iter()
        .zip(new.as_chunks::<BLOCK>().0.iter())
        .take_while(|(a, b)| a == b)
        .count()
        * BLOCK;
    let start = old[..prefix]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let (old, new) = (&old[start..], &new[start..]);
    let suffix = old
        .rchunks_exact(BLOCK)
        .zip(new.rchunks_exact(BLOCK))
        .take_while(|(a, b)| a == b)
        .count()
        * BLOCK;
    let trim = old[old.len() - suffix..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(0, |i| suffix - i - 1);
    (&old[..old.len() - trim], &new[..new.len() - trim])
}

fn unix_endings(bytes: &[u8]) -> Cow<'_, [u8]> {
    if !bytes.contains(&b'\r') || !bytes.windows(2).any(|pair| pair == b"\r\n") {
        return Cow::Borrowed(bytes);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes.iter().peekable();
    while let Some(&byte) = rest.next() {
        if byte == b'\r' && rest.peek() == Some(&&b'\n') {
            continue;
        }
        out.push(byte);
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_what_git_numstat_counts() {
        assert_eq!(line_counts(b"a\nb\nc\n", b"a\nB\nc\nd\n"), Some((2, 1)));
    }

    #[test]
    fn a_new_file_is_all_additions() {
        assert_eq!(line_counts(b"", b"one\ntwo\n"), Some((2, 0)));
    }

    #[test]
    fn line_endings_alone_change_nothing() {
        assert_eq!(line_counts(b"a\r\nb\r\n", b"a\nb\n"), Some((0, 0)));
    }

    #[test]
    fn one_sided_counts_keep_open_lines_and_crlf() {
        assert_eq!(line_counts(b"a\r\n\r\nb", b""), Some((0, 3)));
        assert_eq!(line_counts(b"", b"\n"), Some((1, 0)));
        assert_eq!(line_counts(b"\0", b"\0"), None);
    }

    #[test]
    fn binary_sides_have_no_line_counts() {
        assert_eq!(line_counts(b"\0\x01\x02", b"text\n"), None);
    }

    #[test]
    fn trimmed_counts_match_full_histogram_across_partial_lines() {
        for n in [0, 1, 63, 64, 65, 127, 200] {
            let shared = format!("{}\n", "x".repeat(n)).repeat(10);
            for (a, b) in [
                ("", "added\n"),
                ("open", "open\n"),
                ("x\ny\n", "y\nx\n"),
                ("one\n", "two\nthree\n"),
            ] {
                let old = format!("{shared}{a}{shared}tail");
                let new = format!("{shared}{b}{shared}tail");
                let input =
                    InternedInput::new(byte_lines(old.as_bytes()), byte_lines(new.as_bytes()));
                let diff = Diff::compute(Algorithm::Histogram, &input);
                assert_eq!(
                    line_counts(old.as_bytes(), new.as_bytes()),
                    Some((diff.count_additions(), diff.count_removals()))
                );
            }
        }
    }
}
