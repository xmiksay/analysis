//! Input rules of the domain (pure): slugs, tags, texts, URLs, list sizes.

use crate::domain::urls;
use crate::error::AppError;
use crate::space::slug;

/// Slugs of topics, analyses and overview pages: `[a-z0-9-]`, 1–80, no edge hyphen.
pub const SLUG_MAX: usize = 80;
pub const TITLE_MAX: usize = 200;
pub const SUMMARY_MAX: usize = 2000;
/// Topic descriptions (characters).
pub const DESCRIPTION_MAX: usize = 20_000;
/// Analysis and page bodies (bytes, 200 KiB; also a DB check).
pub const BODY_MAX_BYTES: usize = 200 * 1024;
pub const TAGS_MAX: usize = 20;
pub const TAG_MAX: usize = 40;
/// Raw `tags` entries accepted before deduplication.
pub const TAGS_INPUT_MAX: usize = 100;
/// Topic slugs in one write (analysis `topics`, news triage).
pub const TOPICS_MAX: usize = 100;
/// URLs (bytes): news `url` and analysis sources, raw and canonical. Longer keys
/// would also break the unique index on `canonical_url`.
pub const URL_MAX_BYTES: usize = 2048;
/// Feed item ids (bytes).
pub const GUID_MAX_BYTES: usize = 1024;

/// A slug from a request body: invalid → 422 on `field`.
pub fn slug(field: &str, value: &str) -> Result<String, AppError> {
    slug::shape(value, 1, SLUG_MAX).map_err(|reason| AppError::field(field, reason))?;
    Ok(value.to_string())
}

/// A slug from a path: one that cannot exist is simply not found.
pub fn path_slug(value: &str) -> Result<&str, AppError> {
    slug::shape(value, 1, SLUG_MAX).map_err(|_| AppError::NotFound)?;
    Ok(value)
}

/// Trimmed optional text (may be empty) of at most `max` characters.
pub fn optional(field: &str, value: Option<&str>, max: usize) -> Result<String, AppError> {
    let v = value.unwrap_or_default().trim();
    if v.chars().count() > max {
        return Err(AppError::field(field, "too_long"));
    }
    Ok(v.to_string())
}

/// A markdown body: not blank, at most [`BODY_MAX_BYTES`]; stored as given.
pub fn body(field: &str, value: &str) -> Result<String, AppError> {
    if value.trim().is_empty() {
        return Err(AppError::field(field, "required"));
    }
    if value.len() > BODY_MAX_BYTES {
        return Err(AppError::field(field, "too_long"));
    }
    Ok(value.to_string())
}

/// At most `max` entries in the list `field`, else 422 `too_many`.
pub fn at_most<T>(field: &str, values: &[T], max: usize) -> Result<(), AppError> {
    if values.len() > max {
        return Err(AppError::field(field, "too_many"));
    }
    Ok(())
}

/// An absolute http(s) URL of at most [`URL_MAX_BYTES`] (also in canonical
/// form): `(trimmed, canonical, domain)`; else 422 `too_long` / `invalid` on `field`.
pub fn url(field: &str, raw: &str) -> Result<(String, String, String), AppError> {
    let raw = raw.trim();
    if raw.len() > URL_MAX_BYTES {
        return Err(AppError::field(field, "too_long"));
    }
    let (canonical, domain) =
        urls::canonical_url(raw).ok_or_else(|| AppError::field(field, "invalid"))?;
    if canonical.len() > URL_MAX_BYTES {
        return Err(AppError::field(field, "too_long"));
    }
    Ok((raw.to_string(), canonical, domain))
}

