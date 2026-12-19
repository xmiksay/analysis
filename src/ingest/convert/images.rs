//! The images of a markdown text, rewritten one by one: a post-pass over the
//! converter's output or over markdown written by hand. The caller decides,
//! per absolute `http(s)` image, whether it keeps its source, gets a new
//! destination or becomes a plain link; other images (relative, `data:`,
//! other schemes) and everything else are copied byte for byte — but raw
//! HTML, which the renderer (raw HTML disabled) shows as text and whose
//! markdown it parses, is defused first ([`defuse_html`]).

use std::borrow::Cow;
use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use url::Url;

use super::escape::{self, LinePos};

/// What becomes of one image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageAction {
    /// Its source stays as it is.
    Keep,
    /// Rewritten as `![alt](dest)`: the alt text as plain text (at most
    /// [`ALT_MAX`] characters), the title dropped. `dest` is written as
    /// given: the caller makes it a valid destination.
    Src(String),
    /// A plain link to the same target: its `!` dropped. The images in its
    /// alt text — and the image itself when it is inside a link already —
    /// become their alt text (a link cannot hold a link, and an image in a
    /// link would still be shown).
    Link,
}

/// Characters kept of a rewritten image's alt text.
pub const ALT_MAX: usize = 100;

/// Passes of [`defuse_html`] before it escapes every `<`.
const DEFUSE_PASSES: usize = 4;

/// The bytes a rewritten image ([`ImageAction::Src`] with `dest`) may add
/// at most to a text without raw HTML (the converter's output): its alt
/// escaped (≤ 2 × 4 bytes a character) and the new destination, the source
/// being at least `![](x)` long. A [`ImageAction::Link`] never adds any.
pub const fn growth_max(dest_len: usize) -> usize {
    "![]()".len() + 8 * ALT_MAX + dest_len
}

/// The pulldown-cmark options of the converter's markdown side.
fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
}

/// What an image being rewritten becomes.
enum Write {
    /// `![alt](dest)`.
    Src(String),
    /// Its alt text, at most as long as its source.
    Alt,
}

/// An image being rewritten: its source range, image nesting level, what it
/// becomes and its alt text.
struct Open {
    range: Range<usize>,
    level: usize,
    write: Write,
    alt: String,
}

impl Open {
    fn new(range: Range<usize>, level: usize, write: Write) -> Option<Self> {
        Some(Self {
            range,
            level,
            write,
            alt: String::new(),
        })
    }
}

/// `md` with each absolute `http(s)` image as `decide` says (called once per
/// image outside other images, in order; images in an image's alt text are
/// left alone unless it becomes a link).
pub fn rewrite_images(md: &str, mut decide: impl FnMut(&Url) -> ImageAction) -> String {
    let md = defuse_html(md);
    let md = md.as_ref();
    let mut out = String::with_capacity(md.len());
    // Source bytes up to here are in `out` (or deliberately dropped).
    let mut copied = 0;
    let (mut depth, mut links) = (0usize, 0usize);
    // The outermost image became a link: the images in it become text.
    let mut linked = false;
    let mut open: Option<Open> = None;
    for (event, range) in Parser::new_ext(md, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { .. }) => links += 1,
            Event::End(TagEnd::Link) => links = links.saturating_sub(1),
            Event::Start(Tag::Image { dest_url, .. }) => {
                depth += 1;
                if open.is_some() || range.start < copied {
                    continue;
                }
                if depth > 1 {
                    if linked {
                        open = Open::new(range, depth, Write::Alt);
                    }
                    continue;
                }
                let action = match web_url(&dest_url) {
                    Some(url) => decide(&url),
                    None => ImageAction::Keep,
                };
                match action {
                    ImageAction::Keep => {}
                    ImageAction::Link if links > 0 => open = Open::new(range, depth, Write::Alt),
                    ImageAction::Link => {
                        if md.get(range.start..range.start + 1) == Some("!") {
                            out.push_str(md.get(copied..range.start).unwrap_or_default());
                            copied = range.start + 1;
                            linked = true;
                        }
                    }
                    ImageAction::Src(dest) => open = Open::new(range, depth, Write::Src(dest)),
                }
            }
            Event::End(TagEnd::Image) => {
                if let Some(img) = open.take_if(|o| o.level == depth) {
                    out.push_str(md.get(copied..img.range.start).unwrap_or_default());
                    match img.write {
                        Write::Src(dest) => push_image(&mut out, &img.alt, &dest),
                        Write::Alt => push_alt(&mut out, &img.alt, img.range.len()),
                    }
                    copied = img.range.end;
                }
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    linked = false;
                }
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some(img) = &mut open {
                    img.alt.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(img) = &mut open {
                    img.alt.push(' ');
                }
            }
            _ => {}
        }
    }
    out.push_str(md.get(copied..).unwrap_or_default());
    out
}

