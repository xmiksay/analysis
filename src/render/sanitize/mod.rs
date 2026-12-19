//! The SVG sanitizer (pure): every SVG the server sends (charts, mermaid
//! diagrams) is re-written from an allowlist — tokenized by quick-xml (no
//! DTD, no entity expansion beyond the predefined ones), elements and
//! attributes kept only by name, every value checked and re-escaped.
//!
//! - Elements: drawing, text, structure, markers / gradients / clip paths /
//!   filters, `a`, `animate` / `animateTransform` of a harmless attribute.
//!   Anything else — `script`, `style`, `foreignObject`, `iframe`, `image`,
//!   `set`, `animateMotion`, unknown or prefixed names — is dropped with its
//!   subtree.
//! - Attributes: presentation, geometry, accessibility; never `on*`, `class`
//!   (the app's CSS classes could restyle the page) or namespaced ones but
//!   `xlink:href` (written as `href`).
//! - Links: `href` of `a` only absolute `http(s)` or the app's record paths
//!   (`/analyses/…`, `/news/…`, `/topics/…`); every other `href` only `#id`.
//!   `javascript:`, `vbscript:`, `data:` are refused in any value, `url(…)`
//!   only as `url(#id)`.
//! - `style` attributes: an allowlist of properties with plain values (no
//!   `url()` but `#id`, no `\`, `@`, `/*`, braces).
//! - Ids are prefixed per document (`s{8 hex of its SHA-256}-`), and so are
//!   the `#id` references: ids of two SVGs on one page do not collide, and none
//!   can shadow an element id of the app (DOM clobbering).

mod lists;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use sha2::{Digest, Sha256};

use self::lists::{ANIMATED, ATTRIBUTES, ELEMENTS, STYLE_PROPERTIES};

/// Input larger than this is refused.
pub const MAX_INPUT: usize = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 256;
const MAX_ELEMENTS: usize = 200_000;

/// The record paths an `a` may link to (the app routes them).
const APP_PATHS: &[&str] = &["/analyses/", "/news/", "/topics/"];

/// Why an input was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    TooLarge,
    Malformed,
    /// The document's root is not `<svg>`.
    NotSvg,
    TooDeep,
}

fn allowed(list: &[&'static str], name: &str) -> Option<&'static str> {
    list.iter().copied().find(|n| *n == name)
}

fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
}

fn is_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

/// `value` with every `url(…)` checked (only `url(#id)`, the id prefixed);
/// `None` when one is anything else.
fn urls(value: &str, prefix: &str) -> Option<String> {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(at) = lower.find("url(") else {
            out.push_str(rest);
            return Some(out);
        };
        out.push_str(&rest[..at]);
        let after = &rest[at + 4..];
        let end = after.find(')')?;
        let inner = after[..end].trim().trim_matches(|c| c == '"' || c == '\'');
        let id = inner.strip_prefix('#').filter(|id| is_id(id))?;
        out.push_str(&format!("url(#{prefix}{id})"));
        rest = &after[end + 1..];
    }
}

/// A value nothing executable can hide in.
fn plain(value: &str) -> bool {
    let squeezed: String = value
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect::<String>()
        .to_ascii_lowercase();
    // `\`: presentation attributes parse as CSS, whose escapes could spell `url(`.
    !["javascript:", "vbscript:", "data:", "expression(", "\\"]
        .iter()
        .any(|bad| squeezed.contains(bad))
}

/// Attributes that carry text for people (escaped, any character).
const TEXT_ATTRIBUTES: &[&str] = &["aria-label", "aria-roledescription", "font-family"];

/// The characters of a geometry / presentation value: no quotes, `<`, `>`,
/// `&` or `=` (nothing that reads as markup if a consumer re-serializes it).
fn simple(value: &str) -> bool {
    value.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || c.is_whitespace()
            || matches!(
                c,
                '#' | '.' | ',' | '%' | '(' | ')' | '+' | '-' | '_' | ':' | ';' | '/' | '\''
            )
    })
}

/// A `style` attribute rebuilt from its allowed declarations.
fn style(value: &str, prefix: &str) -> Option<String> {
    let mut out = Vec::new();
    for decl in value.split(';') {
        let Some((prop, val)) = decl.split_once(':') else {
            continue;
        };
        let (prop, val) = (prop.trim().to_ascii_lowercase(), val.trim());
        let chars_ok = val.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    ' ' | '#' | '.' | ',' | '%' | '(' | ')' | '\'' | '"' | '-' | '_' | '+'
                )
        });
        if val.is_empty() || !chars_ok || allowed(STYLE_PROPERTIES, &prop).is_none() {
            continue;
        }
        if let Some(v) = urls(val, prefix) {
            out.push(format!("{prop}:{v}"));
        }
    }
    (!out.is_empty()).then(|| out.join(";"))
}

