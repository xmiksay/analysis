//! A window of an attachment's markdown in characters (`GET
//! /api/attachments/{id}?offset&limit`, the MCP `get_attachment`): an agent
//! reads a long extraction in pages instead of one result of up to 1 MiB.

use serde::Deserialize;
use utoipa::IntoParams;

use crate::error::AppError;

/// The most characters one window holds.
pub const LIMIT_MAX: u64 = 100_000;
/// The MCP tool's window when it names no `limit` (REST: the whole text).
pub const MCP_LIMIT: u64 = 40_000;

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MarkdownWindow {
    /// The first character of the markdown returned (default 0).
    pub offset: Option<u64>,
    /// Characters of markdown returned, 1–100 000; omitted: all of it (the MCP
    /// tool: 40 000).
    pub limit: Option<u64>,
}

/// A window of a text.
#[derive(Debug, PartialEq, Eq)]
pub struct Window {
    pub text: String,
    /// Characters of the whole text.
    pub total: u64,
    /// Where the next window starts; `None` at the end.
    pub next: Option<u64>,
}

impl MarkdownWindow {
    /// `limit` out of 1..=[`LIMIT_MAX`]: `422 limit out_of_range`.
    pub fn check(&self) -> Result<(), AppError> {
        match self.limit {
            Some(l) if l == 0 || l > LIMIT_MAX => Err(AppError::field("limit", "out_of_range")),
            _ => Ok(()),
        }
    }

    /// The characters `offset..offset + limit` of `text`.
    pub fn apply(&self, text: &str) -> Window {
        let total = text.chars().count() as u64;
        let start = self.offset.unwrap_or(0).min(total);
        let end = self
            .limit
            .map_or(total, |l| start.saturating_add(l).min(total));
        let taken = usize::try_from(end - start).unwrap_or(usize::MAX);
        let skipped = usize::try_from(start).unwrap_or(usize::MAX);
        Window {
            text: text.chars().skip(skipped).take(taken).collect(),
            total,
            next: (end < total).then_some(end),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(offset: Option<u64>, limit: Option<u64>) -> MarkdownWindow {
        MarkdownWindow { offset, limit }
    }

    #[test]
    fn windows_count_characters() {
        let text = "čáp a ďas";
        assert_eq!(
            w(None, None).apply(text),
            Window {
                text: text.into(),
                total: 9,
                next: None
            }
        );
        assert_eq!(
            w(None, Some(3)).apply(text),
            Window {
                text: "čáp".into(),
                total: 9,
                next: Some(3)
            }
        );
        assert_eq!(w(Some(6), Some(3)).apply(text).text, "ďas");
        assert_eq!(w(Some(6), Some(3)).apply(text).next, None);
        assert_eq!(w(Some(50), Some(3)).apply(text).text, "");
        assert_eq!(w(Some(50), None).apply(text).next, None);
        assert_eq!(w(Some(u64::MAX), Some(u64::MAX)).apply(text).text, "");
    }

    #[test]
    fn limits_are_checked() {
        assert!(w(None, Some(LIMIT_MAX)).check().is_ok());
        assert!(w(Some(5), None).check().is_ok());
        for bad in [0, LIMIT_MAX + 1] {
            assert!(w(None, Some(bad)).check().is_err(), "{bad}");
        }
    }
}
