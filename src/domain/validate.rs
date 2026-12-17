//! Input rules of the domain (pure): slugs, tags, texts.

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

/// Tags: trimmed, lowercase, deduplicated (first occurrence kept), at most
/// [`TAGS_MAX`] of at most [`TAG_MAX`] characters each, none empty.
pub fn tags(values: &[String]) -> Result<Vec<String>, AppError> {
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
        }
    }
    if out.len() > TAGS_MAX {
        return Err(AppError::field("tags", "too_many"));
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
