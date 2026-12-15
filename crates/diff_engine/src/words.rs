use similar::{
    Algorithm, ChangeTag, algorithms::IdentifyDistinct, capture_diff, capture_diff_slices,
};

const MAX_BLOCK_RATIO: usize = 100;

pub type Spans = Vec<(u32, u32)>;

fn is_operator_char(ch: char) -> bool {
    matches!(
        ch,
        '+' | '-' | '*' | '/' | '%' | '=' | '!' | '<' | '>' | '&' | '|' | '^' | '~' | '?' | ':'
    )
}

/// Token buffers kept across the line pairs of one diff: each pair fills them again.
#[derive(Debug, Default)]
pub(crate) struct Tokens<'a> {
    old: Vec<&'a str>,
    new: Vec<&'a str>,
}

fn tokenize(text: &str) -> impl Iterator<Item = &str> {
    let mut chars = text.char_indices().peekable();

    std::iter::from_fn(move || {
        let (start, ch) = chars.next()?;
        if ch.is_whitespace() {
            while let Some(&(_, next)) = chars.peek() {
                if next.is_whitespace() {
                    chars.next();
                } else {
                    break;
                }
            }
        } else if ch.is_alphanumeric() || ch == '_' {
            while let Some(&(_, next)) = chars.peek() {
                if next.is_alphanumeric() || next == '_' {
                    chars.next();
                } else {
                    break;
                }
            }
        } else if ch == '.' {
            while let Some(&(_, next)) = chars.peek() {
                if next == '.' {
                    chars.next();
                } else {
                    break;
                }
            }
        } else if is_operator_char(ch) {
            while let Some(&(_, next)) = chars.peek() {
                if is_operator_char(next) {
                    chars.next();
                } else {
                    break;
                }
            }
        }
        let end = chars.peek().map_or(text.len(), |&(idx, _)| idx);
        #[cfg(test)]
        TOKEN_BYTES.update(|n| n + end - start);
        Some(&text[start..end])
    })
}

