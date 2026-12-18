//! The images of a markdown text, rewritten one by one: a post-pass over the
//! converter's output or over markdown written by hand. The caller decides,
//! per absolute `http(s)` image, whether it keeps its source, gets a new
//! destination or becomes a plain link; other images (relative, `data:`,
//! other schemes) and everything else are copied byte for byte.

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
    /// A plain link to the same target: its `!` dropped.
    Link,
}

/// Characters kept of a rewritten image's alt text.
pub const ALT_MAX: usize = 100;

/// The bytes a rewritten image ([`ImageAction::Src`] with `dest`) may add
/// at most to the text: its alt escaped (≤ 2 × 4 bytes a character) and the
/// new destination, the source being at least `![](x)` long.
pub const fn growth_max(dest_len: usize) -> usize {
    "![]()".len() + 8 * ALT_MAX + dest_len
}

/// The pulldown-cmark options of the converter's markdown side.
fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
}

/// An image being rewritten: its source range, new destination and alt text.
struct Open {
    range: Range<usize>,
    dest: String,
    alt: String,
}

/// `md` with each absolute `http(s)` image as `decide` says (called once per
/// image, in order; images in an image's alt text are left alone).
pub fn rewrite_images(md: &str, mut decide: impl FnMut(&Url) -> ImageAction) -> String {
    let mut out = String::with_capacity(md.len());
    // Source bytes up to here are in `out` (or deliberately dropped).
    let mut copied = 0;
    let mut depth = 0usize;
    let mut open: Option<Open> = None;
    for (event, range) in Parser::new_ext(md, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Image { dest_url, .. }) => {
                depth += 1;
                if depth > 1 || range.start < copied {
                    continue;
                }
                let action = match web_url(&dest_url) {
                    Some(url) => decide(&url),
                    None => ImageAction::Keep,
                };
                match action {
                    ImageAction::Keep => {}
                    ImageAction::Link => {
                        if md.get(range.start..range.start + 1) == Some("!") {
                            out.push_str(md.get(copied..range.start).unwrap_or_default());
                            copied = range.start + 1;
                        }
                    }
                    ImageAction::Src(dest) => {
                        open = Some(Open {
                            range,
                            dest,
                            alt: String::new(),
                        });
                    }
                }
            }
            Event::End(TagEnd::Image) => {
                depth = depth.saturating_sub(1);
                if depth > 0 {
                    continue;
                }
                if let Some(img) = open.take() {
                    out.push_str(md.get(copied..img.range.start).unwrap_or_default());
                    push_image(&mut out, &img.alt, &img.dest);
                    copied = img.range.end;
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

/// `raw` if it is an absolute `http(s)` URL with a host.
fn web_url(raw: &str) -> Option<Url> {
    Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
}

/// `![alt](dest)`: the alt text's words joined by single spaces, cut to
/// [`ALT_MAX`] characters, escaped as text.
fn push_image(out: &mut String, alt: &str, dest: &str) {
    out.push_str("![");
    let alt = escape::normalize(alt, &mut false);
    let words = alt.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = words.chars().take(ALT_MAX).peekable();
    while let Some(c) = chars.next() {
        escape::push_char(out, c, chars.peek().copied(), LinePos::Mid, false);
    }
    out.push_str("](");
    out.push_str(dest);
    out.push(')');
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
        // Inline HTML (`<b>`) is not text: dropped.
        assert!(alt.starts_with(r"a \] \[x\] c w w"), "{alt}");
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
}