/// Tags: trimmed, lowercase, deduplicated (first occurrence kept), at most
/// [`TAGS_MAX`] of at most [`TAG_MAX`] characters each, none empty. More than
/// [`TAGS_INPUT_MAX`] raw entries are refused before any work.
pub fn tags(values: &[String]) -> Result<Vec<String>, AppError> {
    at_most("tags", values, TAGS_INPUT_MAX)?;
    let mut out: Vec<String> = Vec::new();
    for raw in values {
        let tag = raw.trim().to_lowercase();
        if tag.is_empty() {
            return Err(AppError::field("tags", "invalid"));
        }
        if tag.chars().count() > TAG_MAX {
            return Err(AppError::field("tags", "too_long"));
        }
        if !out.contains(&tag) {
            out.push(tag);
            // Stop at the first tag past the limit: `out` stays tiny.
            if out.len() > TAGS_MAX {
                return Err(AppError::field("tags", "too_many"));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(e: AppError) -> String {
        match e {
            AppError::Validation(f) => f.into_values().next().unwrap_or_default(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn slugs() {
        for ok in ["a", "nvidia", "php-bugs", "x2", &"a".repeat(80)] {
            assert_eq!(slug("slug", ok).expect(ok), ok);
        }
        for (bad, why) in [
            ("", "too_short"),
            (&"a".repeat(81) as &str, "too_long"),
            ("Nvidia", "invalid_chars"),
            ("a.b", "invalid_chars"),
            ("-a", "edge_hyphen"),
            ("www", "ok"),
        ] {
            match slug("slug", bad) {
                Ok(_) => assert_eq!(why, "ok", "{bad}: reserved names are fine here"),
                Err(e) => assert_eq!(reason(e), why, "{bad}"),
            }
        }
        assert!(matches!(path_slug("A"), Err(AppError::NotFound)));
    }

    #[test]
    fn tags_are_normalized() {
        let got = tags(&[" AI ".into(), "ai".into(), "Česko".into()]).expect("ok");
        assert_eq!(got, ["ai", "česko"]);
        assert_eq!(reason(tags(&[" ".into()]).expect_err("empty")), "invalid");
        assert_eq!(
            reason(tags(&["x".repeat(41)]).expect_err("long")),
            "too_long"
        );
        assert!(tags(&["ž".repeat(40)]).is_ok(), "characters, not bytes");
        let many: Vec<String> = (0..21).map(|i| format!("t{i}")).collect();
        assert_eq!(reason(tags(&many).expect_err("many")), "too_many");
        let dupes: Vec<String> = (0..25).map(|i| format!("T{}", i % 3)).collect();
        assert_eq!(tags(&dupes).expect("deduplicated first").len(), 3);
        let raw: Vec<String> = vec!["same".into(); TAGS_INPUT_MAX + 1];
        assert_eq!(reason(tags(&raw).expect_err("raw cap")), "too_many");
        assert!(tags(&vec!["same".into(); TAGS_INPUT_MAX]).is_ok());
    }

    #[test]
    fn urls_and_list_sizes() {
        let (raw, canonical, domain) = url("url", " https://www.x.cz/a#f ").expect("ok");
        assert_eq!(
            (raw.as_str(), canonical.as_str(), domain.as_str()),
            ("https://www.x.cz/a#f", "https://x.cz/a", "x.cz")
        );
        let long = format!("https://x.cz/{}", "a".repeat(URL_MAX_BYTES));
        assert_eq!(reason(url("u", &long).expect_err("long")), "too_long");
        let fits = format!("https://x.cz/{}", "a".repeat(URL_MAX_BYTES - 13));
        assert!(url("u", &fits).is_ok());
        assert_eq!(reason(url("u", "x.cz/a").expect_err("relative")), "invalid");
        assert!(at_most("topics", &[1, 2], 2).is_ok());
        assert_eq!(
            reason(at_most("topics", &[1, 2, 3], 2).expect_err("many")),
            "too_many"
        );
    }

    #[test]
    fn bodies_and_optional_texts() {
        assert_eq!(reason(body("body", " \n").expect_err("blank")), "required");
        assert!(body("body", &"x".repeat(BODY_MAX_BYTES)).is_ok());
        assert_eq!(
            reason(body("body", &"x".repeat(BODY_MAX_BYTES + 1)).expect_err("big")),
            "too_long"
        );
        assert_eq!(optional("s", None, 5).expect("none"), "");
        assert_eq!(optional("s", Some(" ab "), 5).expect("trim"), "ab");
        assert!(optional("s", Some("abcdef"), 5).is_err());
    }
}
