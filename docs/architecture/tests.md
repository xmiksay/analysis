# Analysis — tests

Part of the architecture ([`../architecture.md`](../architecture.md)): what each test binary and the unit
tests cover, phase by phase. The gate: `make lint` and `make test` ([`../../.claude/CLAUDE.md`](../../.claude/CLAUDE.md)).

| Kind | Where | Run |
|---|---|---|
| Rust unit | `#[cfg(test)] mod tests` next to the code | `make test-unit` |
| Rust integration | `tests/*.rs`, harness `tests/common/` | `make test-integration` |
| Frontend | `frontend/src/**/*.test.ts` (Vitest, jsdom) | `make test-frontend` |

Integration harness: `TestDb::new()` connects to `TEST_DATABASE_URL`, creates a unique schema
(`test_<pid>_<nanos>_<n>`), runs every migration into it (`up_locked`; `TestDb::empty()` skips that) with that schema as `search_path`
(a session `SET` by sea-orm on connect: tests only, production runs in the default schema), and
drops it on `Drop`, also when the test panics (first terminating the sessions that still hold locks in
it: a current-thread test blocks its runtime in `Drop`, so a pooled connection after a rolled-back
transaction is never returned; a failed drop is printed to stderr). The first `TestDb` of a process drops
`test_*` schemas older than 1 h (the name's `<nanos>`), left by killed runs; `make test-db-clean` drops all.
Tests run in parallel; without Postgres they fail with a pointer to `.env.example`, never skip.
The 2 document extraction slots are process-wide (`attachments::extract`), so all tests of one binary share
them: `TestDb` raises their wait from 10 s to 300 s (`extract::set_slot_wait`), so under load a test's
upload or fetched PDF queues behind the others' PDFs instead of failing `503 busy`; the limit and the busy
answer are the unit test of `extract`. Other runs (another checkout, another binary) share the test
database, so a catalog check (`pg_class`, `information_schema`) names the test's own schema
(`current_schema()`) and a wall-clock bound becomes the thread's CPU time (the converter's amplification
tests: `/proc/thread-self/schedstat`).
`TestDb::app()` gives the full router; tests that never touch the database use `common::app_without_db()`
(lazy pool to a closed port, no schema). `common::get` / `common::send` send one request through the router in-process.
`TestDb::scalar::<T>(sql)` (the first column of the one row), `row` and `rows` (`common/sql.rs`) read the
schema below the API. `common::ctx::Ctx` is the core of the binaries' `Ctx` (a schema, the router and a `Fixture`
space; `call` as its editor, `json`: `GET` → 200 JSON): `domain` and `mcp` add their helpers to it, `ingest` and
`shares` wrap it (`Deref`), `sharing` (two spaces) uses its `call` / `ok_json`.

Phase 2 tests live in one binary, `tests/access/` (one link step): `common::request::req` sends a request
with `Host` and a session cookie (+ the page's `Origin` on mutations) or a Bearer token; `common::seed`
creates spaces (with encrypted OIDC / SMTP settings under the test key `common::key()`), users with or
without a role, sessions and tokens, and `Fixture` a space with one member per role, an outsider (logged
in, no role) and tokens; `common::oidc::OidcMock::start(slug)` is an in-process OpenID provider on
127.0.0.1 for one space (its own client id / secret and redirect URI; discovery, JWKS, a token endpoint
checking client secret + redirect URI + PKCE, ES256 ID tokens with keys generated per run; extra JWKS keys,
key rotation, raw tokens, JWKS and discovery fetch counts, a discovery outage, a second space's redirect URI
for one issuer in two spaces); `TestDb::app_strict` runs with private endpoints refused, `TestDb::app_on`
on another public URL (https); `common::mail::Captured` records the mails of spaces with SMTP
instead of sending (`TestDb::app_with_mail`); `common::logs::capture` records log output. `roles.rs` asserts
the access decision of every space route for every kind of caller in one table (cells run concurrently
through `futures`' `buffer_unordered`; each allowed write gets a fresh space, the other cells of a route
share one), and that every OpenAPI
operation is in it or in its list of non-space routes; `oidc.rs` covers rejected ID tokens, `isolation.rs`
two spaces with two providers (no cookie, pending login or ID token of one works on the other) and one
issuer shared by two spaces, `policy.rs` the access modes, `idp.rs` the IdP role mapping, `idp_tokens.rs`
API tokens in `idp` mode, `settings.rs` the write-only settings, `grants.rs` what a demotion / removal
revokes, `cli.rs` creation and recovery (owner grants too), `hardening.rs` the egress rule, the `__Host-`
cookie, undecryptable secrets and the OIDC client cache. The role table's phase 2 rows (members, invitations,
tokens, settings) are in `roles_space.rs`, its phase 3 rows (every content route, with a tag, topic, page,
review, analysis and news item seeded per space) in `roles_domain.rs`, its phase 8 rows (the attachment routes,
the router with an `fs` storage, a text attachment marked extracted with one figure per space) in
`roles_attachments.rs`.

