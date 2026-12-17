# Analysis — ingest API (phase 4)

Feeds, polling, the full-article fetcher and the agent's triage workflow. Conventions (access, errors,
isolation, lists) as in [`domain.md`](domain.md); hosts, authentication and the error format in
[`../api.md`](../api.md). How the workers run: [`../architecture.md`](../architecture.md) (Ingest).

## Feeds

A space's RSS / Atom feeds (RSS 0.9x / 2.0, RSS 1.0, Atom), shared by all topics.

| Field | |
|---|---|
| `url` | http(s), ≤ 2048 bytes, unique per space (the upsert key), stored in the URL parser's normal form (scheme / host lowercase) |
| `title` | ≤ 500 chars; empty → filled from the feed's own title at the next successful poll (a title set by hand is never replaced) |
| `poll_interval_minutes` | 5–1440, default 60 |
| `enabled` | default `true`; a disabled feed is never polled by the worker (poll now still works) |
| `last_polled_at`, `next_poll_at` | the last attempt and the next due time |
| `last_error`, `last_error_at`, `consecutive_failures` | the last failure (a short fixed text, e.g. `HTTP 500`, `timed out`, `response larger than 10 MiB`, `not a valid RSS / Atom feed`, `address not allowed`); cleared by a success |

| Route | Min | Notes |
|---|---|---|
| `GET /api/feeds` | viewer | `{items: [Feed], total}`, every feed by URL, never paginated |
| `PUT /api/feeds` | editor | `{url, title?, poll_interval_minutes?, enabled?}` — upsert by `url`: `201` creates (due at once), `200` changes **only the fields sent** (PATCH-like). A changed interval or re-enabling makes the feed due at once. `422` on `url` (`invalid`: not http(s) / no host; `too_long`; `not_allowed`: credentials in the URL, or an IP literal that is private / loopback / link-local … while `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` is off), `title` (`too_long`), `poll_interval_minutes` (`out_of_range`) |
| `DELETE /api/feeds/{id}` | editor | `204`; its news stay, with `feed_id: null` |
| `POST /api/feeds/{id}/poll` | editor | polls now, synchronously (also a disabled feed): `{new, duplicates, ignored, skipped, error}` — `new` inserted as `new`, `ignored` inserted as `ignored`, `duplicates` already known, `skipped` entries without a usable http(s) link, `error` the failure (`null` on success; also stored on the feed, with backoff). Always `200` once the feed exists |

The egress rule at save checks only the URL's shape and an IP-literal host; a **name** is checked when it
resolves, at every fetch (a name resolving to a private address fails the poll with `address not allowed`).

### What a poll does

1. `GET url` with `If-None-Match` / `If-Modified-Since` from the last success; `304` → nothing new (a success).
2. Limits: 20 s for the whole exchange, 10 MiB of body **after** decompression (gzip), at most 5 redirects —
   each target re-checked by the egress rule —, `User-Agent: analysis-feed/<version>`, no proxy.
3. At most 500 entries are read. Each entry: its `alternate` (or untyped, else first) link resolved against
   the feed URL — no usable http(s) link → skipped; `guid` = the entry id (Atom `id`, RSS `guid`; none in
   RSS 1.0), trimmed, longer than 1024 bytes → `sha256:<hex>`; `title` (HTML reduced to text, one line,
   ≤ 500 chars, else the URL); `summary` = the summary or else the content, sanitized HTML → markdown,
   ≤ 2000 chars (cut with `…`); `published_at` = published, else updated, else now.
4. Dedup, in one transaction under the `news` lock: an entry whose `(feed, guid)` or canonical URL is
   already stored (by any feed or manually) is a duplicate and skipped (the stored item is not changed).
5. Ignore rule: a domain whose **space default** relevance is `ignore` → stored `ignored`, article `none`
   (never fetched); else `new`, article `pending`. Tags: none.
6. Success: validators stored (`ETag`, `Last-Modified`), `last_polled_at`, `next_poll_at = now + interval`,
   the error cleared, `consecutive_failures = 0`. Failure: `last_error`, `last_error_at`,
   `consecutive_failures + 1`, `next_poll_at = now + min(interval × 2^failures, 24 h)`.

Feed content is attacker-controlled: XML is parsed without DTDs or external entities, HTML is sanitized
before the markdown conversion (no scripts, styles, frames, objects, form controls or event handlers; link
and image URLs only `http` / `https` / `mailto`, relative ones resolved against the entry's link), and
nothing from a feed is logged above DEBUG except the feed id.

## Full articles

Every `new` feed item gets `article_status: pending`; the article worker fetches it (15 s, 5 MiB after
decompression, redirects and egress as above), requires `text/html` or `application/xhtml+xml` (else
`failed`, `unsupported content type`), decodes the `Content-Type` charset (default UTF-8), extracts the main
content (readability), sanitizes it, converts it to markdown and caps it at 1 MiB (cut with
`*[Article truncated]*`). Result: `ok` + `article_markdown`, or `failed` + `article_error` (e.g. `HTTP 404`,
`timed out`, `no readable content`); a failure keeps a previously fetched article. Full-text search covers
the article.

| Route | Min | Notes |
|---|---|---|
| `POST /api/news/{id}/refetch` | editor | the article becomes `pending` again (error cleared; the old text stays until the new fetch) and is fetched within seconds: any non-ignored item, manual ones too → `NewsView`. An `ignored` item → `409 news_ignored` (restore it first) |

## Triage workflow (the agent)

1. `GET /api/work-queue` → `new_news`: how many items wait for triage (plus the stale pages / reviews).
2. `GET /api/news?status=new&sort=published_asc&limit=50` → the untriaged items, oldest first (`sort`:
   `published_desc` (default) or `published_asc`, by `published_at`, else `created_at`); page with `offset`.
3. Per item, `GET /api/news/{id}` for the article (`article_status` `pending` → retry later; `failed` → read
   the source yourself or `POST …/refetch`).
4. Decide:
   - relevant → `PUT /api/news/{id}/topics` `{topics: [...], tags?: [...]}` → `triaged`;
   - noise → `PUT /api/news/{id}/status` `{status: "ignored"}`; a whole source that is noise →
     `PUT /api/source-relevance/{domain}` `{relevance: "ignore"}` (future items arrive `ignored`).
5. Write analyses citing the item (`news: [id]` in `PUT /api/analyses/{slug}`) → `analyzed`; then the stale
   pages / reviews from the work queue.
