# Public and shared spaces (phase 11)

Part of the API reference ([`../api.md`](../api.md)). Decisions: [`../plan.md`](../plan.md) → Public and
shared spaces (phase 11). Module: `src/sharing/` ([`../architecture/sharing.md`](../architecture/sharing.md)).

A space can read another space's **results** — its topics (the tree), the topics' overview pages, its
analyses that are not retracted and its run digests (phase 14: [`digests.md`](digests.md#sharing)) — never its
source material (articles, attachments, feeds, sources, untriaged news), reviews, skills, series or tags as
records (a digest's frozen markets table is part of the digest). One exception behind the owner's switch
(phase 15, [shared news](#shared-news)): its **triaged news** as metadata + the original link. Nothing is
copied: a reader always sees the publisher's current version.

## Trust

- **Visibility** (owner): `private` (default) or `public`. Public = readable by anyone on the web
  (`/p/{space}/`, below) and by any space that follows it without a grant. Turning private again ends, in
  the same transaction, the follows that have no grant.
- **Indexing** (owner): `indexable` (default `false`): a public space's pages are `noindex` until it is
  set; then `index`, canonical URLs and a sitemap. A private space is never indexable in effect.
- **Description** (owner): one line (≤ 500 chars, line breaks become spaces) for the directories.
- **Shared news** (owner): `share_news` (default `false`): followers (and, for a public space, the web)
  read its `triaged` / `analyzed` news ([below](#shared-news)).
- **Grant** (the publisher's decision): the publisher's owner grants read to another space by slug
  (`space_grants`, ≤ **100** per publisher). Revoking it ends the reader's follow in the same transaction
  (also of a public publisher: the reader may follow again).
- **Follow** (the reader's decision; nobody is ever a member automatically): the reader's owner accepts a
  grant offered to it or follows a public space (`space_follows`, ≤ **100** per reader). A follow is
  valid while a grant backs it or the publisher is public; only a valid follow brings the publisher's
  results into the reader's views, search and MCP. Unfollow anytime.
- The **publisher always sees its followers** (granted or public).
- Trust is **owner only, people only**: a session of an owner; API tokens (and so MCP) get `403`, other
  roles `403`. Exception: the list of followed spaces is any member's, API tokens too (the agent's
  `list_followed_spaces`).
- Deleting a space cascades both ways (its grants and follows, given and received).
- Identity stays per space: reading through a follow needs no account in the publisher's space.

| Route (space host) | Minimum | Answer |
|---|---|---|
| `PUT /api/sharing` | owner, no token | `{visibility?, indexable?, description?, share_news?}`, a merge ([`domain.md`](domain.md#merge-writes): `null` = `private` / `false` / empty / `false`) → `SpaceInfo` (`GET /api/context` carries the same fields); `422 description too_long` |
| `GET /api/sharing/grants` | owner, no token | `{items: [GrantView], total}`, by reader slug; `GrantView` = `{reader, name, followed, created_at}`: `reader` the slug, `name` only once it follows (else `null`: a grant must not disclose a private space's name) |
| `POST /api/sharing/grants` | owner, no token | `{reader}` (a space slug) → `201` the `GrantView`, `200` when it existed; `422 reader unknown` (no such space) / `self`; `422 too_many_grants` |
| `DELETE /api/sharing/grants/{reader}` | owner, no token | `204`, the reader's follow ends too; no grant → `404` |
| `GET /api/sharing/offers` | owner, no token | grants to this space it does not follow yet: `{items: [{publisher: {slug, name}, description, created_at}], total}` |
| `GET /api/sharing/directory` | owner, no token | the public spaces but this one, by name: `{items: [{space: {slug, name}, description, followed}], total}` |
| `PUT /api/sharing/follows/{publisher}` | owner, no token | `201` the follow `{publisher, description, via: grant\|public, created_at}`, `200` when followed already; a space that neither granted read nor is public, an unknown one or the own one → `404` alike; `422 too_many_follows` |
| `DELETE /api/sharing/follows/{publisher}` | owner, no token | `204`; not followed → `404` |
| `GET /api/sharing/followers` | owner, no token | every space that follows this one: `{items: [{reader, via, created_at}], total}` |
| `GET /api/sharing/follows` | viewer, token ok | the spaces this one follows (valid follows only): `{items: [FollowView], total}` |

**Concurrency**: grant / revoke and visibility writes lock the publisher's spaces row (`FOR NO KEY
UPDATE`), so the caps are exact and a revoke or a turn to private deletes the follows it ends before
anyone can read through them; a follow locks **both** spaces rows in id order (one statement), then reads
the grant and the visibility again — a revoke or a turn to private waits for it or comes first. Lock
order: [`../architecture/data.md`](../architecture/data.md#concurrency).

## Reading a followed space

`ReadScope` (`sharing::scope`) = the own space + the publishers of its valid follows, read per request.
Every read of another space starts from it; a space not in it — not followed, unknown, a follow whose
grant was revoked meanwhile — answers `404`, exactly like a space that does not exist. The own space is
read through its normal routes, never these. Writes never cross spaces: there is no write route here,
and every content write keeps its own `space_id`.

| Route (space host, viewer+, API tokens too) | Answer |
|---|---|
| `GET /api/shared/{space}/topics` | `{space: {slug, name}, items: [{slug, parent, title, position}]}`: the whole tree, flat |
| `GET /api/shared/{space}/topics/{slug}` | `{space, topic, description, children, pages: [{slug, title, summary, position, updated_at, cross_links}], cross_links, updated_at}` (no review, staleness, series or backlinks; each page summary rewritten with its own `cross_links`) |
| `GET /api/shared/{space}/topics/{slug}/overview/{page}` | `{space, topic, topic_title, slug, title, position, summary, body, updated_at, cross_links}` |
| `GET /api/shared/{space}/analyses?topic=&q=&limit=&offset=` | `Paged` of `{slug, title, summary, status, relevance, impact, confidence, keywords, topics, cross_links, updated_at}`: active and superseded, newest update first (`topic`: the publisher's slug incl. descendants, `422 topic unknown`); each summary rewritten with its own `cross_links`; any other parameter (the own list's `status`, `tag`, …) → `400 bad_request` (MCP: `422 {field} unknown`) |
| `GET /api/shared/{space}/analyses/{slug}` | `{space, slug, title, summary, body, status, supersedes, superseded_by, relevance, impact, confidence, keywords, topics, sources: [{url, domain, title, published_at}], news: [{title, url}], cross_links, created_at, updated_at}`; retracted → `404`; supersede links name only shared analyses |
| `GET /api/shared/{space}/digests?from=&to=&limit=` | phase 14: `Paged` of `{run, title, summary, cross_links, updated_at}`, newest run first, each summary rewritten |
| `GET /api/shared/{space}/digests/{run}` | `{space, run, title, summary, body, pages, analyses, markets, cross_links, created_at, updated_at}`: the texts rewritten, `pages` only overview pages that exist, `analyses` only those not retracted, no series links, the frozen markets table as stored |
| `GET /api/shared/{space}/news?topic=&q=&since=&until=&limit=&offset=` | phase 15, while the publisher shares its news (else `404` like an unknown space): `Paged` of `SharedNewsItem` = `{id, title, url, domain, published_at, created_at, summary, status, topics: [{slug, title}], analyses: [{slug, title}], cross_links}` — `triaged` / `analyzed` items only, newest published (else created) first; `topic` incl. descendants (`422 topic unknown`), `since` / `until` on `published_at` (else `created_at`); `url` the original, `summary` the feed's rewritten, `analyses` only those not retracted; any other parameter → `400 bad_request` (MCP: `422 {field} unknown`) |
| `GET /api/shared/{space}/news/{id}` | `SharedNewsDetail` = `{space, …SharedNewsItem}`; an item `new` / `ignored`, unknown or not shared → `404` |
| `GET /api/shared/{space}/figures/{id}/{sha256}` | a figure of the publisher's attachment, only while one of its shared texts shows it (`/api/attachments/{id}/figures/{sha256}` in a summary, body or topic description); else `404` |
| `GET /api/shared/{space}/media/{key}` | the publisher's article image `key` on the same condition (its stored blob, else fetched through the image proxy's rules: `502 media_unavailable`) |
| `POST /api/render?space={space}` | a chart block of the publisher's shared text drawn with **its** series ([`series.md`](series.md)); a chart that no shared text holds → an error box (the series stay unlisted); a mermaid block as without `space`. The shared texts holding every non-empty line of the block are read (20 at most, in a fixed order), then the block is matched exactly |

Images are served `nosniff`, with the sandbox CSP, `Cache-Control: private, max-age=3600`. Nothing lists
a publisher's attachments, media or series.

### A shared text, as the reader gets it

The texts (topic descriptions, page summaries and bodies, analysis summaries and bodies — also the summaries
of the lists: a topic's pages, the analyses, MCP `get_topic` / `list_analyses` with `space`) are rewritten on
read (`sharing::rewrite`, pure; markdown links and images only, code untouched):

| In the publisher's text | Reader (`/api/shared/…`) | Public web (`/p/…`) |
|---|---|---|
| `/news/{id}` | the item's original URL | the same |
| `/attachments/{id}`, `/topics/{t}/review`, a malformed record path, any other app path | its label as text | the same |
| `/analyses/{slug}`, `/topics/{slug}`, `/topics/{t}/overview/{p}`, `/digests/{run}` | `/@{publisher}/…` | `/p/{publisher}/…` |
| `/@{x}/…` (a cross-space link) | the reader's own record → `/…`; a space it follows → `/@{x}/…`; else kept as written and `available: false` in `cross_links` (the UI shows "unavailable") | a public space's shared record → `/p/{x}/…`; else its label as text |
| `![…](/api/attachments/{id}/figures/{sha})`, `![…](/api/media/{key})` | `/api/shared/{publisher}/figures/…` / `…/media/…` | `/p/{publisher}/figures/…` / `…/media/…` |
| any other image | its alt text | the same |
| `http(s)` / `mailto:` links | kept | kept |

A rewritten destination is written in `<…>` with `<`, `>`, spaces and `\` percent-encoded, so a stored
URL cannot inject markdown; a `!` right before a rewritten link (the text of a link before it) is escaped,
so a link never turns into an image. The written text is then read again until it settles: removing a
link's syntax can join its neighbours into a new link or image (`[a][](/attachments/1)(/news/…)`), and every
link or image whose destination the rewrite did not write (or keep) becomes its label / alt text.

**In the UI** (phase 11 part B): the owner's Sharing tab of the settings manages all of the above (phase 15:
also the `share_news` switch, with a hint that only metadata + link of triaged news is shared, never the
articles); the reader views live at the SPA routes `/@{space}/`, `/@{space}/topics/{slug}`,
`/@{space}/topics/{slug}/overview/{page}`, `/@{space}/analyses`, `/@{space}/analyses/{slug}`,
`/@{space}/digests` and `/@{space}/digests/{run}` (phase 14) (the analyses' and pages' are exactly the paths of
the cross-space links below, so a link opens its reader view), framed as "{name} · shared"; a
`404` there reads "not available: not followed or no longer shared". Phase 15 adds `/@{space}/news` (topic
filter, search, load more; each title opens its original in a new tab, its topics and analyses are reader
links; a `404` reads "not available: not followed or news not shared"); the frame links it only while
`GET …/news?limit=1` answers, as no endpoint carries the publisher's switch. A `/@{own slug}/…` path is
redirected to the own route. Followed spaces are listed in the sidebar. A grant lists the reader by its slug
until it follows.

## Shared news

Phase 15 ([`../plan.md`](../plan.md) → Shared news): a group of spaces does not triage the same feeds
twice. While the owner's `share_news` is on, the reader routes above and the public `/p/{space}/news` show
the publisher's items in status `triaged` or `analyzed` (never `new` / `ignored`) as metadata + link:
title, original URL, domain, published / created time, the feed's summary (a shared text, rewritten as
below), status, its topics (slugs + titles) and the shared analyses linking it. Never the article, its
attachment, the feed, the source settings or the tags. The switch is read per request: turning it off
hides the news at once (`404`), nothing is copied. Unchanged: `/news/{id}` in a shared text still becomes
the original URL, `/@{space}/news/…` stays a malformed cross-space path, and the merged search does not
include shared news.

## Cross-space links

`/@{space}/analyses/{slug}`, `/@{space}/topics/{slug}` and `/@{space}/topics/{slug}/overview/{page}` in
any markdown text are links to another space's shared records (the space slug and the fixed segments
case-insensitive, one trailing `/` and a `#fragment` allowed, as the record paths of
[`domain.md`](domain.md#links)). Other `/@{space}/…` record paths (a review, a news item, an attachment)
are malformed: a `link_unknown` warning, never stored.

- **Stored** with their target space: `links.to_space` (the own space's links have `''`). They never
  count as backlinks of the own space's records. A `/@{own slug}/…` link is stored as the own link
  (`to_space = ''`), so it counts as a backlink like `/…`.
- **Resolved at read time with the reader's permission**: every record view of the own space (analysis,
  news item, overview page, review, attachment, topic — its description) carries `cross_links: [{path, space, kind, key,
  available}]` — `available` when the target is the own space's record or a shared record (an analysis
  not retracted, a topic, an overview page) of a space it follows now. When the follow or the grant ends,
  the link stays in the text and turns unavailable; nothing is copied.
- **Writes** warn `link_unknown` for each cross-space link not available at write time (still stored).
- **Shares** (phase 9 snapshots, PDFs) write cross-space links as their label, like every non-`http(s)`
  link ([`shares.md`](shares.md)).

## Search

`GET /api/search?…&spaces=` ([`domain.md`](domain.md#search)): `spaces` is a comma-separated list of the
own slug and followed slugs, or `*` (the own space and every followed one); default: the own space only.
Followed spaces contribute their topics, overview pages, analyses that are not retracted and digests (no
news, attachments); every hit carries `space` (its slug). The `topic` and `tag` filters are the own space's:
with either, followed spaces drop out. A slug that is neither the own nor a followed space → `422 spaces
unknown`. A hit's `snippet` is `ts_headline` over the stored text, not rewritten: plain text with only the
match marks (`<b>`), which the UI escapes (`snippetHtml`), so a followed space's snippet never links
anywhere; a path in it is the publisher's own, never one to follow.

## MCP

The read tools `list_topics`, `get_topic`, `get_overview_page`, `list_analyses`, `get_analysis`,
`list_digests`, `get_digest`, `list_news` and `get_news` (phase 15: the shared news) take an optional `space` (a followed space's slug): the result is then the reader route's (above), errors alike
(`not_found` for a space not followed). `list_analyses` with `space` takes only `topic` (the publisher's),
`q`, `limit`, `offset`; the own list's filters (`status`, `tag`, `relevance`, …) are refused (`validation`,
`{field}: unknown`); `list_news` with `space` likewise takes only `topic`, `q`, `since`, `until`, `limit`,
`offset` (`status`, `tag`, `feed`, `domain`, `sort` refused). `search` takes `spaces` (default: the own space only, so the agent
stays focused). `list_followed_spaces` lists the follows. No tool manages trust, and no write tool takes a
space. [`mcp.md`](mcp.md).

## Public pages (base host)

Server-rendered like the shares' `/s/{token}` ([`shares.md`](shares.md)): pulldown-cmark with raw HTML
as text, links only to `http(s)` / `mailto:` and `/p/…`, images only the space's own `/p/{space}/…`
routes; minimal inline CSS by its SHA-256 in `Content-Security-Policy: default-src 'none'; img-src 'self';
style-src 'sha256-…'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`; labels in Czech or
English by `Accept-Language`; OG `title`, `description`, `site_name`.

| Route | Answer |
|---|---|
| `GET /p/{space}/` | the space's name and description, its topic tree, the 20 latest analyses (`/p/{space}` redirects here, `308`) |
| `GET /p/{space}/topics/{slug}` | the description, subtopics, overview pages, the topic's 50 latest analyses (incl. descendants) |
| `GET /p/{space}/topics/{slug}/overview/{page}` | the page |
| `GET /p/{space}/analyses/{slug}` | an active analysis, or a superseded one with a banner naming its successors; `## Sources` with their external URLs; retracted → `404` |
| `GET /p/{space}/digests` | phase 14: the 50 latest digests (run, title, summary); linked from the index |
| `GET /p/{space}/digests/{run}` | a digest: its text (charts as `…/blocks/{n}`), its links to shared overview pages and analyses, the frozen markets table (series, last value, 1d / 1m / 1y) |
| `GET /p/{space}/news` | phase 15, while the space shares its news (else `404`): the 50 latest shared items, each linking to its original (`rel="nofollow noopener noreferrer"`) with domain, date, topics and the summary as plain text; linked from the index only while shared; not in the sitemap (the items are external URLs) |
| `GET /p/{space}/sitemap.xml` | indexable spaces only (else `404`): the index, every topic, overview page, shared analysis and digest with `lastmod` |
| `GET /p/{space}/…/blocks/{n}?layout=` | block `n` (0-based, text order) of that page's text: a ```` ```chart ```` drawn with the space's series (`layout=narrow`: the phone drawing; the page holds a chart as both images and its CSS shows the narrow one below 640 px) or a ```` ```mermaid ```` diagram, sanitized SVG (an error box when it cannot be drawn), the sandbox CSP |
| `GET /p/{space}/figures/{id}/{sha256}`, `/p/{space}/media/{key}` | as the reader's routes: only an image a shared text shows |
| `GET /api/directory` | the landing page's directory: `{items: [{slug, name, description, url}], total}` of the public spaces by name; base host only (`404` elsewhere), no login |

- Only for `public` spaces: a private or unknown space, an unknown record, a retracted analysis → a small
  `404` HTML page (`no-store`). On a space host (or an unknown one) every `/p/…` is a JSON `404`, never the
  SPA.
- **Robots**: `noindex, nofollow` (meta + `X-Robots-Tag`) unless the space is indexable; then `index,
  follow`, `<link rel="canonical">` / `og:url` on the base origin and the sitemap.
- **Images and charts** are drawn on request through the renderer's cache (charts 60 s, diagrams a day),
  not frozen: a public page always shows the current version, and nothing is stored per page.
- **Caching**: pages, sitemap and drawings `public, max-age=60` (a turn to private takes effect within a
  minute in shared caches), images `public, max-age=300`. The pages carry `Vary: Accept-Language` (their
  labels follow it).
- **Rate limit**: the ingress limits `/p/` per client IP like `/s/` (60/min, burst 30;
  [`../deploy.md`](../deploy.md)).
- **Known limit**: an anonymous `/p/{space}/figures/…` or `/media/…` request scans the publisher's shared
  texts (`strpos`) to check the image is shown (digests excepted: their stored, GIN-indexed `refs`,
  [`digests.md`](digests.md#sharing)), and an image not stored is fetched through the publisher's
  image proxy slots; left to the ingress rate limit for now.
