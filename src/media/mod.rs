//! The images of articles, served through `/api/media/{key}`.
//!
//! When an article is stored (fetched, from a feed's content or written via
//! `PUT /api/news`), its absolute `http(s)` images are handled by the
//! source's `images` setting ([`rewrite`]): `proxy` registers each URL in
//! `media` under a [`key`] and points the image to `/api/media/{key}` (at
//! most [`MAX_IMAGES`] an article, the rest and longer URLs become plain
//! links); `link` makes every image a plain link. Only registered URLs are
//! ever fetched: the endpoint is not an open proxy.
//!
//! `GET /api/media/{key}` fetches the URL on demand through the ingest
//! [`Fetcher`](crate::ingest::Fetcher) (egress rule, redirects re-checked, no
//! proxy, no cookies, no `Referer`) within
//! [`Timeouts::media`](crate::ingest::fetch::Timeouts) and the 5 MiB body
//! cap, in one of the proxy's [`slots`] (per process and per space), and
//! serves it only when its magic bytes show a raster image ([`sniff`]),
//! never trusting the upstream `Content-Type`: SVG (scriptable) and anything
//! else is refused.
//!
//! `store` (with a blob storage configured) registers like `proxy` and also
//! queues each image ([`store`]): a worker downloads it once through the same
//! checks and keeps it as a blob; `GET` then serves the blob (with an `ETag`)
//! and falls back to the on-demand fetch while it is not stored.

pub mod repo;
pub mod routes;
pub mod service;
pub mod slots;
pub mod store;

use sha2::{Digest, Sha256};

use crate::domain::kinds::SourceImages;
use crate::ingest::convert::{ImageAction, growth_max, rewrite_images};

/// Images of one article served through the proxy; the rest become links.
pub const MAX_IMAGES: usize = 100;
/// Longer image URLs become links (the `media.url` check).
pub const URL_MAX: usize = 2048;
/// Where a registered image is served (+ its key).
pub const PATH: &str = "/api/media/";
/// The image extensions a key keeps (the `media.key` check).
const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "avif"];
/// The most [`rewrite`] adds to a text without raw HTML (converted articles,
/// which leave this room); a manual article is checked after it.
pub const GROWTH_MAX: usize = MAX_IMAGES * growth_max(PATH.len() + 16 + ".jpeg".len());

/// A key [`key`] makes (the `media.key` check): 16 lowercase hex digits and
/// an optional image extension. Checked before a path's key reaches the
/// database.
pub fn is_key(key: &str) -> bool {
    let (hex, ext) = match key.split_once('.') {
        Some((hex, ext)) => (hex, Some(ext)),
        None => (key, None),
    };
    hex.len() == 16
        && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && ext.is_none_or(|e| EXTENSIONS.contains(&e))
}

/// `If-None-Match` (its entity tags, unquoted) matches a stored blob of
/// SHA-256 `sha` (its tag): `*` or the tag itself.
pub fn etag_matches(if_none_match: &[&str], sha: &str) -> bool {
    if_none_match.iter().any(|t| *t == "*" || *t == sha)
}

/// An image URL to register under its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaRef {
    pub key: String,
    pub url: String,
    /// Queued for the blob storage (a `store` source).
    pub store: bool,
}

/// The public id of an image URL: the first 16 hex digits of its SHA-256 and
/// the extension of its path when it is an image one (`3fa9c0d1e2b4a5f6.png`).
pub fn key(url: &url::Url) -> String {
    let digest = Sha256::digest(url.as_str().as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    let last = url.path().rsplit('/').next().unwrap_or_default();
    let ext = last
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| EXTENSIONS.contains(&e.as_str()));
    match ext {
        Some(e) => format!("{hex}.{e}"),
        None => hex,
    }
}

