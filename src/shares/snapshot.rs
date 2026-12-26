//! The markdown of a snapshot (pure): a record's text made public. Links
//! other than absolute `http(s)` / `mailto:` ones (record paths, app paths,
//! fragments, relative URLs) become their label as plain text; each image is
//! either frozen (a new destination) or replaced by its alt text; raw HTML is
//! defused first (shown as text, as the reader does).
//!
//! Two steps, so the images can be fetched in between: [`plan`] reads the
//! text once and [`Plan::apply`] writes it with the destinations found
//! (both through the walker `domain::links::rewrite`, shared with
//! `sharing::rewrite`).

use url::Url;
use uuid::Uuid;

use crate::domain::links::rewrite::{self, Action, Walk, angle, walk};
pub use crate::domain::links::rewrite::{escape, options};
use crate::ingest::convert::defuse_html;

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

/// A text read by [`plan`], to be written by [`Plan::apply`].
#[derive(Debug)]
pub struct Plan<R> {
    md: String,
    walk: Walk<R>,
    /// The sources of the images the classifier refused, in text order.
    pub dropped: Vec<String>,
}

/// A link of a snapshot: kept when public, else its label.
fn link<R>(dest: &str) -> Action<R> {
    if public_link(dest) {
        Action::Keep
    } else {
        Action::Text
    }
}

/// Reads `md`: its links and its images (outside other images), each image
/// source through `classify` (`None`: dropped, its alt text kept).
pub fn plan<R>(md: &str, classify: impl Fn(&str) -> Option<R>) -> Plan<R> {
    let md = defuse_html(md).into_owned();
    let mut dropped = Vec::new();
    let walk = walk(&md, link, |src| match classify(src) {
        Some(r) => Action::Dest(r),
        None => {
            dropped.push(src.to_string());
            Action::Text
        }
    });
    Plan { md, walk, dropped }
}

impl<R> Plan<R> {
    /// The images to find destinations for, in text order (repeats included).
    pub fn images(&self) -> impl Iterator<Item = &R> {
        self.walk.dests()
    }

    /// The text with every edit made: an image whose `dest` is found becomes
    /// `![alt](dest)` — a plain destination (the share-local `img/…`) as
    /// given, any other in `<…>` —, any other its alt text.
    pub fn apply(self, mut dest: impl FnMut(&R) -> Option<String>) -> String {
        self.walk.apply(&self.md, |r| dest(r).map(written))
    }
}

/// `d` as a written destination: bare when nothing in it is markdown.
fn written(d: String) -> String {
    let plain = !d.is_empty()
        && d.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'));
    if plain { d } else { angle(&d) }
}

/// A written snapshot read again until nothing changes
/// ([`rewrite::settle`]): every image whose destination `keep` refuses
/// becomes its alt text, every non-public link its label.
pub fn settle(md: String, keep: impl Fn(&str) -> bool) -> String {
    rewrite::settle(md, |md| {
        let md = defuse_html(md);
        let image = |src: &str| {
            if keep(src) {
                Action::Keep
            } else {
                Action::Text
            }
        };
        walk::<()>(&md, link, image).apply(&md, |_| None)
    })
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
