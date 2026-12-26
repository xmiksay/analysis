# Analysis — domain API (phases 3–5, 8, 13, 14)

The content of a space: tags, topics, sources (relevance), news, analyses, overview pages, reviews, skills,
attachments (phase 8: [`attachments.md`](attachments.md)), time series (phase 10: [`series.md`](series.md)), run digests (phase 14: [`digests.md`](digests.md)), staleness and search. Feeds, polling, article fetching and the triage workflow: [`ingest.md`](ingest.md). Hosts,
authentication, the error format and the access model are in [`../api.md`](../api.md); the OpenAPI document
has every request / response shape.

## Conventions

- **Access**: every route here is a space route. Reads need `viewer`, writes `editor`; API tokens act with
  their own role (content access is what they are for). Order of checks as everywhere: base host → 404, no
  caller → 401, not a member → 404, role too low → 403.
- **Natural keys**: topics, analyses and skills are addressed by slug, overview pages by topic slug + page slug,
  domains by name; only news (and versions) by id. Slugs: `[a-z0-9-]`, 1–80 chars, no leading / trailing
  `-`. A path slug or id that cannot exist (bad shape) is a plain 404; in a write it is `422` on `slug`.
- **Isolation**: every query is scoped by the caller's space, and every link between rows is a composite
  `(space_id, id)` foreign key. Anything of another space is `404` in a path and `422 unknown` when referenced
  from a body (`topics`, `parent`, `supersedes`, `news`), exactly as if it did not exist.
