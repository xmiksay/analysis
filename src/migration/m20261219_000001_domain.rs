//! Phase 3 domain: tags, topics (tree), source relevance (space defaults +
//! topic overrides), news (manual for now; feeds come in phase 4), analyses (+
//! topics, sources, news links, supersede), overview pages and reviews (+
//! versions), and the full-text search over them.
//!
//! Every table carries `space_id`; a cross-row reference is a composite
//! `(space_id, id)` foreign key, so a row can never point into another space.
//! Enumerations are `text` + `CHECK` (as `users.role`).
//!
//! Tags are soft references: `tags text[]` of slugs on topics, news, analyses
//! and pages, no foreign key. Writers keep only slugs that exist in `tags` at
//! save time; deleting a tag leaves the arrays alone and readers resolve them
//! against `tags`.
//!
//! Search: `fts_doc` is an IMMUTABLE wrapper of `to_tsvector('simple',
//! public.unaccent(…))` with a weight, usable in the stored generated `tsv`
//! columns; queries use `websearch_to_tsquery('simple', fts_unaccent(q))`. The
//! functions reference only `public.unaccent` and the catalog, never this
//! schema, so they behave the same whatever the `search_path`. The text search
//! configuration `fts_headline` (simple + unaccent) is only for `ts_headline`:
//! it matches unaccented query lexemes against the original text, so a snippet
//! keeps its diacritics and still highlights them.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261219_000001_domain"
    }
}

const UP: &str = r#"
CREATE FUNCTION fts_unaccent(text) RETURNS text
    LANGUAGE sql IMMUTABLE PARALLEL SAFE STRICT
    AS $$ SELECT public.unaccent('public.unaccent'::regdictionary, $1) $$;
CREATE FUNCTION fts_doc(text, "char") RETURNS tsvector
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    AS $$ SELECT setweight(to_tsvector('simple'::regconfig,
        public.unaccent('public.unaccent'::regdictionary, coalesce($1, ''))), $2) $$;
-- array_to_string is only STABLE in general; for text[] its result is fixed.
CREATE FUNCTION fts_doc(text[], "char") RETURNS tsvector
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    AS $$ SELECT setweight(to_tsvector('simple'::regconfig,
        public.unaccent('public.unaccent'::regdictionary, coalesce(array_to_string($1, ' '), ''))), $2) $$;
CREATE TEXT SEARCH CONFIGURATION fts_headline (COPY = simple);
ALTER TEXT SEARCH CONFIGURATION fts_headline
    ALTER MAPPING FOR hword, hword_part, word WITH public.unaccent, simple;

-- Space-global tags. A slug is immutable (no rename); the description tells
-- the agent when to use the tag.
CREATE TABLE tags (
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    slug text NOT NULL CHECK (slug ~ '^[a-z0-9]([a-z0-9-]{0,38}[a-z0-9])?$'),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    description text NOT NULL DEFAULT '' CHECK (octet_length(description) <= 4096),
    color text NOT NULL CHECK (color ~ '^#[0-9a-f]{6}$'),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (space_id, slug)
);

CREATE TABLE topics (
    id uuid PRIMARY KEY,
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    parent_id uuid,
    slug text NOT NULL CHECK (slug ~ '^[a-z0-9]([a-z0-9-]{0,78}[a-z0-9])?$'),
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    description text NOT NULL DEFAULT '',
    position integer NOT NULL DEFAULT 0,
    tags text[] NOT NULL DEFAULT '{}' CHECK (cardinality(tags) <= 20),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (space_id, slug),
    UNIQUE (space_id, id),
    CHECK (parent_id <> id),
    -- NO ACTION: a topic with children cannot be deleted (the app answers 409 first).
    FOREIGN KEY (space_id, parent_id) REFERENCES topics (space_id, id)
);
CREATE INDEX topics_parent ON topics (space_id, parent_id);
CREATE INDEX topics_tags ON topics USING gin (tags);

CREATE TABLE source_relevance (
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    domain text NOT NULL CHECK (domain = lower(domain) AND char_length(domain) BETWEEN 1 AND 253),
    relevance text NOT NULL CHECK (relevance IN ('ignore', 'low', 'normal', 'high', 'primary')),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (space_id, domain)
);

CREATE TABLE topic_source_relevance (
    space_id uuid NOT NULL,
    topic_id uuid NOT NULL,
    domain text NOT NULL CHECK (domain = lower(domain) AND char_length(domain) BETWEEN 1 AND 253),
    relevance text NOT NULL CHECK (relevance IN ('ignore', 'low', 'normal', 'high', 'primary')),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (topic_id, domain),
    FOREIGN KEY (space_id, topic_id) REFERENCES topics (space_id, id) ON DELETE CASCADE
);
CREATE INDEX topic_source_relevance_space ON topic_source_relevance (space_id, topic_id);

