//! The pages' language (Czech or English by `Accept-Language`) and their
//! labels: one [`Label`] per text, so a key cannot be mistyped.

use axum::http::{HeaderMap, header};

/// The language of a page's labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Cs,
    En,
}

/// A text of the public pages (`/s/`, `/p/`, the feeds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    /// A share of an analysis; a public space's analysis page.
    Analysis,
    /// A share of a news item.
    NewsItem,
    /// A share of an overview page; a public space's overview page.
    Overview,
    /// A share of a topic review.
    Review,
    SnapshotOf,
    Source,
    DownloadPdf,
    /// An unknown, revoked or expired share link (title and text).
    LinkGone,
    LinkGoneText,
    Topics,
    LatestAnalyses,
    Subtopics,
    OverviewPages,
    Analyses,
    Updated,
    Digests,
    Digest,
    Markets,
    AsOf,
    Series,
    Last,
    PagesReviews,
    SeriesList,
    Superseded,
    News,
    Nothing,
    /// Anything of `/p/` not found or not public (title and text).
    NotFound,
    NotFoundText,
}

impl Lang {
    /// The preferred of Czech and English in an `Accept-Language` value
    /// (highest `q`, first on a tie); English when neither is named.
    pub fn from_accept(header: Option<&str>) -> Self {
        let mut best: Option<(f32, Lang)> = None;
        for item in header.unwrap_or_default().split(',') {
            let mut parts = item.split(';');
            let tag = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
            let q = parts
                .find_map(|p| p.trim().strip_prefix("q="))
                .and_then(|q| q.parse::<f32>().ok())
                .unwrap_or(1.0);
            let lang = match tag.split('-').next() {
                Some("cs") => Lang::Cs,
                Some("en") => Lang::En,
                _ => continue,
            };
            if q > 0.0 && best.is_none_or(|(b, _)| q > b) {
                best = Some((q, lang));
            }
        }
        best.map_or(Lang::En, |(_, l)| l)
    }

    /// [`Lang::from_accept`] of a request's `Accept-Language`.
    pub fn from_headers(headers: &HeaderMap) -> Self {
        Self::from_accept(
            headers
                .get(header::ACCEPT_LANGUAGE)
                .and_then(|v| v.to_str().ok()),
        )
    }

    /// The `<html lang>` code.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Cs => "cs",
            Lang::En => "en",
        }
    }

    /// `label` in this language.
    pub fn label(self, label: Label) -> &'static str {
        let (cs, en) = match label {
            Label::Analysis => ("Analýza", "Analysis"),
            Label::NewsItem => ("Zpráva", "News"),
            Label::Overview => ("Přehled", "Overview"),
            Label::Review => ("Shrnutí", "Review"),
            Label::SnapshotOf => ("snímek z", "snapshot of"),
            Label::Source => ("Zdroj", "Source"),
            Label::DownloadPdf => ("Stáhnout PDF", "Download PDF"),
            Label::LinkGone => ("Odkaz neexistuje", "Link not found"),
            Label::LinkGoneText => (
                "Tento odkaz neexistuje, vypršel nebo byl zrušen.",
                "This link does not exist, has expired or was revoked.",
            ),
            Label::Topics => ("Témata", "Topics"),
            Label::LatestAnalyses => ("Nejnovější analýzy", "Latest analyses"),
            Label::Subtopics => ("Podtémata", "Subtopics"),
            Label::OverviewPages => ("Přehledy", "Overview pages"),
            Label::Analyses => ("Analýzy", "Analyses"),
            Label::Updated => ("aktualizováno", "updated"),
            Label::Digests => ("Souhrny běhů", "Run digests"),
            Label::Digest => ("Souhrn běhu", "Run digest"),
            Label::Markets => ("Trhy", "Markets"),
            Label::AsOf => ("stav k", "as of"),
            Label::Series => ("Řada", "Series"),
            Label::Last => ("Poslední", "Last"),
            Label::PagesReviews => ("Přehledy a shrnutí témat", "Overview pages and reviews"),
            Label::SeriesList => ("Řady", "Series"),
            Label::Superseded => (
                "Tuto analýzu nahradila novější:",
                "This analysis was superseded by:",
            ),
            Label::News => ("Zprávy", "News"),
            Label::Nothing => ("Zatím nic.", "Nothing yet."),
            Label::NotFound => ("Stránka nenalezena", "Page not found"),
            Label::NotFoundText => (
                "Tato stránka neexistuje nebo není veřejná.",
                "This page does not exist or is not public.",
            ),
        };
        match self {
            Lang::Cs => cs,
            Lang::En => en,
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn the_language_comes_from_the_request() {
        let mut h = HeaderMap::new();
        assert_eq!(Lang::from_headers(&h), Lang::En);
        h.insert(
            header::ACCEPT_LANGUAGE,
            HeaderValue::from_static("cs-CZ,en;q=0.5"),
        );
        assert_eq!(Lang::from_headers(&h), Lang::Cs);
        assert_eq!(Lang::Cs.code(), "cs");
        assert_eq!(Lang::En.code(), "en");
    }

    #[test]
    fn each_label_has_its_own_text_in_both_languages() {
        // The not-found text was once a catch-all arm: a mistyped key showed it.
        assert_eq!(
            Lang::Cs.label(Label::NotFoundText),
            "Tato stránka neexistuje nebo není veřejná."
        );
        assert_eq!(Lang::Cs.label(Label::News), "Zprávy");
        assert_eq!(Lang::Cs.label(Label::NewsItem), "Zpráva");
        assert_eq!(Lang::En.label(Label::NewsItem), "News");
    }
}
