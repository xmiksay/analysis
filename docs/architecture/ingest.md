# Analysis — ingest

Part of the architecture ([`../architecture.md`](../architecture.md)): the feed and article workers, the
series sync worker and the HTML / markdown converter. Their HTTP side: [`../api/ingest.md`](../api/ingest.md).

## Workers

`serve` spawns two Tokio tasks next to the cleanup (`ingest::spawn`), the series sync loops
(`domain::series::sync::spawn`), and with a blob storage the image
store worker and the blob GC (at start it also prepares the temp directory of PDF extraction); tests never start them and drive the same functions directly. Tunables are constants in `ingest/` (not env): tick 30 s (feeds) / 10 s
(articles), 2 feed slots per process (`fetch::FEED_SLOTS`, shared with poll-now), 4 article slots
(`fetch::ARTICLE_SLOTS`), 10-minute leases, 10 s of processing per job. `main` builds the Tokio runtime with a 16 MiB thread
stack (workers and blocking threads) as a backstop for the parsers (feed XML, markdown).

- **Feed worker**: each tick drains the due feeds of **every** space: whenever a feed slot is free it claims
  one feed (`ingest::repo::claim_feeds`: enabled, `next_poll_at <= now()`, no live `poll_lease_until`;
  `FOR UPDATE SKIP LOCKED`, the lease set to `now() + 10 min`, database time) and polls it in a task. Claims
  are **fair across spaces**: candidates rank by `ROW_NUMBER() OVER (PARTITION BY space_id ORDER BY
  next_poll_at)` plus the space's leases in progress, so one space's backlog cannot starve another's single
  feed. A second replica never polls a leased feed; a crashed poll is retried when the lease ends; an interval
  change during a poll does not lift the lease. A poll records its outcome in SQL from the row's current
  values (validators, `next_poll_at = now() + interval`, or the error + `consecutive_failures + 1` + backoff
  `min(interval × 2^failures, 24 h)`) and clears the lease. New items go through `news::service::ingest`
  (one transaction, no row lock — batch lookups `guid = ANY`, `canonical_url = ANY`, one relevance lookup per
  domain, one multi-row insert in canonical URL order `ON CONFLICT DO NOTHING RETURNING id`: an entry a concurrent writer stored
  first counts as a duplicate). A poll loads the space's source records once (`sources::service::sites`, ≤ 500 rows) and
  passes them into the parse: each entry's exact domain gets its record, whose selectors filter its
  HTML content and whose `fetch_articles = false` or `ignore` turns a would-be fetch into `none`. `POST
  /api/feeds/{id}/poll` (`poll::poll_now`) takes the same lease (`409 poll_in_progress` while one is live)
  and a feed slot.
- **Article worker**: the same drain over `pending` articles of items not `ignored` (an ignored item's article
  is `skipped`, [`../api/ingest.md`](../api/ingest.md#ignored-items); lease `article_lease_until`, fair across
  spaces, oldest first within one), 4 at a time, and writes the result only `WHERE article_status =
  'pending' AND article_lease_until = <its lease>`: a refetch, a manual article or a newer claim meanwhile
  wins over a late result. A crashed worker's rows are claimed again after 10 minutes; each claim counts
  `article_attempts` (reset by a result, a refetch, a manual article), and before claiming the worker fails
  rows claimed `ARTICLE_ATTEMPTS` = 3 times whose lease ran out (`processing interrupted`; up to 100, id
  order, `SKIP LOCKED`), so a PDF that kills the process is not claimed forever. No other lock: it
  updates one row. Per claim one query looks up the source record of now (exactly `news.domain`; none →
  the defaults): `fetch_articles = false` or `ignore` stores `none` without fetching; otherwise
  the `.md` variant is tried first when set (any failure falls back to the page), the site's
  `User-Agent` / `Accept-Language` go with both requests and its selectors filter the HTML. A feed whose `articles` setting takes the entry's own content (`auto` from 1500
  characters of text, `feed`) stores it at ingest (`article_source: feed`) and never queues a fetch.