-- feed_id: the feed of phase 4 (no foreign key until that table exists); NULL = manual.
CREATE TABLE news (
    id uuid PRIMARY KEY,
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    feed_id uuid,
    guid text CHECK (octet_length(guid) <= 1024),
    -- URLs are capped (also by the API): the unique btree key must stay small.
    url text NOT NULL CHECK (octet_length(url) <= 2048),
    canonical_url text NOT NULL CHECK (octet_length(canonical_url) <= 2048),
    domain text NOT NULL,
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 500),
    summary text NOT NULL DEFAULT '',
    published_at timestamptz,
    status text NOT NULL DEFAULT 'new' CHECK (status IN ('new', 'triaged', 'ignored', 'analyzed')),
    article_markdown text,
    article_status text NOT NULL DEFAULT 'none' CHECK (article_status IN ('pending', 'ok', 'failed', 'none')),
    article_error text,
    tags text[] NOT NULL DEFAULT '{}' CHECK (cardinality(tags) <= 20),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    -- The article is cut for the index: a tsvector is limited to 1 MB.
    tsv tsvector GENERATED ALWAYS AS (
        fts_doc(title, 'A') || fts_doc(summary, 'B') || fts_doc(left(article_markdown, 200000), 'C')
    ) STORED,
    UNIQUE (space_id, canonical_url),
    UNIQUE (space_id, id)
);
CREATE INDEX news_space_status ON news (space_id, status);
CREATE INDEX news_space_time ON news (space_id, (coalesce(published_at, created_at)) DESC);
CREATE INDEX news_tsv ON news USING gin (tsv);
CREATE INDEX news_tags ON news USING gin (tags);

CREATE TABLE news_topics (
    space_id uuid NOT NULL,
    news_id uuid NOT NULL,
    topic_id uuid NOT NULL,
    PRIMARY KEY (news_id, topic_id),
    FOREIGN KEY (space_id, news_id) REFERENCES news (space_id, id) ON DELETE CASCADE,
    FOREIGN KEY (space_id, topic_id) REFERENCES topics (space_id, id) ON DELETE CASCADE
);
CREATE INDEX news_topics_topic ON news_topics (space_id, topic_id);

CREATE TABLE analyses (
    id uuid PRIMARY KEY,
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    slug text NOT NULL CHECK (slug ~ '^[a-z0-9]([a-z0-9-]{0,78}[a-z0-9])?$'),
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    summary text NOT NULL DEFAULT '',
    body text NOT NULL CHECK (octet_length(body) <= 204800),
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'superseded', 'retracted')),
    supersedes_id uuid,
    relevance text NOT NULL CHECK (relevance IN ('low', 'normal', 'high', 'critical')),
    impact text NOT NULL CHECK (impact IN ('positive', 'negative', 'neutral', 'mixed')),
    confidence text NOT NULL CHECK (confidence IN ('low', 'medium', 'high')),
    tags text[] NOT NULL DEFAULT '{}' CHECK (cardinality(tags) <= 20),
    -- Free-form descriptors for search (tags are filters, not indexed text).
    keywords text[] NOT NULL DEFAULT '{}' CHECK (cardinality(keywords) <= 30),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    tsv tsvector GENERATED ALWAYS AS (
        fts_doc(title, 'A') || fts_doc(summary, 'B') || fts_doc(keywords, 'B') || fts_doc(body, 'C')
    ) STORED,
    UNIQUE (space_id, slug),
    UNIQUE (space_id, id),
    CHECK (supersedes_id <> id),
    FOREIGN KEY (space_id, supersedes_id) REFERENCES analyses (space_id, id)
        ON DELETE SET NULL (supersedes_id)
);
CREATE INDEX analyses_space_updated ON analyses (space_id, updated_at DESC);
CREATE INDEX analyses_supersedes ON analyses (space_id, supersedes_id);
CREATE INDEX analyses_tags ON analyses USING gin (tags);
CREATE INDEX analyses_tsv ON analyses USING gin (tsv);

CREATE TABLE analysis_topics (
    space_id uuid NOT NULL,
    analysis_id uuid NOT NULL,
    topic_id uuid NOT NULL,
    PRIMARY KEY (analysis_id, topic_id),
    FOREIGN KEY (space_id, analysis_id) REFERENCES analyses (space_id, id) ON DELETE CASCADE,
    FOREIGN KEY (space_id, topic_id) REFERENCES topics (space_id, id) ON DELETE CASCADE
);
CREATE INDEX analysis_topics_topic ON analysis_topics (space_id, topic_id);