Phase 3 tests are the binary `tests/domain/` (`Ctx`: the core `common::ctx::Ctx` — a schema, the router and a
`Fixture` space; requests as its editor): `topics.rs` (tree CRUD, cycles, depth, delete rules), `sources.rs` (relevance per exact
domain, the defaults without a record, list filter), `news.rs` (canonical dedup, ignore rule, triage, status changes, filters), `analyses.rs` (merge
upsert, links, supersede / restore, filters), `merge.rs` (per kind: omitted kept, `null` cleared / reset,
`[]` emptied, required on create; the triage with `status`; no version for an unchanged page / review),
`skills.rs` (CRUD, validation, the list without bodies, the 200 cap also under parallel creates, isolation), `skill_versions.rs` (phase 13: a version per changed text, none for a no-op, a token as author, list / detail, restore and its no-op, cascade on delete, viewers refused), `page_restore.rs` (phase 13: page and review restore — new version, author, kept title / tags, no-op, 404s, viewers refused),
`links.rs` (rows replaced on rewrite, `link_unknown` warnings, backlinks of every target kind, deletes of
sources, a target created later, the URL → news mapping, space isolation), `links_keys.rs` (a topic and its
review as two targets of one text, trailing `/` and case, repeated links), `pages.rs` (versions, no-op writes, staleness, review, work
queue), `search.rs` (diacritics, snippets, filters, ranking), `tags.rs` (tag CRUD, unknown tags dropped with
warnings on every kind, a deleted tag gone from reads with the arrays untouched), `tag_filters.rs` (`tag=` on
news / analyses / search, keywords in full-text search, tags across spaces), `access.rs` (space isolation, viewer / token
roles), `races.rs` (concurrent writers: news status vs analysis linking, topic / news deletes vs the
writers referencing them, tag upsert vs delete, a domain-wide refetch vs analyses marking the same news),
`row_locks.rs` (writes of other rows do not wait for a held row or the space row, same-key upserts converge
on one row, topic deletes leave no link, concurrent moves / supersedes build no cycle, cap races admit one,
page versions stay sequential, concurrent ingests store each entry once), `caps.rs` (the 1000 topics / 500 tags per
space and 100 overview pages per topic: refused beyond, existing ones writable, parallel creates admit one, a new
tag waits for the space row; the topic detail lists pages without bodies).
Phase 4 tests are the binary `tests/ingest/` (`Ctx`: the core `common::ctx::Ctx`, a `Fetcher`
and `server::Server`, an in-process axum server on 127.0.0.1 serving RSS / Atom / RSS 1.0, ETag + 304, a
redirect chain, a failing, a slow, an oversized and a gzip-bomb feed, articles, a PDF, a markdown answer,
a heavy page, a feed with full content and an entry bomb — `pages.rs`): `feeds.rs` (upsert / validation / delete keeping
news / the egress rule and ports with the flag off / isolation / 200 per space), `poll.rs` (formats,
conditional GET, redirects, backoff, limits, an entry bomb refused with backoff, timeouts, dedup by GUID and canonical URL, ignore rule, triage
order), `articles.rs` (ok / failed, refetch, lease recovery, markdown answers and `Accept`, processing
timeout), `ignored.rs` (an ignored item's article `skipped` and never claimed, a running fetch discarded,
`pending` again on a restore or an analysis link, the refetch refused, the database check; its migration:
`tests/migration_article_skipped.rs`, rolled back and forth), `content.rs` (the
`articles` setting), `claims.rs` (`SKIP LOCKED`: two claimers get disjoint
feeds; leases vs interval change and poll-now; fairness across spaces; the worker drain; an article claimed 3
times without a result fails `processing interrupted`, a stored one resets its attempts), `sites.rs` (source
records at fetch time against `site_pages.rs`: selectors, include miss, `.md` variant, its skips and
fallbacks, headers seen by the server, fetching disabled or `ignore`), `sites_api.rs` (records, validation,
the 500 cap, the domain-wide refetch of the exact domain, space isolation), `media.rs` / `media_limits.rs`
(the image proxy against `media_pages.rs`: registration, serving, the signature check; a feed with too many
images refused and disabled, the size cap after the rewrite, raw HTML and nested images, a refused redirect,
`no-store` failures), `media_store.rs` (phase 8, `images: store` with a per-test `fs` storage
under Cargo's `target/tmp` — `common::scratch::Scratch`, `Ctx::app_stored`: queued at registration, stored by the
worker — one blob for three URLs of equal bytes —, svg / HTML / oversize recorded `failed`, served from the
storage with `ETag` and `304` and no upstream request (the test server's image hit counter), a missing
object served through the proxy and stored again, `store` without a storage = proxy, switching a source to
`store` queues registered and failed images), `attachments.rs` (upload typed by the bytes — text and HTML kept as
markdown, an image stored, the rest `unsupported_type` — and deduplicated, limits incl. the 1000 cap, an image's
download headers, a document's `410`, the metadata merge, delete + GC, the removed file routes), `attachments_api.rs`
(links and backlinks, list filters and search, `from-url` incl. an HTML page's links — also behind a redirect —, a
`text/html` answer without an HTML start, a failed extraction and the egress rule), `attachments_legacy.rs` (a legacy
`failed` PDF extracted in place by an upload or a fetched article of its bytes; a failing retry leaves it), `attachments_pdf.rs` (pdfium from `make pdfium`, the fixture `tests/fixtures/report.pdf`: markdown +
figures served, no blob of the PDF, dedup; a corrupt PDF, 301 pages, a page over the area cap, empty pages refused
with nothing created; an unwritable temp dir → `503`), `pdf_child.rs` (the extraction's child process: a
16 MP image past a 64 MiB cap is `processing failed`, a 500 ms timeout kills and reaps the child and removes
its file), `attachments_limits.rs` (the stale temp file sweep, equal bytes
and the cap under concurrent uploads), `pdf_articles.rs` (the article fetcher's PDFs against `pdf_pages.rs`: extracted
at once, one attachment shared by two articles, a failed one failing its article with nothing created, the 50 MiB / 5
MiB caps, without a storage, refetch, delete), `blob_gc.rs` (object ages through file modification times:
unreferenced old rows and objects without a row deleted, referenced / young / foreign kept, a deleted
space's objects, `--dry-run`, the `jobs` lease, a row held by a writer skipped, an object the storage fails to delete — a read-only
directory — counted and kept while the run deletes the others), `article_links.rs` (a fetched article drops the links of the text it replaces). The role table has the feed,
refetch and sources routes. `tests/storage.rs` (no database) covers the `fs` backend: put / get / delete / list, modification times,
keys that cannot escape. `tests/db_limits.rs`: the server's pool has the `statement_timeout`, the migrations' none, a
statement cut off by it is `503 unavailable`; the request and header-read timeouts are the unit tests of `server.rs` (a
real listener). `tests/migration.rs` also runs two migrations concurrently on an empty schema (each
migration applied once), injects a failing last migration (`up_locked_with`: nothing of the run is left, not even
`seaql_migrations`), rolls the domain, ingest, sources, MCP, media, links, blobs and attachments migrations back and
forth (a `store` source becomes `proxy`, a `pdf` article source `null`) and checks that the sources migration keeps the phase 3 relevance rows. `src/layering/` (unit tests) checks
the layering rule over the sources, that `ingest::convert` stays self-contained (`layering/converter.rs`) and
that reads across spaces go through `sharing::scope` only (`layering/sharing.rs`).
Phase 9 tests are the binary `tests/shares/` (`Ctx`: the core `common::ctx::Ctx` — requests as its viewer —, an `fs` storage and the router
with the stub renderer; `stub.rs`: an in-process server on 127.0.0.1 serving images and standing in for
mdcast-server — `/v1/render` with the 409 blob negotiation, `/v1/blobs`, a failure switch): `api.rs`
(snapshots: record links as text, media and figures frozen, external / unreadable images as alt text with
warnings; every kind; refresh under the same token and `origin_gone`; the expiry merge, expired 404 and
the cleanup's purge; revoke and the GC keeping referenced blobs; the 1000 cap; space isolation),
`public.rs` (the page escaped with its CSP / `noindex` / cs labels, unknown and expired links, base host
only and never the SPA, images cached for good, `last_used_at`), `pdf.rs` (rendered once and kept with its
asset, concurrent first downloads store one document, a refresh drops it, the export stores nothing, `503
pdf_unavailable` without detail and without a renderer, a private mdcast URL without the private-endpoints
flag). The role table's phase 9 rows are `roles_shares.rs`.
Phase 10 tests: `tests/domain/series.rs` (CRUD and merge, topic links and the topic views, the 1000 / 1 000 000 caps,
points upsert and period delete, isolation), `tests/domain/series_links.rs` (create-only `POST /api/series` and its
`409 exists`, topic link / unlink one at a time, the last point in the list and on topics), `tests/domain/series_reads.rs` (day / week / month buckets with every `fn`,
`limit`, queries with the points they rest on, concurrent point writes keeping `point_count` exact), `tests/domain/render.rs` (`POST /api/render`: charts of the
space's series, error boxes with `X-Render-Status`, the chart cache per space dropped by series writes, sanitized mermaid, the SPA's CSP),
`tests/mermaid.rs` (no database: the child process renders, the known blow-ups refused or stopped by the memory / CPU /
output / wall-clock limits within bounded time, the negative cache), `tests/shares/blocks.rs` (blocks frozen as SVG images
served `image/svg+xml`, `render_failed`, a temporary failure → `503 render_busy` with nothing stored, the share PDF's and the
export's `.svg` assets), `tests/mcp/series.rs` (the series tools equal REST, `delete_points` / `remove_series` behind the switch),
`tests/migration_series.rs` (the series migration rolled back, non-finite values refused by the table; the OHLCV migration: a partial OHLC and a negative volume refused, rolled back keeping the points; `pinned` unset by default, rolled back keeping the series; phase 13: `polarity` `neutral` for existing series, other values refused, rolled back); phase 12 A: `tests/domain/series_ohlcv.rs` (OHLCV written whole and validated, reads by field, a week's candle, `gap_pct` / `gap_max` / `gaps`, gaps of extreme values, chart field paths), `tests/domain/series_snapshot.rs` (the snapshot's changes — 1d only from a point ≤ 5 days old —, rounded values, 52-week range, volume ratio and gap, a `%` series in percentage points with its last change, the topic / series filters, the reserved slug), `tests/mcp/series.rs` (`series_snapshot`'s table and JSON, `polarity` through `upsert_series` and its `Rise` column); phase 12 C: `tests/domain/series_markets.rs` (`pinned` merged and filtered, `polarity` merged — default, `null` → neutral, a bad value refused — and in the snapshot rows, row topics, `spark` = the last value of each week, the snapshot cache kept until a write, `overview` reserved); `tests/migration_markdown.rs` (#13's data migration: an `ok` PDF loses its file, a pending one fails with its news, legacy files and images keep theirs; `news.article_attempts` added and dropped); the role table rows in `roles_series.rs`.
Unit tests: the period grammar, a write's points, `auto_bucket`, the series merge and query values, the chart block parser,
ticks and labels, the chart snapshots, the sanitizer's XSS vectors (`render/sanitize/tests.rs`), fences, the cache, the mermaid pre-checks, child outcomes and negative cache.
Phase 11 tests (`tests/sharing/`, `tests/mcp/shared.rs`, `tests/migration_sharing.rs`, `roles_sharing.rs`, unit
tests): [`architecture/sharing.md`](sharing.md#tests). Phase 15 (shared news): `tests/sharing/news.rs`,
`tests/mcp/shared.rs` (`list_news` / `get_news` with `space`), `tests/migration_share_news.rs`, the role rows
`roles_sharing.rs`, unit tests `sharing/public/news.rs`, `sharing/public/html_tests.rs` (the index's link).
The public HTML kit (`public_html/`): unit tests of the labels and `Lang::from_headers` (`lang.rs`), the
description (`markdown.rs`), the style's CSP hash and the document head (`mod.rs`); the share page and the
`/p/` pages keep theirs (`shares/html_tests.rs`, `sharing/public/*_tests.rs`).
Phase 14 A tests: `tests/domain/digests.rs` (the merge upsert by run in any RFC 3339 form, validation, the
list newest first with `from` / `to` / `limit`, delete, the markets table frozen at each write and kept
otherwise, an older stored table passed through as written, the `refs` a digest keeps of its images and charts,
concurrent writes of one run → one `201`, one digest, one link row per target),
`tests/domain/digest_links.rs` (pages with the version written — a version of another page refused, the current
one by default, `current: false` after a page write —, analyses, series, the body's links: resolved, backlinks
of every target incl. series, kept / emptied by a merge, gone targets without titles, the links gone with the
digest; `/digests/{run}` as a link target; search; isolation), `tests/sharing/digests.rs` (a follower's reads
with shared links only, search and charts of a followed space; the public pages, blocks, sitemap),
`tests/mcp/digests.rs` (the three tools equal REST, `space`, no remove tool), `tests/migration_digests.rs` (the
checks, the cascade of link rows, rolled back and forth), the role rows `roles_digests.rs`. Unit tests: `run`
parsing and keys, the merge and the link lists (`digests/input.rs`), `/digests/{run}` links
(`links/extract.rs`), the public digest pages incl. an older table shape (`sharing/public/digests_tests.rs`), a text's references
(`sharing/read/media.rs`).
Phase 14 B tests: the binary `tests/feeds/` — `tokens.rs` (the lifecycle: the secret and the feed URLs once, only
the digest stored, a member's own list / an admin's all, last use, revoke own / an admin any, people only, the
name rules, 20 per member; a token dying with its member: removed, left, a user row without a role),
`access.rs` (one identical 404 for no / a malformed / an unknown / an API / another space's token, a path or host of
another space, the base host, a token one character off; feed tokens refused by `/api`; the per-token rate limit
→ 429 with `Retry-After`), `content.rs` (the Atom document parsed as XML: the required elements, entries newest
first with the full HTML — absolute links, raw HTML as text, inline SVG, code blocks kept, the structured links
and the frozen markets table —, no token in it, no other space's digest, Czech labels; the widget JSON empty and
filled); `tests/access/idp.rs` (an `idp` login without a role deletes the feed tokens, a demotion keeps
them), `tests/migration_feed_tokens.rs` (checks, the same-space member key cascading, rolled back and forth),
the role rows in `roles_digests.rs`. Unit tests: the token shapes (`token.rs`), whose tokens a role sees
(`space/service/feed_tokens.rs`), the Atom document and its escaping (`feeds/atom.rs`), the entry HTML and its
links (`feeds/entry.rs`), the widget (`feeds/widget.rs`), the bucket (`feeds/limit.rs`), the URLs (`feeds/mod.rs`);
the view `frontend/src/views/space/FeedTokensView.test.ts`.
Phase 5 MCP tests are the binary `tests/mcp/` (`Ctx`, `Client`: JSON-RPC `POST /api/mcp` with a token or
session; `ok` checks every result against the tool's output schema with `jsonschema`): `access.rs`
(initialize, `tools/list` per role / credential and with the remove switch, hidden tools = unknown tools, 401
/ 404 / CSRF / 405, space isolation), `attachments.rs` (`get_attachment` = the REST view, the markdown in windows, the only attachment tool), `links.rs` (the get tools' backlinks and linked news,
the upserts' `link_unknown` warnings), `tools.rs` (every tool once, reads equal the REST responses, error
bodies, unknown arguments, protocol errors, merge), `skills.rs` (phase 13: `upsert_skill` creates, merges, versions, validates; hidden from viewers). `tests/migration_skills.rs`: the seeded version per existing skill (unknown author), the deferred foreign key, rolled back and forth; `tests/access/roles_versions.rs`: the role rows of the version routes. `src/mcp/tests.rs`: unique names, descriptions, the
schemas valid JSON Schema.
