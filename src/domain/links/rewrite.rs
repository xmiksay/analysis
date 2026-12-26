//! The link / image walker of markdown texts made readable elsewhere (pure):
//! `shares::snapshot` (a record text made public) and `sharing::rewrite`
//! (a publisher's text for a reader or the web) both rewrite with it.
//! [`walk`] reads each link destination and each image source (outside
//! other images) once, a callback deciding what becomes of it
//! ([`Action`]); [`Walk::apply`] writes the text. Markdown links only
//! (inline, reference, autolinks), as [`super::extract`] reads them; code
//! is untouched, raw HTML is the caller's.
//!
//! Dropping a link's syntax can join its neighbours into a new link or
//! image (`[a][](/x)(/y)`), so a caller [`settle`]s what it wrote.

use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};

/// The pulldown-cmark options of record texts (the reader: GFM tables and
/// strikethrough).
pub fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
}

/// What becomes of one destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action<D = String> {
    /// Left as written.
    Keep,
    /// The same link / image to another destination (written as
    /// [`Walk::apply`]'s `dest` finds it; not found: [`Action::Text`]).
    Dest(D),
    /// A link's label, an image's alt text, as plain text.
    Text,
}

/// A link or image to rewrite (never [`Action::Keep`]).
#[derive(Debug)]
enum Edit<D> {
    Link {
        range: Range<usize>,
        /// The range of its label (none: empty).
        label: Option<Range<usize>>,
        /// An autolink (`<scheme:…>`, `<a@b.cz>`): its text.
        auto: Option<String>,
        action: Action<D>,
    },
    Image {
        range: Range<usize>,
        alt: String,
        action: Action<D>,
    },
}

impl<D> Edit<D> {
    fn start(&self) -> usize {
        match self {
            Self::Link { range, .. } | Self::Image { range, .. } => range.start,
        }
    }

    fn action(&self) -> &Action<D> {
        match self {
            Self::Link { action, .. } | Self::Image { action, .. } => action,
        }
    }
}

/// A text read by [`walk`]: its edits in text order.
#[derive(Debug)]
pub struct Walk<D> {
    edits: Vec<Edit<D>>,
}

/// A link being read.
struct OpenLink<D> {
    range: Range<usize>,
    label: Option<Range<usize>>,
    action: Action<D>,
    auto: Option<String>,
}

