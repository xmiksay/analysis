use super::*;

fn clean(svg: &str) -> String {
    sanitize(svg).unwrap_or_else(|e| panic!("{e:?}: {svg}"))
}

fn prefix(svg: &str) -> String {
    id_prefix(svg)
}

/// No executable or external construct survives, whatever the casing.
fn assert_inert(out: &str) {
    let low = out.to_ascii_lowercase();
    for bad in [
        "<script",
        "javascript:",
        "vbscript:",
        "data:",
        "onload",
        "onerror",
        "onclick",
        "onbegin",
        "onmouseover",
        "foreignobject",
        "<iframe",
        "<style",
        "<image",
        "<set",
        "xlink:href",
        "<!entity",
        "<!doctype",
        "expression(",
        "class=",
        "<animatemotion",
    ] {
        assert!(!low.contains(bad), "{bad} in {out}");
    }
}

#[test]
fn keeps_drawing_and_text() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" width="100%" role="img" aria-label="Chart"><title>T &amp; U</title><g transform="translate(1,2)"><path d="M0 0L10 10" stroke="#333" stroke-width="1.5" fill="none"/><text x="1" y="2" text-anchor="middle" font-family="sans-serif">a &lt; b</text></g></svg>"##;
    assert_eq!(
        clean(svg),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" width="100%" role="img" aria-label="Chart"><title>T &amp; U</title><g transform="translate(1,2)"><path d="M0 0L10 10" stroke="#333" stroke-width="1.5" fill="none"/><text x="1" y="2" text-anchor="middle" font-family="sans-serif">a &lt; b</text></g></svg>"##
    );
}

