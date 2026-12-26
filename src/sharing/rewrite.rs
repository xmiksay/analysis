//! A publisher's text made readable outside its space (pure): each link and
//! image destination is kept, pointed elsewhere or turned into its text, as
//! the caller decides (`read::text`). Markdown links only (inline,
//! reference, autolinks), as `links::extract` reads them; code is untouched.
//! The written text is settled: dropping a link's syntax can join its
//! neighbours into a new link or image (`[a][](/attachments/1)(/news/…)`),
//! so it is read again until every link and image is one written here.

use std::collections::HashSet;
use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Parser, Tag, TagEnd};

use crate::shares::snapshot::{escape, fixpoint, options};

/// What becomes of one destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Left as written.
    Keep,
    /// The same link / image to another destination.
    Dest(String),
    /// A link's label, an image's alt text, as plain text.
    Text,
}

/// One change of the text.
struct Edit {
    range: Range<usize>,
    with: String,
}

/// A link being read.
struct OpenLink {
    range: Range<usize>,
    label: Option<Range<usize>>,
    action: Action,
    /// An autolink (`<scheme:…>`): its text collected.
    auto: Option<String>,
}

/// `d` safe inside `<…>`: the characters that would end it encoded.
fn angle(d: &str) -> String {
    let mut out = String::with_capacity(d.len());
    for c in d.chars() {
        match c {
            '<' | '>' | ' ' | '\\' => out.push_str(&format!("%{:02X}", u32::from(c))),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// `md` with each link's destination through `link` and each image's
/// (outside other images) through `image`, settled.
pub fn rewrite(
    md: &str,
    mut link: impl FnMut(&str) -> Action,
    mut image: impl FnMut(&str) -> Action,
) -> String {
    let (mut links, mut images) = (HashSet::new(), HashSet::new());
    let out = once(
        md,
        |d| allow(&mut links, d, link(d)),
        |s| allow(&mut images, s, image(s)),
    );
    let keep = |ok: bool| if ok { Action::Keep } else { Action::Text };
    fixpoint(out, |md| {
        once(
            md,
            |d| keep(links.contains(d)),
            |s| keep(images.contains(s)),
        )
    })
}

/// `action` of destination `d`, the destination it leaves (as read back from
/// the written text) recorded in `set`.
fn allow(set: &mut HashSet<String>, d: &str, action: Action) -> Action {
    match &action {
        Action::Keep => {
            set.insert(d.to_string());
        }
        Action::Dest(to) => {
            set.extend(read_back(&angle(to)));
        }
        Action::Text => {}
    }
    action
}

/// The destination a reader reads from `<written>` (entities decoded).
fn read_back(written: &str) -> Option<String> {
    let md = format!("[x](<{written}>)");
    Parser::new(&md).find_map(|e| match e {
        Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.into_string()),
        _ => None,
    })
}

/// One pass of [`rewrite`].
fn once(
    md: &str,
    mut link: impl FnMut(&str) -> Action,
    mut image: impl FnMut(&str) -> Action,
) -> String {
    let mut edits: Vec<Edit> = Vec::new();
    let mut links: Vec<OpenLink> = Vec::new();
    // The outermost image being read: its range, source and alt text.
    let mut img: Option<(Range<usize>, String, String)> = None;
    let mut depth = 0usize;
    for (event, range) in Parser::new_ext(md, options()).into_offset_iter() {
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
                action: link(&dest_url),
                auto: matches!(link_type, LinkType::Autolink | LinkType::Email).then(String::new),
            }),
            Event::End(TagEnd::Link) if depth == 0 => {
                if let Some(l) = links.pop() {
                    close(l, &mut edits);
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                if depth == 0 {
                    img = Some((range, dest_url.to_string(), String::new()));
                }
                depth += 1;
            }
            Event::End(TagEnd::Image) => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some((range, src, alt)) = img.take()
                {
                    let with = match image(&src) {
                        Action::Keep => continue,
                        Action::Dest(d) => format!("![{}](<{}>)", escape(&alt), angle(&d)),
                        Action::Text => escape(&alt),
                    };
                    edits.push(Edit { range, with });
                }
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((_, _, alt)) = &mut img {
                    alt.push_str(&t);
                } else if let Some(OpenLink {
                    auto: Some(text), ..
                }) = links.last_mut()
                {
                    text.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, _, alt)) = &mut img {
                    alt.push(' ');
                }
            }
            _ => {}
        }
    }
    apply(md, edits)
}

/// The edits of a closed link.
fn close(l: OpenLink, edits: &mut Vec<Edit>) {
    let edit = |range, with: &str| Edit {
        range,
        with: with.to_string(),
    };
    match (l.action, l.auto, l.label) {
        (Action::Keep, _, _) => {}
        (Action::Text, Some(text), _) => edits.push(edit(l.range, &escape(&text))),
        (Action::Dest(d), Some(text), _) => edits.push(edit(
            l.range,
            &format!("[{}](<{}>)", escape(&text), angle(&d)),
        )),
        (Action::Text, None, Some(label)) => {
            edits.push(edit(l.range.start..label.start, ""));
            edits.push(edit(label.end..l.range.end, ""));
        }
        (Action::Dest(d), None, Some(label)) => {
            edits.push(edit(l.range.start..label.start, "["));
            edits.push(edit(label.end..l.range.end, &format!("](<{}>)", angle(&d))));
        }
        (Action::Text, None, None) => edits.push(edit(l.range, "")),
        (Action::Dest(d), None, None) => {
            edits.push(edit(l.range, &format!("[](<{}>)", angle(&d))));
        }
    }
}

