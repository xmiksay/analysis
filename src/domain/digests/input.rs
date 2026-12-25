//! The digest write (pure): the input, its texts merged over the stored row
//! and validated, the link lists checked for shape (their targets are looked
//! up by the service).

use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::StoredPage;
use super::repo::DigestModel;
use super::{PAGES_MAX, SUMMARY_MAX};
use crate::domain::validate;
use crate::error::AppError;
use crate::patch::Patch;
use crate::space::slug;

/// An overview page or a review the run refreshed. (Named apart from the
/// pages' own inputs: OpenAPI schemas are keyed by the type name alone.)
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DigestPageInput {
    /// Topic slug.
    pub topic: String,
    /// Overview page slug; omitted or `null`: the topic's review.
    #[serde(default)]
    pub page: Option<String>,
    /// The version the run wrote (`version_id` of the page's write); omitted:
    /// the page's current version at this write. A version of another page →
    /// 422 `pages[i].version_id` `unknown`.
    #[serde(default)]
    pub version_id: Option<Uuid>,
}

/// A partial write: an omitted field or link list is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DigestInput {
    /// One line (line breaks become spaces), ≤ 200 characters; required for a
    /// new digest (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub title: Patch<String>,
    /// ≤ 300 characters; `null`: empty.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub summary: Patch<String>,
    /// Markdown (record links, ```` ```chart ```` blocks), ≤ 200 KiB, not
    /// blank; required for a new digest (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub body: Patch<String>,
    /// ≤ 100 overview pages / reviews, in order (a page repeated with the same version counts once, with another
    /// one: 422 `pages[i]` `invalid`);
    /// replaces the list (`null` / `[]`: none). Unknown → 422 `pages[i]`.
    #[serde(default)]
    #[schema(value_type = Option<Vec<DigestPageInput>>)]
    pub pages: Patch<Vec<DigestPageInput>>,
    /// ≤ 200 analysis slugs, deduplicated; replaces the list (`null` / `[]`:
    /// none). Unknown → 422 `analyses[i]`.
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub analyses: Patch<Vec<String>>,
    /// ≤ 200 series slugs, deduplicated; replaces the list (`null` / `[]`:
    /// none). Unknown → 422 `series[i]`.
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub series: Patch<Vec<String>>,
}

/// A digest's texts after a write: the stored ones merged with the input,
/// validated.
#[derive(Debug, PartialEq, Eq)]
pub struct DigestFields {
    pub title: String,
    pub summary: String,
    pub body: String,
}

impl DigestInput {
    /// The texts merged over `current` (`None`: a new digest), validated.
    pub fn merge(&self, current: Option<&DigestModel>) -> Result<DigestFields, AppError> {
        let c = current;
        let title = self
            .title
            .clone()
            .required("title", c.map(|d| d.title.clone()))?;
        let summary = self.summary.clone().or_empty(c.map(|d| d.summary.clone()));
        let body = self
            .body
            .clone()
            .required("body", c.map(|d| d.body.clone()))?;
        Ok(DigestFields {
            title: crate::extract::text(
                "title",
                &validate::stored_line(title),
                validate::TITLE_MAX,
            )?,
            summary: validate::optional("summary", Some(&summary), SUMMARY_MAX)?,
            body: validate::body("body", &body)?,
        })
    }
}

/// A slug of a link list: one that cannot exist is `unknown` at its index.
fn listed_slug(field: &str, i: usize, raw: &str) -> Result<String, AppError> {
    let s = raw.trim();
    slug::shape(s, 1, validate::SLUG_MAX)
        .map_err(|_| AppError::field(&format!("{field}[{i}]"), "unknown"))?;
    Ok(s.to_string())
}

/// The slugs of `analyses` / `series` as sent: each well-formed, the first of
/// each kept, in order (`None`: omitted, keep the stored list).
pub fn slugs(
    field: &str,
    max: usize,
    patch: &Patch<Vec<String>>,
) -> Result<Option<Vec<String>>, AppError> {
    let raw = match patch {
        Patch::Missing => return Ok(None),
        Patch::Null => return Ok(Some(Vec::new())),
        Patch::Value(v) => v,
    };
    validate::at_most(field, raw, max)?;
    let mut out: Vec<String> = Vec::new();
    for (i, s) in raw.iter().enumerate() {
        let s = listed_slug(field, i, s)?;
        if !out.contains(&s) {
            out.push(s);
        }
    }
    Ok(Some(out))
}

/// A page reference checked for shape, with its index as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRef {
    pub index: usize,
    pub topic: String,
    pub page: Option<String>,
    pub version_id: Option<Uuid>,
}

/// The pages as sent, well-formed slugs, in order (`None`: omitted); the
/// service resolves their versions, then [`distinct_pages`].
pub fn pages(patch: &Patch<Vec<DigestPageInput>>) -> Result<Option<Vec<PageRef>>, AppError> {
    let raw = match patch {
        Patch::Missing => return Ok(None),
        Patch::Null => return Ok(Some(Vec::new())),
        Patch::Value(v) => v,
    };
    validate::at_most("pages", raw, PAGES_MAX)?;
    let mut out: Vec<PageRef> = Vec::new();
    for (i, p) in raw.iter().enumerate() {
        let topic = listed_slug("pages", i, &p.topic)?;
        let page = match &p.page {
            Some(s) => Some(listed_slug("pages", i, s)?),
            None => None,
        };
        out.push(PageRef {
            index: i,
            topic,
            page,
            version_id: p.version_id,
        });
    }
    Ok(Some(out))
}