/// `markdown` with its absolute `http(s)` images as `mode` says, and the URLs
/// to register (distinct, in order).
pub fn rewrite(markdown: &str, mode: SourceImages) -> (String, Vec<MediaRef>) {
    let mut refs: Vec<MediaRef> = Vec::new();
    let mut proxied = 0;
    let out = rewrite_images(markdown, |url| {
        if mode == SourceImages::Link || proxied >= MAX_IMAGES || url.as_str().len() > URL_MAX {
            return ImageAction::Link;
        }
        proxied += 1;
        let key = key(url);
        if !refs.iter().any(|r| r.url == url.as_str()) {
            refs.push(MediaRef {
                key: key.clone(),
                url: url.to_string(),
                store: mode == SourceImages::Store,
            });
        }
        ImageAction::Src(format!("{PATH}{key}"))
    });
    (out, refs)
}

/// A fetched or stored image and the type its bytes show.
#[derive(Debug)]
pub struct Image {
    pub content_type: &'static str,
    pub bytes: bytes::Bytes,
    /// The blob's SHA-256 when served from the storage (the `ETag`).
    pub sha256: Option<String>,
}

/// The raster image type of `bytes` by their signature: PNG, JPEG, GIF,
/// WebP or AVIF; `None` for anything else (SVG, HTML, HEIC, …).
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    let at = |range: std::ops::Range<usize>| bytes.get(range);
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if at(0..4) == Some(b"RIFF") && at(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if is_avif(bytes) {
        Some("image/avif")
    } else {
        None
    }
}