/// `md` as a renderer with raw HTML disabled reads it: each `<` of raw HTML
/// (blocks and inline) written `&lt;` — shown the same, but the markdown in
/// and around it (an image in a `<div>` block or in an attribute) is parsed
/// as such. A defused block may expose new raw HTML (a block turned paragraph
/// takes the next lines as its own), so it repeats; after [`DEFUSE_PASSES`]
/// every `<` is escaped.
pub fn defuse_html(md: &str) -> Cow<'_, str> {
    let mut text = Cow::Borrowed(md);
    if !md.contains('<') {
        return text;
    }
    for _ in 0..DEFUSE_PASSES {
        let html: Vec<Range<usize>> = Parser::new_ext(&text, options())
            .into_offset_iter()
            .filter(|(e, _)| matches!(e, Event::Html(_) | Event::InlineHtml(_)))
            .map(|(_, r)| r)
            .collect();
        if html.is_empty() {
            return text;
        }
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        for r in html {
            if r.start < copied {
                continue;
            }
            out.push_str(text.get(copied..r.start).unwrap_or_default());
            out.push_str(&text.get(r.clone()).unwrap_or_default().replace('<', "&lt;"));
            copied = r.end;
        }
        out.push_str(text.get(copied..).unwrap_or_default());
        text = Cow::Owned(out);
    }
    Cow::Owned(text.replace('<', "&lt;"))
}

/// `raw` if it is an absolute `http(s)` URL with a host.
fn web_url(raw: &str) -> Option<Url> {
    Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
}

/// `![alt](dest)`: the alt text as [`push_alt`] writes it.
fn push_image(out: &mut String, alt: &str, dest: &str) {
    out.push_str("![");
    push_alt(out, alt, usize::MAX);
    out.push_str("](");
    out.push_str(dest);
    out.push(')');
}

