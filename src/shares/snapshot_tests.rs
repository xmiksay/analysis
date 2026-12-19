use super::*;

const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const ID: &str = "6f9619ff-8b86-d011-b42d-00c04fc964ff";

/// The plan of record text `md` applied with every image frozen as `img/{n}.png`.
fn freeze_all(md: &str) -> String {
    let p = plan(md, record_image);
    let mut n = 0;
    p.apply(|_| {
        n += 1;
        Some(format!("img/{n}.png"))
    })
}

#[test]
fn record_links_become_their_label() {
    let md = "See [the analysis](/analyses/a), [*news*](/news/1) and [x](/topics/t/review).";
    assert_eq!(freeze_all(md), "See the analysis, *news* and x.");
}

#[test]
fn app_paths_fragments_and_relative_links_become_text() {
    let md = "[a](/api/attachments/x/file) [b](#part) [c](rel/x) [d](javascript:alert(1)) [](/analyses/a)";
    assert_eq!(freeze_all(md), "a b c d ");
}

#[test]
fn external_links_are_kept() {
    let md = "[a](https://x.cz/a?b=1) <https://y.cz> [m](mailto:a@b.cz) [r][ref]\n\n[ref]: https://z.cz\n";
    assert_eq!(freeze_all(md), md);
}

#[test]
fn reference_links_to_records_become_text() {
    let md = "Read [this][r] and [r].\n\n[r]: /analyses/a\n";
    assert_eq!(freeze_all(md), "Read this and r.\n\n[r]: /analyses/a\n");
}

#[test]
fn media_and_figure_images_are_frozen() {
    let md = format!(
        "![a *b*](/api/media/0123456789abcdef.png) ![fig](/api/attachments/{ID}/figures/{SHA})"
    );
    let p = plan(&md, record_image);
    let refs: Vec<_> = p.images().cloned().collect();
    assert_eq!(
        refs,
        [
            ImageRef::Media("0123456789abcdef.png".into()),
            ImageRef::Figure {
                attachment: Uuid::parse_str(ID).expect("uuid"),
                sha256: SHA.into()
            }
        ]
    );
    assert!(p.dropped.is_empty());
    assert_eq!(freeze_all(&md), "![a b](img/1.png) ![fig](img/2.png)");
}

#[test]
fn other_images_become_their_alt_text() {
    let md = "![ext](https://x.cz/a.png) ![rel](a.png) ![](data:image/png;base64,xx)";
    let p = plan(md, record_image);
    assert_eq!(p.dropped.len(), 3);
    assert_eq!(p.apply(|_| None::<String>), "ext rel ");
}

#[test]
fn an_image_not_found_becomes_its_alt_text() {
    let md = "![chart [1]](/api/media/0123456789abcdef)";
    let p = plan(md, record_image);
    assert_eq!(p.apply(|_| None), "chart \\[1\\]");
}

#[test]
fn an_image_inside_a_record_link_is_frozen_and_unlinked() {
    let md = "[![logo](/api/media/abc.png)](/analyses/a) [![x](/api/media/abc.png)](https://x.cz)";
    assert_eq!(
        freeze_all(md),
        "![logo](img/1.png) [![x](img/2.png)](https://x.cz)"
    );
}

#[test]
fn raw_html_is_defused() {
    let md = "<page class=\"hero\">x</page>\n\n<img src=/api/media/a.png onerror=alert(1)>";
    let out = freeze_all(md);
    assert!(!out.contains("<page"), "{out}");
    assert!(!out.contains("<img"), "{out}");
}

#[test]
fn code_is_left_alone() {
    let md = "`[a](/analyses/a)`\n\n```\n![x](/api/media/a.png)\n```\n";
    assert_eq!(freeze_all(md), md);
}

#[test]
fn image_sources() {
    assert_eq!(
        record_image("/api/media/0123456789abcdef.webp"),
        Some(ImageRef::Media("0123456789abcdef.webp".into()))
    );
    for bad in [
        "/api/media/",
        "/api/media/../x",
        "/api/media/a/b",
        "/api/attachments/x/figures/abc",
        &format!("/api/attachments/{ID}/figures/{}", SHA.to_uppercase()),
        "https://x.cz/a.png",
    ] {
        assert_eq!(record_image(bad), None, "{bad}");
    }
}

#[test]
fn local_destinations_round_trip() {
    let d = local_dest(SHA, "png");
    assert_eq!(local_image(&d), Some((SHA, "png")));
    for bad in [
        "img/x.png",
        "img/",
        &format!("{SHA}.png"),
        &format!("img/{SHA}."),
    ] {
        assert_eq!(local_image(bad), None, "{bad}");
    }
}

#[test]
fn escape_makes_literal_text() {
    assert_eq!(escape("a *b* [c](d)\n#"), "a \\*b\\* \\[c\\]\\(d\\) \\#");
}

#[test]
fn public_links() {
    for ok in ["https://x.cz", "http://x.cz/a", "mailto:a@b.cz"] {
        assert!(public_link(ok), "{ok}");
    }
    for bad in [
        "/analyses/a",
        "#x",
        "javascript:alert(1)",
        "ftp://x.cz",
        "data:text/html,x",
    ] {
        assert!(!public_link(bad), "{bad}");
    }
}

#[test]
fn a_delinked_autolink_cannot_form_an_image() {
    let md = format!("<ab:![x](img/{SHA}.png)> and <https://x.cz/a>");
    let out = freeze_all(&md);
    assert!(!out.contains("](img/"), "{out}");
    assert_eq!(
        out,
        format!("ab\\:\\!\\[x\\]\\(img\\/{SHA}\\.png\\) and <https://x.cz/a>")
    );
    let images = plan(&out, |s| local_image(s).map(|_| ())).images().count();
    assert_eq!(images, 0);
}

#[test]
fn settle_drops_images_joined_by_a_removed_link() {
    // `[](/x)` is deleted and joins `![a]` and `(img/…)` into an image.
    let md = format!("![a][](/x)(img/{SHA}.png)");
    let once = freeze_all(&md);
    assert_eq!(once, format!("![a](img/{SHA}.png)"));
    assert_eq!(settle(once.clone(), |_| false), "a");
    // A frozen image of the share stays, and a settled text is unchanged.
    assert_eq!(settle(once.clone(), |d| local_image(d).is_some()), once);
    let text = "Kept ![b](img/1.png) [w](https://x.cz) `code` \\*x\\*".to_string();
    assert_eq!(settle(text.clone(), |_| true), text);
}

#[test]
fn safe_urls_cannot_close_their_brackets() {
    assert_eq!(
        safe_url(" https://x.cz/a>b\n# H\\c ").as_deref(),
        Some("https://x.cz/a%3Eb#%20H%5Cc")
    );
    assert_eq!(
        safe_url("https://x.cz/p?q=<x> y").as_deref(),
        Some("https://x.cz/p?q=%3Cx%3E%20y")
    );
    for bad in ["/analyses/a", "javascript:alert(1)", "mailto:a@b.cz", "x"] {
        assert_eq!(safe_url(bad), None, "{bad}");
    }
}