#[test]
fn drops_scripts_and_foreign_content_with_their_subtrees() {
    for svg in [
        r#"<svg><script>alert(1)</script><rect width="1"/></svg>"#,
        r#"<svg><script xlink:href="https://evil/x.js"/><rect width="1"/></svg>"#,
        r#"<svg><foreignObject><iframe src="javascript:alert(1)"></iframe><body onload="alert(1)"/></foreignObject><rect width="1"/></svg>"#,
        r#"<svg><style>@import url(https://evil/x.css); rect{fill:url(javascript:alert(1))}</style><rect width="1"/></svg>"#,
        r#"<svg><image href="data:image/svg+xml;base64,PHN2Zz4=" /><rect width="1"/></svg>"#,
        r#"<svg><svg:script>alert(1)</svg:script><rect width="1"/></svg>"#,
        r#"<svg><g><unknown><script>alert(1)</script><rect/></unknown></g><rect width="1"/></svg>"#,
        r#"<svg><iframe srcdoc="&lt;script&gt;alert(1)&lt;/script&gt;"/><rect width="1"/></svg>"#,
    ] {
        let out = clean(svg);
        assert_inert(&out);
        assert!(out.contains(r#"<rect width="1"/>"#), "{out}");
        assert!(!out.contains("alert"), "{out}");
    }
}

#[test]
fn drops_event_handlers_and_classes() {
    let out = clean(
        r#"<svg onload="alert(1)" ONLOAD="x"><rect onclick="alert(1)" onmouseover="x" class="fixed inset-0" width="1"/><animate onbegin="alert(1)" attributeName="opacity" dur="1s"/></svg>"#,
    );
    assert_inert(&out);
    assert_eq!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="1"/><animate attributeName="opacity" dur="1s"/></svg>"#
    );
}

#[test]
fn animations_may_not_change_links_or_handlers() {
    for svg in [
        r#"<svg><a><animate attributeName="href" values="javascript:alert(1)"/><text>x</text></a></svg>"#,
        r#"<svg><a><animate attributeName="xlink:href" to="javascript:alert(1)"/><text>x</text></a></svg>"#,
        r#"<svg><a><set attributeName="href" to="javascript:alert(1)"/><text>x</text></a></svg>"#,
        r#"<svg><a><animate attributeName="onclick" to="alert(1)"/><text>x</text></a></svg>"#,
        r#"<svg><a><animate values="1;0"/><text>x</text></a></svg>"#,
        r#"<svg><a><animateMotion><mpath href="https://evil/p"/></animateMotion><text>x</text></a></svg>"#,
    ] {
        let out = clean(svg);
        assert_inert(&out);
        assert!(!out.contains("<animate"), "{out}");
        assert!(out.contains("<a><text>x</text></a>"), "{out}");
    }
    let ok = clean(
        r#"<svg><path><animate attributeName="stroke-dashoffset" values="16;0" dur="0.6s" repeatCount="indefinite"/></path></svg>"#,
    );
    assert!(ok.contains(r#"<animate attributeName="stroke-dashoffset" values="16;0" dur="0.6s" repeatCount="indefinite"/>"#), "{ok}");
}

#[test]
fn links_are_web_or_app_paths() {
    let svg = |href: &str| format!(r#"<svg><a href="{href}"><text>x</text></a></svg>"#);
    let href_of = |h: &str| {
        let out = clean(&svg(h));
        assert_inert(&out);
        out.split("href=\"")
            .nth(1)
            .map(|r| r.split('"').next().unwrap_or_default().to_string())
    };
    assert_eq!(
        href_of("https://example.com/a?b=1"),
        Some("https://example.com/a?b=1".into())
    );
    assert_eq!(
        href_of("http://example.com"),
        Some("http://example.com/".into())
    );
    assert_eq!(href_of("/analyses/nvidia"), Some("/analyses/nvidia".into()));
    assert_eq!(
        href_of("/topics/a/overview/b"),
        Some("/topics/a/overview/b".into())
    );
    assert_eq!(
        href_of("/news/0b6c3f3e-8f7c-4d7e-9a43-1d0d8b0e7c11"),
        Some("/news/0b6c3f3e-8f7c-4d7e-9a43-1d0d8b0e7c11".into())
    );
    for bad in [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        " javascript:alert(1)",
        "java&#x09;script:alert(1)",
        "java&#10;script:alert(1)",
        "&#106;avascript:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,<script>alert(1)</script>",
        "data:text/html;base64,PHNjcmlwdD4=",
        "//evil.example/x",
        "/api/space",
        "/analyses//evil.example",
        "/analyses/x\\..\\y",
        "/settings",
        "relative/path",
        "mailto:a@b.cz",
        "ftp://evil.example/x",
    ] {
        assert_eq!(href_of(bad), None, "{bad}");
    }
    let xlink = clean(
        r##"<svg xmlns:xlink="http://www.w3.org/1999/xlink"><a xlink:href="javascript:alert(1)"><text>x</text></a><a xlink:href="https://ok.example/"><text>y</text></a><use xlink:href="#m"/></svg>"##,
    );
    assert_inert(&xlink);
    assert!(xlink.contains(r#"<a><text>x</text></a>"#), "{xlink}");
    assert!(
        xlink.contains(r#"<a href="https://ok.example/">"#),
        "{xlink}"
    );
}

#[test]
fn references_stay_internal_and_prefixed() {
    let svg = r##"<svg><defs><marker id="arrow"><path d="M0 0"/></marker><linearGradient id="g1"/></defs><path marker-end="url(#arrow)" fill="url('#g1')" filter="url(https://evil/f.svg#x)" clip-path="url(data:image/svg+xml,x)"/><use href="#arrow"/><use href="https://evil/s.svg#a"/></svg>"##;
    let p = prefix(svg);
    let out = clean(svg);
    assert_inert(&out);
    assert!(out.contains(&format!(r#"<marker id="{p}arrow">"#)), "{out}");
    assert!(
        out.contains(&format!(r#"marker-end="url(#{p}arrow)""#)),
        "{out}"
    );
    // No quotes in a presentation value, not even around a local reference.
    assert!(!out.contains("fill="), "{out}");
    assert!(!out.contains("evil"), "{out}");
    assert!(
        out.contains(&format!(r##"<use href="#{p}arrow"/>"##)),
        "{out}"
    );
    assert!(out.contains("<use/>"), "{out}");
    assert!(
        p.starts_with('s') && p.ends_with('-') && p.len() == 10,
        "{p}"
    );
    // An id that is not a plain name is dropped.
    let bad = clean(r#"<svg><g id="a&quot; onload=&quot;x"/><g id="app"/></svg>"#);
    assert!(
        !bad.contains("onload")
            && bad.contains(&format!(
                "id=\"{}app\"",
                prefix(r#"<svg><g id="a&quot; onload=&quot;x"/><g id="app"/></svg>"#)
            )),
        "{bad}"
    );
}

#[test]
fn styles_keep_only_plain_declarations() {
    let svg = r#"<svg style="max-width: 300px; position: fixed; top: 0; z-index: 9999"><rect style="fill: #fff; stroke: url(#a); background: url(https://evil/x); behavior: url(x.htc); cursor:pointer; margin: -999px"/><rect style="fill: red; width: expression(alert(1))"/><text style="font-family: 'Segoe UI', sans-serif">x</text><text style="fill: \75 rl(javascript:alert(1))">y</text><g style="position:fixed"/><g style="fill: url(https://evil/p#x)"/></svg>"#;
    let p = prefix(svg);
    let out = clean(svg);
    assert_inert(&out);
    assert!(
        out.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" style="max-width:300px">"#),
        "{out}"
    );
    assert!(
        out.contains(&format!(
            r#"<rect style="fill:#fff;stroke:url(#{p}a);cursor:pointer"/><rect/>"#
        )),
        "{out}"
    );
    assert!(
        out.contains(r#"<text style="font-family:'Segoe UI', sans-serif">x</text><text>y</text>"#),
        "{out}"
    );
    assert!(out.contains("<g/><g/>"), "{out}");
    for bad in [
        "position",
        "z-index",
        "evil",
        "behavior",
        "expression",
        "margin",
        "\\",
    ] {
        assert!(!out.contains(bad), "{bad}: {out}");
    }
}

#[test]
fn values_cannot_smuggle_urls_or_markup() {
    let out = clean(
        r#"<svg><rect fill="\75 rl(https://evil/x)" stroke="java&#x0A;script:alert(1)" width="1&quot; onload=&quot;alert(1)" height="2&gt;&lt;script&gt;" x="3"/></svg>"#,
    );
    assert_inert(&out);
    assert_eq!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect x="3"/></svg>"#
    );
    // Text for people keeps any character, escaped.
    let q = clean(
        r#"<svg aria-label="&lt;img src=x onerror=alert(1)&gt;"><text font-family="A&quot;B">x</text></svg>"#,
    );
    assert!(
        q.contains(r#"aria-label="&lt;img src=x onerror=alert(1)&gt;""#),
        "{q}"
    );
    assert!(q.contains(r#"font-family="A&quot;B""#), "{q}");
    assert!(!q.contains("<img"), "{q}");
}

#[test]
fn entities_and_doctypes_are_not_expanded() {
    let xxe = r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY xxe SYSTEM "file:///etc/passwd"><!ENTITY x "<script>alert(1)</script>">]><svg><text>&xxe;</text></svg>"#;
    assert_eq!(sanitize(xxe), Err(Refused::Malformed));
    let ok = r#"<?xml version="1.0"?><!DOCTYPE svg><!-- c --><svg><text>&#65;&#x42;&quot;&apos;</text><![CDATA[<script>alert(1)</script>]]></svg>"#;
    let out = clean(ok);
    assert_inert(&out);
    assert_eq!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg"><text>AB&quot;'</text>&lt;script&gt;alert(1)&lt;/script&gt;</svg>"#
    );
}

#[test]
fn only_one_svg_root_is_written() {
    assert_eq!(sanitize("<html><svg/></html>"), Err(Refused::NotSvg));
    assert_eq!(
        sanitize("<script>alert(1)</script><svg/>"),
        Err(Refused::NotSvg)
    );
    assert_eq!(sanitize(""), Err(Refused::Malformed));
    assert_eq!(sanitize("<svg><g></svg>"), Err(Refused::Malformed));
    assert_eq!(sanitize("<svg>"), Err(Refused::Malformed));
    assert_eq!(
        clean("<svg/><script>alert(1)</script>"),
        r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#
    );
    assert_eq!(
        clean("<svg></svg><svg onload=alert(1)>"),
        r#"<svg xmlns="http://www.w3.org/2000/svg"></svg>"#
    );
}

#[test]
fn limits_hold() {
    let deep = format!(
        "<svg>{}{}</svg>",
        "<g>".repeat(MAX_DEPTH),
        "</g>".repeat(MAX_DEPTH)
    );
    assert_eq!(sanitize(&deep), Err(Refused::TooDeep));
    let big = format!("<svg>{}</svg>", " ".repeat(MAX_INPUT));
    assert_eq!(sanitize(&big), Err(Refused::TooLarge));
    let deep_dropped = format!(
        "<svg>{}{}</svg>",
        "<x>".repeat(MAX_DEPTH),
        "</x>".repeat(MAX_DEPTH)
    );
    assert_eq!(sanitize(&deep_dropped), Err(Refused::TooDeep));
}

#[test]
fn mermaid_output_survives() {
    let svg = mermaid_svg::render("flowchart LR\n  A[Start] --> B{Ok?}\n  B -->|yes| C[Done]\n  click C \"https://example.com/docs\" _blank\n")
        .expect("mermaid");
    let out = clean(&svg);
    assert_inert(&out);
    assert!(out.contains("<marker id=\"s"), "{out}");
    assert!(out.contains("marker-end=\"url(#s"), "{out}");
    assert!(out.contains(">Start<"), "{out}");
    assert!(out.contains("href=\"https://example.com/docs\""), "{out}");
    // Its own output passes again.
    assert_inert(&clean(&out));
}

#[test]
fn css_calls_are_only_local_references_colors_and_transforms() {
    let svg = r##"<svg><rect mask="image-set('https://evil.example/b.png' 1x)"/><rect mask="image-set(https://evil.example/b.png 1x)"/><rect filter="url(#a) image('https://e/x')"/><rect fill="cross-fade(url(#a), red)"/><rect fill="element(#a)"/><rect fill="src('https://e/x')"/><rect fill="var(--x)"/><rect fill="(1)"/><rect fill="rgb(1, 2, 3)" stroke="hsla(1, 2%, 3%, 0.5)" transform="translate(1, 2) rotate(3) scale(2) skewX(1) matrix(1 0 0 1 0 0)" filter="url(#f)"/><rect style="mask: image-set('https://e/b.png' 1x); fill: image('https://e/x'); stroke: cross-fade(red, blue); color: rgb(1,2,3); filter: url('#f')"/></svg>"##;
    let out = clean(svg);
    assert_inert(&out);
    for bad in [
        "image",
        "cross-fade",
        "element(",
        "src(",
        "var(",
        "evil",
        "https",
    ] {
        assert!(!out.contains(bad), "{bad} in {out}");
    }
    let p = prefix(svg);
    assert!(
        out.contains(&format!(
            r#"<rect fill="rgb(1, 2, 3)" stroke="hsla(1, 2%, 3%, 0.5)" transform="translate(1, 2) rotate(3) scale(2) skewX(1) matrix(1 0 0 1 0 0)" filter="url(#{p}f)"/>"#
        )),
        "{out}"
    );
    assert!(
        out.contains(&format!(
            r#"<rect style="color:rgb(1,2,3);filter:url(#{p}f)"/>"#
        )),
        "{out}"
    );
    assert_eq!(out.matches("<rect/>").count(), 8, "{out}");
}

#[test]
fn an_attribute_is_written_once() {
    let out = clean(
        r##"<svg><a href="#a" xlink:href="#b"><text>x</text></a><use xlink:href="#c" href="#d"/></svg>"##,
    );
    let p = prefix(
        r##"<svg><a href="#a" xlink:href="#b"><text>x</text></a><use xlink:href="#c" href="#d"/></svg>"##,
    );
    assert!(out.contains(&format!(r##"<a href="#{p}a">"##)), "{out}");
    assert!(out.contains(&format!(r##"<use href="#{p}c"/>"##)), "{out}");
    // Valid XML: it parses again with duplicate checks on.
    assert_eq!(clean(&out).matches("href=").count(), 2);
}

#[test]
fn app_paths_cannot_climb_out() {
    let svg = |href: &str| format!(r#"<svg><a href="{href}"><text>x</text></a></svg>"#);
    for bad in [
        "/analyses/../../api/x",
        "/analyses/..",
        "/analyses/./x",
        "/analyses/%2e%2e/%2e%2e/api/x",
        "/analyses/%2E%2E/api",
        "/analyses/.%2e/api",
        "/analyses/x%2f..%2f..%2fapi",
        "/analyses/x%5c..",
    ] {
        let out = clean(&svg(bad));
        assert!(!out.contains("href"), "{bad}: {out}");
    }
    for ok in ["/analyses/a.b", "/topics/x/overview/y?v=1#h", "/news/..x"] {
        assert!(clean(&svg(ok)).contains(&format!("href=\"{ok}\"")), "{ok}");
    }
}

#[test]
fn overflow_is_not_kept() {
    let out = clean(
        r#"<svg overflow="visible"><rect overflow="visible" style="overflow: visible; fill: red"/></svg>"#,
    );
    assert!(!out.contains("overflow"), "{out}");
    assert!(out.contains(r#"style="fill:red""#), "{out}");
}