CREATE TABLE analysis_sources (
    space_id uuid NOT NULL,
    analysis_id uuid NOT NULL,
    position integer NOT NULL,
    url text NOT NULL CHECK (octet_length(url) <= 2048),
    domain text NOT NULL,
    title text NOT NULL DEFAULT '',
    published_at timestamptz,
    PRIMARY KEY (analysis_id, position),
    FOREIGN KEY (space_id, analysis_id) REFERENCES analyses (space_id, id) ON DELETE CASCADE
);

CREATE TABLE analysis_news (
    space_id uuid NOT NULL,
    analysis_id uuid NOT NULL,
    news_id uuid NOT NULL,
    PRIMARY KEY (analysis_id, news_id),
    FOREIGN KEY (space_id, analysis_id) REFERENCES analyses (space_id, id) ON DELETE CASCADE,
    FOREIGN KEY (space_id, news_id) REFERENCES news (space_id, id) ON DELETE CASCADE
);
CREATE INDEX analysis_news_news ON analysis_news (space_id, news_id);

-- An overview page (kind 'page': slug + title) or the topic's review (kind
-- 'review': one per topic, no slug / title). The row holds the current version's
-- text (indexed for search) and its id / time; page_versions keeps the history.
CREATE TABLE pages (
    id uuid PRIMARY KEY,
    space_id uuid NOT NULL,
    topic_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('page', 'review')),
    slug text CHECK (slug ~ '^[a-z0-9]([a-z0-9-]{0,78}[a-z0-9])?$'),
    title text CHECK (char_length(title) BETWEEN 1 AND 200),
    position integer NOT NULL DEFAULT 0,
    summary text NOT NULL DEFAULT '',
    body text NOT NULL CHECK (octet_length(body) <= 204800),
    version_id uuid NOT NULL,
    version_at timestamptz NOT NULL,
    -- On the page, not per version: a retag is not a new version.
    tags text[] NOT NULL DEFAULT '{}' CHECK (cardinality(tags) <= 20),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    tsv tsvector GENERATED ALWAYS AS (
        fts_doc(title, 'A') || fts_doc(summary, 'B') || fts_doc(body, 'C')
    ) STORED,
    CHECK ((kind = 'page') = (slug IS NOT NULL AND title IS NOT NULL)),
    UNIQUE (topic_id, slug),
    UNIQUE (space_id, id),
    FOREIGN KEY (space_id, topic_id) REFERENCES topics (space_id, id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX pages_one_review ON pages (topic_id) WHERE kind = 'review';
CREATE INDEX pages_space_topic ON pages (space_id, topic_id);
CREATE INDEX pages_tsv ON pages USING gin (tsv);
CREATE INDEX pages_tags ON pages USING gin (tags);

-- author: the user or API token that wrote it (no foreign key: the history
-- outlives them) and its display label at that time.
CREATE TABLE page_versions (
    id uuid PRIMARY KEY,
    space_id uuid NOT NULL,
    page_id uuid NOT NULL,
    summary text NOT NULL DEFAULT '',
    body text NOT NULL CHECK (octet_length(body) <= 204800),
    author_user_id uuid,
    author_token_id uuid,
    author_label text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (space_id, id),
    FOREIGN KEY (space_id, page_id) REFERENCES pages (space_id, id) ON DELETE CASCADE
);
CREATE INDEX page_versions_page ON page_versions (page_id, created_at DESC);

-- A page and its first version are written in one transaction.
ALTER TABLE pages ADD FOREIGN KEY (space_id, version_id) REFERENCES page_versions (space_id, id)
    DEFERRABLE INITIALLY DEFERRED;
"#;

const DOWN: &str = r#"
DROP TABLE page_versions CASCADE;
DROP TABLE pages;
DROP TABLE analysis_news;
DROP TABLE analysis_sources;
DROP TABLE analysis_topics;
DROP TABLE analyses;
DROP TABLE news_topics;
DROP TABLE news;
DROP TABLE topic_source_relevance;
DROP TABLE source_relevance;
DROP TABLE topics;
DROP TABLE tags;
DROP TEXT SEARCH CONFIGURATION fts_headline;
DROP FUNCTION fts_doc(text[], "char");
DROP FUNCTION fts_doc(text, "char");
DROP FUNCTION fts_unaccent(text);
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(UP)
            .await
            .map(drop)
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(DOWN)
            .await
            .map(drop)
    }
}