fn apply(md: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| e.range.start);
    let mut out = String::with_capacity(md.len());
    let mut copied = 0;
    for e in edits {
        if e.range.start < copied {
            // Inside an edit already made: never writes a byte twice.
            continue;
        }
        push(&mut out, md.get(copied..e.range.start).unwrap_or_default());
        push(&mut out, &e.with);
        copied = e.range.end;
    }
    push(&mut out, md.get(copied..).unwrap_or_default());
    out
}

/// Appends `chunk`; a `!` that would now open an image (`[x](/attachments/1)`
/// as text `!` before a link) is escaped first.
fn push(out: &mut String, chunk: &str) {
    if chunk.starts_with('[')
        && let Some(head) = out.strip_suffix('!')
    {
        let slashes = head.bytes().rev().take_while(|b| *b == b'\\').count();
        if slashes % 2 == 0 {
            out.insert(out.len() - 1, '\\');
        }
    }
    out.push_str(chunk);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(md: &str) -> String {
        rewrite(
            md,
            |d| match d {
                "/news/1" => Action::Dest("https://x.cz/a".into()),
                "/attachments/1" => Action::Text,
                d if d.starts_with("/topics/") => Action::Dest(format!("/@pub{d}")),
                _ => Action::Keep,
            },
            |src| match src {
                "/api/media/k.png" => Action::Dest("/p/pub/media/k.png".into()),
                "https://cdn.cz/i.png" => Action::Keep,
                _ => Action::Text,
            },
        )
    }

    #[test]
    fn links_are_kept_pointed_elsewhere_or_text() {
        assert_eq!(
            links("See [the **news**](/news/1), [file](/attachments/1) and [t](/topics/t#x)."),
            "See [the **news**](<https://x.cz/a>), file and [t](</@pub/topics/t#x>)."
        );
        assert_eq!(
            links("[e](https://e.cz) <https://e.cz/a> [r][x]\n\n[x]: /topics/r"),
            "[e](https://e.cz) <https://e.cz/a> [r](</@pub/topics/r>)\n\n[x]: /topics/r"
        );
        assert_eq!(
            links("`[c](/news/1)`\n\n    [i](/news/1)\n"),
            "`[c](/news/1)`\n\n    [i](/news/1)\n"
        );
    }

    #[test]
    fn images_are_kept_pointed_elsewhere_or_alt_text() {
        assert_eq!(
            links("![a *b*](/api/media/k.png) ![c](https://cdn.cz/i.png) ![d](/api/x)"),
            "![a b](</p/pub/media/k.png>) ![c](https://cdn.cz/i.png) d"
        );
        // An image inside a rewritten link keeps its own rewrite.
        assert_eq!(
            links("[![a](/api/media/k.png)](/attachments/1)"),
            "![a](</p/pub/media/k.png>)"
        );
    }

    #[test]
    fn destinations_cannot_break_out() {
        let md = rewrite(
            "[a](/x) <https://a.cz>",
            |_| Action::Dest("/y> [z](/w) <q".into()),
            |_| Action::Keep,
        );
        assert_eq!(
            md,
            "[a](</y%3E%20[z](/w)%20%3Cq>) [https\\:\\/\\/a\\.cz](</y%3E%20[z](/w)%20%3Cq>)"
        );
    }

    #[test]
    fn a_bang_before_a_rewritten_link_never_makes_an_image() {
        assert_eq!(
            links("[!](/attachments/1)[c](/topics/a)"),
            "\\![c](</@pub/topics/a>)"
        );
        assert_eq!(
            links("[!](/attachments/1)[e](https://e.cz)"),
            "\\![e](https://e.cz)"
        );
        assert_eq!(
            links("[wow!](/attachments/1)[c](/topics/a)"),
            "wow\\![c](</@pub/topics/a>)"
        );
        // Escaped already, or not before a link: left alone.
        assert_eq!(links("\\![c](/topics/a)"), "\\![c](</@pub/topics/a>)");
        assert_eq!(links("[!](/attachments/1) [c]"), "! [c]");
    }

    #[test]
    fn links_joined_by_a_removed_link_become_text() {
        let id = "6f9619ff-8b86-d011-b42d-00c04fc964ff";
        // `[](/attachments/1)` is dropped and joins `[alt]` and `(/news/…)`.
        assert_eq!(
            links(&format!("[alt][](/attachments/1)(/news/{id})")),
            "alt"
        );
        assert_eq!(links("[alt][](/attachments/1)(/api/spaces)"), "alt");
        // … or `![a]` and a `/p/` path into an image.
        assert_eq!(links("![a][](/attachments/1)(/p/pub/../api/x)"), "a");
        // A label's brackets around a removed link.
        assert_eq!(links("[a [b](/attachments/1) c](/api/x)"), "a b c");
        // What the rewrite wrote stays, entities included.
        let md = rewrite(
            "[a](/x)",
            |_| Action::Dest("/y?a&amp;b".into()),
            |_| Action::Keep,
        );
        assert_eq!(md, "[a](</y?a&amp;b>)");
    }

    #[test]
    fn autolinks_as_text_are_escaped() {
        let md = rewrite("<ab:![x](y)>", |_| Action::Text, |_| Action::Keep);
        assert_eq!(md, "ab\\:\\!\\[x\\]\\(y\\)");
    }
}
