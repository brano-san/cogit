#[must_use]
pub fn image_mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if data.starts_with(b"\xff\xd8\xff") {
        return Some("image/jpeg");
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if is_bmp(data) {
        return Some("image/bmp");
    }
    if is_svg(data) {
        return Some("image/svg+xml");
    }
    None
}

/// "BM", the four reserved bytes zero, and a DIB header of a size Windows defines: a text
/// file that starts with "BM" is not a bitmap.
fn is_bmp(data: &[u8]) -> bool {
    const HEADERS: [u32; 6] = [12, 40, 52, 56, 108, 124];
    data.len() >= 26
        && data.starts_with(b"BM")
        && data[6..10] == [0, 0, 0, 0]
        && HEADERS.contains(&u32::from_le_bytes([
            data[14], data[15], data[16], data[17],
        ]))
}

/// A document whose first element is `<svg`, after an optional byte-order mark, the XML
/// declaration, comments and a doctype. `<svg` anywhere else is text about an SVG.
fn is_svg(data: &[u8]) -> bool {
    if data
        .first()
        .is_none_or(|&b| b >= 0xf5 || (b.is_ascii() && b != b'<' && !char::from(b).is_whitespace()))
    {
        return false;
    }
    let head = &data[..data.len().min(1024)];
    let text = String::from_utf8_lossy(head);
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        let skipped = if rest.starts_with("<?") {
            rest.find("?>").map(|end| &rest[end + 2..])
        } else if rest.starts_with("<!--") {
            rest.find("-->").map(|end| &rest[end + 3..])
        } else if rest.starts_with("<!DOCTYPE") || rest.starts_with("<!doctype") {
            rest.find('>').map(|end| &rest[end + 1..])
        } else {
            break;
        };
        let Some(after) = skipped else { return false };
        rest = after.trim_start();
    }
    rest.starts_with("<svg")
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[must_use]
pub fn data_url(mime: &str, data: &[u8]) -> String {
    let prefix = ["data:", mime, ";base64,"];
    let head: usize = prefix.iter().map(|part| part.len()).sum();
    let mut out = Vec::with_capacity(head + encoded_len(data.len()));
    for part in prefix {
        out.extend_from_slice(part.as_bytes());
    }
    encode_into(&mut out, data);
    ascii_string(out)
}

#[must_use]
pub fn base64(data: &[u8]) -> String {
    let mut out = Vec::with_capacity(encoded_len(data.len()));
    encode_into(&mut out, data);
    ascii_string(out)
}

fn encoded_len(bytes: usize) -> usize {
    bytes.div_ceil(3) * 4
}

fn sextet(n: u32, shift: u32) -> u8 {
    ALPHABET[((n >> shift) & 63) as usize]
}

fn encode_into(out: &mut Vec<u8>, data: &[u8]) {
    let encode = |[a, b, c]: [u8; 3]| {
        let n = u32::from_be_bytes([0, a, b, c]);
        [sextet(n, 18), sextet(n, 12), sextet(n, 6), sextet(n, 0)]
    };
    let (blocks, tail) = data.as_chunks::<12>();
    for block in blocks {
        let mut bytes = [0; 16];
        for (dest, src) in bytes
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(block.as_chunks::<3>().0)
        {
            *dest = encode(*src);
        }
        out.extend_from_slice(&bytes);
    }
    let (chunks, remainder) = tail.as_chunks::<3>();
    for chunk in chunks {
        out.extend_from_slice(&encode(*chunk));
    }
    match *remainder {
        [a] => {
            let n = u32::from(a) << 16;
            out.extend_from_slice(&[sextet(n, 18), sextet(n, 12), b'=', b'=']);
        }
        [a, b] => {
            let n = (u32::from(a) << 16) | (u32::from(b) << 8);
            out.extend_from_slice(&[sextet(n, 18), sextet(n, 12), sextet(n, 6), b'=']);
        }
        _ => {}
    }
}

fn ascii_string(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())
}