/// An ISO-BMFF `ftyp` box whose major or a compatible brand is `avif` /
/// `avis` (an AVIF may carry the generic `mif1` as its major brand).
fn is_avif(bytes: &[u8]) -> bool {
    if bytes.get(4..8) != Some(b"ftyp") {
        return false;
    }
    let Some(size) = bytes
        .get(0..4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map(|s| u32::from_be_bytes(s) as usize)
    else {
        return false;
    };
    let Some(ftyp) = bytes.get(..size).filter(|_| size >= 16) else {
        return false;
    };
    let (compatible, _) = ftyp.get(16..).unwrap_or_default().as_chunks::<4>();
    ftyp.get(8..12)
        .into_iter()
        .chain(compatible.iter().map(|c| c.as_slice()))
        .any(|brand| brand == b"avif" || brand == b"avis")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_blob_matches_its_tag_or_any() {
        assert!(etag_matches(&["x", "abc"], "abc"));
        assert!(etag_matches(&["*"], "abc"));
        assert!(!etag_matches(&["abd"], "abc"));
        assert!(!etag_matches(&[], "abc"));
    }

    #[test]
    fn keys_hash_the_url_and_keep_an_image_extension() {
        let k = |u: &str| key(&url::Url::parse(u).expect("url"));
        let png = k("https://a.example/img/Photo.PNG?w=200");
        assert_eq!(png.len(), 16 + 4, "{png}");
        assert!(png.ends_with(".png") && png[..16].bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(
            k("https://a.example/img/photo.PNG?w=200"),
            k("https://a.example/img/photo.PNG?w=200")
        );
        assert_ne!(k("https://a.example/a.jpg"), k("https://a.example/b.jpg"));
        assert_eq!(k("https://a.example/x.svg").len(), 16);
        assert_eq!(k("https://a.example/v1.2/img").len(), 16);
        assert!(k("https://a.example/x.webp").ends_with(".webp"));
        for u in ["https://a.example/a.JPEG", "https://a.example/v1.2/img"] {
            assert!(is_key(&k(u)), "{u}");
        }
    }

    #[test]
    fn only_key_shapes_are_keys() {
        assert!(is_key("3fa9c0d1e2b4a5f6") && is_key("3fa9c0d1e2b4a5f6.avif"));
        for bad in [
            "",
            "3fa9c0d1e2b4a5f",
            "3fa9c0d1e2b4a5f6.svg",
            "3fa9c0d1e2b4a5f6.",
            "3fa9c0d1e2b4a5f6.png.png",
            "3FA9C0D1E2B4A5F6",
            "3fa9c0d1e2b4a5f\0",
            "3fa9c0d1e2b4a5f6\0",
        ] {
            assert!(!is_key(bad), "{bad:?}");
        }
    }

    #[test]
    fn proxy_registers_up_to_the_cap_and_links_the_rest() {
        let mut md =
            String::from("![a](https://a.example/a.png) ![again](https://a.example/a.png)\n\n");
        for i in 0..MAX_IMAGES {
            md.push_str(&format!("![i{i}](https://b.example/{i}.gif)\n\n"));
        }
        let (out, refs) = rewrite(&md, SourceImages::Proxy);
        // The repeated image counts against the cap but is registered once.
        assert_eq!(refs.len(), MAX_IMAGES - 1);
        assert_eq!(refs[0].url, "https://a.example/a.png");
        let first = format!("![a]({PATH}{})", refs[0].key);
        assert!(out.starts_with(&first), "{out}");
        assert_eq!(out.matches("](/api/media/").count(), MAX_IMAGES);
        assert!(
            out.contains("[i98](https://b.example/98.gif)"),
            "linked past the cap"
        );
        assert!(!out.contains("![i98]"));
        assert!(out.len() <= md.len() + GROWTH_MAX);
    }

    #[test]
    fn store_mode_rewrites_like_proxy_and_flags_the_refs() {
        let md = "![a](https://a.example/a.png)";
        let (proxied, refs) = rewrite(md, SourceImages::Proxy);
        assert!(!refs[0].store);
        let (stored, refs) = rewrite(md, SourceImages::Store);
        assert_eq!(stored, proxied);
        assert!(refs[0].store);
    }

    #[test]
    fn link_mode_and_long_urls_make_links() {
        let md = "![a](https://a.example/a.png) ![r](/rel.png)";
        let (out, refs) = rewrite(md, SourceImages::Link);
        assert_eq!(out, "[a](https://a.example/a.png) ![r](/rel.png)");
        assert!(refs.is_empty());
        let long = format!("![l](https://a.example/{}.png)", "x".repeat(URL_MAX));
        let (out, refs) = rewrite(&long, SourceImages::Proxy);
        assert_eq!(out, long[1..]);
        assert!(refs.is_empty());
    }

    fn ftyp(major: &[u8; 4], compatible: &[&[u8; 4]]) -> Vec<u8> {
        let size = 16 + 4 * compatible.len();
        let mut b = u32::try_from(size).expect("small").to_be_bytes().to_vec();
        b.extend_from_slice(b"ftyp");
        b.extend_from_slice(major);
        b.extend_from_slice(&[0, 0, 0, 0]);
        for c in compatible {
            b.extend_from_slice(*c);
        }
        b.extend_from_slice(b"\0\0\0\x08mdat");
        b
    }

    #[test]
    fn raster_images_by_signature() {
        let cases: [(&[u8], &str); 6] = [
            (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", "image/png"),
            (&[0xff, 0xd8, 0xff, 0xe0, 0, 0x10], "image/jpeg"),
            (b"GIF89a\x01\0\x01\0", "image/gif"),
            (b"GIF87a\x01\0\x01\0", "image/gif"),
            (b"RIFF\x24\0\0\0WEBPVP8 ", "image/webp"),
            (&ftyp(b"avif", &[b"mif1"]), "image/avif"),
        ];
        for (bytes, want) in cases {
            assert_eq!(sniff(bytes), Some(want), "{want}");
        }
        assert_eq!(sniff(&ftyp(b"mif1", &[b"avif"])), Some("image/avif"));
        assert_eq!(sniff(&ftyp(b"avis", &[])), Some("image/avif"));
    }

    #[test]
    fn everything_else_is_refused() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
        let xml_svg = b"<?xml version=\"1.0\"?><svg/>";
        let heic = ftyp(b"heic", &[b"mif1", b"heic"]);
        // A box size larger than the body, or too small for a brand list.
        let truncated = b"\0\0\x01\0ftypavif".to_vec();
        let tiny = b"\0\0\0\x08ftypavif".to_vec();
        for bad in [
            &svg[..],
            xml_svg,
            b"<!doctype html><html><img src=x onerror=alert(1)>",
            b"%PDF-1.7",
            b"\x89PN",
            b"RIFF\x24\0\0\0WAVEfmt ",
            b"",
            &heic,
            &truncated,
            &tiny,
        ] {
            assert_eq!(sniff(bad), None, "{:?}", String::from_utf8_lossy(bad));
        }
    }
}
