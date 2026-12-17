# Analysis — domain API (phases 3–4)

The content of a space: tags, topics, source relevance, news, analyses, overview pages, reviews, staleness
and search. Feeds, polling, article fetching and the triage workflow: [`ingest.md`](ingest.md). Hosts,
authentication, the error format and the access model are in [`../api.md`](../api.md); the OpenAPI document
has every request / response shape.

## Conventions

- **Access**: every route here is a space route. Reads need `viewer`, writes `editor`; API tokens act with
  their own role (content access is what they are for). Order of checks as everywhere: base host → 404, no
  caller → 401, not a member → 404, role too low → 403.
- **Natural keys**: topics and analyses are addressed by slug, overview pages by topic slug + page slug,
  domains by name; only news (and versions) by id. Slugs: `[a-z0-9-]`, 1–80 chars, no leading / trailing
  `-`. A path slug or id that cannot exist (bad shape) is a plain 404; in a write it is `422` on `slug`.
- **Isolation**: every query is scoped by the caller's space, and every link between rows is a composite
  `(space_id, id)` foreign key. Anything of another space is `404` in a path and `422 unknown` when referenced
  from a body (`topics`, `parent`, `supersedes`, `news`), exactly as if it did not exist.
- **Upserts** (`PUT`) answer `201` when they created the row, `200` when they replaced it. The writes that
  carry `tags` (topic, news, triage, analysis, page and review upserts) answer the record plus `warnings:
  [{field, code, value}]` — empty when nothing was dropped (see [Tags](#tags)).
- **Lists**: `limit` (1–200, default 50; else `422 limit out_of_range`) and `offset`; the answer is
  `{items, total}` (`total` = all matches). Exceptions: `GET /api/topics` returns the whole tree;
  `GET /api/search` takes `limit` 1–50 (default 20).
- **Query strings** are typed: a value that does not parse (an unknown enum value — `status` filters
  included —, a bad timestamp) is `400 bad_request`. Timestamps are RFC 3339 (`2026-12-01T00:00:00Z`); all stored times are UTC.
- **Texts** are markdown, stored raw. Limits: titles 200 chars (news and source titles 500), summaries
  2000 chars, topic descriptions 20 000 chars, analysis / page / review bodies 200 KiB (not blank), manual
  articles 1 MiB, URLs (news `url`, analysis `sources[].url`, raw and canonical) 2048 bytes, news `guid`
  1024 bytes (`422 too_long` on the field).
- **List sizes** in a body (`422 too_many`): `tags` ≤ 100 entries as sent (≤ 20 kept), analysis
  `keywords` ≤ 100 as sent (≤ 30 after deduplication), `topics` ≤ 100 (analyses, news triage), analysis
  `sources` ≤ 200 and `news` ≤ 200.
- **Concurrency**: writes run in one transaction under per-space advisory locks, taken in the order
  `topics` → `news` → `analyses` → `pages`. Writers that only *reference* topics (analysis upserts, page /
  review writes, news triage, topic relevance overrides) hold `topics` shared, topic writes / deletes hold
  it exclusive; analysis upserts hold `news` shared against a news delete (exclusive); news status changes
  and triage lock the news row (`SELECT … FOR UPDATE`). Tag upserts take a `tags` lock of their own and
  nothing else; content writers never wait for it (tag references are soft). A race the locks still lose (a row of a constraint
  changed under the writer) answers `409 conflict`; a deadlock or serialization failure `503 busy` (retry)
  — never `500`.
- **Full-text `q`** (news, analyses, search): web search syntax (`"a phrase"`, `or`, `-word`) via
  `websearch_to_tsquery('simple', unaccent(q))`, case- and diacritics-insensitive (`zadluzenost` finds
  `zadluženost`).

New error codes: `409 topic_cycle`, `topic_has_children`, `supersede_cycle`, `news_analyzed`,
`news_not_ignored`, `news_ignored`, `conflict` (a concurrent write won); `503 busy`. New `validation` reasons: `invalid_chars`, `too_short`, `edge_hyphen` (slugs),
`unknown` (a referenced row), `too_deep`, `too_many`, `self`, `out_of_range`, `invalid`.

## Tags

Space-global labels: `slug` (`[a-z0-9-]`, 1–40, no leading / trailing `-`, **immutable**), `name` (1–80),
`description` (markdown, ≤ 4 KiB: tells the agent when to use the tag), `color` (`#rrggbb`, stored
lowercase), `created_at`, `updated_at`.

| Route | Min | Notes |
|---|---|---|
| `GET /api/tags` | viewer | `{items: [Tag], total}`, every tag by slug, never paginated |
| `PUT /api/tags/{slug}` | editor | `{name, description?, color?}` — a replace of name / description (omitted = empty); `color` omitted keeps it (`#64748b` for a new tag). `422` on `slug`, `name`, `description` (`too_long`), `color` (`invalid`) |
| `DELETE /api/tags/{slug}` | editor | `204` / `404`; the records keep the slug (see below) |

Topics, news, analyses, overview pages and reviews carry `tags`: tag slugs, stored as an array on the row
(a page's tags belong to the page, not to a version: a retag stores no version) — **soft references**,
no foreign key:

- **Writes** normalize each entry (trim, lowercase), deduplicate (first occurrence wins, order kept) and
  keep only the slugs that exist in the space **at save time**. Every other entry (unknown, blank, of
  another space) is **dropped** and the write still succeeds, answering `warnings: [{"field": "tags",
  "code": "unknown_tag", "value": "<slug>"}]` (one per distinct dropped value). More than 100 entries as
  sent or more than 20 kept → `422 tags too_many`.
- `tags` omitted keeps the current tags (none for a new row) in the topic, news, triage, page and review
  writes; `[]` clears them. An analysis upsert replaces the whole record: omitted = none.
- News tags are set by `PUT /api/news` and by the triage `PUT /api/news/{id}/topics` (`{topics, tags?}`).
- **Deleting a tag** leaves the arrays untouched. Every read resolves them against `tags`, so a deleted
  tag disappears from all responses at once; re-creating the slug brings it back.
- **Read shape**: records — `Topic` (also in the topic tree and the upsert answer), `TopicDetail`'s page
  summaries and review, `NewsView`, `AnalysisView`, `PageView` — carry tag objects `{slug, name, color}`
  in stored order; the paginated list items of `GET /api/news` and `GET /api/analyses` carry slugs only
  (names and colors: `GET /api/tags`).
- **Filter** `tag=<slug>` (news, analyses, search: every kind): normalized like a write; a tag that does not
  exist in the space (also a deleted one, or one of another space) → `422 tag unknown`. Tags are filters
  only, never full-text indexed.

## Topics

A tree per space: `parent_id` (same space), max depth 8 (a root is depth 1), `title`, `description`,
`position` (order among siblings).

| Route | Min | Notes |
|---|---|---|
| `GET /api/topics` | viewer | `{items: [Topic], total}`, the whole tree as a flat list by `position`, then `title`; each has `id`, `parent_id`, `parent` (slug) and `tags` (objects) |
| `GET /api/topics/{slug}` | viewer | `{topic, children: [slug], pages: [{slug, title, summary, position, tags, updated_at, stale, newer_analyses}], review: {exists, summary, tags, updated_at, stale, newer_analyses}}` |
| `PUT /api/topics/{slug}` | editor | `{title, description?, parent?, position?, tags?}` — a whole replace (no `parent` = root, no `description` = empty); `position` and `tags` omitted keep them (0 / none when new); answers `Topic` + `warnings`. Parent under the topic itself or its subtree → `409 topic_cycle`; deeper than 8 levels (the moved subtree counted) → `422 parent too_deep`; unknown parent → `422 parent unknown` |
| `DELETE /api/topics/{slug}` | editor | `204`; a topic with subtopics → `409 topic_has_children`. Deletes its news / analysis links, its relevance overrides, its overview pages and review; never the news or analyses (an analysis may be left without topics until its next write) |

Tree writes take a per-space lock, so concurrent moves cannot build a cycle.

## Source relevance

`ignore < low < normal < high < primary` per source **domain**: the host name lowercased, IDN as punycode,
without a trailing dot or a leading `www.`; IP addresses and malformed names are `422 domain invalid`.
A configured domain also covers its subdomains; the **longest** matching suffix wins (`zpravy.hn.cz` →
`hn.cz` → `cz`). Effective value for a topic: the nearest topic with a matching override (itself, then its
ancestors), else the space default, else `normal`.

| Route | Min | Notes |
|---|---|---|
| `GET /api/source-relevance` | viewer | space defaults, paginated, by domain: `{domain, relevance, updated_at}` |
| `PUT /api/source-relevance/{domain}` | editor | `{relevance}` → the stored (normalized) entry |
| `DELETE /api/source-relevance/{domain}` | editor | `204` / `404` |
| `GET /api/topics/{slug}/source-relevance` | viewer | this topic's own overrides (not inherited ones), paginated |
| `PUT /api/topics/{slug}/source-relevance/{domain}` | editor | `{relevance}` |
| `DELETE /api/topics/{slug}/source-relevance/{domain}` | editor | `204` / `404` |
| `GET /api/source-relevance/effective?domain=&topic=` | viewer | `{domain, relevance, origin: topic\|space\|default, topic, matched}`: `topic` is the slug whose override applied, `matched` the configured suffix |

## News

A news item: `url` (as given, trimmed), `canonical_url` (scheme / host lowercase, host without a leading
`www.` — `www.x.cz/a` and `x.cz/a` are one item —, no fragment, no `utm_*` / `fbclid` / `gclid`
parameters, the other parameters untouched), `domain` (normalized, of the canonical
host), `title`, `summary`, `published_at`, `status` (`new → triaged | ignored → analyzed`), `article_markdown`
+ `article_status` (`pending | ok | failed | none`) + `article_error` + `article_source` (`html | markdown |
feed`; `null` without an article or for one written here, [`ingest.md`](ingest.md)), `feed_id` / `guid` (filled by the feed
poller, [`ingest.md`](ingest.md); `feed_id` `null` for manual items and after the feed was deleted). Unique per
space by canonical URL, a feed's items also by `(feed, guid)`.

| Route | Min | Notes |
|---|---|---|
| `PUT /api/news` | editor | `{url, title, summary?, published_at?, guid?, article_markdown?, tags?}` — upsert by canonical URL; answers `NewsView` + `warnings`. A **new** item whose domain is `ignore` by the **space default** is stored as `ignored` (topic overrides do not apply here). An update keeps the status, and `published_at` / `guid` / the article / `tags` when omitted; an article sets `article_status` `ok` and `article_source` `null` (else `none` for a new item) |
| `GET /api/news` | viewer | `status`, `topic` (incl. descendants; unknown — also a topic of another space — → `422 topic unknown`), `tag`, `since` / `until` (on `published_at`, else `created_at`, inclusive), `q`, `sort` (`published_desc` default: newest first; `published_asc`: oldest first, for triage); items without the article, with `topics` and `tags` (slugs) |
| `GET /api/news/{id}` | viewer | everything, + `tags` (objects), `topics` and `analyses` (slugs) |
| `DELETE /api/news/{id}` | editor | `204`, with its links |
| `PUT /api/news/{id}/topics` | editor | `{topics: [slug], tags?: [slug]}` (≤ 100) replaces the links (and the tags when sent); non-empty `topics` makes a `new` item `triaged` (other statuses stay, also one an analysis linked meanwhile); answers `NewsView` + `warnings` |
| `POST /api/news/{id}/refetch` | editor | article `pending` again (fetched by the article worker); `ignored` item → `409 news_ignored` ([`ingest.md`](ingest.md)) |
| `PUT /api/news/{id}/status` | editor | `{status: ignored}` from `new` / `triaged` (`analyzed` → `409 news_analyzed`); `{status: new}` restores an `ignored` item — to `triaged` when it has topics — (else `409 news_not_ignored`); other values `422 status invalid` |

## Analyses

| Field | |
|---|---|
| `slug` | unique per space (the path) |
| `title`, `summary`, `body` | markdown; body ≤ 200 KiB |
| `status` | `active` (default) or `retracted` in a write; `superseded` is set by the system only (`422` if sent) |
| `supersedes` | slug of another analysis of the space; itself → `422 self`, unknown → `422 unknown`, a loop → `409 supersede_cycle` |
| `relevance` | `low < normal < high < critical` |
| `impact`, `confidence` | `positive \| negative \| neutral \| mixed`, `low \| medium \| high` |
| `tags` | tag slugs, see [Tags](#tags): unknown ones dropped with a warning; ≤ 20 kept (≤ 100 entries as sent) |
| `keywords` | free-form descriptors for search: trimmed, lowercased, deduplicated; ≤ 30, each 1–60 chars (blank → `422 invalid`; ≤ 100 entries as sent); full-text indexed with weight B |
| `topics` | 1–100 topic slugs |
| `sources` | ordered `[{url, title?, published_at?}]`, ≤ 200, `url` ≤ 2048 bytes; `domain` derived from the URL |
| `news` | news ids, ≤ 200; linking makes each `analyzed` (unlinking later does not change it back) |

| Route | Min | Notes |
|---|---|---|
| `PUT /api/analyses/{slug}` | editor | the whole record: every field and link is replaced, `created_at` kept, `updated_at` = now; answers `AnalysisView` + `warnings` |
| `GET /api/analyses/{slug}` | viewer | + `tags` (objects), `keywords`, `supersedes`, `superseded_by` (slugs), `topics` (slugs, alphabetical), `news` (`{id, title, url}`), and per source `relevance: [{topic, relevance}]` — its effective relevance in **each** linked topic, in `topics` order |
| `GET /api/analyses` | viewer | `topic` (incl. descendants; unknown or of another space → `422 topic unknown`), `status` (`active` default, `superseded`, `retracted`, `any`; else `400`), `tag`, `relevance` (minimum), `impact`, `since` / `until` (`updated_at`), `q`; by `updated_at` desc; items without body / sources / news, `tags` as slugs |
| `DELETE /api/analyses/{slug}` | editor | `204`; see supersede |

**Supersede** (in one transaction under a per-space lock): writing a non-retracted A with `supersedes =
X` makes X `superseded` if it is `active` (a `retracted` X stays retracted). A **retracted** analysis
never holds its target: when A is deleted, rewritten with another (or no) `supersedes`, or retracted
(also when written as retracted from the start), X becomes `active` again if it is still `superseded` and
no other non-retracted analysis supersedes it. An analysis that a non-retracted one supersedes stays
`superseded` when it is rewritten as `active`; `retracted` always wins. Each such status change also moves the analysis' `updated_at` (it counts for
staleness while active).

## Overview pages and reviews

Per topic: free **pages** (unique slug per topic, `title`, `position`, `summary`, `body`, `tags`) and one
**review** (`summary`, `body`, `tags`). Each write whose `summary` or `body` differs from the current version stores
a new **version** with its author (`{user_id, token_id, label}`: the user's name / e-mail or `API token
{name}`, kept when the user / token is gone); an unchanged write stores no version and only updates the
title / position / tags. A page is `PageView`: `{topic, kind: page|review, slug, title, position, summary,
body, version_id, version_at, author, tags, stale, newer_analyses, created_at}`; a write answers it +
`warnings`.

| Route | Min | Notes |
|---|---|---|
| `PUT /api/topics/{slug}/overview/{page}` | editor | `{title, summary?, body, position?, tags?}`; `tags` omitted keeps them, `position` omitted keeps it (a new page goes last: the topic's highest page position + 1, 0 for the first) |
| `GET /api/topics/{slug}/overview/{page}` | viewer | current version + staleness |
| `DELETE /api/topics/{slug}/overview/{page}` | editor | `204`, with its versions |
| `GET /api/topics/{slug}/overview/{page}/versions` | viewer | newest first, without bodies: `{id, summary, created_at, author, current}` |
| `GET /api/topics/{slug}/overview/{page}/versions/{id}` | viewer | one version with its body |
| `PUT /api/topics/{slug}/review` | editor | `{summary?, body, tags?}` (`tags` omitted: kept) |
| `GET /api/topics/{slug}/review` | viewer | `404` until the first write (the topic's `review.exists` says so too) |
| `GET /api/topics/{slug}/review/versions`, `…/versions/{id}` | viewer | as for pages |

## Staleness and the work queue

A page or review is **stale** when an `active` analysis linked to its topic **or any descendant** has
`updated_at` later than the current version's time; `newer_analyses` counts those analyses. A topic
without a review is stale as soon as one such analysis exists. Superseded and retracted analyses never
count.

One query computes it for a whole space (a join + `GROUP BY` over the pages and the active analyses of
each topic subtree, not a count per page).

`GET /api/work-queue` (viewer): `{stale: [{topic, kind, page, exists, newer_analyses}], new_news}` — every
stale page and review of the space (by topic slug; `exists: false` for a review never written) and the
number of news items in status `new`.

## Search

`GET /api/search?q=&kind=&topic=&status=&tag=&relevance=&since=&until=&limit=&offset=` (viewer) → ranked
`{items: [{kind, key, topic, title, snippet, rank, updated_at}], total}` over analyses (title, summary,
keywords, body), news (title, summary, article) and overview pages (title, summary, body of the current version;
reviews are not searched). `key`: the analysis slug, the news id, or `{topic}/{page}`; `topic` only for pages.
Weights: titles A, summaries and analysis keywords B, bodies / articles C (tags are not indexed); ordered by `ts_rank`, then newest. `snippet`
is a `ts_headline` of the summary + body, for an analysis its keywords first (so a keyword-only hit is highlighted too) (matches in `<b>…</b>`, original diacritics kept; the text is
markdown, not HTML-escaped: escape it before rendering).

- `q` required (`422 q required`); `kind`: `analysis | news | overview`; `limit` 1–50 (default 20; else
  `422 limit out_of_range`).
- `topic`: incl. descendants (analyses and news by link, pages by their topic); unknown — also a topic of
  another space — → `422 topic unknown`.
- `status`: an analysis status matches analyses only, a news status news only (other kinds drop out);
  `any` or no `status` searches every status; any other value is `400 bad_request`.
- `tag`: every kind (analyses, news, overview pages by their own `tags`); unknown → `422 tag unknown`.
- `relevance` (minimum): analyses only — other kinds drop out.
- `since` / `until`: analyses `updated_at`, news `published_at` (else `created_at`), pages `version_at`.
- `total` counts every hit; with an `offset` past the end it is `0`.
