//! The record a share or an export is made of: its current title, text and
//! (news) source URL, read by kind and key.

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use crate::domain::kinds::ShareKind;
use crate::domain::pages::{self, Target};
use crate::domain::{analyses, news, validate};
use crate::error::AppError;
use crate::shares::snapshot::{escape, safe_url};

/// A record's current content (its text not yet made public).
#[derive(Clone, Debug)]
pub struct Origin {
    /// The normalized key (a news id lowercase, hyphenated).
    pub key: String,
    pub title: String,
    pub markdown: String,
    pub source_url: Option<String>,
}

/// The record `kind` / `key` of the space; 404 when there is none (or the
/// key cannot name one).
pub async fn load(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    kind: ShareKind,
    key: &str,
) -> Result<Origin, AppError> {
    let key = key.trim();
    match kind {
        ShareKind::Analysis => {
            let a = analyses::service::find(db, space_id, key)
                .await?
                .ok_or(AppError::NotFound)?;
            let view = analyses::service::view(db, a).await?;
            let sources: Vec<(String, String)> =
                view.sources.into_iter().map(|s| (s.title, s.url)).collect();
            Ok(Origin {
                key: view.slug,
                title: view.title,
                markdown: analysis_text(&view.summary, &view.body, &sources),
                source_url: None,
            })
        }
        ShareKind::News => {
            let id = Uuid::parse_str(key).map_err(|_| AppError::NotFound)?;
            let n = news::service::find(db, space_id, id).await?;
            let text = n.article_markdown.unwrap_or(n.summary);
            Ok(Origin {
                key: n.id.to_string(),
                title: n.title,
                markdown: text,
                source_url: Some(n.url),
            })
        }
        ShareKind::OverviewPage => {
            let (topic, page) = key.split_once('/').ok_or(AppError::NotFound)?;
            let page = validate::path_slug(page)?;
            let (t, p) =
                pages::service::get(db, space_id, topic, &Target::Page(page.into())).await?;
            let slug = p.slug.clone().unwrap_or_else(|| page.to_string());
            Ok(Origin {
                key: format!("{}/{slug}", t.slug),
                title: p.title.unwrap_or(slug),
                markdown: join(&[&p.summary, &p.body]),
                source_url: None,
            })
        }
        ShareKind::Review => {
            let (t, p) = pages::service::get(db, space_id, key, &Target::Review).await?;
            Ok(Origin {
                key: t.slug,
                title: t.title,
                markdown: join(&[&p.summary, &p.body]),
                source_url: None,
            })
        }
    }
}

/// The non-blank parts as paragraphs.
fn join(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// An analysis as one text: its summary, body and a list of its cited
/// sources (`(title, url)`).
pub fn analysis_text(summary: &str, body: &str, sources: &[(String, String)]) -> String {
    let mut list = String::new();
    if !sources.is_empty() {
        list.push_str("## Sources\n");
        for (title, url) in sources {
            let label = escape(if title.trim().is_empty() { url } else { title });
            match safe_url(url) {
                Some(url) => list.push_str(&format!("\n- [{label}](<{url}>)")),
                None => list.push_str(&format!("\n- {label}")),
            }
        }
    }
    join(&[summary, body, &list])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_analysis_lists_its_sources() {
        let sources = vec![
            ("A [1]".to_string(), "https://x.cz/a".to_string()),
            (String::new(), "https://y.cz/b".to_string()),
        ];
        assert_eq!(
            analysis_text("Sum.", "  Body  ", &sources),
            "Sum.\n\nBody\n\n## Sources\n\n- [A \\[1\\]](<https://x.cz/a>)\n- [https\\:\\/\\/y\\.cz\\/b](<https://y.cz/b>)"
        );
        assert_eq!(analysis_text("", "Body", &[]), "Body");
    }

    #[test]
    fn a_source_url_cannot_inject_markdown() {
        let sources = vec![
            (
                "A".to_string(),
                "https://x.cz/a>)\n# H ![i](img/x.png)".to_string(),
            ),
            ("B".to_string(), "javascript:alert(1)".to_string()),
        ];
        assert_eq!(
            analysis_text("", "Body", &sources),
            "Body\n\n## Sources\n\n- [A](<https://x.cz/a%3E)#%20H%20![i](img/x.png)>)\n- B"
        );
    }
}
