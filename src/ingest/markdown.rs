//! Ingest's use of [`convert`]: the limits of articles, summaries and titles,
//! and the marks of a cut.

use url::Url;

use super::convert::{self, Format, Limits};
use crate::domain::news::{ARTICLE_MAX_BYTES, TITLE_MAX};
use crate::domain::validate::{self, SUMMARY_MAX};

/// The input of an article page conversion (a longer page is cut first).
pub const ARTICLE_INPUT_MAX: usize = 2 * 1024 * 1024;
/// Appended to an article cut at a limit.
pub const TRUNCATED: &str = "\n\n*[Article truncated]*";
/// Appended to a cut summary / title.
const CUT: &str = "…";

/// An article (page or feed content) from at most `input_max` bytes of
/// `text`: markdown of at most [`ARTICLE_MAX_BYTES`] (with [`TRUNCATED`] when
/// cut) and its text length.
pub fn article(text: &str, format: Format, base: &Url, input_max: usize) -> (String, usize) {
    let limits = Limits {
        input_bytes: input_max,
        output_bytes: ARTICLE_MAX_BYTES - TRUNCATED.len(),
        ..Limits::default()
    };
    let out = convert::convert(text, format, Some(base), &limits);
    let mut md = out.markdown;
    if out.truncated && !md.is_empty() {
        md.push_str(TRUNCATED);
    }
    (md, out.stats.text_chars)
}

/// A fetched article page as markdown; `Err` with a short reason when
/// nothing readable is left.
pub fn article_markdown(text: &str, format: Format, page: &Url) -> Result<String, &'static str> {
    let (md, _) = article(text, format, page, ARTICLE_INPUT_MAX);
    if md.is_empty() {
        return Err("no readable content");
    }
    Ok(md)
}

/// A summary from at most `input_max` bytes: markdown of at most
/// [`SUMMARY_MAX`] bytes (so also characters), ending with `…` when cut.
pub fn summary(text: &str, format: Format, base: &Url, input_max: usize) -> String {
    const PARAGRAPH: &str = "\n\n";
    let limits = Limits {
        input_bytes: input_max,
        output_bytes: SUMMARY_MAX - PARAGRAPH.len() - CUT.len(),
        ..Limits::default()
    };
    let out = convert::convert(text, format, Some(base), &limits);
    let mut md = out.markdown;
    if out.truncated && !md.is_empty() {
        // After a closing fence `…` would be its info string: the fence
        // would no longer close.
        if ends_with_fence(&md) {
            md.push_str(PARAGRAPH);
        }
        md.push_str(CUT);
    }
    md
}

/// The last line of `md` is a code fence (in quotes or list items).
fn ends_with_fence(md: &str) -> bool {
    let last = md.rsplit('\n').next().unwrap_or_default();
    let fence = last.trim_start_matches(['>', ' ']);
    fence.len() >= 3 && fence.chars().all(|c| c == '`')
}

/// A title from at most `input_max` bytes: plain text in one line (HTML
/// reduced to its text, no controls), at most [`TITLE_MAX`] characters.
pub fn title(text: &str, html: bool, input_max: usize) -> String {
    let text = if html {
        let limits = Limits {
            input_bytes: input_max,
            // Enough for TITLE_MAX characters and the sign of a cut.
            output_bytes: TITLE_MAX * 4 + 4,
            ..Limits::default()
        };
        convert::plain_text(text, &limits)
    } else {
        convert::head(text, input_max).to_string()
    };
    cut_chars(&one_line(&validate::stored_line(text)), TITLE_MAX)
}

/// Plain text in one line: whitespace runs collapsed.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// At most `max` characters; a cut text ends with `…` (counted).
pub fn cut_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let keep: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{keep}{CUT}")
}

#[cfg(test)]
mod tests;
