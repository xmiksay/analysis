//! The markdown of a snapshot (pure): a record's text made public. Links
//! other than absolute `http(s)` / `mailto:` ones (record paths, app paths,
//! fragments, relative URLs) become their label as plain text; each image is
//! either frozen (a new destination) or replaced by its alt text; raw HTML is
//! defused first (shown as text, as the reader does).
//!
//! Two steps, so the images can be fetched in between: [`plan`] reads the
//! text once and [`Plan::apply`] writes it with the destinations found.

use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use url::Url;
use uuid::Uuid;

use crate::ingest::convert::defuse_html;

/// The pulldown-cmark options of record texts (the reader: GFM tables and
/// strikethrough).
pub fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
}

/// An image of a record text that can be frozen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageRef {
    /// `/api/media/{key}`: a registered article image.
    Media(String),
    /// `/api/attachments/{id}/figures/{sha256}`: a figure of an extracted PDF.
    Figure { attachment: Uuid, sha256: String },
    /// A chart / mermaid block the snapshot rendered (`RENDERED` + `{sha256}.svg`).
    Rendered(String),
}

/// Where a snapshot puts a rendered block before freezing it (never served:
/// a text naming one whose SHA-256 the snapshot did not render loses it).
pub const RENDERED: &str = "/api/render/";

/// The placeholder of a rendered block of SVG `sha256`.
pub fn rendered_path(sha256: &str) -> String {
    format!("{RENDERED}{sha256}.svg")
}

/// What an image source of a record text is ([`plan`]'s classifier of
/// record texts): a media or figure path, else `None` (dropped).
pub fn record_image(src: &str) -> Option<ImageRef> {
    if let Some(sha) = src
        .strip_prefix(RENDERED)
        .and_then(|r| r.strip_suffix(".svg"))
    {
        return is_sha256(sha).then(|| ImageRef::Rendered(sha.to_string()));
    }
    if let Some(key) = src.strip_prefix(crate::media::PATH) {
        let ok = !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.');
        return ok.then(|| ImageRef::Media(key.to_string()));
    }
    let rest = src.strip_prefix("/api/attachments/")?;
    let (id, sha) = rest.split_once("/figures/")?;
    let attachment = Uuid::parse_str(id).ok()?;
    is_sha256(sha).then(|| ImageRef::Figure {
        attachment,
        sha256: sha.to_string(),
    })
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The share-local destination of a frozen image: `img/{sha256}.{ext}`.
pub fn local_dest(sha256: &str, ext: &str) -> String {
    format!("img/{sha256}.{ext}")
}

/// A frozen image's `(sha256, ext)` from its share-local destination.
pub fn local_image(src: &str) -> Option<(&str, &str)> {
    let (sha, ext) = src.strip_prefix("img/")?.split_once('.')?;
    let ext_ok = !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_lowercase());
    (is_sha256(sha) && ext_ok).then_some((sha, ext))
}

/// The file extension of an image type ([`crate::media::sniff`], or a
/// rendered block's `image/svg+xml`).
pub fn extension(content_type: &str) -> &'static str {
    match content_type {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        _ => "avif",
    }
}

/// A link kept as a link in public: an absolute `http(s)` URL with a host,
/// or `mailto:`.
pub fn public_link(dest: &str) -> bool {
    Url::parse(dest.trim()).is_ok_and(|u| match u.scheme() {
        "http" | "https" => u.has_host(),
        "mailto" => true,
        _ => false,
    })
}