/// Reads `md`: each link's destination through `link`, each image's
/// (outside other images) through `image`, in the order they close.
pub fn walk<D>(
    md: &str,
    mut link: impl FnMut(&str) -> Action<D>,
    mut image: impl FnMut(&str) -> Action<D>,
) -> Walk<D> {
    let mut edits = Vec::new();
    let mut links: Vec<OpenLink<D>> = Vec::new();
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
                if let Some(l) = links.pop()
                    && !matches!(l.action, Action::Keep)
                {
                    edits.push(Edit::Link {
                        range: l.range,
                        label: l.label,
                        auto: l.auto,
                        action: l.action,
                    });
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
                    let action = image(&src);
                    if !matches!(action, Action::Keep) {
                        edits.push(Edit::Image { range, alt, action });
                    }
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
    edits.sort_by_key(Edit::start);
    Walk { edits }
}

impl<D> Walk<D> {
    /// The destinations to find, in text order (repeats included).
    pub fn dests(&self) -> impl Iterator<Item = &D> {
        self.edits.iter().filter_map(|e| match e.action() {
            Action::Dest(d) => Some(d),
            Action::Keep | Action::Text => None,
        })
    }

    /// `md` (the text read) with every edit made, each [`Action::Dest`]
    /// written as `dest` finds it — the destination's markdown, [`angle`]
    /// unless it is of a fixed safe shape —, else as text.
    pub fn apply(self, md: &str, mut dest: impl FnMut(&D) -> Option<String>) -> String {
        let mut pieces: Vec<(Range<usize>, String)> = Vec::new();
        for edit in self.edits {
            match edit {
                Edit::Link {
                    range,
                    label,
                    auto,
                    action,
                } => {
                    let to = match &action {
                        Action::Dest(d) => dest(d),
                        Action::Keep | Action::Text => None,
                    };
                    link_pieces(&mut pieces, range, label, auto, to);
                }
                Edit::Image { range, alt, action } => {
                    let to = match &action {
                        Action::Dest(d) => dest(d),
                        Action::Keep | Action::Text => None,
                    };
                    let with = match to {
                        Some(to) => format!("![{}]({to})", escape(&alt)),
                        None => escape(&alt),
                    };
                    pieces.push((range, with));
                }
            }
        }
        pieces.sort_by_key(|(r, _)| r.start);
        let mut out = String::with_capacity(md.len());
        let mut copied = 0;
        for (range, with) in pieces {
            if range.start < copied {
                // Inside an edit already made: never writes a byte twice.
                continue;
            }
            push(&mut out, md.get(copied..range.start).unwrap_or_default());
            push(&mut out, &with);
            copied = range.end;
        }
        push(&mut out, md.get(copied..).unwrap_or_default());
        out
    }
}

/// The pieces of a link rewritten: to `to` (written), else its text.
fn link_pieces(
    pieces: &mut Vec<(Range<usize>, String)>,
    range: Range<usize>,
    label: Option<Range<usize>>,
    auto: Option<String>,
    to: Option<String>,
) {
    match (to, auto, label) {
        (None, Some(text), _) => pieces.push((range, escape(&text))),
        (Some(to), Some(text), _) => pieces.push((range, format!("[{}]({to})", escape(&text)))),
        (None, None, Some(label)) => {
            pieces.push((range.start..label.start, String::new()));
            pieces.push((label.end..range.end, String::new()));
        }
        (Some(to), None, Some(label)) => {
            pieces.push((range.start..label.start, "[".into()));
            pieces.push((label.end..range.end, format!("]({to})")));
        }
        (None, None, None) => pieces.push((range, String::new())),
        (Some(to), None, None) => pieces.push((range, format!("[]({to})"))),
    }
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

/// `d` as a destination in `<…>`: the characters that would end it encoded,
/// controls dropped.
pub fn angle(d: &str) -> String {
    let mut out = String::with_capacity(d.len() + 2);
    out.push('<');
    for c in d.chars() {
        match c {
            '<' | '>' | ' ' | '\\' => out.push_str(&format!("%{:02X}", u32::from(c))),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('>');
    out
}

/// The destination a reader reads from `written` ([`angle`]'s: entities
/// decoded).
pub fn read_back(written: &str) -> Option<String> {
    let md = format!("[x]({written})");
    Parser::new(&md).find_map(|e| match e {
        Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.into_string()),
        _ => None,
    })
}

/// Passes of [`settle`] before it gives up on a text.
const SETTLE_PASSES: usize = 8;

/// A written text read again by `pass` (a [`walk`] that keeps only what the
/// writer wrote) until nothing changes. Each pass only shortens the text;
/// one that still changes after [`SETTLE_PASSES`] is written as plain text.
pub fn settle(mut md: String, pass: impl Fn(&str) -> String) -> String {
    for _ in 0..SETTLE_PASSES {
        let next = pass(&md);
        if next == md {
            return md;
        }
        md = next;
    }
    escape(&md)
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
mod tests {
    use super::*;

    /// `md` with every link to `/x` and image of `/i` pointed to `/y`, the
    /// rest as text.
    fn to_y(md: &str) -> String {
        let dest = |d: &str| match d {
            "/x" | "/i" => Action::Dest("/y".to_string()),
            _ => Action::Text,
        };
        walk(md, dest, dest).apply(md, |d| Some(angle(d)))
    }

    #[test]
    fn links_and_images_are_pointed_elsewhere_or_text() {
        assert_eq!(
            to_y("[a *b*](/x) [c](/z) ![d](/i) ![e](/z) <https://u.cz>"),
            "[a *b*](</y>) c ![d](</y>) e https\\:\\/\\/u\\.cz"
        );
        // An image in a link label is the image's own edit; code untouched.
        assert_eq!(to_y("[![d](/i)](/z) `[a](/x)`"), "![d](</y>) `[a](/x)`");
    }

    #[test]
    fn dests_are_in_text_order_and_unresolved_ones_are_text() {
        let w = walk(
            "![a](/1) [b](/2) ![c](/3)",
            |d| Action::Dest(d.to_string()),
            |s| Action::Dest(s.to_string()),
        );
        assert_eq!(w.dests().collect::<Vec<_>>(), ["/1", "/2", "/3"]);
        let out = w.apply("![a](/1) [b](/2) ![c](/3)", |d| {
            (d != "/2").then(|| angle(d))
        });
        assert_eq!(out, "![a](</1>) b ![c](</3>)");
    }

    #[test]
    fn a_bang_never_opens_an_image() {
        let md = "[!](/z)[c](https://e.cz)";
        let out = walk::<()>(
            md,
            |d| {
                if d == "/z" {
                    Action::Text
                } else {
                    Action::Keep
                }
            },
            |_| Action::Keep,
        )
        .apply(md, |_| None);
        assert_eq!(out, "\\![c](https://e.cz)");
    }

    #[test]
    fn angle_destinations_read_back() {
        assert_eq!(angle("/a b<c>\\d\n"), "</a%20b%3Cc%3E%5Cd>");
        assert_eq!(read_back(&angle("/y?a&amp;b")).as_deref(), Some("/y?a&b"));
        assert_eq!(
            read_back(&angle("/a> [z](/w)")).as_deref(),
            Some("/a%3E%20[z](/w)")
        );
    }

    #[test]
    fn a_text_that_never_settles_is_plain_text() {
        assert_eq!(settle("a*".into(), |m| m.to_string()), "a*");
        assert_eq!(settle("a*".into(), |m| format!("{m}x")), "a\\*xxxxxxxx");
    }
}
