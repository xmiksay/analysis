//! A public text's markdown as HTML (pure), the start of a text as a page's
//! description, HTML escaping.

use pulldown_cmark::{CowStr, Event, Parser, Tag, TagEnd};

use crate::shares::snapshot::options;

/// Characters of the `description` meta (the start of the text).
const DESCRIPTION_MAX: usize = 200;

/// A public text's markdown as HTML: raw HTML as text, a link only where
/// `keep_link` says (others become their label; an app path `/…` without
/// `rel`), an image only where `image` gives its source (others become their
/// alt text). Of the share page (`shares::html`) and the public spaces'
/// pages (`sharing::public`).
pub fn body_with(
    md: &str,
    keep_link: impl Fn(&str) -> bool,
    image_src: impl Fn(&str) -> Option<String>,
) -> String {
    let link = |d: &str| keep_link(d).then(|| d.trim().to_string());
    body_with_links(md, link, image_src)
}

/// [`body_with`], each link's destination given by `link` (`None`: its label
/// only): the feeds make the app's paths absolute.
pub fn body_with_links(
    md: &str,
    link: impl Fn(&str) -> Option<String>,
    image_src: impl Fn(&str) -> Option<String>,
) -> String {
    let mut events: Vec<Event> = Vec::new();
    // Per open link: whether its tag was written.
    let mut links: Vec<bool> = Vec::new();
    // The image being read: its frozen source (if any) and alt text.
    let mut image: Option<(Option<String>, String)> = None;
    let mut depth = 0usize;
    for event in Parser::new_ext(md, options()) {
        if depth > 0 {
            match event {
                Event::Start(Tag::Image { .. }) => depth += 1,
                Event::End(TagEnd::Image) => {
                    depth -= 1;
                    if depth == 0
                        && let Some((src, alt)) = image.take()
                    {
                        events.push(match src {
                            Some(src) => Event::Html(
                                format!(
                                    "<img src=\"{src}\" alt=\"{}\" loading=\"lazy\">",
                                    escape(&alt)
                                )
                                .into(),
                            ),
                            None => Event::Text(alt.into()),
                        });
                    }
                }
                Event::Text(t) | Event::Code(t) => {
                    if let Some((_, alt)) = &mut image {
                        alt.push_str(&t);
                    }
                }
                Event::SoftBreak | Event::HardBreak => {
                    if let Some((_, alt)) = &mut image {
                        alt.push(' ');
                    }
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Html(t) | Event::InlineHtml(t) => events.push(Event::Text(t)),
            Event::Start(Tag::Link { dest_url, .. }) => {
                let href = link(&dest_url);
                links.push(href.is_some());
                if let Some(href) = href {
                    let rel = if dest_url.trim().starts_with('/') {
                        ""
                    } else {
                        " rel=\"nofollow noopener noreferrer\""
                    };
                    events.push(Event::Html(
                        format!("<a href=\"{}\"{rel}>", escape(&href)).into(),
                    ));
                }
            }
            Event::End(TagEnd::Link) => {
                if links.pop().unwrap_or(false) {
                    events.push(Event::Html(CowStr::Borrowed("</a>")));
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                depth = 1;
                let src = image_src(&dest_url);
                image = Some((src.map(|s| escape(&s)), String::new()));
            }
            e => events.push(e),
        }
    }
    let mut out = String::with_capacity(md.len() * 3 / 2);
    pulldown_cmark::html::push_html(&mut out, events.into_iter());
    out
}

/// The start of the text (its words, without markup), at most
/// [`DESCRIPTION_MAX`] characters.
pub fn description(md: &str) -> String {
    let mut text = String::new();
    for event in Parser::new_ext(md, options()) {
        match event {
            Event::Text(t) | Event::Code(t) => text.push_str(&t),
            Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
            ) => {}
            Event::SoftBreak | Event::HardBreak | Event::End(_) => text.push(' '),
            _ => {}
        }
        if text.chars().count() > DESCRIPTION_MAX * 2 {
            break;
        }
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let joined = words.join(" ");
    match joined.char_indices().nth(DESCRIPTION_MAX) {
        Some((at, _)) => format!("{}…", joined[..at].trim_end()),
        None => joined,
    }
}

/// `s` as HTML text or a quoted attribute value.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn description_is_the_start_of_the_text() {
        let long = "word ".repeat(100);
        let d = description(&format!("# Head\n\n{long}"));
        assert!(d.starts_with("Head word word"), "{d}");
        assert!(
            d.ends_with('…') && d.chars().count() <= DESCRIPTION_MAX + 1,
            "{d}"
        );
        assert_eq!(description("*a*  \n`b`"), "a b");
    }
}
