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
| `articles` | where the full articles come from (see [Full articles](#full-articles)): `auto` (default), `feed`, `fetch` |
| `last_polled_at`, `next_poll_at` | the last attempt and the next due time |
| `last_error`, `last_error_at`, `consecutive_failures` | the last failure (a short fixed text, e.g. `HTTP 500`, `timed out`, `response larger than 5 MiB`, `not a valid RSS / Atom feed`, `address not allowed`, `processing timed out`); cleared by a success |

| Route | Min | Notes |
|---|---|---|
| `GET /api/feeds` | viewer | `{items: [Feed], total}`, every feed by URL, never paginated |
| `PUT /api/feeds` | editor | `{url, title?, poll_interval_minutes?, enabled?, articles?}` — upsert by `url`: `201` creates (due at once), `200` changes **only the fields sent** (PATCH-like). A changed interval or re-enabling makes the feed due at once (a poll in progress keeps its lease). `422` on `url` (`invalid`: not http(s) / no host; `too_long`; `not_allowed`: credentials in the URL, a port other than 80 / 443 / 8080 / 8443, or an IP literal that is private / loopback / link-local … — both while `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` is off), `title` (`too_long`), `poll_interval_minutes` (`out_of_range`); `422 too_many_feeds`: a new feed beyond **200 per space** |
| `DELETE /api/feeds/{id}` | editor | `204`; its news stay, with `feed_id: null` |
| `POST /api/feeds/{id}/poll` | editor | polls now, synchronously (also a disabled feed): `{new, duplicates, ignored, skipped, error}` — `new` inserted as `new`, `ignored` inserted as `ignored`, `duplicates` already known, `skipped` entries without a usable http(s) link or that do not fit the `news` columns, `error` the failure (`null` on success; also stored on the feed, with backoff). `200` once the feed exists and is not being polled; `409 poll_in_progress` while the worker or another poll-now polls it (the same lease) |

The egress rule at save checks only the URL's shape, its port and an IP-literal host; a **name** is checked
when it resolves, at every fetch (a name resolving to a private address fails the poll with `address not
allowed`). The port rule (80, 443, 8080, 8443) also applies to every redirect hop and to articles (a fetch
error then: `URL not allowed` / `redirect refused …`).

### What a poll does

1. `GET url` with `If-None-Match` / `If-Modified-Since` from the last success; `304` → nothing new (a success).
2. Limits: 20 s for the whole exchange, 5 MiB of body **after** decompression (gzip), at most 5 redirects —
   each target re-checked by the egress rule —, `User-Agent: analysis-feed/<version>`, no proxy; parsing
   and converting the entries at most 10 s (`processing timed out`). At most 2 feeds are fetched + parsed at
   once per process (the worker and poll-now share the slots); a timed-out parse still running keeps its slot
   until it ends (the poll is recorded failed at the timeout).
3. At most 500 entries are read. Each entry: its `alternate` (or untyped, else first) link resolved against
   the feed URL — no usable http(s) link → skipped; `guid` = the entry id (Atom `id`, RSS `guid`; none in
   RSS 1.0), trimmed, longer than 1024 bytes → `sha256:<hex>`; `title` — plain text, never markdown
   (HTML reduced to its text, entities decoded, scripts / styles dropped; one line, ≤ 500 chars, else the
   URL); `summary` = the summary (`description`) or else the content: HTML converted to safe markdown
   ([What the markdown looks like](#what-the-markdown-looks-like)), plain text escaped (never raw HTML or
   link syntax; blank lines separate paragraphs, a single newline is a line break), from at most 64 KiB of
   input, ≤ 2000 bytes (so ≤ 2000 chars; a cut ends with `…` — after a code block in a paragraph of its own — and never leaves a link or code span open); `published_at` = published, else updated, else
   now — a future date becomes now. Every stored text (also the feed title and fetched articles) drops C0
   control characters but `\t` / `\n` (Postgres refuses `\0`; a `\r` becomes `\n`, or a space in one-line
   fields).
4. Entries that still do not fit the `news` columns (title 1–500 chars, guid ≤ 1024 bytes, URLs ≤ 2048 bytes,
   no `\0`) are counted `skipped` before the single batch insert: one bad entry never fails the feed.
   Dedup, in one transaction under the `news` lock: an entry whose `(feed, guid)` or canonical URL is
   already stored (by any feed or manually) is a duplicate and skipped (the stored item is not changed).
5. Ignore rule: a domain whose **space default** relevance is `ignore` → stored `ignored`, article `none`
   (never fetched); else `new`, the article per the feed's `articles` ([Full articles](#full-articles)).
   Tags: none.
6. Success: validators stored (`ETag`, `Last-Modified`), `last_polled_at`, `next_poll_at = now + interval`,
   the error cleared, `consecutive_failures = 0`. Failure: `last_error`, `last_error_at`,
   `consecutive_failures + 1`, `next_poll_at = now + min(interval × 2^failures, 24 h)`. Both computed in the
   database from the row's current interval (a change during the poll counts).

Feed content is attacker-controlled: XML is parsed without DTDs or external entities; HTML goes through a
streaming converter (html5ever's tokenizer, no tree builder: linear in the input, hard limits on input,
output, nesting and tokens) that emits only allow-listed markdown, escapes all text and never emits raw
HTML. Nothing from a feed is logged above DEBUG except the feed id.

### What the markdown looks like

The same for summaries, feed content and fetched articles (HTML, markdown or plain text input):

| Input | Markdown |
|---|---|
| `h1`–`h6` | `#`–`######` headings |
| `p`, `div`, `section`, `article`, `dt`, `dd`, other blocks | paragraphs (blank line) |
| `br` | hard line break (`\` at the line end) |
| `hr` | `---` |
| `ul` / `ol` / `li` | `- ` / `1. ` items, nested up to 8 levels (deeper items flattened) |
| `a href` | `[text](url)` — `http` / `https` / `mailto` only, relative URLs resolved against the page; else the text alone |
| `img src alt` | `![alt](url)` — `http` / `https` only; else the alt text |
| `strong` / `b`, `em` / `i` | `**…**`, `*…*` |
| `code` | `` `…` `` (a longer backtick run when the code contains backticks) |
| `pre` | a fenced code block (fence longer than any backtick run inside), content verbatim |
| `blockquote` | `> ` quotes, nested up to 64 levels |
| `table` | each row a line, cells joined by ` \| ` (no header row) |
| any other tag | ignored, its text kept |
| `script`, `style`, `template`, `head`, `title`, `svg`, `math`, `iframe`, `object`, `embed`, `select`, `button`, form controls | dropped with their content (`noscript` content is kept) |
| comments, doctypes, raw HTML inside markdown | dropped |

Text is always escaped (`\*`, `\_`, `\[`, `\<`, `\|`, …; list / heading markers at a line start; GFM
autolink triggers: `https\://`, `www\.`), so text that looks like markup stays text — also for a GFM
renderer (no autolinks or tables from text); whitespace is collapsed outside code blocks, line endings are
`\n`. `$` is not escaped. A conversion stops at its output
limit and closes what is open (a link cut short is dropped).

**Rendering stored markdown** (summaries, articles): it is safe by construction at ingest, **and** every client must
render it with raw HTML disabled, links / images restricted to `http` / `https` / `mailto` and no math
extension (`$` stays text). Both layers
are required: the ingest is one parser's view of hostile input, the renderer is the last line.

## Full articles

Where a `new` feed item's article comes from is the feed's `articles` setting; the entry's **content** is
RSS 2.0 `content:encoded` or Atom `<content>` (html / xhtml / text):

| `articles` | Article |
|---|---|
| `auto` (default) | the content, when its text — markup not counted, a whitespace run counted once — has **≥ 1500 characters**; else (a teaser, or no content) fetched |
| `feed` | the content (any length), never fetched; an entry without content gets `article_status: none` |
| `fetch` | always fetched |

The ignore rule wins (an `ignored` item has no article). An article from the content is stored at once:
`ok`, `article_source: feed`, through the same converter as a page (plain text escaped, paragraphs kept),
converted from at most 256 KiB of the content, at most 1 MiB (a cut ends with `*[Article truncated]*`). The
summary stays the short description; an entry with only the content takes its summary from it (as above).

A fetched article (`article_status: pending`) is fetched by the article worker with `Accept: text/markdown,
text/html;q=0.9, application/xhtml+xml;q=0.9` (content negotiation, e.g. "Markdown for Agents"; 15 s, 5 MiB
after decompression, redirects, ports and egress as above). The answer must be HTML (`text/html`,
`application/xhtml+xml`) or markdown (`text/markdown`, `text/x-markdown`), else `failed`, `unsupported
content type`. The `Content-Type` charset is decoded (default UTF-8). HTML: the **whole page** (`<body>`; no
readability, no content filtering — per-site selectors are a later phase) is converted to markdown.
Markdown is never stored verbatim: it is parsed and re-emitted by the same converter (raw HTML in it is
dropped). Only the first 2 MiB of the decoded page are converted (a longer page is cut at a character
boundary first). At most 10 s of processing (`processing timed out`: `failed`, not retried by itself; the
conversion still running keeps its article slot until it ends), the markdown capped at 1 MiB (a cut — of the
input or the output — ends with `*[Article truncated]*`). Result: `ok` + `article_markdown` + `article_source` (`html` /
`markdown`), or `failed` + `article_error` (e.g. `HTTP 404`, `timed out`, `no readable content`); a failure
keeps a previously fetched article and its source. `article_source` is `null` without an article or for
one written via `PUT /api/news`. Full-text search covers the article.

The worker fetches 4 articles at once and picks fairly across spaces (a space's in-progress fetches count
against it), as the feed worker does with feeds.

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