- **Upserts** (`PUT`) are **merges** ([Merge writes](#merge-writes)): an omitted field is kept, `null`
  clears it (or resets it to its default), `[]` empties a list. They answer `201` when they created the
  row, `200` when they changed it. The writes that
  carry `tags` (topic, news, triage, analysis, page and review upserts) answer the record plus `warnings:
  [{field, code, value}]` — empty when nothing was dropped (see [Tags](#tags)) and every internal link
  resolves (`link_unknown`, see [Links](#links)).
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
- **Concurrency**: each write runs in one transaction; the database orders concurrent writers by row
  locks and unique keys only ([architecture: Concurrency](../architecture/data.md#concurrency)): writes of
  different records wait for each other only on the space row of a space-wide rule (topic writes,
  feed / source / skill creates, every analysis write, member and token / invitation changes). Upserts by natural key insert `ON CONFLICT DO NOTHING` or
  update the row locked by key, so concurrent upserts of one key all succeed on one row (one `201`, the
  rest `200`). Writers linking topics or news lock them first: a concurrent delete waits for them or
  makes them a `422 … unknown`, never a dangling link. The space-wide rules — the topic tree, the
  supersede graph, the feed / source / skill caps — lock the space row; multi-row writes take their rows in
  one order (id, an ingest by canonical URL), so they wait but do not deadlock. A race the locks still lose (a row of a
  constraint changed under the writer) answers `409 conflict`; a deadlock or serialization failure `503
  busy` (retry) — never `500`.
- **Full-text `q`** (news, analyses, search): web search syntax (`"a phrase"`, `or`, `-word`) via
  `websearch_to_tsquery('simple', unaccent(q))`, case- and diacritics-insensitive (`zadluzenost` finds
  `zadluženost`).

New error codes: `409 topic_cycle`, `topic_has_children`, `supersede_cycle`, `news_analyzed`,
`news_not_ignored`, `news_ignored`, `conflict` (a concurrent write won); `422 too_many_skills`,
`too_many_topics`, `too_many_tags`, `too_many_overview_pages` (and the
ingest's `too_many_feeds` / `too_many_sources`); `503 busy`. Attachments: `409 storage_not_configured`;
`410 file_deleted`; `422 file unsupported_type` / an extraction's fixed text; `422 too_many_attachments`; `502
download_failed`. New `validation` reasons: `invalid_chars`, `too_short`, `edge_hyphen` (slugs),
`unknown` (a referenced row), `too_deep`, `too_many`, `self`, `out_of_range`, `invalid`.

## Merge writes

Every upsert — `PUT` of tags, topics, news, triage, analyses, overview pages, reviews, skills, digests,
feeds ([`ingest.md`](ingest.md)), sources and the space itself ([`../api.md`](../api.md)) — and the MCP tools over
the same handlers ([`mcp.md`](mcp.md)) change only what the body sends:

| Sent | Effect |
|---|---|
| omitted | kept (a new record: the default; a field marked *required* below must be sent on create) |
| `null` | an optional field is cleared, a field with a default is reset to it; a field without a default (*required*) → `422 required` |
| `[]` | the list (tags, keywords, topics, sources, news, selectors) is emptied |
| a value | replaces the stored one (a list as a whole: no element-wise merge) |

The service reads the current row under its lock, merges, then validates the **merged** record (so an
update never needs to resend a required field, and a create without one answers `422 required`, not 400),
all in the write's transaction. A body without any field (`{}`) is valid: on an existing record it changes
nothing but `updated_at`. A body field the input does not have → `422 validation` with
`fields: {"<path>": "unknown"}`: the field's name (`nope`), or its path inside a list (an analysis' cited source:
`sources[0].nope`); the same as a tool error over MCP.

| Record | Field: `null` means |
|---|---|
| tag | `name` *required*; `description` → empty; `color` → `#64748b` |
| topic | `title` *required*; `description` → empty; `parent` → a root topic; `position` → 0; `tags` → none |
| news (`PUT /api/news`, keyed by `url`) | `title` *required*; `summary` → empty; `published_at`, `guid` → cleared; `article_markdown` → no article (`article_status: none`, no error / source); `tags` → none |
| triage | `topics` → no links; `tags` → none; `status` `null` = omitted (no explicit change) |
| analysis | `title`, `body`, `relevance`, `impact`, `confidence` *required*; `summary` → empty; `status` → `active`; `supersedes` → none; `tags`, `keywords`, `sources`, `news` → none; `topics` `null` / `[]` → `422 topics required` (an analysis keeps at least one) |
| overview page | `title`, `body` *required*; `summary` → empty; `position` → last (the topic's other pages' highest + 1); `tags` → none |
| review | `body` *required*; `summary` → empty; `tags` → none |
| skill | `name`, `description`, `body` *required* |
| digest (`PUT /api/digests/{run}`, phase 14: [`digests.md`](digests.md)) | `title`, `body` *required*; `summary` → empty; `pages`, `analyses`, `series` → none (the markets table is frozen anew at every write) |
| series (`PUT /api/series/{slug}`, phase 10: [`series.md`](series.md)) | `name` *required*; `unit`, `description` → empty; `topics` → none |
| attachment (`PUT /api/attachments/{id}`, update only) | `title` *required*; `description` → empty; `tags` → none |
| feed (keyed by `url`) | `title` → empty (filled from the feed at the next poll); `poll_interval_minutes` → 60; `enabled` → `true`; `articles` → `auto` |
| source | `relevance` → `normal`; `include`, `exclude` → none; `try_md_variant` → `false`; `user_agent`, `accept_language` → none; `fetch_articles` → `true` |
| space (`PUT /api/space`) | `name` *required*; `mcp_remove_tools`, `mcp_output_schemas` → `false` |

An omitted analysis `status` keeps `retracted` and otherwise asks for `active` (a stored `superseded` is
the system's: it stays while another analysis holds it). Omitted link sets of an analysis (topics,
sources, news) are not touched; sent ones replace the stored set.

## Tags

Space-global labels: `slug` (`[a-z0-9-]`, 1–40, no leading / trailing `-`, **immutable**), `name` (1–80),
`description` (markdown, ≤ 4 KiB: tells the agent when to use the tag), `color` (`#rrggbb`, stored
lowercase), `created_at`, `updated_at`.

| Route | Min | Notes |
|---|---|---|
| `GET /api/tags` | viewer | `{items: [Tag], total}`, every tag by slug, never paginated |
| `PUT /api/tags/{slug}` | editor | `{name?, description?, color?}` — a merge; `name` required for a new tag, `#64748b` its default color. `422` on `slug`, `name` (`required`, `too_long`), `description` (`too_long`), `color` (`invalid`); `422 too_many_tags`: a new tag beyond **500 per space** (which bounds the unpaginated list) |
| `DELETE /api/tags/{slug}` | editor | `204` / `404`; the records keep the slug (see below) |

Topics, news, analyses, overview pages, reviews and attachments carry `tags`: tag slugs, stored as an array on the row
(a page's tags belong to the page, not to a version: a retag stores no version) — **soft references**,
no foreign key:

- **Writes** normalize each entry (trim, lowercase), deduplicate (first occurrence wins, order kept) and
  keep only the slugs that exist in the space **at save time**. Every other entry (unknown, blank, of
  another space) is **dropped** and the write still succeeds, answering `warnings: [{"field": "tags",
  "code": "unknown_tag", "value": "<slug>"}]` (one per distinct dropped value). More than 100 entries as
  sent or more than 20 kept → `422 tags too_many`.
- `tags` omitted keeps the current tags (none for a new row) in every write (topic, news, triage,
  analysis, page, review); `[]` or `null` clears them. Kept tags are not re-checked (a deleted tag stays
  in the array, reads skip it).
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
| `GET /api/topics` | viewer | `{items: [Topic], total}`, the whole tree as a flat list by `position`, then `title`; each has `id`, `parent_id`, `parent` (slug), `tags` (objects) and `series` (slugs of its linked time series, phase 10: [`series.md`](series.md)) |
| `GET /api/topics/{slug}` | viewer | `{topic, children: [slug], pages: [{slug, title, summary, position, tags, updated_at, stale, newer_analyses}], review: {exists, summary, tags, updated_at, stale, newer_analyses}, series: [{slug, name, unit}], backlinks, backlinks_total, cross_links}` (the links to `/topics/{slug}` itself, [Links](#links); `cross_links`: the description's links to other spaces, [`spaces.md`](spaces.md#cross-space-links)) |
| `PUT /api/topics/{slug}` | editor | `{title?, description?, parent?, position?, tags?}` — a merge (`title` required for a new topic; `parent: null` moves it to the root; a new topic: root, position 0, no tags); answers `Topic` + `warnings`. Parent under the topic itself or its subtree → `409 topic_cycle`; deeper than 8 levels (the moved subtree counted) → `422 parent too_deep`; unknown parent → `422 parent unknown`; `422 too_many_topics`: a new topic beyond **1000 per space** (which bounds the unpaginated tree) |
| `DELETE /api/topics/{slug}` | editor | `204`; a topic with subtopics → `409 topic_has_children`. Deletes its news / analysis links, its overview pages and review; never the news or analyses (an analysis may be left without topics until its next write) |

Tree writes lock the space row, so concurrent moves cannot build a cycle.

## Sources

One space-global record per source **domain**: the host name lowercased, IDN as punycode, without a
trailing dot or a leading `www.`; IP addresses, ports and malformed names are `422 domain invalid`. A record
applies to **exactly** its domain — no suffix inheritance (`zpravy.hn.cz` does not use `hn.cz`'s record) —
and a domain without one has the defaults. Its `relevance` (`ignore < low < normal < high < primary`,
default `normal`) is the same in every topic (no per-topic overrides; an article that is off for a topic
gets its analysis' own `relevance`). `ignore` stores new news of the domain `ignored` (below) and disables
article fetching. The rest of the record (selectors, `.md` variant, headers, `fetch_articles`) and the
routes `GET /api/sources`, `GET | PUT | DELETE /api/sources/{domain}`, `POST /api/sources/{domain}/refetch`:
[`ingest.md`](ingest.md#sources).

## News

A news item: `url` (as given, trimmed), `canonical_url` (scheme / host lowercase, host without a leading
`www.` — `www.x.cz/a` and `x.cz/a` are one item —, no fragment, no `utm_*` / `fbclid` / `gclid`
parameters, the other parameters untouched), `domain` (normalized, of the canonical
host), `title`, `summary`, `published_at`, `status` (`new → triaged | ignored → analyzed`), `article_markdown`
+ `article_status` (`pending | ok | failed | none | skipped`; `skipped`: the article of an `ignored` item,
never fetched, [`ingest.md`](ingest.md#ignored-items)) + `article_error` + `article_source` (`html | markdown |
feed | pdf`; `null` without an article or for one written here, [`ingest.md`](ingest.md)) + `article_attachment`
(the attachment a fetched PDF became, [`ingest.md`](ingest.md#pdf-articles)), `feed_id` / `guid` (filled by the feed
poller, [`ingest.md`](ingest.md); `feed_id` `null` for manual items and after the feed was deleted). Unique per
space by canonical URL, a feed's items also by `(feed, guid)`.
While the owner's `share_news` is on, the `triaged` / `analyzed` items are readable by the following spaces
(and on a public space's pages) as metadata + the original link (phase 15, [`spaces.md`](spaces.md#shared-news)).

| Route | Min | Notes |
|---|---|---|
| `PUT /api/news` | editor | `{url, title?, summary?, published_at?, guid?, article_markdown?, tags?}` — upsert by canonical URL, a merge (`title` required for a new item); answers `NewsView` + `warnings`. A sent article's web images are proxied (and with `store` stored), or made links, by the domain's source `images` ([`ingest.md`](ingest.md#article-images)). A **new** item whose (exact) domain's source is `ignore` is stored as `ignored`. An update keeps the status; an article sets `article_status` `ok` and `article_source` `null`, `article_markdown: null` removes it (`none`; a new item without one: `none`) |
| `GET /api/news` | viewer | `status`, `topic` (incl. descendants; unknown — also a topic of another space — → `422 topic unknown`), `tag`, `feed` (a feed id: its items; unknown — also another space's feed — → `422 feed unknown`, not a UUID → `400`), `domain` (exactly this source domain, normalized like a source's — `www.`, case and a trailing dot do not matter, subdomains are other sources; not a domain → `422 domain invalid`), `since` / `until` (on `published_at`, else `created_at`, inclusive), `q`, `sort` (`published_desc` default: newest first; `published_asc`: oldest first, for triage); items without the article, with `topics` and `tags` (slugs) |
| `GET /api/news/{id}` | viewer | everything, + `tags` (objects), `topics` and `analyses` (slugs), `backlinks`, `backlinks_total`, `linked_news` ([Links](#links)) |
| `DELETE /api/news/{id}` | editor | `204`, with its links |
| `PUT /api/news/{id}/topics` | editor | the **triage**: `{topics?: [slug], tags?: [slug], status?}` in one transaction — `topics` (≤ 100) replaces the links, `tags` the tags (each only when sent), `status` (`ignored`, or `new` = restore) is applied by the rules of `…/status` below (`409 news_analyzed` / `news_not_ignored`, `422 status invalid`) against the links after this write (a restore with topics lands on `triaged`). Without `status`, sent non-empty `topics` make a `new` item `triaged` (other statuses stay, also one an analysis linked meanwhile). A refused status changes nothing. Answers `NewsView` + `warnings` |
| `POST /api/news/{id}/refetch` | editor | article `pending` again (fetched by the article worker); `ignored` item → `409 news_ignored` (an ignored item's article is never fetched: restore it, which fetches a `skipped` one); its source disables fetching (`fetch_articles: false` or `ignore`) → `409 fetch_disabled` ([`ingest.md`](ingest.md)) |
| `PUT /api/news/{id}/status` | editor | `{status: ignored}` from `new` / `triaged` (`analyzed` → `409 news_analyzed`); `{status: new}` restores an `ignored` item — to `triaged` when it has topics — (else `409 news_not_ignored`); other values `422 status invalid`. The triage with only `status`. The article follows: ignoring makes a `pending` one `skipped`, a restore (or an analysis linking the item) makes a `skipped` one `pending` ([`ingest.md`](ingest.md#ignored-items)) |

## Analyses

| Field | |
|---|---|
| `slug` | unique per space (the path) |
| `title`, `summary`, `body` | markdown; body ≤ 200 KiB; `title` and `body` required for a new analysis |
| `status` | `active` (default) or `retracted` in a write; `superseded` is set by the system only (`422` if sent) |
| `supersedes` | slug of another analysis of the space; itself → `422 self`, unknown → `422 unknown`, a loop → `409 supersede_cycle` |
| `relevance` | `low < normal < high < critical`; required for a new analysis (as `impact`, `confidence`) |
| `impact`, `confidence` | `positive \| negative \| neutral \| mixed`, `low \| medium \| high` |
| `tags` | tag slugs, see [Tags](#tags): unknown ones dropped with a warning; ≤ 20 kept (≤ 100 entries as sent) |
| `keywords` | free-form descriptors for search: trimmed, lowercased, deduplicated; ≤ 30, each 1–60 chars (blank → `422 invalid`; ≤ 100 entries as sent); full-text indexed with weight B |
| `topics` | 1–100 topic slugs; required for a new analysis, and the merged record keeps at least one (an analysis left without topics by a topic delete needs them in its next write) |
| `sources` | ordered `[{url, title?, published_at?}]`, ≤ 200, `url` ≤ 2048 bytes; `domain` derived from the URL |
| `news` | news ids, ≤ 200; linking makes each `analyzed` (unlinking later does not change it back) |

| Route | Min | Notes |
|---|---|---|
| `PUT /api/analyses/{slug}` | editor | a merge: the fields and link sets sent are replaced, the others kept ([Merge writes](#merge-writes)); `created_at` kept, `updated_at` = now; answers `AnalysisView` + `warnings` |
| `GET /api/analyses/{slug}` | viewer | + `tags` (objects), `keywords`, `supersedes`, `superseded_by` (slugs), `topics` (slugs, alphabetical), `news` (`{id, title, url}`), per source `relevance` — the space-level relevance of its exact domain (`normal` without a source record) —, `backlinks`, `backlinks_total`, `linked_news` ([Links](#links)) |
| `GET /api/analyses` | viewer | `topic` (incl. descendants; unknown or of another space → `422 topic unknown`), `status` (`active` default, `superseded`, `retracted`, `any`; else `400`), `tag`, `relevance` (minimum), `impact`, `since` / `until` (`updated_at`), `q`; by `updated_at` desc; items without body / sources / news, `tags` as slugs |
| `DELETE /api/analyses/{slug}` | editor | `204`; see supersede |

**Supersede** (in one transaction; setting `supersedes` locks the space row, every write locks the
analysis rows it reads or changes): writing a non-retracted A with `supersedes =
X` makes X `superseded` if it is `active` (a `retracted` X stays retracted). A **retracted** analysis
never holds its target: when A is deleted, rewritten with another (or no) `supersedes`, or retracted
(also when written as retracted from the start), X becomes `active` again if it is still `superseded` and
no other non-retracted analysis supersedes it. An analysis that a non-retracted one supersedes stays
`superseded` when it is rewritten as `active`; `retracted` always wins. Each such status change also moves the analysis' `updated_at` (it counts for
staleness while active).

## Overview pages and reviews

Per topic: free **pages** (unique slug per topic, `title`, `position`, `summary`, `body`, `tags`) and one
**review** (`summary`, `body`, `tags`). Each write whose merged `summary` or `body` differs from the current version stores
a new **version** with its author (`{user_id, token_id, label}`: the user's name / e-mail or `API token
{name}`, kept when the user / token is gone); an unchanged write (also one that omits both) stores no version and only updates the
title / position / tags. A page is `PageView`: `{topic, kind: page|review, slug, title, position, summary,
body, version_id, version_at, author, tags, stale, newer_analyses, backlinks, backlinks_total, linked_news,
created_at}` ([Links](#links)); a write answers it + `warnings`.

| Route | Min | Notes |
|---|---|---|
| `PUT /api/topics/{slug}/overview/{page}` | editor | `{title?, summary?, body?, position?, tags?}`, a merge (`title` and `body` required for a new page); a new page, and `position: null`, go last: the highest position of the topic's other pages + 1, 0 for the first; `422 too_many_overview_pages`: a new page beyond **100 per topic** (the review aside; the topic detail lists them all, without bodies) |
| `GET /api/topics/{slug}/overview/{page}` | viewer | current version + staleness |
| `DELETE /api/topics/{slug}/overview/{page}` | editor | `204`, with its versions |
| `GET /api/topics/{slug}/overview/{page}/versions` | viewer | newest first, without bodies: `{id, summary, created_at, author, current}` |
| `GET /api/topics/{slug}/overview/{page}/versions/{id}` | viewer | one version with its body |
| `POST /api/topics/{slug}/overview/{page}/versions/{id}/restore` | editor | [restore](#restoring-a-version) → `PageView` + `warnings` (`200`) |
| `PUT /api/topics/{slug}/review` | editor | `{summary?, body?, tags?}`, a merge (`body` required for the first write) |
| `GET /api/topics/{slug}/review` | viewer | `404` until the first write (the topic's `review.exists` says so too) |
| `GET /api/topics/{slug}/review/versions`, `…/versions/{id}` | viewer | as for pages |
| `POST /api/topics/{slug}/review/versions/{id}/restore` | editor | as for pages |

### Restoring a version

`POST …/versions/{id}/restore` (overview pages, reviews, [skills](#skills); editors, API tokens with their
role, not over MCP) writes the chosen version's text — a page's / review's `summary` and `body`, a skill's
`name`, `description` and `body` — as the current one **through the normal write**: under the record's row
lock, a new version authored by the caller (the restorer), the links replaced; title, position and tags are
kept. A restore is a new editorial write: its version's time is now, so a page or review that was
[stale](#staleness-and-the-work-queue) is not stale after it (the restorer vouches for the old text against
the analyses since), exactly as after a `PUT` of that text. When that text is the current one it stores no version (a no-op but
`updated_at`). It answers the record as its `PUT` does (`200`): `PageView` + `warnings` (a link of the old
text whose target is gone warns `link_unknown`), a `Skill`. An unknown record, or a version id of another
record, is `404`; the restore never creates a record.

## Links

Records link each other with ordinary markdown links whose destination is a **relative UI path** (the SPA
routes are exactly these):

| Path | Target | Key |
|---|---|---|
| `/analyses/{slug}` | analysis | `slug` |
| `/news/{id}` | news item | the id (lowercase, hyphenated) |
| `/attachments/{id}` | attachment | the id (lowercase, hyphenated) |
| `/topics/{slug}` | topic | `slug` |
| `/topics/{slug}/overview/{page}` | overview page | `{slug}/{page}` |
| `/topics/{slug}/review` | review | the topic `slug` |
| `/digests/{run}` | digest (phase 14) | the run as `YYYY-MM-DDTHH:MM:SSZ` (any RFC 3339 form of it links) |

- A `#fragment` is allowed and ignored, so are one trailing `/` and the case of the fixed segments
  (`/Analyses/a/`, `/topics/t/Review`), as the SPA router matches them; slugs and ids are as in the table.
  Only markdown links count (inline, reference, autolinks `<…>`):
  not images, code spans / blocks, raw HTML or bare URLs. A `?query` makes the path a view, not a record
  link; any other path (`/api/media/…`, `/analyses`) and relative paths without the leading `/` are not
  checked. Absolute URLs to the app's own host are external URLs.
- **Sources**: the `summary` and `body` of analyses, overview pages, reviews and digests (with a digest's
  structured links, every write), the `summary` and
  `article_markdown` of news (manual and fetched articles; feed content and fetched articles never link a
  record — the converter makes every link absolute —, but a fetched article replaces the links of the text
  it replaces), the `description` of attachments (not their extracted `markdown`: the converter drops its
  relative links, so it can never hold one; its external URLs still count for `linked_news`). Each write of such a record that changes those texts replaces its stored links with those
  of its current texts (in the write's transaction); only the current version counts. Deleting the record
  deletes its links. At most the first **1000** distinct record links (and 1000 external URLs, 1000
  malformed paths) of each text count; later ones are ignored.
- **Warnings**: analysis, overview page, review, news and digest upserts (`PUT`) — and attachment writes (upload,
  `from-url`, `PUT`) for their `description` — answer `{"field": "body" |
  "summary" | "article_markdown", "code": "link_unknown", "value": "<path>"}` for each distinct link of a
  text whose target does not exist in the space at write time (the canonical path), and for each record path
  of the wrong shape (`/analyses/Bad`, `/news/42`, `/topics/a/overview`: as written, without the fragment;
  never stored). The write still succeeds and the link stays in the text. The article fetcher stores links
  without warnings.
- **Targets are keys, not foreign keys**: a link to a record that does not exist yet (or was deleted) is
  kept and resolves once a record of that key exists; keys never change (slugs are immutable).
- **`backlinks`** (`GET` of an analysis, news item, topic, overview page, review, attachment, digest, series —
  and the upsert answers of those that have them): `[{kind: analysis | overview_page | review | news |
  attachment | digest, key, title}]`, the records
  of the space whose current text links here (the record itself excluded) — and the digests whose structured
  links name it ([`digests.md`](digests.md#links-and-backlinks); a series has only those) —, by kind, then title,
  then key, at most 100; `backlinks_total` counts them all. `key` as in the table above (an overview page
  `{topic}/{page}`, a review its topic slug, a digest its run); a review's `title` is its topic's. A topic's backlinks are
  links to `/topics/{slug}` only, not to its pages or review.
- **Cross-space links** (phase 11): `/@{space}/analyses/{slug}`, `/@{space}/topics/{slug}`,
  `/@{space}/topics/{slug}/overview/{page}` link another space's shared records. They are stored with
  their target space (never a backlink here), warn `link_unknown` when the space cannot read the target
  at write time, and every view above carries **`cross_links`**: `[{path, space, kind, key, available}]`
  — `available` while the record is this space's own or a shared record of a space it follows
  ([`spaces.md`](spaces.md#cross-space-links)).
- **`linked_news`** (analysis, overview page, review, news, attachment — its description and markdown): `[{url, id, title}]` — the external http(s)
  URLs of the record's texts whose [canonical form](#news) is the canonical URL of a stored news item of
  the space (a news item never lists itself); `url` as written (each distinct one once, in text order, so
  `www.x.cz/a` and `x.cz/a` may both map to one item). Computed on read, not stored: the first 200 distinct
  canonical URLs are looked up, in one query.

## Skills

Procedures the agent loads (how to triage, how to write an analysis, …), per space: `slug` (the topic slug
rules), `name` (1–200), `description` (one line — line breaks become spaces —, 1–300 chars: when to load
it), `body` (markdown, ≤ 200 KiB, not blank), `version_id` and `author` (of the current version),
`created_at`, `updated_at`. At most **200 per space**. The MCP server lists, reads and writes them
(`list_skills`, `get_skill`, `upsert_skill`); deleting and restoring are the UI's / REST's.

**Versions** as for [overview pages](#overview-pages-and-reviews): each write whose merged `name`,
`description` or `body` differs from the current version stores a new version with its author (`{user_id,
token_id, label}`, kept when the user / token is gone); an unchanged write stores none and only moves
`updated_at`. Every version is kept; deleting the skill deletes them. Skills older than phase 13 start with
one version of their text at their `updated_at`, by an unknown author (`user_id` and `token_id` `null`, label
`unknown`). Writes of one skill take turns on its row (a create on the space row first, for the cap), so its
versions stay sequential.

| Route | Min | Notes |
|---|---|---|
| `GET /api/skills` | viewer | `{items: [{slug, name, description, updated_at}], total}` by slug, paginated, without bodies |
| `GET /api/skills/{slug}` | viewer | the skill with its body |
| `PUT /api/skills/{slug}` | editor | `{name?, description?, body?}`, a merge (all three required for a new skill) → `Skill`; `201` / `200`; a changed text stores a version. `422` on `slug`, `name` / `description` / `body` (`required`, `too_long`); `422 too_many_skills`: a new skill beyond 200 |
| `DELETE /api/skills/{slug}` | editor | `204` / `404`, with its versions |
| `GET /api/skills/{slug}/versions` | viewer | newest first (`limit` / `offset`), without descriptions and bodies: `{id, name, created_at, author, current}` |
| `GET /api/skills/{slug}/versions/{id}` | viewer | one version: `{id, name, description, body, created_at, author, current}` |
| `POST /api/skills/{slug}/versions/{id}/restore` | editor | [restore](#restoring-a-version) → `Skill` (`200`) |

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

`GET /api/search?q=&kind=&topic=&status=&tag=&relevance=&since=&until=&spaces=&limit=&offset=` (viewer) → ranked
`{items: [{space, kind, key, topic, title, snippet, rank, updated_at}], total}` over analyses (title, summary,
keywords, body), news (title, summary, article), overview pages (title, summary, body of the current version;
reviews are not searched), attachments (title, description, extracted markdown), topics (phase 11:
title A, description B, matched on the fly) and digests (phase 14: title A, summary B, body C;
[`digests.md`](digests.md#search)). `key`: the analysis or topic slug,
the news or attachment id, `{topic}/{page}`, or a digest's run; `topic` only for pages; `space`: the hit's space slug.
`spaces` (phase 11): followed spaces too — their topics, overview pages, analyses that are not
retracted and digests (phase 14) — as a comma-separated list of slugs (the own one included or not) or `*`; default the own
space only; another slug → `422 spaces unknown` ([`spaces.md`](spaces.md#search)). `topic` and `tag` are
the own space's: with either, followed spaces drop out.
Weights: titles A, summaries, attachment descriptions and analysis keywords B, bodies / articles / extracted
markdown C (tags are not indexed); ordered by `ts_rank`, then newest. `snippet`
is a `ts_headline` of the summary + body (an attachment: description + markdown), for an analysis its keywords first (so a keyword-only hit is highlighted too) (matches in `<b>…</b>`, original diacritics kept; the text is
markdown, not HTML-escaped: escape it before rendering).

- `q` required (`422 q required`); `kind`: `analysis | news | overview | attachment | topic | digest`; `limit` 1–50 (default 20; else
  `422 limit out_of_range`).
- `topic`: incl. descendants (analyses and news by link, pages by their topic; attachments and digests have
  no topic and drop out); unknown — also a topic of another space — → `422 topic unknown`.
- `status`: an analysis status matches analyses only, a news status news only (other kinds drop out);
  `any` or no `status` searches every status (attachments drop out of any other); any other value is
  `400 bad_request`.
- `tag`: every kind (analyses, news, overview pages, attachments by their own `tags`; digests have none and
  drop out); unknown → `422 tag unknown`.
- `relevance` (minimum): analyses only — other kinds drop out.
- `since` / `until`: analyses and attachments `updated_at`, news `published_at` (else `created_at`), pages
  `version_at`, digests `run`.
- `total` counts every hit; with an `offset` past the end it is `0`.