#[cfg(test)]
thread_local! {
    static TOKEN_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn suffix_insertions_do_not_tokenize_the_prefix_twice() {
    let code = "let value = compute(input, offset); ".repeat(8000);
    let identifier = "x".repeat(300000);
    for (old, new, span) in [
        (&code, format!("{code} extra()"), (287999, 288008)),
        (
            &code,
            format!("{}, extra); ", code.trim_end_matches("); ")),
            (287997, 288004),
        ),
        (&identifier, format!("{identifier} ;"), (300000, 300002)),
    ] {
        TOKEN_BYTES.set(0);
        let (removed, added) = inline_spans(old, &new);
        assert_eq!(added, [span]);
        let bytes = TOKEN_BYTES.get();
        assert!(bytes <= old.len() + new.len() + 256, "{bytes} token bytes");
        if old == &identifier {
            assert!(removed.is_empty());
            assert_eq!(inline_spans(&new, old), (added, removed));
            assert!(TOKEN_BYTES.get() <= 512);
        }
    }
}

#[test]
fn a_probe_restarted_inside_utf8_keeps_the_entire_changed_token() {
    let prefix = format!("{} ", "日".repeat(80));
    let word = "a".repeat(200);
    let old = format!("{prefix}{word}x");
    let new = format!("{prefix}{word}y");
    assert_eq!(inline_spans(&old, &new), (vec![(81, 282)], vec![(81, 282)]));
    assert_eq!(
        inline_spans(&format!("{prefix}left"), &format!("{prefix}right")),
        (vec![(81, 85)], vec![(81, 86)])
    );
}

/// Changed words on each side, in **UTF-16 units**: the consumer is JavaScript, where a
/// string index is a UTF-16 unit (doc/12-risks.md, R-10).
#[must_use]
pub fn inline_spans(old: &str, new: &str) -> (Spans, Spans) {
    inline_spans_in(old, new, &mut Tokens::default())
}

/// `inline_spans` that tokenizes into `tokens`, kept from the pair before.
pub(crate) fn inline_spans_in<'a>(
    old: &'a str,
    new: &'a str,
    tokens: &mut Tokens<'a>,
) -> (Spans, Spans) {
    if old == new {
        return (Vec::new(), Vec::new());
    }
    let start = probe_start(old, new);
    let mut previous = None;
    let mut bytes = start;
    let pairs = tokenize(&old[start..]).zip(tokenize(&new[start..]));
    for (i, (a, b)) in pairs.enumerate() {
        if a != b {
            let suffix = &new[bytes + b.len()..];
            if (start == 0 || i >= 2)
                && previous != Some(b)
                && &old[bytes + a.len()..] == suffix
                && tokenize(suffix).next() != Some(b)
            {
                let at = utf16_len(&old[..bytes]);
                return (vec![(at, at + utf16_len(a))], vec![(at, at + utf16_len(b))]);
            }
            break;
        }
        bytes += a.len();
        previous = Some(b);
    }
    if bytes == old.len().min(new.len()) && old.chars().next_back() != new.chars().next_back() {
        let at = utf16_len(&old[..bytes]);
        if bytes == old.len() {
            return (Vec::new(), vec![(at, at + utf16_len(&new[bytes..]))]);
        }
        return (vec![(at, at + utf16_len(&old[bytes..]))], Vec::new());
    }
    tokens.old.clear();
    tokens.new.clear();
    tokens.old.extend(tokenize(old));
    tokens.new.extend(tokenize(new));
    let ops = if tokens.old.len().max(tokens.new.len()) > 100 {
        let ids = IdentifyDistinct::<u32>::new(
            &tokens.old,
            0..tokens.old.len(),
            &tokens.new,
            0..tokens.new.len(),
        );
        capture_diff(
            Algorithm::Myers,
            ids.old_lookup(),
            ids.old_range(),
            ids.new_lookup(),
            ids.new_range(),
        )
    } else {
        capture_diff_slices(Algorithm::Myers, &tokens.old, &tokens.new)
    };

    let mut old_spans = Spans::new();
    let mut new_spans = Spans::new();
    let mut old_at = 0_u32;
    let mut new_at = 0_u32;
    let mut old_soft = false;
    let mut new_soft = false;

    for change in ops
        .iter()
        .flat_map(|op| op.iter_changes(&tokens.old, &tokens.new))
    {
        let width = utf16_len(change.value());
        match change.tag() {
            ChangeTag::Equal => {
                let blank = change.value().trim().is_empty();
                old_soft &= blank;
                new_soft &= blank;
                old_at += width;
                new_at += width;
            }
            ChangeTag::Delete => {
                push(&mut old_spans, old_at, old_at + width, old_soft);
                old_at += width;
                old_soft = true;
            }
            ChangeTag::Insert => {
                push(&mut new_spans, new_at, new_at + width, new_soft);
                new_at += width;
                new_soft = true;
            }
        }
    }

    (old_spans, new_spans)
}

fn probe_start(old: &str, new: &str) -> usize {
    const BLOCK: usize = 64;
    let shared = old
        .as_bytes()
        .as_chunks::<BLOCK>()
        .0
        .iter()
        .zip(new.as_bytes().as_chunks::<BLOCK>().0)
        .take_while(|(a, b)| a == b)
        .count();
    old.floor_char_boundary(shared.saturating_sub(1) * BLOCK)
}

#[must_use]
pub fn block_is_comparable(deleted: usize, inserted: usize) -> bool {
    let (low, high) = (deleted.min(inserted), deleted.max(inserted));
    low > 0 && high <= low * MAX_BLOCK_RATIO
}

fn utf16_len(text: &str) -> u32 {
    if text.is_ascii() {
        text.len() as u32
    } else {
        text.encode_utf16().count() as u32
    }
}

/// Words separated only by whitespace read as one highlight, not as stripes.
fn push(spans: &mut Spans, from: u32, to: u32, soft: bool) {
    match spans.last_mut() {
        Some(last) if soft && last.1 <= from => last.1 = to,
        _ => spans.push((from, to)),
    }
}
