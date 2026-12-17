//! Ingest's use of [`convert`]: the limits of articles, summaries and titles,
//! and the marks of a cut.

use url::Url;

use super::convert::{self, Filter, Format, Limits};
use crate::domain::news::{ARTICLE_MAX_BYTES, TITLE_MAX};
use crate::domain::validate::{self, SUMMARY_MAX};

/// The input of an article page conversion (a longer page is cut first).
pub const ARTICLE_INPUT_MAX: usize = 2 * 1024 * 1024;
/// Appended to an article cut at a limit.
pub const TRUNCATED: &str = "\n\n*[Article truncated]*";
/// Appended to a cut summary / title.
const CUT: &str = "…";
/// The stored `article_error` of an article whose include selectors matched
/// nothing — or only elements without text, like a script-rendered shell's
/// empty container (stored `ok` all the same).
pub const INCLUDE_MISSED: &str = "include selector matched nothing; full page stored";

/// An article converted by [`article`].
#[derive(Debug, PartialEq, Eq)]
pub struct Article {
    /// At most [`ARTICLE_MAX_BYTES`], with [`TRUNCATED`] when cut.
    pub markdown: String,
    /// Its text length (see [`convert::Stats::text_chars`]).
    pub text_chars: usize,
    /// [`INCLUDE_MISSED`]: the include selectors matched nothing, the whole
    /// page (still without the excluded elements) was converted.
    pub note: Option<&'static str>,
}

/// An article (page or feed content) from at most `input_max` bytes of
/// `text`, HTML reduced by `filter`.
pub fn article(
    text: &str,
    format: Format,
    base: &Url,
    input_max: usize,
    filter: &Filter,
) -> Article {
    let limits = Limits {
        input_bytes: input_max,
        output_bytes: ARTICLE_MAX_BYTES - TRUNCATED.len(),
        ..Limits::default()
    };
    let mut out = convert::convert(text, format, Some(base), &limits, filter);
    let mut note = None;
    if !out.stats.include_matched {
        let exclude_only = Filter {
            include: Vec::new(),
            exclude: filter.exclude.clone(),
        };
        out = convert::convert(text, format, Some(base), &limits, &exclude_only);
        note = Some(INCLUDE_MISSED);
    }
    let mut markdown = out.markdown;
    if out.truncated && !markdown.is_empty() {
        markdown.push_str(TRUNCATED);
    }
    Article {
        markdown,
        text_chars: out.stats.text_chars,
        note,
    }
}

/// A fetched article page as markdown (HTML reduced by `filter`) and its
/// note; `Err` with a short reason when nothing readable is left.
pub fn article_markdown(
    text: &str,
    format: Format,
    page: &Url,
    filter: &Filter,
) -> Result<(String, Option<&'static str>), &'static str> {
    let a = article(text, format, page, ARTICLE_INPUT_MAX, filter);
    if a.markdown.is_empty() {
        return Err("no readable content");
    }
    Ok((a.markdown, a.note))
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
    let out = convert::convert(text, format, Some(base), &limits, &Filter::default());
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
