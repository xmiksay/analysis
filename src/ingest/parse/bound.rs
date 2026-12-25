//! A cheap pass over a feed body before `feed-rs` parses it: `feed-rs` keeps
//! every entry (and every link, category, media object, … of each) it reads,
//! so 5 MiB of `<item/>` or JSON Feed `{},` would allocate gigabytes before
//! [`super::MAX_ENTRIES`] applies. This pass allocates nothing.
//!
//! The format is chosen as `feed-rs` chooses it: the first `<` or `{` byte.
//! Both are scanned as bytes, never decoded. That is exact for every
//! ASCII-compatible encoding `feed-rs` transcodes (UTF-8, windows-1250,
//! ISO-8859-2, Shift_JIS, GBK, …: no multi-byte sequence holds a `<`, `>`,
//! `"` or `'` byte), so an XML body `feed-rs` would decode from any other
//! one — UTF-16 (its BOM or `<?` pattern), ISO-2022-JP (declared) — is
//! refused ([`UNSUPPORTED_ENCODING`]): there a code unit could fake a quote
//! and hide elements from the scan. The encoding is found as `feed-rs` finds
//! it (quick-xml's `detect_encoding`, then the declaration's `encoder()`).
//! JSON Feed is UTF-8 only. Where the scan and quick-xml could otherwise read
//! a construct apart, the scan counts more, never less: a refusal, never a
//! bypass.

use quick_xml::Reader;
use quick_xml::encoding::{DetectedEncoding, detect_encoding};
use quick_xml::events::Event;

use super::MAX_ENTRIES;

/// Entries (`<item>`, `<entry>`) a body may hold: past [`MAX_ENTRIES`] they
/// are not read, but `feed-rs` still builds them.
pub const ENTRIES_MAX: usize = 10 * MAX_ENTRIES;
/// XML elements + attributes, or JSON values, a body may hold: a 500-entry
/// feed has some 30 000, full XHTML content (counted too, though `feed-rs`
/// keeps it as text) a few thousand per entry. A few hundred bytes of
/// `feed-rs` structures each at most.
pub const NODES_MAX: usize = 200_000;

/// The stored error of a body over [`ENTRIES_MAX`] / [`NODES_MAX`].
pub const TOO_MANY_NODES: &str = "feed refused: too many entries or elements";
/// The stored error of a body in an encoding that is not ASCII-compatible.
pub const UNSUPPORTED_ENCODING: &str = "feed refused: unsupported encoding";

/// `Ok` when `bytes` stays within the limits (or is no feed at all: `feed-rs`
/// then refuses it itself).
pub fn check(bytes: &[u8]) -> Result<(), &'static str> {
    match bytes.iter().find(|b| matches!(b, b'<' | b'{')) {
        Some(b'{') => json(bytes),
        Some(_) if !ascii_compatible(bytes) => Err(UNSUPPORTED_ENCODING),
        Some(_) => xml(bytes),
        None => Ok(()),
    }
}

/// Whether `feed-rs` decodes the XML `bytes` from an ASCII-compatible
/// encoding: no UTF-16 BOM or pattern, and no declaration naming another
/// encoding (`feed-rs` switches on any declaration before the root).
fn ascii_compatible(bytes: &[u8]) -> bool {
    use DetectedEncoding::{Utf16BeBom, Utf16BeLike, Utf16LeBom, Utf16LeLike};
    if let Some(Utf16BeBom | Utf16BeLike | Utf16LeBom | Utf16LeLike) = detect_encoding(bytes) {
        return false;
    }
    let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut reader = Reader::from_reader(body);
    loop {
        match reader.read_event() {
            Ok(Event::Decl(d)) if d.encoder().is_some_and(|e| !e.is_ascii_compatible()) => {
                return false;
            }
            // The root (or what feed-rs refuses itself) ends the prolog.
            Ok(Event::Start(_) | Event::Empty(_) | Event::Eof) | Err(_) => return true,
            Ok(_) => {}
        }
    }
}

/// Markup that holds no element, by opener and closer. quick-xml ends each
/// at the first closer too; any other `<!…` (a DOCTYPE, whose internal subset
/// only declares) is skipped to its first `>`, never further.
const SKIPPED: &[(&[u8], &[u8])] = &[
    (b"<!--", b"-->"),
    (b"<![CDATA[", b"]]>"),
    (b"<?", b"?>"),
    (b"<!", b">"),
    (b"</", b">"),
];

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn xml(bytes: &[u8]) -> Result<(), &'static str> {
    let (mut entries, mut nodes) = (0usize, 0usize);
    let mut rest = bytes;
    while let Some(at) = rest.iter().position(|&b| b == b'<') {
        rest = &rest[at..];
        if let Some((open, close)) = SKIPPED.iter().find(|(o, _)| rest.starts_with(o)) {
            let Some(end) = find(&rest[open.len()..], close) else {
                return Ok(());
            };
            rest = &rest[open.len() + end + close.len()..];
            continue;
        }
        let tag = start_tag(rest);
        entries += usize::from(tag.entry);
        nodes += 1 + tag.attributes;
        if entries > ENTRIES_MAX || nodes > NODES_MAX {
            return Err(TOO_MANY_NODES);
        }
        rest = &rest[tag.len..];
    }
    Ok(())
}

struct StartTag {
    /// Up to the `>` outside quotes, else the rest of the body.
    len: usize,
    /// At least the attributes: the words outside quotes after the name.
    attributes: usize,
    /// `item` / `entry` under any prefix.
    entry: bool,
}

/// The start tag at `tag` (`tag[0] == b'<'`).
fn start_tag(tag: &[u8]) -> StartTag {
    let name_end = tag
        .iter()
        .skip(1)
        .position(|&b| b.is_ascii_whitespace() || b == b'/' || b == b'>')
        .map_or(tag.len(), |n| n + 1);
    let name = &tag[1..name_end];
    let local = name.rsplit(|&b| b == b':').next().unwrap_or(name);
    let mut t = StartTag {
        len: tag.len(),
        attributes: 0,
        entry: local == b"item" || local == b"entry",
    };
    // Quotes are tracked from right after `<`, as quick-xml's `ElementParser`
    // tracks them: the tag ends at the same `>`.
    let (mut in_word, mut i) = (true, 1);
    while let Some(&b) = tag.get(i) {
        match b {
            b'>' => {
                t.len = i + 1;
                break;
            }
            b'"' | b'\'' => match tag[i + 1..].iter().position(|&c| c == b) {
                Some(n) => i += n + 1,
                None => break,
            },
            _ if b.is_ascii_whitespace() || b == b'/' => in_word = false,
            _ if !in_word => {
                in_word = true;
                t.attributes += 1;
            }
            _ => {}
        }
        i += 1;
    }
    t
}

/// Counts the values of a JSON document by its structural bytes outside
/// strings: every `{`, `[` and `,`.
fn json(bytes: &[u8]) -> Result<(), &'static str> {
    let (mut nodes, mut in_string, mut escaped) = (0usize, false, false);
    for &b in bytes {
        if in_string {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' | b',' => {
                nodes += 1;
                if nodes > NODES_MAX {
                    return Err(TOO_MANY_NODES);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