/// The pages with their versions resolved (`(index as sent, page)`), each
/// page once: a repeat naming the same version is dropped, one naming
/// another → 422 `pages[i]` `invalid` (a page names one version).
pub fn distinct_pages(resolved: Vec<(usize, StoredPage)>) -> Result<Vec<StoredPage>, AppError> {
    let mut out: Vec<StoredPage> = Vec::new();
    for (i, p) in resolved {
        match out.iter().find(|o| o.topic == p.topic && o.page == p.page) {
            Some(o) if o.version_id != p.version_id => {
                return Err(AppError::field(&format!("pages[{i}]"), "invalid"));
            }
            Some(_) => {}
            None => out.push(p),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::SERIES_MAX;
    use super::*;
    use chrono::Utc;

    fn stored() -> DigestModel {
        let now = Utc::now();
        DigestModel {
            id: Uuid::nil(),
            space_id: Uuid::nil(),
            run: now,
            title: "T".into(),
            summary: "S".into(),
            body: "B".into(),
            pages: serde_json::json!([]),
            analyses: Vec::new(),
            series: Vec::new(),
            markets: serde_json::json!({}),
            refs: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }

    fn parse(j: &str) -> DigestInput {
        serde_json::from_str(j).expect(j)
    }

    #[test]
    fn merge_keeps_omitted_and_requires_on_create() {
        let s = stored();
        let kept = parse("{}").merge(Some(&s)).expect("kept");
        assert_eq!((kept.title.as_str(), kept.summary.as_str()), ("T", "S"));
        let reset = parse(r#"{"summary": null, "title": "a\nb"}"#)
            .merge(Some(&s))
            .expect("reset");
        assert_eq!((reset.title.as_str(), reset.summary.as_str()), ("a b", ""));
        assert!(parse(r#"{"title": "T"}"#).merge(None).is_err(), "body");
        assert!(parse(r#"{"body": "B"}"#).merge(None).is_err(), "title");
        assert!(parse(r#"{"body": null}"#).merge(Some(&s)).is_err());
        let long = format!(r#"{{"summary": "{}"}}"#, "s".repeat(SUMMARY_MAX + 1));
        assert!(parse(&long).merge(Some(&s)).is_err());
        assert!(serde_json::from_str::<DigestInput>(r#"{"nope": 1}"#).is_err());
    }

    #[test]
    fn link_lists_are_checked_and_deduplicated() {
        let p: Patch<Vec<String>> = Patch::Value(vec!["a".into(), " b".into(), "a".into()]);
        assert_eq!(
            slugs("analyses", 200, &p).expect("ok"),
            Some(vec!["a".into(), "b".into()])
        );
        assert_eq!(slugs("series", 200, &Patch::Missing).expect("ok"), None);
        assert_eq!(
            slugs("series", 200, &Patch::Null).expect("ok"),
            Some(Vec::new())
        );
        let bad: Patch<Vec<String>> = Patch::Value(vec!["a".into(), "Bad!".into()]);
        let e = slugs("series", 200, &bad).expect_err("bad");
        assert!(format!("{e:?}").contains("series[1]"), "{e:?}");
        let many: Patch<Vec<String>> = Patch::Value(vec!["a".into(); SERIES_MAX + 1]);
        assert!(slugs("series", SERIES_MAX, &many).is_err());

        let input = parse(
            r#"{"pages": [{"topic": "t", "page": "p"}, {"topic": "t"},
                {"topic": "t", "page": "p"}]}"#,
        );
        let refs = pages(&input.pages).expect("ok").expect("sent");
        assert_eq!(refs.len(), 3);
        assert_eq!(
            (refs[1].index, refs[1].page.as_deref()),
            (1, None),
            "the review"
        );
        let page = |p: Option<&str>, v: u128| StoredPage {
            topic: "t".into(),
            page: p.map(Into::into),
            version_id: Uuid::from_u128(v),
        };
        let resolved = vec![
            (0, page(Some("p"), 1)),
            (1, page(None, 2)),
            (2, page(Some("p"), 1)),
        ];
        let kept = distinct_pages(resolved).expect("same version");
        assert_eq!(
            kept,
            [page(Some("p"), 1), page(None, 2)],
            "a repeat counts once"
        );
        let e = distinct_pages(vec![(0, page(None, 1)), (3, page(None, 2))]).expect_err("two");
        assert!(format!("{e:?}").contains("pages[3]"), "{e:?}");
        let bad = parse(r#"{"pages": [{"topic": "t"}, {"topic": "t", "page": "X"}]}"#);
        let e = pages(&bad.pages).expect_err("bad");
        assert!(format!("{e:?}").contains("pages[1]"), "{e:?}");
        assert!(
            serde_json::from_str::<DigestInput>(r#"{"pages": [{"topic": "t", "x": 1}]}"#).is_err()
        );
    }
}
