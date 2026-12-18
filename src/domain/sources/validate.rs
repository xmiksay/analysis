//! Validation of a [`SourceSettings`]: selectors parsed, header values bounded.

use std::collections::BTreeMap;

use super::{ACCEPT_LANGUAGE_MAX, SELECTOR_MAX, SELECTORS_MAX, SourceSettings, USER_AGENT_MAX};
use crate::error::AppError;
use crate::ingest::convert::Selector;

/// A validated [`SourceSettings`] (selectors trimmed, blank headers `None`).
#[derive(Debug, PartialEq, Eq)]
pub struct Valid {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub user_agent: Option<String>,
    pub accept_language: Option<String>,
}

/// Checks every field; all failures at once (422 `validation`).
pub fn validate(input: &SourceSettings) -> Result<Valid, AppError> {
    let mut errors = BTreeMap::new();
    let include = selectors("include", &input.include, &mut errors);
    let exclude = selectors("exclude", &input.exclude, &mut errors);
    let user_agent = header(
        "user_agent",
        input.user_agent.as_deref(),
        USER_AGENT_MAX,
        |_| true,
        &mut errors,
    );
    let accept_language = header(
        "accept_language",
        input.accept_language.as_deref(),
        ACCEPT_LANGUAGE_MAX,
        accept_language_ok,
        &mut errors,
    );
    if !errors.is_empty() {
        return Err(AppError::Validation(errors));
    }
    Ok(Valid {
        include,
        exclude,
        user_agent,
        accept_language,
    })
}

fn selectors(field: &str, raw: &[String], errors: &mut BTreeMap<String, String>) -> Vec<String> {
    if raw.len() > SELECTORS_MAX {
        errors.insert(field.to_string(), "too_many".into());
        return Vec::new();
    }
    let mut kept = Vec::new();
    for (i, s) in raw.iter().enumerate() {
        let s = s.trim();
        let reason = if s.chars().count() > SELECTOR_MAX {
            Some("too_long")
        } else if Selector::parse(s).is_err() {
            Some("invalid_selector")
        } else {
            None
        };
        match reason {
            Some(r) => {
                errors.insert(format!("{field}[{i}]"), r.into());
            }
            None => kept.push(s.to_string()),
        }
    }
    kept
}

/// A header value: trimmed, blank → `None`, ≤ `max` printable ASCII and `ok`.
fn header(
    field: &str,
    raw: Option<&str>,
    max: usize,
    ok: fn(&str) -> bool,
    errors: &mut BTreeMap<String, String>,
) -> Option<String> {
    let v = raw.map(str::trim).filter(|v| !v.is_empty())?;
    let reason = if v.chars().count() > max {
        "too_long"
    } else if !v.bytes().all(|b| (b' '..=b'~').contains(&b)) || !ok(v) {
        "invalid"
    } else {
        return Some(v.to_string());
    };
    errors.insert(field.to_string(), reason.into());
    None
}

/// `Accept-Language` (RFC 9110): comma-separated language ranges (`*` or
/// `en`, `en-US`, …), each with an optional `;q=` weight.
pub fn accept_language_ok(v: &str) -> bool {
    let range_ok = |r: &str| {
        r == "*"
            || r.split('-').enumerate().all(|(i, sub)| {
                (1..=8).contains(&sub.len())
                    && sub
                        .bytes()
                        .all(|b| b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()))
            })
    };
    let q_ok = |q: &str| {
        let Some(v) = q.trim().strip_prefix("q=") else {
            return false;
        };
        let (int, frac) = v.split_once('.').unwrap_or((v, ""));
        frac.len() <= 3
            && frac.bytes().all(|b| b.is_ascii_digit())
            && (int == "0" || (int == "1" && frac.bytes().all(|b| b == b'0')))
    };
    v.split(',').all(|item| {
        let mut parts = item.split(';');
        let range = parts.next().unwrap_or_default().trim();
        let weight = match (parts.next(), parts.next()) {
            (None, _) => true,
            (Some(q), None) => q_ok(q),
            _ => false,
        };
        range_ok(range) && weight
    })
}