- **Image store worker** (phase 8, `media::store`; spawned only with a blob storage configured): every 10 s
  the same drain over `media` rows `pending` (lease `store_lease_until`, 10 minutes, fair across spaces,
  oldest first within one), 2 downloads at once per process (`store::SLOTS`, apart from the proxy's
  slots). Each download goes through the `Fetcher` with the image proxy's rules (`media::service::download`:
  `Target::Media`, 10 s in all, 5 MiB, a raster image by its magic bytes); the blob is written
  (`blobs::service::put`: its row committed, then the object), then one transaction inserts or locks the
  `blobs` row and records `stored` + `blob_sha256` only under the claim's lease (else it rolls back; the blob
  is left to the GC). A refused image is recorded `failed` with the fetch error's fixed text; a storage
  failure records nothing (logged; claimed again after the lease) and ends the round: no further claims
  until the next tick. Queued rows wait while no storage is configured. The **blob GC**
  (`blobs::gc`) is spawned with it: [data → Blobs and the GC](data.md#blobs-and-the-gc).
- **Document extraction** (phase 8, #13: not a worker — `attachments::extract::document`, called by the
  upload / `from-url` request and by the article fetcher's job for a fetched PDF, which wait for it): 2
  extractions per process (`extract::SLOTS`, process-wide; none free within the slot wait, `ANALYSIS__EXTRACT_SLOT_WAIT_SECS`, default 10 s →
  `503 busy`, the fetcher's item claimed again after its lease). pdf2md cannot be limited or cancelled
  ([xmiksay/pdfparser#1](https://github.com/xmiksay/pdfparser/issues/1)), so a PDF is extracted in a child
  process (`analysis extract-pdf`: `RLIMIT_AS` 1 GiB, `RLIMIT_CPU` 60 s, killed at 60 s); the caller holds
  the slot until the child is reaped, so a timed-out or runaway PDF frees it at once.
  Text / markdown and HTML go through the converter off the runtime (`ingest::off_runtime`, 60 s). A PDF is
  written to a temporary file (pdf2md reads paths; `ANALYSIS__TEMP_DIR`, removed when the job ends; at start
  the directory is probed and our copies older than 1 h removed) and runs `attachments::pdf::extract`: in
  the child, pdfium bound through pdf2md before the limits, the page count and the page sizes first from the page tree (> 300:
  `more than 300 pages`, a page over 2.1 M pt²: `page too large`), pdf2md's markdown with figure
  placeholders, the figures kept (≤ 100 raster, ≤ 5 MiB each), the text through the converter's markdown
  side, ≤ 1 MiB — all within 60 s (`processing timed out`: the child killed, its file removed); the answer
  comes back length-prefixed on stdout and is re-checked by the server (`pdf::wire`). On success `attachments::service::save` writes the figures' objects (`blobs::service::put`), then
  one transaction inserts the attachment (no file), its figure rows and their blob rows; on failure nothing
  is written. The former asynchronous extraction worker and its queue are gone (the migration
  `m20261230_000001_markdown_only` failed the rows still `pending`).
- **Series sync** (phase 12, `domain::series::sync`; connectors in `src/connectors/`, self-contained:
  kinds, param validation, the fixed URLs, the CSV / pipe / JSON parsers, `yoy_pct`, the 23:30
  Europe/Prague schedule with the EU summer-time rule computed in `connectors::schedule`): one loop per
  provider (ČNB, ČSÚ, ECB, FRED, ARAD, Tiingo, Twelve Data), every 60 s claiming that provider's due series
  one at a time (`series_repo::sync::claim_due`: `sync_due_at <= now()`, no live `sync_lease_until`, `FOR
  UPDATE SKIP LOCKED`, leased for 30 minutes, with the connector's `connector_version` and the pending
  `sync_backfill`, which only a successful run settles) until none is due. The window: the backfill, or the
  last 10 days reaching back to the series' last stored point. A run
  decrypts the space's key of a keyed provider (`connector_keys`), fetches through the connector, writes the
  points through the points service in chunks of 10 000, each in a transaction that first locks the series
  by id **while lease and connector version are still the run's** (else nothing is written: `superseded`;
  its validation, cap and row lock; the series' charts forgotten) and records `synced_at` / `sync_error` / `synced_points` and the next 23:30 **only
  under its lease** (a connector changed or removed meanwhile: the record only ends the lease; a change keeps
  the lease, so no second run starts). Requests go through the
  `Fetcher` (`Target::Series`: 60 s, 10 MiB; ČSÚ's ~70 MB CSV is streamed by `Fetcher::get_lines` as
  `Target::Bulk`: 10 minutes in all, ≤ 60 s between two chunks, ≤ 256 MiB read, only the wanted lines kept) behind a gate per provider: one request at a time per process and
  a pause after it (`sync::http::Pauses`: Tiingo 75 s, Twelve Data 8 s, ARAD 5 s, ČNB / ČSÚ / ECB 2 s,
  FRED 1 s; one gate per provider in a map built from `Provider::ALL`). A `429` (Twelve Data: a `200`
  with `code: 429`; the outcome's typed `rate_limited` flag) fails the provider's remaining series of the
  round with `rate_limited` without asking again. `POST /api/series/{slug}/sync` claims the same lease
  (`409 sync_in_progress`) and runs in a task. Tests replace the base URLs (`connectors::Bases`) and the
  pauses and call `sync::run_due` / the route.
- **Egress** (`ingest::fetch::Fetcher`, one reqwest client in `AppState`, with its `Timeouts` and the feed
  slots): the URL and every redirect target (≤ 5) pass `egress::fetch_url_allowed` (http / https, ports 80 /
  443 / 8080 / 8443, no credentials, IP literals public), names resolve through `PublicResolver`; no proxy;
  `User-Agent: analysis-feed/<version>` (an article fetch may replace it and add `Accept-Language` from the
  site's settings; nothing else). Feeds: 20 s, 5 MiB; articles: 15 s, 5 MiB, HTML or markdown
  (`Accept: text/markdown, text/html;q=0.9, …`) — a body starting with `%PDF-` up to 50 MiB (an attachment);
  attachment downloads (`from-url`): 60 s, 50 MiB. The timeout covers the body; the cap counts decompressed
  bytes (gzip bombs stop at it). `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` lifts the address and port rule (tests,
  local feeds).
- **Untrusted content**: feed XML through feed-rs / quick-xml (no DTD, no external entities). feed-rs
  builds every entry, link, category, … before `MAX_ENTRIES` applies, so `parse::bound` first counts them
  in a byte scan that allocates nothing (XML: start tags + their attributes outside comments / CDATA /
  PIs, quotes tracked as quick-xml tracks them; JSON Feed: `{` `[` `,` outside strings) and refuses more
  than 5000 entries or 200 000 nodes — an entry bomb (5 MiB of `<item/>`, a few kB gzipped) is a
  recorded failure with backoff, not an OOM kill. The scan counts bytes, never decoded text, which is
  exact for every ASCII-compatible encoding; an XML body feed-rs would decode from another one (UTF-16 by
  its BOM or pattern, ISO-2022-JP or UTF-16 declared — found as feed-rs finds it, quick-xml's
  `detect_encoding` then the declaration: a code unit could fake a quote and hide elements) is refused as
  `unsupported encoding`. Where the scan and quick-xml
  could otherwise disagree, it counts more. Input caps
  before any conversion: titles and summaries 64 KiB, an entry's content 256 KiB, an article page 2 MiB
  (cut at a char boundary). Everything goes through `ingest::convert` ([Converter](#converter)): HTML
  (summaries, feed content, pages), fetched markdown (never stored verbatim: its events are re-emitted)
  and plain text (escaped; paragraphs and line breaks kept) become escaped, allow-listed markdown; titles
  are plain text (`convert::plain_text`). Output caps (`ingest::markdown`): an article 1 MiB (a cut ends
  with `*[Article truncated]*`), a summary 2000 bytes (`SUMMARY_MAX`, so never over the API's 2000
  characters; a cut ends with `…`, in a paragraph of its own after a code block), a title 500 characters. No readability: the whole `<body>` is kept unless the site's selectors filter it.
  The UI must render stored markdown with raw HTML disabled and the same URL allow-list — both layers are
  required. Parsing and conversion run through `off_runtime`
  (`spawn_blocking` under a 10 s timeout: a feed poll fails, an article is `failed`, `processing timed
  out`); the blocking job holds its feed / article slot (`ingest::Slot`, shared with the task) until it
  really ends, so jobs that outlive the timeout cannot pile up beyond the slots. Stored errors are fixed short texts; logs name feeds and news by id only (fetch errors of articles
  at DEBUG).

## Converter

`ingest::convert` turns untrusted HTML, markdown or plain text into safe markdown in one streaming pass.
It is self-contained (only `std`, html5ever's **tokenizer**, pulldown-cmark, `url`; checked by
`src/layering/converter.rs`, which also rejects inline paths like `serde_json::…` from any other crate) so
it can become a crate; a fuzz target is planned for then.

- **Why no tree.** html5ever's tree builder reconstructs the open formatting elements at every block and
  runs the adoption agency for misnested ones: hostile pages amplify 50–85× (a 2 MiB page of `<ul><li>` +
  60 × `<b id=N>` + `<li>x` × N took 31 s and 5 GB; the tokenizer-only converter takes 0.2 s and 7 MB).
- **HTML** (`html`, `tokens`, `tags`): html5ever's `Tokenizer` with a `TokenSink`; the sink switches the
  tokenizer state itself (`script` script data; `style`, `xmp`, `iframe`, `noembed`, `noframes` raw text;
  `title`, `textarea` RCDATA; `plaintext`). An element stack of fixed capacity (`max_depth`, 64): deeper
  structure is ignored, its text kept. Implied closing only in the spec's simple cases (a block closes an
  open `p`; `li`, `dt` / `dd`, `tr`, `td` / `th` their sibling; a heading an open heading; any start tag
  outside `head`'s content closes `head`); an end tag without an open element is ignored, nothing is ever
  reopened, everything open is closed at EOF. Every token costs O(depth). Dropped with their content:
  `script`, `style`, `template`, `head`, `title`, `svg`, `math`, `iframe`, `object`, `embed`, `noembed`,
  `noframes`, `canvas`, `select`, `button`, form controls (a dropped element stays dropped even beyond the
  stack's capacity: its name and nesting are tracked until its end tag); `noscript` is kept. Raw text is
  switched on by name alone, also in foreign content (`<svg><style>` is raw text here, markup in a browser):
  intentionally conservative, since `svg` / `math` are dropped anyway.
- **Tokenizer guard** (`tokens`): the tokenizer compares each attribute with the tag's earlier ones
  (quadratic: one 2 MiB tag took 52 s). The input is fed in pieces that end before every `<` (at most
  2 KiB); after 8 KiB without a token (only a tag, comment or doctype accumulates that long) the construct
  is abandoned and reading resumes with a fresh tokenizer, by what the construct was (the first piece
  opening one after the last tag / comment / doctype token): a comment after its `-->` (or `--!>`); a start
  tag of a raw-text element (`script`, `style`, `title`, `textarea`, `xmp`, `iframe`, `noembed`,
  `noframes`, `plaintext`) or of `svg`, `math`, `template` at its end tag (`</name`, any case), the
  content skipped (also of `xmp` / `plaintext`, which are otherwise kept; none: the rest); anything else
  (tag, doctype, `<!…`, `<?…`) after the next `>`. Searches start where feeding stopped: nothing is fed
  twice. A long data-URI image or attribute-heavy tag is dropped; markup inside a long comment or a
  script never surfaces.
- **Selectors** (`select`, `Filter { include, exclude }` passed to `convert`): a CSS subset — compounds of a
  tag (or `*`), `#id`, `.class`, `[attr]`, `[attr=value]` joined by descendant / child combinators;
  ≤ 200 characters, 16 compounds, 32 parts. Matching streams over the element stack: each entry keeps two
  bit sets over all compounds (`M`: the selector's prefix matches with this compound at the element, `A`: at
  it or an ancestor), computed from the parent's alone, so a start tag costs O(compounds + parts) at any
  depth and nothing backtracks. Every id, class and attribute (with its value) the selectors name is
  interned once into a fact number; a start tag becomes a bit set of the facts it has (one hash lookup per
  attribute and class token) and a part check is a bit test. An excluded element is dropped like a `script`
  (exclude wins) but still ends implicitly like any element (`Opened::Excluded`: an excluded `li` ends at the
  next `li`, an excluded `p` at a block); with include selectors the content outside the outermost
  matching element is not emitted (structure only) and `Stats::include_matched` reports whether a match
  emitted any text (an empty match — a script-rendered shell — is a miss; the ingest then converts again
  with `exclude` only and notes it). Nothing
  matches inside dropped elements or beyond the stack's capacity. Markdown and text are never filtered.
- **Markdown** (`markdown`): pulldown-cmark (tables, strikethrough) events drive the same emitter; raw HTML
  events (inline and block) are dropped.
- **Emitter** (`emit`): allow-list → markdown — ATX headings, paragraphs, hard breaks (`\`), `---`,
  lists (≤ `max_list_depth` 8 nested, deeper items flattened into the deepest), links (`http` / `https` /
  `mailto`, resolved against the page; a nested link is text), images (`http` / `https`, else the alt
  text), strong / emphasis (opened lazily: an empty span leaves nothing; reopened after a block
  boundary), code spans (a backtick run longer than any inside), fenced code blocks (a fence longer than
  any backtick run; content verbatim), block quotes (≤ `max_depth`), tables as lines of cells joined by
  ` | ` (structure inside a cell flattened; a row never starts with a bare `|`). Text is always escaped
  (`\`, `` ` ``, `*`, `_`, `[`, `]`, `<`, `>`, `!`, `~`, `|`; at a line start `#`, `-`, `+`, `=`, `:`,
  digits + `.` / `)`; `#` in headings; `&` before an entity-like sequence; the GFM autolink triggers: `:`
  before `/` (`https\://`), after `xmpp`, the `.` of `www.`), whitespace collapsed outside code blocks. A
  code span gets a space before it after text (else it could extend an autolink before it). All text
  enters through one choke point (`Emitter::text`) that normalises line endings (`\r\n`, a lone `\r` →
  `\n`: a `\r` would end a code block line without its `> ` / indent prefix) and drops NUL. `$` is not
  escaped (prices stay readable): **the UI renderer must not enable math** (`$…$`).
- **Images** (`images`, `rewrite_images`): a post-pass over any markdown text (the converter's output or
  an article written by hand), pulldown-cmark offsets: each absolute `http(s)` image (not one inside
  another's alt text) is kept, rewritten as `![alt](dest)` (alt as plain text ≤ 100 characters, escaped
  like text; title dropped; `growth_max` bounds the growth) or made a link by dropping its `!`, as a
  callback decides; the images inside an image made a link, and an image made a link inside a link,
  become their alt text (never longer than their source); everything else is copied byte for byte. Raw
  HTML is defused first (`defuse_html`): pulldown-cmark hides the markdown of an HTML block or attribute
  that a renderer with raw HTML off shows, so each raw HTML `<` becomes `&lt;` and the text is re-parsed
  (a defused block can expose new raw HTML; after 4 passes every `<` is escaped). The converter's output
  has no raw HTML: unchanged by it. `media::rewrite` (outside the converter)
  decides by the source's `images` setting and computes the keys; converted articles leave
  `media::GROWTH_MAX` bytes of room under the 1 MiB cap for it.
- **Invariants**: outside code no raw `<` and no raw HTML; links and images only with the allowed schemes,
  also through a GFM renderer (autolinks, tables, strikethrough: no tables or other tags appear); no CR or
  NUL;
  the output never exceeds `output_bytes` — each write is all or nothing, the closers of open spans are
  reserved, a link cut short is dropped, code is written whole or cut inside its fence. Limits
  (`convert::Limits`, ingest defaults): input 2 MiB, output 1 MiB, depth 64, list depth 8, 2 000 000
  tokens / events; any cut sets `truncated`. Tests: per-construct unit tests, selector parsing and
  matching (`tests/select.rs`), property tests (`proptest`:
  random HTML-ish / markdown-ish input and random filters → bounded, safe, no panic, checked by an independent parse with
  pulldown-cmark), a differential property test (`tests/gfm.rs`: every output rendered by comrak with GFM
  autolinks / tables / strikethrough and raw HTML **on** holds only allow-listed tags and URL schemes; 1000
  cases in the gate, `PROPTEST_CASES=100000 make test-unit` for a long run), amplification regressions
  (2 MiB patterns, output ≤ 4 × input, timed; also under 40 selectors of the largest shape and of the most parts), fixtures. html5ever, its atoms, pulldown-cmark and comrak
  build optimized in dev / test profiles (`Cargo.toml`).
