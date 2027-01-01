# Analysis — ingest API (phase 4)

Feeds, polling, the full-article fetcher, the per-site source records and the agent's triage workflow. Conventions (access, errors,
isolation, lists) as in [`domain.md`](domain.md); hosts, authentication and the error format in
[`../api.md`](../api.md). How the workers run: [`../architecture/ingest.md`](../architecture/ingest.md).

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
| `last_error`, `last_error_at`, `consecutive_failures` | the last failure (a short fixed text, e.g. `HTTP 500`, `timed out`, `response larger than 5 MiB`, `not a valid RSS / Atom feed`, `address not allowed`, `processing timed out`; `too_many_images` also disables the feed, [What a poll does](#what-a-poll-does)); cleared by a success |

| Route | Min | Notes |
|---|---|---|
| `GET /api/feeds` | viewer | `{items: [Feed], total}`, every feed by URL, never paginated |
| `PUT /api/feeds` | editor | `{url, title?, poll_interval_minutes?, enabled?, articles?}` — upsert by `url`: `201` creates (due at once), `200` changes **only the fields sent** (a merge, [`domain.md`](domain.md#merge-writes): `null` resets a field to its default — empty title, 60, `true`, `auto`). A changed interval or re-enabling makes the feed due at once (a poll in progress keeps its lease). `422` on `url` (`invalid`: not http(s) / no host; `too_long`; `not_allowed`: credentials in the URL, a port other than 80 / 443 / 8080 / 8443, or an IP literal that is private / loopback / link-local … — both while `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` is off), `title` (`too_long`), `poll_interval_minutes` (`out_of_range`); `422 too_many_feeds`: a new feed beyond **200 per space** |
| `DELETE /api/feeds/{id}` | editor | `204`; its news stay, with `feed_id: null` |
| `POST /api/feeds/{id}/poll` | editor | polls now, synchronously (also a disabled feed): `{new, duplicates, ignored, skipped, error}` — `new` inserted as `new`, `ignored` inserted as `ignored`, `duplicates` already known, `skipped` entries without a usable http(s) link or that do not fit the `news` columns, `error` the failure (`null` on success; also stored on the feed, with backoff). `200` once the feed exists and is not being polled; `409 poll_in_progress` while the worker or another poll-now polls it (the same lease) |

The egress rule at save checks only the URL's shape, its port and an IP-literal host; a **name** is checked
when it resolves, at every fetch (a name resolving to a private address fails the poll with `address not
allowed`). The port rule (80, 443, 8080, 8443) also applies to every redirect hop and to articles (a fetch
error then: `URL not allowed` / `redirect refused …`).

### What a poll does

1. `GET url` with `If-None-Match` / `If-Modified-Since` from the last success; `304` → nothing new (a success).
2. Limits: 20 s for the whole exchange, 5 MiB of body **after** decompression (gzip), at most 5 redirects —
   each target re-checked by the egress rule —, `User-Agent: analysis-feed/<version>` (the source record of the feed URL's
   domain may replace it and add `Accept-Language`, as for articles), no proxy; parsing
   and converting the entries at most 10 s (`processing timed out`). At most 2 feeds are fetched + parsed at
   once per process (the worker and poll-now share the slots); a timed-out parse still running keeps its slot
   until it ends (the poll is recorded failed at the timeout).
3. A body of more than 5000 entries (`<item>` / `<entry>`) or 200 000 XML elements + attributes / JSON Feed
   values is refused before it is parsed (`feed refused: too many entries or elements`, a failure with backoff):
   the parser would build every one of them. So is a body in an encoding that is not ASCII-compatible — UTF-16,
   ISO-2022 (`feed refused: unsupported encoding`). At most 500 entries are read. Each entry: its `alternate` (or untyped, else first) link resolved against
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
   Dedup, in one transaction: an entry whose `(feed, guid)` or canonical URL is already stored (by any feed
   or manually, also concurrently: the insert is `ON CONFLICT DO NOTHING`) is a duplicate and skipped (the
   stored item is not changed).
5. Ignore rule: a domain whose [source](#sources) relevance is `ignore` (exact domain) → stored `ignored`,
   article `none` (never fetched); else `new`, the article per the feed's `articles` ([Full
   articles](#full-articles)) and the domain's [source record](#sources) (selectors on HTML content;
   fetching disabled → `none` instead of a fetch).
   Tags: none. Images of feed content follow the source's `images` ([Article images](#article-images)):
   when the new items would register more than **1000** distinct image URLs in all, the poll stores nothing,
   records `last_error` `too_many_images` and **disables the feed** (`enabled: false`, no backoff: it is not
   polled until re-enabled; poll-now answers the same `error`). Image URLs are only registered, never
   fetched at ingest.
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
| `img src alt` | `![alt](url)` — `http` / `https` only; else the alt text; in an article then handled as in [Article images](#article-images) |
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

### Article images

When an article is stored — fetched, from a feed's content, or written via `PUT /api/news`
(`article_markdown`) — each of its absolute `http(s)` images follows the `images` setting of the
[source](#sources) of the news item's exact domain (looked up at that moment, like the fetch settings):

- `proxy` (default): the URL is registered in the space (table `media`, one row per URL, `ON CONFLICT DO
  NOTHING`, in the transaction that stores the article) under a **key** — the first 16 hex digits of
  SHA-256(url) plus the path's extension when it is `png` / `jpg` / `jpeg` / `gif` / `webp` / `avif`
  (`3fa9c0d1e2b4a5f6.png`) — and the image becomes `![alt](/api/media/{key})` (the alt text as plain text,
  ≤ 100 characters; the title dropped). At most **100 images an article**; further images and URLs over
  2048 bytes become plain links.
- `store` (phase 8): registered and rewritten exactly like `proxy`, and each image is also **queued to be
  stored** (`media.store_status = pending`): the store worker downloads it once with the proxy's checks
  (below: the egress rule, 10 s, 5 MiB, a raster image by its magic bytes) and keeps the bytes in the
  instance's blob storage (S3, or a directory in development: [Blob storage](#blob-storage)) as the
  space's blob `{space_id}/blobs/{sha256}` — the same bytes once per space. A refused image is recorded
  `failed` with the reason (`store_error`: `not a raster image`, `response larger than 5 MiB`, `HTTP 404`,
  `timed out`, …) and keeps being served through the proxy, which refuses it too. Registering a URL again
  for a `store` source (another article, a refetch) queues it again when it is not stored or queued, so a
  failed image is retried then and images registered while the source was `proxy` are stored once it is
  `store`; a stored image is never downloaded again. No quota. **Without a configured storage `store` is
  `proxy`**: the images are queued, but nothing downloads them (until a storage is configured) and they are
  served on demand. Setting `store` is accepted either way.
- `link`: every such image becomes a plain link `[alt](url)` (its `!` dropped); nothing is registered.
  Images in its alt text, and an image made a link inside a link (`[![a](x)](y)`), become their alt text
  (a link cannot hold a link, and an image inside one would still be shown).

Raw HTML is first read as the renderer (raw HTML disabled) reads it: as text, with the markdown in and
around it parsed — so its `<` are stored as `&lt;` (shown the same) and an image inside an HTML block or
attribute is handled like any other.

Relative, `data:` and other images are left as they are (the converter already dropped them from fetched
and feed articles); so are `/api/media/…` images, so sending a stored article back registers nothing new.
A manual article over 1 MiB after the rewrite → `422 article_markdown too_long` (converted articles leave
room for it). Summaries and the other texts (analyses, overview pages, reviews, skills) are never
rewritten: clients show their images as links. Rows are never deleted (an image URL is shared by articles
and costs one row; deleting news keeps them); `GET /api/media/{key}` serves registered keys whatever the
source's current setting.

| Route | Min | Notes |
|---|---|---|
| `GET /api/media/{key}` | viewer (API tokens too) | the image registered as `key` **in the caller's space** (unknown → `404`). **Stored** (a `store` source, downloaded): served from the blob storage with `ETag: "{sha256}"` and `Cache-Control: private, max-age=604800` (an `If-None-Match` naming it or `*` → `304`, nothing read); a stored blob the storage cannot read within 3 s is served as below (a missing object also queues the image to be stored again). **Otherwise** fetched now — nothing is stored or cached server-side. The egress-guarded fetch client: the egress rule and its ports (also for every redirect, at most 5), no cookies, no `Referer`, `User-Agent: analysis-feed/<version>`, 10 s in all (waiting at most 2 s for a fetch slot included: 8 per process, at most 4 of them for one space, so a slow upstream ties up only its own space's), at most 5 MiB (streamed; more → refused). Served only when its **magic bytes** show PNG, JPEG, GIF, WebP or AVIF (the upstream `Content-Type` is ignored; SVG and anything else is refused), with that type as `Content-Type`, `X-Content-Type-Options: nosniff`, `Content-Security-Policy: sandbox; default-src 'none'; frame-ancestors 'none'`, `Cache-Control: private, max-age=86400`, `Content-Disposition: inline`. Any upstream failure (no slot free, refused URL or redirect, status, timeout, too large, not a raster image) → `502 media_unavailable` with `Cache-Control: no-store`, the cause only logged (without the URL) |

### Blob storage

Instance-wide, optional (`ANALYSIS__STORAGE_KIND` = `s3` | `fs`, unset = none; settings in
[`../architecture.md`](../architecture.md#configuration-env)). Every space keeps its blobs under its own prefix
`{space_id}/blobs/{sha256-hex}` (content-addressed: equal bytes are one object per space), each with a row in
`blobs` (size, the detected content type) that the records holding it reference (stored images,
image attachments, legacy files and PDF figures: [`attachments.md`](attachments.md)). A daily **GC** (also `analysis gc [--dry-run]`) deletes a `blobs` row nothing references
once it is 24 h old and an object without a row once it is 24 h old; a deleted space's objects go at the next
run (its rows cascade with it). Details: [`../architecture/data.md`](../architecture/data.md#blobs-and-the-gc).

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
`application/xhtml+xml`) or markdown (`text/markdown`, `text/x-markdown`) — or a PDF ([PDF
articles](#pdf-articles)) —, else `failed`, `unsupported content type`. The `Content-Type` charset is decoded (default UTF-8). HTML: the **whole page** (`<body>`; no
readability) is converted to markdown, reduced only by the site's [selectors](#sources).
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
| `POST /api/news/{id}/refetch` | editor | the article becomes `pending` again (error cleared; the old text stays until the new fetch) and is fetched within seconds: any non-ignored item, manual ones too → `NewsView`. An `ignored` item → `409 news_ignored` (restore it first: [ignored items](#ignored-items)); one whose source disables fetching (`fetch_articles: false` or relevance `ignore`) → `409 fetch_disabled` |

### Ignored items

The article of an `ignored` item is never fetched. Ignoring an item (`PUT /api/news/{id}/status`, the
triage) whose article is `pending` makes it **`skipped`** (lease cleared, attempts kept): a terminal status,
nothing polls or claims it; a fetch already running is discarded (its result is stored only while the
article is still `pending`). An article in any other status stays as it is. Restoring the item (`new`, or
`triaged` with topics) — or an analysis linking it, which makes it `analyzed` — makes a `skipped` article
`pending` again, fetched within seconds (unless its source disables fetching by then: `none`). A refetch of
an ignored item is refused (`409 news_ignored`): no new fetch starts while it is ignored. The database holds the rule (`news_ignored_not_pending`:
an ignored item's article is never `pending`) and the claim skips ignored items too. Items stored `ignored`
by their source's relevance `ignore` get `none`, as before (their source disables fetching): restoring one
queues nothing, a refetch does once the source allows it.

### PDF articles

An answer whose bytes start with `%PDF-` (whatever its `Content-Type`) is a PDF: it may be up to **50 MiB** (within the
article's 15 s; an HTML / markdown answer stays at 5 MiB; a `Content-Length` over 50 MiB is refused at
once) and is **extracted right away** in the article fetcher's job, as an upload is
([`attachments.md`](attachments.md#extraction): the 2 extraction slots, 60 s, 300 pages, ≤ 1 MiB markdown,
figures as `/api/attachments/{id}/figures/{sha256}` images). Only its markdown and figures are kept — an
**attachment** with `source: fetch`, `origin_url` the article's URL, the file name from the final URL, no
file — or the attachment the space already has of these bytes (another article of the same PDF shares it).
The item gets `article_source: pdf`, `article_attachment` (its id) and `ok` with the markdown at once. A
failed extraction fails the item with that fixed text (`not a readable PDF`, …; a previous article kept)
and creates no attachment; a known legacy PDF whose extraction failed before #13 is extracted again (on
success that attachment becomes `ok` in place, [`attachments.md`](attachments.md#the-record); else the item
fails with the new error). No extraction slot free within 10 s: nothing is recorded, the item is claimed
again after its lease.

**Attempts.** Every claim of a `pending` article counts (`news.article_attempts`); a recorded result, a
refetch or an article written via the API resets the count. An item claimed **3 times** without a recorded
result (`ingest::ARTICLE_ATTEMPTS`) whose last lease ran out fails with `processing interrupted` (a previous
article kept) before the next claim, and is not claimed again until refetched: a PDF that kills the process
(OOM, [`attachments.md`](attachments.md#extraction)) costs at most 3 restarts. The limit is low on purpose
but not 1: a claim that found no extraction slot free (`503 busy` after 10 s) records nothing either and
counts as an attempt.

Without a blob storage the item is `failed`, `PDF articles need the blob storage`; beyond the space's 1000
attachments, `too_many_attachments`. A refetch (also the domain-wide one) drops `article_attachment` and
fetches the page again (a known PDF comes back as above). Deleting the attachment leaves the items their
article (`article_attachment` → `null`). The source's `fetch_articles` / `ignore` apply as to any article.

## Sources

One record per source domain and space: its relevance ([`domain.md`](domain.md#sources)) and what the
article fetcher does for the site. The domain is normalized (lowercase, IDN → punycode, no trailing dot,
no `www.`; no ports or IP addresses) and matched **exactly**: `news.example.com` does not use
`example.com`'s record. A domain without a record has the defaults below. At most **500 records per
space**. Looked up when an article is fetched (and once per feed poll for feed content): a change applies
to the next fetches, stored articles stay until refetched.

| Field | |
|---|---|
| `domain` | the key (path parameter) |
| `relevance` | default `normal`; `ignore` also disables fetching (as `fetch_articles: false`) |
| `include` | CSS selectors, ≤ 20, each ≤ 200 characters: only the content of matching elements is kept |
| `exclude` | CSS selectors, ≤ 20, each ≤ 200 characters: the content of matching elements is dropped |
| `try_md_variant` | default `false`: request the page's `.md` URL first |
| `user_agent` | ≤ 200 printable ASCII; replaces `analysis-feed/<version>` on article requests |
| `accept_language` | ≤ 100, an `Accept-Language` value (`cs, en;q=0.8`); sent with article requests |
| `fetch_articles` | default `true`; `false`: articles of the site are never fetched |
| `images` | default `proxy`: article images served through `/api/media/{key}`, fetched on demand; `store`: the same, but each image is downloaded once and served from the blob storage (without one: `proxy`); `link`: plain links ([Article images](#article-images)) |
| `configured` | read only: `false` for a domain without a record (every field the default) |
| `created_at`, `updated_at` | `null` without a record |

| Route | Min | Notes |
|---|---|---|
| `GET /api/sources` | viewer | the stored records by domain, paginated (`limit` 1–200, default 50, `offset`); `relevance=` only those of one relevance |
| `GET /api/sources/{domain}` | viewer | the record of exactly this domain, or its defaults with `configured: false`; not a domain → `404` |
| `PUT /api/sources/{domain}` | editor | `{relevance?, include?, exclude?, try_md_variant?, user_agent?, accept_language?, fetch_articles?, images?}` — a **merge** ([`domain.md`](domain.md#merge-writes)): an omitted field is kept (the default for a new record), `null` resets it to the default, `[]` empties a selector list; the merged record is validated. `201` created / `200` changed. Selectors are trimmed, blank headers stored as `null`. `422 validation` (every failing field at once): `domain` `invalid`; `include` / `exclude` `too_many`; `include[i]` / `exclude[i]` `too_long` / `invalid_selector`; `user_agent` / `accept_language` `too_long` / `invalid`. `422 too_many_sources`: a new record beyond 500 |
| `DELETE /api/sources/{domain}` | editor | `204` (the domain has the defaults again) / `404` (no record, or not a domain) |
| `POST /api/sources/{domain}/refetch` | editor | every non-ignored news item of exactly this domain becomes `pending` again (error cleared, any lease void; the old text stays until the new fetch) → `{count}`; a domain without a record too (the defaults fetch). Not a domain → `404`; `fetch_articles: false` or relevance `ignore` → `409 fetch_disabled` |

### Selectors

A CSS subset. A selector is a chain of compounds joined by a space (descendant) or `>` (child); a compound
is a tag name or `*`, then any of `#id`, `.class` (several allowed), `[attr]`, `[attr=value]` (value bare
or quoted with `'` / `"`, no escapes). At most 16 compounds and 32 `#` / `.` / `[]` parts per selector. Tag
and attribute names ignore case; ids, classes and values do not. Not supported (`invalid_selector`):
selector lists (`a, b` — use separate entries), pseudo-classes and pseudo-elements (`:not`, `::before`),
sibling combinators (`+`, `~`), attribute operators other than `=` (`~=`, `^=`, …).

| Example | Matches |
|---|---|
| `article` | every `article` element |
| `main .post-body` | an element of class `post-body` inside a `main` |
| `div#content > p` | a `p` directly in the `div` with id `content` |
| `.ad.banner` | an element with both classes |
| `[data-testid=article-body]`, `a[href='/']` | by attribute value |
| `nav`, `footer`, `[aria-hidden]` | typical `exclude` entries |

Matching follows the converter's element stack: the elements as written (an element closed implicitly —
a block closes an open `p`, the next `li` an open `li` — ends there, an excluded one too; as in a browser,
neither the next `li` nor another element's end tag such as `</span>` closes past an open block such as
`section`); nothing matches inside dropped elements such as `script` or `template`, or deeper than 64 open
elements.

- **exclude wins**: an element matching any exclude selector is dropped with all its content, also inside
  an included element and when it matches an include selector too.
- **include**: with include selectors only the content of matching elements is kept — the outermost
  match; a nested match does not repeat it; separate matches become separate paragraphs; a matched table
  row (or `tbody`) stays a table, matched content of a `pre` a code block. When **no**
  element matched — or only elements without any text, such as the empty container of a page rendered by
  JavaScript —, the whole page is converted with the exclude selectors only and stored `ok` with
  `article_error: "include selector matched nothing; full page stored"` (fix the selector, then refetch).
- Applied to fetched HTML pages; HTML feed content taken as the article gets the **exclude** selectors
  only (a feed's fragment rarely holds the page's container an include names; for `auto`, the 1500
  characters count the filtered text); never to markdown answers (the `.md` variant included) or summaries.

### `.md` variant

With `try_md_variant` the fetcher first requests the page's markdown URL: a path ending with `/` gets
`index.md`; a last segment ending with `.html`, `.htm` or `.php` gets that extension replaced by `.md`;
any other path gets `.md` appended (`/post` → `/post.md`, `/v1.2/post` → `/v1.2/post.md`); the fragment
is dropped. No variant is tried for a URL with a query string (`?id=1` and `?id=2` would share one) or a
path already ending in `.md`. Same egress rule, redirects, timeout and size cap as the page, and the site's
headers. It is used when the answer is 2xx and markdown — `text/markdown`, `text/x-markdown`, or
`text/plain` when the final URL's path ends with `.md` — with readable text: `article_source: markdown`.
Any other outcome (an error status such as `404`, an HTML answer, a timeout, nothing readable) falls back
to the page itself, as without the setting.

### Headers and disabled fetching

`user_agent` replaces the default `User-Agent`, `accept_language` adds `Accept-Language` — on article
requests of the domain and on polls of a feed whose URL is on it (some hosts, e.g. `sec.gov`, refuse a
request without a declared User-Agent). No other headers, no cookies or authorization.

`fetch_articles: false` (or relevance `ignore`): new feed items of the site get `article_status: none` instead of `pending` (the
feed's own content is still taken per `articles`: `feed`, or `auto` from 1500 characters); an item still
`pending` when the setting changed is stored `none` by the worker without a request (an earlier article
is kept); refetching such an item, or the domain-wide refetch → `409 fetch_disabled`.

## Triage workflow (the agent)

1. `GET /api/work-queue` → `new_news`: how many items wait for triage (plus the stale pages / reviews).
2. `GET /api/news?status=new&sort=published_asc&limit=50` → the untriaged items, oldest first (`sort`:
   `published_desc` (default) or `published_asc`, by `published_at`, else `created_at`); page with `offset`.
3. Per item, `GET /api/news/{id}` for the article (`article_status` `pending` → retry later; `failed` → read
   the source yourself or `POST …/refetch`).
4. Decide, one triage call per item (`PUT /api/news/{id}/topics`, MCP `triage_news`):
   - relevant → `{topics: [...], tags?: [...]}` → `triaged`;
   - noise → `{status: "ignored"}` (a mistake: `{status: "new"}` restores it, with `topics` straight to
     `triaged`); a whole source that is noise → `PUT /api/sources/{domain}` `{relevance: "ignore"}`
     (future items of exactly that domain arrive `ignored`; the record's other settings are kept).
5. Write analyses citing the item (`news: [id]` in `PUT /api/analyses/{slug}`) → `analyzed`; then the stale
   pages / reviews from the work queue.