/// The alt text's words joined by single spaces, cut to [`ALT_MAX`]
/// characters and to at most `budget` bytes written, escaped as text.
fn push_alt(out: &mut String, alt: &str, budget: usize) {
    let alt = escape::normalize(alt, &mut false);
    let words = alt.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut room = budget;
    // Room for each character's escape too.
    let kept: Vec<char> = words
        .chars()
        .take(ALT_MAX)
        .take_while(|c| match room.checked_sub(1 + c.len_utf8()) {
            Some(rest) => {
                room = rest;
                true
            }
            None => false,
        })
        .collect();
    let line = out.rsplit('\n').next().unwrap_or_default();
    let mut pos = if line.chars().all(|c| matches!(c, ' ' | '\t' | '>')) {
        LinePos::Start
    } else {
        LinePos::Mid
    };
    let mut chars = kept.into_iter().peekable();
    while let Some(c) = chars.next() {
        pos = escape::push_char(out, c, chars.peek().copied(), pos, false);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Images of `a.example` get `/m/{n}`, of `link.example` become links.
    fn rewrite(md: &str) -> (String, Vec<String>) {
        let mut seen = Vec::new();
        let out = rewrite_images(md, |url| {
            seen.push(url.to_string());
            match url.host_str() {
                Some("a.example") => ImageAction::Src(format!("/m/{}", seen.len())),
                Some("link.example") => ImageAction::Link,
                _ => ImageAction::Keep,
            }
        });
        (out, seen)
    }

    #[test]
    fn rewrites_each_web_image_in_place() {
        let md = "# T\n\nText ![A *pic*](https://a.example/x.png \"t\") and \
                  ![b](https://link.example/y.png) end.\n\n- ![c](http://k.example/z)\n";
        let (out, seen) = rewrite(md);
        assert_eq!(
            out,
            "# T\n\nText ![A pic](/m/1) and [b](https://link.example/y.png) end.\n\n\
             - ![c](http://k.example/z)\n"
        );
        assert_eq!(
            seen,
            [
                "https://a.example/x.png",
                "https://link.example/y.png",
                "http://k.example/z"
            ]
        );
    }

    #[test]
    fn other_images_and_code_are_untouched() {
        let md = "![r](/api/media/abc.png) ![d](data:image/png;base64,AA) \
                  ![j](javascript:x)\n\n`![c](https://a.example/c.png)`\n\n    \
                  ![i](https://a.example/i.png)\n";
        let (out, seen) = rewrite(md);
        assert_eq!(out, md);
        assert!(seen.is_empty(), "{seen:?}");
    }

    #[test]
    fn reference_images_and_images_in_links() {
        let md = "[![logo](https://a.example/l.png)](https://site.example/)\n\n\
                  ![ref][r]\n\n[r]: https://link.example/r.png\n";
        let (out, _) = rewrite(md);
        assert_eq!(
            out,
            "[![logo](/m/1)](https://site.example/)\n\n[ref][r]\n\n\
             [r]: https://link.example/r.png\n"
        );
    }

    #[test]
    fn alt_text_is_escaped_and_capped() {
        let long = "w ".repeat(200);
        let md = format!("![a \\] [x] <b> *c*\n{long}](https://a.example/p.png)");
        let (out, _) = rewrite(&md);
        let alt = out
            .strip_prefix("![")
            .and_then(|s| s.strip_suffix("](/m/1)"))
            .expect("one image");
        // Raw HTML (`<b>`) is text to a renderer without HTML: kept, escaped.
        assert!(alt.starts_with(r"a \] \[x\] \<b\> c w w"), "{alt}");
        let unescaped = alt.replace('\\', "");
        assert_eq!(unescaped.chars().count(), ALT_MAX, "{alt}");
        assert!(out.len() <= md.len() + growth_max("/m/1".len()));
    }

    #[test]
    fn nested_images_in_alt_text_are_left_alone() {
        let md = "![outer ![inner](https://a.example/i.png)](https://a.example/o.png)";
        let (out, seen) = rewrite(md);
        assert_eq!(seen, ["https://a.example/o.png"]);
        assert_eq!(out, "![outer inner](/m/1)");
    }

    #[test]
    fn images_in_an_image_made_a_link_become_text() {
        let md = "![o ![i](https://a.example/i.png) *e*](https://link.example/o.png)";
        let (out, seen) = rewrite(md);
        assert_eq!(seen, ["https://link.example/o.png"]);
        assert_eq!(out, "[o i *e*](https://link.example/o.png)");
        // Deeper ones go with the alt text of theirs.
        let md = "![o ![i ![j](https://a.example/j.png)](/r.png)](https://link.example/o.png)";
        assert_eq!(rewrite(md).0, "[o i j](https://link.example/o.png)");
    }

    #[test]
    fn an_image_made_a_link_inside_a_link_becomes_text() {
        let md = "[![a *b*](https://link.example/a.png)](https://site.example/) \
                  [x ![c](https://link.example/c.png)][r]\n\n[r]: https://site.example/r\n";
        let (out, seen) = rewrite(md);
        assert_eq!(seen.len(), 2);
        assert_eq!(
            out,
            "[a b](https://site.example/) [x c][r]\n\n[r]: https://site.example/r\n"
        );
        // Never longer than the image it replaces.
        let md = format!(
            "[![{}](https://link.example/a.png)](https://s.example/)",
            "*".repeat(30)
        );
        let (out, _) = rewrite(&md);
        assert!(out.len() <= md.len(), "{out}");
        assert!(!out.contains("!["), "{out}");
    }

    #[test]
    fn markdown_in_raw_html_is_rewritten() {
        let md = "<div>\n![x](https://a.example/x.png)\n</div>\n\n\
                  <span title=\"![y](https://link.example/y.png)\">s</span>\n\n\
                  <!-- ![z](https://a.example/z.png) -->\n";
        let (out, seen) = rewrite(md);
        assert_eq!(
            seen,
            [
                "https://a.example/x.png",
                "https://link.example/y.png",
                "https://a.example/z.png"
            ]
        );
        assert_eq!(
            out,
            "&lt;div>\n![x](/m/1)\n&lt;/div>\n\n\
             &lt;span title=\"[y](https://link.example/y.png)\">s&lt;/span>\n\n\
             &lt;!-- ![z](/m/3) -->\n"
        );
        // Without raw HTML nothing changes but the images.
        let plain = "a < b `<i>` ![x](https://k.example/x.png)\n";
        assert_eq!(rewrite(plain).0, plain);
    }

    #[test]
    fn html_exposed_by_a_defused_block_is_defused_too() {
        // The comment block turns paragraph; the indented line, code before,
        // continues it and its tag becomes raw HTML.
        let md = "<!--\n-->\n    <b title=\"![x](https://a.example/x.png)\">\n";
        let (out, seen) = rewrite(md);
        assert_eq!(seen, ["https://a.example/x.png"]);
        assert!(!out.contains('<'), "{out}");
        assert!(out.contains("![x](/m/1)"), "{out}");
    }
}