/// `raw` as a link destination safe inside `<…>` (an autolink or an
/// angle-bracket destination): an absolute `http(s)` URL in its serialized
/// (percent-encoded) form, with `\`, `<`, `>`, spaces and controls encoded
/// too — a raw URL (REST / MCP input) could otherwise close the brackets and
/// inject markdown. `None` for anything else.
pub fn safe_url(raw: &str) -> Option<String> {
    let u = Url::parse(raw.trim()).ok()?;
    if !matches!(u.scheme(), "http" | "https") || !u.has_host() {
        return None;
    }
    let mut out = String::with_capacity(u.as_str().len());
    // The serialization is ASCII (punycode host, percent-encoded rest).
    for c in u.as_str().chars() {
        match c {
            c if matches!(c, '\\' | '<' | '>' | ' ') || c.is_ascii_control() => {
                out.push_str(&format!("%{:02X}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    Some(out)
}

/// One change of the text.
#[derive(Debug)]
enum Edit<R> {
    /// Dropped (a link's brackets and destination).
    Delete(Range<usize>),
    /// Replaced by escaped text (a de-linked autolink: its text as written
    /// is a URL, not markdown, and could re-form an image without `<>`).
    Replace(Range<usize>, String),
    /// An image: frozen (`src`, if its destination is found) or its alt text.
    Image {
        range: Range<usize>,
        alt: String,
        src: Option<R>,
    },
}

impl<R> Edit<R> {
    fn start(&self) -> usize {
        match self {
            Self::Delete(r) | Self::Replace(r, _) | Self::Image { range: r, .. } => r.start,
        }
    }
}

/// A text read by [`plan`], to be written by [`Plan::apply`].
#[derive(Debug)]
pub struct Plan<R> {
    md: String,
    edits: Vec<Edit<R>>,
    /// The sources of the images the classifier refused, in text order.
    pub dropped: Vec<String>,
}

/// A link being read: its range, and the range of its label.
struct OpenLink {
    range: Range<usize>,
    label: Option<Range<usize>>,
    plain: bool,
    /// An autolink (`<scheme:…>`, `<a@b.cz>`), its text collected.
    auto: Option<String>,
}

/// Reads `md`: its links and its images (outside other images), each image
/// source through `classify` (`None`: dropped, its alt text kept).
pub fn plan<R>(md: &str, classify: impl Fn(&str) -> Option<R>) -> Plan<R> {
    let md = defuse_html(md).into_owned();
    let mut edits = Vec::new();
    let mut dropped = Vec::new();
    let mut links: Vec<OpenLink> = Vec::new();
    // The outermost image being read: its range, source and alt text.
    let mut image: Option<(Range<usize>, String, String)> = None;
    let mut depth = 0usize;
    for (event, range) in Parser::new_ext(&md, options()).into_offset_iter() {
        let own = matches!(
            event,
            Event::Start(Tag::Link { .. }) | Event::End(TagEnd::Link)
        ) && depth == 0;
        if !own && let Some(top) = links.last_mut() {
            let label = top.label.get_or_insert(range.clone());
            label.start = label.start.min(range.start);
            label.end = label.end.max(range.end);
        }
        match event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) if depth == 0 => links.push(OpenLink {
                range,
                label: None,
                plain: !public_link(&dest_url),
                auto: matches!(link_type, LinkType::Autolink | LinkType::Email).then(String::new),
            }),
            Event::End(TagEnd::Link) if depth == 0 => {
                let Some(link) = links.pop() else { continue };
                if !link.plain {
                    continue;
                }
                if let Some(text) = link.auto {
                    edits.push(Edit::Replace(link.range, escape(&text)));
                    continue;
                }
                match link.label {
                    Some(label) => {
                        edits.push(Edit::Delete(link.range.start..label.start));
                        edits.push(Edit::Delete(label.end..link.range.end));
                    }
                    None => edits.push(Edit::Delete(link.range)),
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                if depth == 0 {
                    image = Some((range, dest_url.to_string(), String::new()));
                }
                depth += 1;
            }
            Event::End(TagEnd::Image) => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some((range, raw, alt)) = image.take()
                {
                    let src = classify(&raw);
                    if src.is_none() {
                        dropped.push(raw);
                    }
                    edits.push(Edit::Image { range, alt, src });
                }
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((_, _, alt)) = &mut image {
                    alt.push_str(&t);
                } else if let Some(OpenLink {
                    auto: Some(text), ..
                }) = links.last_mut()
                {
                    text.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, _, alt)) = &mut image {
                    alt.push(' ');
                }
            }
            _ => {}
        }
    }
    edits.sort_by_key(Edit::start);
    Plan { md, edits, dropped }
}

impl<R> Plan<R> {
    /// The images to find destinations for, in text order (repeats included).
    pub fn images(&self) -> impl Iterator<Item = &R> {
        self.edits.iter().filter_map(|e| match e {
            Edit::Image { src, .. } => src.as_ref(),
            Edit::Delete(_) | Edit::Replace(..) => None,
        })
    }

    /// The text with every edit made: an image whose `dest` is found becomes
    /// `![alt](dest)` (`dest` written as given), any other its alt text.
    pub fn apply(self, mut dest: impl FnMut(&R) -> Option<String>) -> String {
        let mut out = String::with_capacity(self.md.len());
        let mut copied = 0;
        for edit in self.edits {
            let start = edit.start();
            if start < copied {
                // Inside an edit already made (cannot happen with the
                // ranges above; never writes a byte twice).
                continue;
            }
            out.push_str(self.md.get(copied..start).unwrap_or_default());
            match edit {
                Edit::Delete(r) => copied = r.end,
                Edit::Replace(r, text) => {
                    out.push_str(&text);
                    copied = r.end;
                }
                Edit::Image { range, alt, src } => {
                    match src.as_ref().and_then(&mut dest) {
                        Some(d) => {
                            out.push_str("![");
                            out.push_str(&escape(&alt));
                            out.push_str("](");
                            out.push_str(&d);
                            out.push(')');
                        }
                        None => out.push_str(&escape(&alt)),
                    }
                    copied = range.end;
                }
            }
        }
        out.push_str(self.md.get(copied..).unwrap_or_default());
        out
    }
}

/// Passes of [`fixpoint`] before it gives up on a text.
const SETTLE_PASSES: usize = 8;

/// A written text read again by `pass` until nothing changes: dropping a
/// link's syntax joins its neighbours, which can form new constructs
/// (`![a][](/x)(img/…)` becomes an image). Each pass only shortens the text;
/// one that still changes after [`SETTLE_PASSES`] is written as plain text.
pub fn fixpoint(mut md: String, pass: impl Fn(&str) -> String) -> String {
    for _ in 0..SETTLE_PASSES {
        let next = pass(&md);
        if next == md {
            return md;
        }
        md = next;
    }
    escape(&md)
}

/// [`fixpoint`] of a snapshot: every image whose destination `keep` refuses
/// becomes its alt text, every non-public link its label.
pub fn settle(md: String, keep: impl Fn(&str) -> bool) -> String {
    fixpoint(md, |md| {
        plan(md, |src| keep(src).then(|| src.to_string())).apply(|d| Some(d.clone()))
    })
}

/// `text` as literal markdown inline text: every ASCII punctuation
/// character backslash-escaped, line breaks as spaces.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '\n' | '\r' => out.push(' '),
            c if c.is_ascii_punctuation() => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
