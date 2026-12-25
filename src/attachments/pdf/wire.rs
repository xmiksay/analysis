//! The child's answer on stdout: the markdown, then each figure, every part
//! prefixed by its length (u64, little-endian). The server re-derives a
//! figure's SHA-256 and type from its bytes, drops repeats, re-checks every
//! cap and strips control characters from the markdown: a misbehaving child
//! cannot break the stored record. Its markdown is otherwise taken as the
//! child's `finish` wrote it (a child that pdfium let an attacker take over
//! could write other links or images; see `docs/api/attachments.md`).

use std::collections::HashSet;

use bytes::Bytes;

use super::{Extracted, FIGURE_MAX_BYTES, FIGURES_MAX, Figure, MARKDOWN_MAX_BYTES};
use crate::domain::validate;
use crate::storage::sha256_hex;

/// The longest answer: the markdown and every figure at their caps.
pub const MAX_BYTES: usize = 8 + MARKDOWN_MAX_BYTES + FIGURES_MAX * (8 + FIGURE_MAX_BYTES);

/// Writes `e` part by part (no second copy of the figures in the child).
pub fn write(e: &Extracted, out: &mut impl std::io::Write) -> std::io::Result<()> {
    let parts =
        std::iter::once(e.markdown.as_bytes()).chain(e.figures.iter().map(|f| &f.bytes[..]));
    for part in parts {
        out.write_all(&(part.len() as u64).to_le_bytes())?;
        out.write_all(part)?;
    }
    Ok(())
}

/// The parts of `bytes` as views of it (no copy); `None` when a length runs
/// past the end.
fn parts(bytes: &Bytes) -> Option<Vec<Bytes>> {
    let mut parts = Vec::new();
    let mut rest = &bytes[..];
    while !rest.is_empty() {
        let (len, tail) = rest.split_first_chunk::<8>()?;
        let len = usize::try_from(u64::from_le_bytes(*len)).ok()?;
        let part = tail.get(..len)?;
        parts.push(bytes.slice_ref(part));
        rest = &tail[len..];
    }
    Some(parts)
}

/// The answer, `None` when it is malformed or over a cap.
pub fn decode(bytes: Bytes) -> Option<Extracted> {
    let parts = parts(&bytes)?;
    let (markdown, figures) = parts.split_first()?;
    if markdown.len() > MARKDOWN_MAX_BYTES || figures.len() > FIGURES_MAX {
        return None;
    }
    // Equal figures once: their rows are keyed by SHA-256 (`finish` already
    // dedups; the child is not trusted to).
    let mut seen = HashSet::new();
    let figures = figures
        .iter()
        .filter(|b| seen.insert(&b[..]))
        .map(|b| {
            let content_type = crate::media::sniff(b).filter(|_| b.len() <= FIGURE_MAX_BYTES)?;
            Some(Figure {
                sha256: sha256_hex(b),
                content_type,
                bytes: b.clone(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let markdown = String::from_utf8(markdown.to_vec()).ok()?;
    Some(Extracted {
        markdown: validate::stored_text(markdown),
        figures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n rest";

    fn encode(e: &Extracted) -> Vec<u8> {
        let mut out = Vec::new();
        write(e, &mut out).expect("a Vec takes every write");
        out
    }

    fn dec(bytes: &[u8]) -> Option<Extracted> {
        decode(Bytes::copy_from_slice(bytes))
    }

    fn figure(bytes: &[u8]) -> Figure {
        Figure {
            sha256: sha256_hex(bytes),
            content_type: "image/png",
            bytes: Bytes::copy_from_slice(bytes),
        }
    }

    #[test]
    fn round_trips() {
        let e = Extracted {
            markdown: "# Report ✓".into(),
            figures: vec![figure(PNG), figure(&[PNG, b"2"].concat())],
        };
        assert_eq!(dec(&encode(&e)), Some(e));
        let empty = Extracted {
            markdown: String::new(),
            figures: Vec::new(),
        };
        assert_eq!(dec(&encode(&empty)), Some(empty));
        let twice = Extracted {
            markdown: "x".into(),
            figures: vec![figure(PNG), figure(PNG)],
        };
        let once = dec(&encode(&twice)).expect("decoded");
        assert_eq!(once.figures, vec![figure(PNG)]);
        let nul = Extracted {
            markdown: "a\0b".into(),
            figures: Vec::new(),
        };
        assert!(!dec(&encode(&nul)).expect("decoded").markdown.contains('\0'));
    }

    #[test]
    fn malformed_or_oversized_answers_are_refused() {
        let ok = encode(&Extracted {
            markdown: "x".into(),
            figures: vec![figure(PNG)],
        });
        assert!(dec(&ok[..ok.len() - 1]).is_none(), "cut short");
        assert!(dec(&[]).is_none(), "no markdown");
        assert!(dec(&[1, 0, 0]).is_none(), "a cut length");
        let huge = [u64::MAX.to_le_bytes().as_slice(), b"x"].concat();
        assert!(dec(&huge).is_none());
        let part = |b: &[u8]| [(b.len() as u64).to_le_bytes().as_slice(), b].concat();
        assert!(dec(&part(&[0xff])).is_none(), "not UTF-8");
        assert!(
            dec(&[part(b"x"), part(b"<svg/>")].concat()).is_none(),
            "not raster"
        );
        let big = [PNG, &vec![0; FIGURE_MAX_BYTES][..]].concat();
        assert!(dec(&[part(b"x"), part(&big)].concat()).is_none());
        let md = vec![b'a'; MARKDOWN_MAX_BYTES + 1];
        assert!(dec(&part(&md)).is_none());
        let many: Vec<u8> = std::iter::once(part(b"x"))
            .chain((0..=FIGURES_MAX).map(|_| part(PNG)))
            .flatten()
            .collect();
        assert!(dec(&many).is_none());
    }
}
