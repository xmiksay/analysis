//! Multi-byte characters before a `(`: `calls_ok` slices on char boundaries,
//! and `simple` admits ASCII whitespace only (CSS reads NBSP / U+3000 as
//! name characters, so `a<NBSP>rgb(` is the unknown call `a<NBSP>rgb(`).

use super::*;

#[test]
fn a_call_after_a_multibyte_char_is_judged_not_panicked_on() {
    for ws in ['\u{a0}', '\u{3000}', '\u{2003}', 'é'] {
        assert!(!calls_ok(&format!("a{ws}b(")), "{ws:?}");
        assert!(!calls_ok(&format!("{ws}(")), "{ws:?}");
        assert!(calls_ok(&format!("{ws} rgb(1,2,3)")), "{ws:?}");
        assert!(!simple(&format!("a{ws}rgb(1,2,3)")), "{ws:?}");
    }
    assert!(simple("translate(1)\tscale(2)\nrotate(3)"));
}

#[test]
fn a_mermaid_style_with_nbsp_before_a_call_is_dropped() {
    // mermaid `style A fill:a<NBSP>b(` used to panic slicing inside the NBSP.
    let out = sanitize(
        "<svg><rect fill=\"a\u{a0}b(\" stroke=\"\u{3000}rgb(1,2,3)\" opacity=\"0.5\"/></svg>",
    )
    .expect("sanitizes");
    assert!(!out.contains("fill=") && !out.contains("stroke="), "{out}");
    assert!(out.contains("opacity=\"0.5\""), "{out}");
}

#[test]
fn urls_slice_on_char_boundaries_around_multibyte_chars() {
    // `urls` finds `url(` in an ASCII-lowercased copy: the same byte offsets,
    // so a multi-byte char before, inside or after the call stays whole.
    for ws in ['\u{a0}', '\u{3000}', 'é', 'İ'] {
        assert_eq!(
            urls(&format!("{ws}url(#a){ws}"), "p-").as_deref(),
            Some(format!("{ws}url(#p-a){ws}").as_str()),
            "{ws:?}"
        );
        assert_eq!(urls(&format!("url(#{ws})"), "p-"), None, "{ws:?}");
        assert_eq!(urls(&format!("url({ws}"), "p-"), None, "{ws:?}");
    }
}
