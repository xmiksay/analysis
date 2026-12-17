//! Markdown escaping of text, link destinations and code delimiters, and the
//! URL allow-list.

use url::Url;

/// Where in a line a text character lands (line-start constructs: ATX
/// headings, list markers, setext underlines).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinePos {
    /// Nothing written on the line yet (after its prefix / marker).
    Start,
    /// Only digits so far: a following `.` / `)` would make a list marker.
    Digits,
    Mid,
}

/// Characters escaped everywhere: inline markup (emphasis, code, links,
/// images, strikethrough), raw HTML and autolinks, the escape itself.
fn always(c: char) -> bool {
    matches!(
        c,
        '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '!' | '~'
    )
}

/// Writes `c` of text to `out`, escaped for its position; `next` is the
/// following character of the same text run (`None` at its end); the new
/// position is returned.
pub fn push_char(
    out: &mut String,
    c: char,
    next: Option<char>,
    pos: LinePos,
    heading: bool,
    table: bool,
) -> LinePos {
    let escape = always(c)
        || (c == '#' && (heading || pos == LinePos::Start))
        || (matches!(c, '-' | '+' | '=') && pos == LinePos::Start)
        || (matches!(c, '.' | ')') && pos == LinePos::Digits)
        || (c == '|' && table)
        // `&amp;` would be decoded by the renderer; a cut run ends unsure.
        || (c == '&' && next.is_none_or(|n| n == '#' || n.is_ascii_alphanumeric()));
    if escape {
        out.push('\\');
    }
    out.push(c);
    match pos {
        LinePos::Start | LinePos::Digits if c.is_ascii_digit() => LinePos::Digits,
        _ => LinePos::Mid,
    }
}

/// `href` resolved against `base`, if its scheme is allowed: `http` /
/// `https` with a host, or (`mailto`) when `mailto` is true.
pub fn allowed_url(href: &str, base: Option<&Url>, mailto: bool) -> Option<Url> {
    // The URL parser strips surrounding whitespace / controls and tabs /
    // newlines inside, as browsers do (`java\nscript:` is `javascript:`).
    let url = match base {
        Some(b) => b.join(href),
        None => Url::parse(href),
    }
    .ok()?;
    match url.scheme() {
        "http" | "https" if url.host().is_some() => Some(url),
        "mailto" if mailto => Some(url),
        _ => None,
    }
}

/// A link destination: characters that would end or break it are escaped
/// (parentheses) or percent-encoded (whitespace, `<`, `>`, `\`, `|`, quotes,
/// backticks, controls).
pub fn destination(url: &Url) -> String {
    let mut out = String::with_capacity(url.as_str().len());
    for c in url.as_str().chars() {
        match c {
            '(' | ')' => {
                out.push('\\');
                out.push(c);
            }
            ' ' | '<' | '>' | '\\' | '|' | '"' | '`' | '\'' => {
                out.push_str(&format!("%{:02X}", u32::from(c)));
            }
            c if c.is_control() || c.is_whitespace() => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// The longest run of backticks in `s`.
pub fn longest_backtick_run(s: &str) -> usize {
    let (mut longest, mut run) = (0, 0);
    for c in s.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

/// `content` as an inline code span: a backtick delimiter longer than any
/// run inside, padded when the content starts or ends with a backtick.
pub fn code_span(content: &str) -> String {
    let ticks = "`".repeat(longest_backtick_run(content) + 1);
    let pad = if content.starts_with('`') || content.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{ticks}{pad}{content}{pad}{ticks}")
}

/// The fence of a code block around `content`: at least three backticks,
/// longer than any run inside.
pub fn fence(content: &str) -> String {
    "`".repeat((longest_backtick_run(content) + 1).max(3))
}
