//! A publisher's text made readable outside its space (pure): each link and
//! image destination is kept, pointed elsewhere or turned into its text, as
//! the caller decides (`read::text`), through the walker
//! `domain::links::rewrite` (shared with `shares::snapshot`). Markdown links
//! only (inline, reference, autolinks), as `links::extract` reads them; code
//! is untouched. Every new destination is written in `<…>`
//! ([`rewrite::angle`]). The written text is settled: dropping a link's
//! syntax can join its neighbours into a new link or image
//! (`[a][](/attachments/1)(/news/…)`), so it is read again until every link
//! and image is one written or kept here.

use std::collections::HashSet;

use crate::domain::links::rewrite::{self, angle, read_back, walk};

pub use crate::domain::links::rewrite::Action;

/// `md` with each link's destination through `link` and each image's
/// (outside other images) through `image`, settled.
pub fn rewrite(
    md: &str,
    mut link: impl FnMut(&str) -> Action,
    mut image: impl FnMut(&str) -> Action,
) -> String {
    let (mut links, mut images) = (HashSet::new(), HashSet::new());
    let out = walk(
        md,
        |d| allow(&mut links, d, link(d)),
        |s| allow(&mut images, s, image(s)),
    )
    .apply(md, |d| Some(angle(d)));
    let keep = |ok: bool| -> Action { if ok { Action::Keep } else { Action::Text } };
    rewrite::settle(out, |md| {
        walk(
            md,
            |d| keep(links.contains(d)),
            |s| keep(images.contains(s)),
        )
        .apply(md, |_| None)
    })
}

/// `action` of destination `d`, the destination it leaves (as read back from
/// the written text) recorded in `set`.
fn allow(set: &mut HashSet<String>, d: &str, action: Action) -> Action {
    match &action {
        Action::Keep => {
            set.insert(d.to_string());
        }
        Action::Dest(to) => set.extend(read_back(&angle(to))),
        Action::Text => {}
    }
    action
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