/// An `href`: `#id` anywhere; on `a` also absolute `http(s)` and the app's record paths.
fn href(element: &str, value: &str, prefix: &str) -> Option<String> {
    let v = value.trim();
    if let Some(id) = v.strip_prefix('#') {
        return is_id(id).then(|| format!("#{prefix}{id}"));
    }
    if element != "a" {
        return None;
    }
    if APP_PATHS.iter().any(|p| v.starts_with(p)) {
        let clean = v
            .chars()
            .all(|c| !c.is_whitespace() && !c.is_control() && c != '\\')
            && !v.contains("//");
        return clean.then(|| v.to_string());
    }
    let u = url::Url::parse(v).ok()?;
    (matches!(u.scheme(), "http" | "https") && u.has_host()).then(|| u.to_string())
}

/// The attributes of a kept element, written; `None`: the element itself
/// must go (an animation of anything but [`ANIMATED`]).
fn attributes(e: &BytesStart, element: &str, prefix: &str) -> Result<Option<String>, Refused> {
    let mut out = String::new();
    let mut animated = None;
    for a in e.attributes().with_checks(true) {
        let a = a.map_err(|_| Refused::Malformed)?;
        let raw = a.key.as_ref();
        let name = if raw == "xlink:href" { "href" } else { raw };
        let Some(name) = allowed(ATTRIBUTES, name) else {
            continue;
        };
        let value = a
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| Refused::Malformed)?;
        if !plain(&value) {
            continue;
        }
        let kept = match name {
            "href" => href(element, &value, prefix),
            "style" => style(&value, prefix),
            "id" => is_id(value.trim()).then(|| format!("{prefix}{}", value.trim())),
            "attributeName" => {
                animated = allowed(ANIMATED, value.trim());
                animated.map(str::to_string)
            }
            _ if allowed(TEXT_ATTRIBUTES, name).is_some() => Some(value.to_string()),
            _ if simple(&value) => urls(&value, prefix),
            _ => None,
        };
        if let Some(v) = kept {
            out.push(' ');
            out.push_str(name);
            out.push_str("=\"");
            escape(&mut out, &v);
            out.push('"');
        }
    }
    let animation = matches!(element, "animate" | "animateTransform");
    if animation && animated.is_none() {
        return Ok(None);
    }
    Ok(Some(out))
}

/// The id prefix of a document.
fn id_prefix(svg: &str) -> String {
    let digest = Sha256::digest(svg.as_bytes());
    let hex: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("s{hex}-")
}

/// `svg` rewritten from the allowlist; its first root element only.
pub fn sanitize(svg: &str) -> Result<String, Refused> {
    if svg.len() > MAX_INPUT {
        return Err(Refused::TooLarge);
    }
    let prefix = id_prefix(svg);
    let mut reader = Reader::from_str(svg);
    reader.config_mut().check_end_names = true;
    let mut out = String::with_capacity(svg.len());
    let mut stack: Vec<&'static str> = Vec::new();
    // Depth inside a dropped subtree.
    let mut skip = 0usize;
    let mut elements = 0usize;
    loop {
        let event = reader.read_event().map_err(|_| Refused::Malformed)?;
        let (e, empty) = match event {
            Event::Start(e) => (e, false),
            Event::Empty(e) => (e, true),
            Event::End(_) if skip > 0 => {
                skip -= 1;
                continue;
            }
            Event::End(_) => {
                let name = stack.pop().ok_or(Refused::Malformed)?;
                out.push_str("</");
                out.push_str(name);
                out.push('>');
                if stack.is_empty() {
                    return Ok(out);
                }
                continue;
            }
            Event::Text(t) if skip == 0 && !stack.is_empty() => {
                escape(&mut out, &t.xml10_content());
                continue;
            }
            Event::CData(t) if skip == 0 && !stack.is_empty() => {
                escape(&mut out, &t.xml10_content());
                continue;
            }
            Event::GeneralRef(r) if skip == 0 && !stack.is_empty() => {
                let c = match r.resolve_char_ref().map_err(|_| Refused::Malformed)? {
                    Some(c) => c,
                    None => match r.xml10_content().as_ref() {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(Refused::Malformed),
                    },
                };
                escape(&mut out, c.encode_utf8(&mut [0; 4]));
                continue;
            }
            Event::Eof => return Err(Refused::Malformed),
            // Comments, declarations, processing instructions, DOCTYPE
            // (never expanded), text outside the root or a dropped subtree.
            _ => continue,
        };
        elements += 1;
        if elements > MAX_ELEMENTS || stack.len() + skip >= MAX_DEPTH {
            return Err(Refused::TooDeep);
        }
        if skip > 0 {
            skip += usize::from(!empty);
            continue;
        }
        let name = allowed(ELEMENTS, e.name().as_ref());
        if stack.is_empty() && name != Some("svg") {
            return Err(Refused::NotSvg);
        }
        let attrs = match name {
            Some(n) => attributes(&e, n, &prefix)?.map(|a| (n, a)),
            None => None,
        };
        let Some((name, attrs)) = attrs else {
            skip = usize::from(!empty);
            continue;
        };
        out.push('<');
        out.push_str(name);
        if stack.is_empty() {
            out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
        }
        out.push_str(&attrs);
        if empty {
            out.push_str("/>");
            if stack.is_empty() {
                return Ok(out);
            }
        } else {
            out.push('>');
            stack.push(name);
        }
    }
}

#[cfg(test)]
mod tests;
