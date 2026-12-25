//! The domain's enumerations, stored as `text` with a `CHECK` (snake_case values).

use sea_orm::{DeriveActiveEnum, EnumIter};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

macro_rules! text_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident),+ $(,)? }) => {
        $(#[$m])*
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
            Serialize, Deserialize, ToSchema, EnumIter, DeriveActiveEnum,
        )]
        #[serde(rename_all = "snake_case")]
        #[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
        pub enum $name { $($(#[$vm])* $v),+ }
    };
}

text_enum! {
    /// Credibility of a source domain, lowest first (`ignore`: news of the domain
    /// is stored as `ignored`).
    SourceRelevance { Ignore, Low, Normal, High, Primary }
}

text_enum! {
    /// What becomes of the images of a source's articles: `link` — plain links
    /// (the reader opens them itself), `proxy` — served through `/api/media/{key}`
    /// (fetched on demand, nothing stored), `store` — like `proxy`, but each
    /// image is downloaded once after ingest and served from the blob storage
    /// (without a configured storage: like `proxy`).
    SourceImages { Link, Proxy, Store }
}

text_enum! {
    /// Where an article image's copy in the blob storage stands
    /// (`media.store_status`; `NULL`: not to be stored).
    StoreStatus { Pending, Stored, Failed }
}

text_enum! {
    /// How an attachment's file arrived: uploaded, downloaded from a URL by
    /// request, or fetched as a news item's article (a PDF).
    AttachmentSource { Upload, Url, Fetch }
}

text_enum! {
    /// An attachment's text extraction: `ok` for every document (PDF, text,
    /// HTML), `none` for images and legacy files never extracted, `failed`
    /// only for legacy PDFs (stored before attachments became markdown-only).
    ExtractStatus { Ok, Failed, None }
}

text_enum! {
    /// What a share is a snapshot of (`shares.kind`).
    ShareKind { Analysis, News, OverviewPage, Review }
}

text_enum! {
    /// `new → triaged | ignored → analyzed`.
    NewsStatus { New, Triaged, Ignored, Analyzed }
}

text_enum! {
    /// State of a news item's full article (`none`: never fetched, e.g. manual
    /// news; `skipped`: not fetched because the item is `ignored`, `pending`
    /// again once it is restored).
    ArticleStatus { Pending, Ok, Failed, None, Skipped }
}

text_enum! {
    /// Where a stored article came from: a fetched page (`html`), a fetched
    /// markdown answer (`markdown`), the feed entry's own content (`feed`) or
    /// a fetched PDF, extracted as an attachment (`pdf`).
    ArticleSource { Html, Markdown, Feed, Pdf }
}

text_enum! {
    /// A feed's articles: `auto` — the entry's content when it has at least
    /// 1500 characters of text, else fetched; `feed` — the entry's content
    /// only, never fetched; `fetch` — always fetched.
    FeedArticles { Auto, Feed, Fetch }
}

text_enum! {
    /// `superseded` is set by the system only (another analysis supersedes it).
    AnalysisStatus { Active, Superseded, Retracted }
}

text_enum! {
    /// Relevance of an analysis to its topics, lowest first.
    AnalysisRelevance { Low, Normal, High, Critical }
}

text_enum! {
    Impact { Positive, Negative, Neutral, Mixed }
}

text_enum! {
    Confidence { Low, Medium, High }
}

text_enum! {
    /// A row of `pages`: an overview page, or the topic's review.
    PageKind { Page, Review }
}

text_enum! {
    /// The record whose markdown (or a digest's structured links) holds an
    /// internal link (`links.from_kind`).
    LinkFrom { Analysis, OverviewPage, Review, News, Attachment, Digest }
}

text_enum! {
    /// What an internal link points at (`links.to_kind`); a series only from
    /// a digest's `series` (no markdown path links one).
    LinkTo { Analysis, News, Topic, OverviewPage, Review, Attachment, Series, Digest }
}

text_enum! {
    /// Whether a rise of a series is good news from the space's viewpoint (a
    /// higher mortgage rate: bad for a borrower, good for a bank); colours its
    /// changes. `neutral`: neither (the default).
    #[derive(Default)]
    SeriesPolarity { UpGood, UpBad, #[default] Neutral }
}

text_enum! {
    /// What a search hit is.
    SearchKind { Analysis, News, Overview, Attachment, Topic, Digest }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::ActiveEnum;

    #[test]
    fn orders_and_names_match_the_database() {
        assert!(SourceRelevance::Ignore < SourceRelevance::Low);
        assert!(SourceRelevance::High < SourceRelevance::Primary);
        assert!(AnalysisRelevance::High < AnalysisRelevance::Critical);
        assert_eq!(ArticleStatus::None.to_value(), "none");
        assert_eq!(SeriesPolarity::UpGood.to_value(), "up_good");
        assert_eq!(
            serde_json::to_value(NewsStatus::Triaged).expect("json"),
            "triaged"
        );
    }
}
