# Analysis — architecture

State after phase 11: auth + spaces (each with its own OIDC provider, SMTP and access policy), the domain
core, ingest (feeds, poller, article fetcher), sources, MCP, the UI, media (blob storage, attachments), shares
and export, time series with charts and diagrams, public and shared spaces
([`architecture/sharing.md`](architecture/sharing.md)). Each phase's scope and the decisions:
[`plan.md`](plan.md) → Phases; the HTTP routes, access model and role rules: [`api.md`](api.md).

## Overview

One Rust binary (`analysis`) serves a JSON API under `/api` and the Vue SPA, which is embedded in the
binary, on every other path. State lives in PostgreSQL 17 (SeaORM). The system never calls an LLM.

```
analysis serve    migrate, then HTTP on ANALYSIS__LISTEN until SIGTERM / SIGINT (drains ≤ 25 s)
analysis migrate  apply pending migrations and exit (k8s Job / init container)
analysis openapi  print the OpenAPI document (source of the frontend's wire types)
analysis space create <slug> --name <name> --owner-email <email>
                  --oidc-issuer <url> --oidc-client-id <id> (--oidc-client-secret <s> | --oidc-client-secret-stdin
                  | env OIDC_CLIENT_SECRET) [--skip-oidc-check]
                  create a space with its OIDC provider (discovery checked) and a pending owner grant
analysis space oidc set <slug> --issuer … --client-id … (--client-secret … | --client-secret-stdin) [--skip-oidc-check]
analysis space owner add <slug> --email <email> | owner list <slug> | owner revoke <slug> --email <email>
analysis space mode set <slug> --mode invite-only|open|idp [--default-role viewer|editor] [--allowed-domain <d>]…
analysis space connector-key set <slug> fred|arad|tiingo|twelvedata --stdin | unset <slug> <p> | list <slug>
analysis space list | analysis space delete <slug> --yes
analysis gc [--dry-run]  delete the blobs nothing references (as the daily run; needs the database and storage
                  settings, runs pending migrations first); --dry-run only counts
```

`space` commands need `ANALYSIS__DATABASE_URL`, `ANALYSIS__PUBLIC_URL` (for the URLs they print) and
`ANALYSIS__SECRET_KEY` (and honour `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` for the issuer); they run pending
migrations first. No HTTP route creates a space. The `oidc-` prefixed flag names are aliases of the plain ones
in both commands. `--client-secret-stdin` prompts without echo when stdin is a terminal, else reads one line.

### Recovery (no local passwords: SSO + CLI only)

- **Broken provider configuration** (wrong issuer / client, provider moved): `analysis space oidc set <slug>
  --issuer … --client-id … --client-secret-stdin`. A new issuer means new identities: users of the old one
  keep their rows and roles but cannot log in again, and their open sessions end at once (the settings UI
  does the same); give the new owner a grant (next point).
- **Nobody can act as owner** (owners left the IdP, issuer changed): `analysis space owner add <slug> --email
  …` — the next login of that space with this e-mail, verified by the provider, within 7 days becomes owner
  (adding it again renews it; `owner list` shows the pending grants and their expiry, `owner revoke` deletes
  one). In `idp` mode this is break-glass for one login; the next login re-syncs the role from the `roles`
  claim.
- **Misconfigured access policy** (e.g. `idp` mode but the IdP sends no `roles`, so nobody has access):
  `analysis space mode set <slug> --mode invite-only`, then an owner grant if needed.
- **Lost `ANALYSIS__SECRET_KEY`**: the stored OIDC client secrets and SMTP URLs cannot be decrypted: login
  and the SMTP test answer `503 unavailable` and each failure logs an ERROR naming the space and the field
  (`oidc_client_secret` / `smtp_url`, never a value); invitation mails are skipped. Set a new key and
  re-enter each space's secret with `space oidc set`; SMTP in the settings UI. Key rotation is not supported
  otherwise.

## Backend (`src/`)

| Module | Role |
|---|---|
| `main.rs` | clap CLI (`main/space.rs`: the `space …` arguments and their dispatch, binary-only), tracing setup, `serve` / `migrate` / `openapi` / `space …` / `gc` / the hidden `render-mermaid` (one diagram under hard limits, dispatched before the Tokio runtime starts: its threads would count against the address-space limit); `serve` also spawns the cleanup task, the ingest workers and the series sync loops, and with a blob storage the image store worker, the temp directory's probe and sweep (`ANALYSIS__TEMP_DIR`: the PDF extraction's copies) and the blob GC |
| `shutdown.rs` | SIGINT / SIGTERM, graceful drain capped at 25 s (under k8s' 30 s grace period) |
| `config/` | `ANALYSIS__*` env → `Config` (`serve`) / `CliConfig` (`space`), validated at start, every problem reported at once; `Secret` redacts credentials in `Debug` |
| `crypto.rs` | `SecretKey` (`ANALYSIS__SECRET_KEY`, redacted in `Debug`): AES-256-GCM of the spaces' secrets, random nonce per value, stored `nonce ‖ ciphertext ‖ tag`, associated data = space id + field name (a connector key's: + its provider); `open_space_secret`: a failed decrypt → ERROR log (space, field) + 503 |
| `egress.rs` | SSRF rule for member-controlled endpoints (OIDC provider, SMTP; feeds and articles: `fetch_url_allowed`, http too, ports 80 / 443 / 8080 / 8443): https only, no loopback / private / link-local / CGNAT / ULA / site-local / reserved / benchmarking / unspecified / multicast / local NAT64 / Teredo `2001::/32` (IPv6 forms embedding IPv4 — mapped, compatible, NAT64, 6to4 — judged by the embedded address) — IP literals checked before connecting, names through `PublicResolver` (the DNS resolver of the OIDC client and the fetcher), the SMTP host resolved and checked before its transport is built; all of it off with `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` |
| `db.rs` | connection pool options (size 10, 5 s connect / acquire timeout) |
| `app.rs` | `AppState` (db, hosts, secret key, per-space OIDC client cache, the private-endpoints flag, the ingest `Fetcher`, the image proxy's `media_slots`, the blob `storage` if configured, `uploads` (3 attachment uploads / downloads buffered at once), the mdcast `pdf` renderer if configured, `render` (the chart / mermaid renderer with its cache), `series_sync` (the connectors' paced HTTP and base URLs), `share_pdf_failures` (share snapshots whose PDF failed lately), test mail override), top-level router: probes on any host, every other `/api` route behind `auth::layer`; the public shares `/s/{token}…` (base host only, `shares::public`); the public spaces' pages `/p/{space}/…` (base host only, `sharing::public`); fallbacks (JSON 404 / 405 under `/api`, else SPA for `GET`/`HEAD`), hardening headers on every response (`X-Frame-Options: DENY`, CSP `frame-ancestors 'none'; img-src 'self' data:; script-src 'self'; object-src 'none'; base-uri 'self'` unless the route set a stricter one, `nosniff`, `Referrer-Policy: same-origin`), request tracing (invitation and share tokens redacted from the path), default log filter |
| `error.rs` | `AppError` → `{"code": "...", "fields"?}` (`bad_request` 400, `unauthenticated` 401, `forbidden` 403, `not_found` 404, `method_not_allowed` 405, rule codes 409, `file_deleted` 410, `validation` 422, `media_unavailable` 502, `unavailable` / `busy` / `pdf_unavailable` (`ServiceDown`: an optional service, its cause logged) 503, `internal` 500); causes only logged (`into_body`, also the MCP tool errors); a 401 carries `WWW-Authenticate: Bearer`. Safety net for database errors: SQLSTATE 23503 / 23505 and `RecordNotUpdated` (the row vanished under an update) → 409 `conflict`, 40P01 / 40001 → 503 `busy` (also through `anyhow` context) |
| `patch.rs` | `Patch<T>` (`Missing` / `Null` / `Value`): one field of a partial write — every upsert input field (`#[serde(default)]`, OpenAPI `T \| null`, not required) — and its merge helpers (`or_default`, `or_keep`, `or_empty`, `required`); the merge semantics: [`api/domain.md`](api/domain.md#merge-writes) |
| `extract.rs` | `Body<T>` (JSON body, bad → 400 JSON, a field the input does not have (`deny_unknown_fields`) → 422 `unknown`; `from_value` is shared with the MCP arguments), `Params<T>` (query string, bad → 400 JSON), path ids, text / e-mail validation |
| `host.rs` | host classification (`Site::Base` / `Site::Space(slug)` / unknown), origins, CSRF `Origin` check (own space origin only), `return_to` validation (a path on the space host) |
| `token.rs` | random tokens, SHA-256 digests, constant-time comparison, PKCE challenge, API token format `an_{prefix}_{secret}` |
| `auth/` | `layer` (host → `Site`; on a space host Bearer / cookie of that space → `Auth`, CSRF, session refresh cookie; the base host has no credentials), `CurrentUser` / `SpaceHost` extractors; `session` (the cookies, pure: host-only session cookie — `__Host-analysis_session` on https, `analysis_session` on http —, 30-day sliding expiry or 24 h absolute in `idp` mode; the `analysis_login` cookie binding a login to its browser), `service` (session create / lookup — valid only for a user of the space's current issuer — / end, the database side of a login: pending login, user upsert, access policy, session in one transaction), `repo` (sessions, pending logins), `oidc` (`OidcConfig`, issuer rule, discovery with its endpoints checked by `egress`, discovery / JWKS cached 1 h, a failed discovery cached 60 s, code + PKCE exchange, ID token verification against JWKS: issuer, audience / `azp`, `exp`, `nbf`, nonce), `claims` (the ID token claims incl. `roles`, the `azp` rule), `clients` (one `Oidc` per space, cached and rebuilt when the space row's settings differ — also after a change on another replica; an entry is evicted when its slug is looked up and missing, or taken by another space), `routes` (login, callback, logout, me, context) |
| `space/` | pure rules: `slug`, `role`, `access` (access modes, the role a login gets, `idp` role mapping, domain list); `scope` (`SpaceScope` + `Viewer` / `Editor` / `Admin` / `Owner` extractors — the only way a handler gets a space id — and `UserViewer` / `UserAdmin` / `UserOwner`, which also refuse API tokens: management is for people); `repo/` (spaces, `users`, `invitations`, `tokens`, `grants` = owner grants, `connector_keys`); `service/` (scope lookup, `update` (name, `mcp_remove_tools`: a merge) / delete, `members`, `invitations`, `tokens` incl. Bearer authentication, `settings`, `login` = owner grant + policy applied at login, `admin` = the CLI's operations, `connector_keys` = the series connectors' encrypted API keys); `routes/` (`PUT` / `DELETE /api/space`, `members`, `invitations`, `tokens`, `settings`); `cli` (flag validation and output of `analysis space …`, over `service::admin`; `connector-key set` / `unset` / `list`) |
| `domain/` | the content of a space ([`api/domain.md`](api/domain.md)); per module `repo` (data access), `service` (the rules, validation and transactions: functions over a connection + space id) and thin `routes` (which the MCP tools call), the module root holds its types and pure rules: `feeds` (CRUD: upsert by URL, the URL / interval rules; the workers are `ingest`), `tags` (CRUD; `soft`: soft references — `service::keep` drops unknown slugs at write with a `Warning`, `service::merge` the tags of a partial write, `Lookup` / `repo::live_slugs` resolve stored arrays at read, `service::filter` checks a `tag=` filter; `Saved<T>` = a record + `warnings`), `topics` (+ `tree`: depth / cycle rules in memory), `sources` (one record per exact domain: relevance + fetcher settings + `images`; merge upsert (`SourceInput` over the stored `SourceSettings`), `validate`: selector / header validation, `rules`: `SiteRules` (`fetches()`: not disabled, not `ignore`) + `Sites` (the exact-domain map a poll uses); a domain without a record gets the defaults; `repo::queue_refetch`: the domain-wide refetch in one `UPDATE` over rows locked in id order), `news` (`input`: the upsert and triage inputs; `service::triage`: topics, tags and status in one transaction — the status route is the triage with only `status`; `service::ingest`: a feed's items — dedup by `(feed, guid)` and canonical URL, also against a concurrent writer (`ON CONFLICT DO NOTHING`), the ignore rule, the articles' images (`media`; a batch over 1000 image URLs is refused: `too_many_images`) —, `refetch`, the list filters incl. `feed` / `domain`), `analyses` (`service/write`: upsert / delete + supersede bookkeeping, `service/read`: view and list), `links` (internal links between records, [`api/domain.md`](api/domain.md#links): `extract` (pure: a markdown text's record paths, malformed ones and external URLs, via `pulldown_cmark`), `service::replace` (a record's rows replaced in its write's transaction when its texts changed, `link_unknown` warnings), `backlinks` / `linked_news` / `info` (the `LinkInfo` fields the analysis, news and page views flatten in; the topic view has backlinks and its description's `cross_links`)), `pages` (overview pages and reviews + versions), `skills` (procedures the agent loads: CRUD, ≤ 200 per space), `series` (phase 10, [`api/series.md`](api/series.md): series keyed by slug + M:N topics, ≤ 1000 per space; points with optional OHLCV (phase 12); `period` (pure: the time grammar — RFC 3339, dates, `now`, `-30d` / `-6m` / `-1y` —, inclusive `Period`), `points` (pure: a write's points sorted / deduplicated / validated incl. the OHLC rules, `Read` (field, bucket, fn), the chart's `auto_bucket`), `field` (pure: `PointField`, field paths `slug.field`), `query` (pure: the query DTOs, `compute`), `snapshot` (pure: the snapshot DTOs, changes in % or percentage points, the markdown table, `Horizons`), `connector` (the stored connector read back, `SyncState`, the sync DTOs), `sync/` (phase 12: the worker loops per provider, the manual start; `http`: the `Fetcher` behind a gate and pause per provider), `repo/` (`mod`: series rows, topic links; `points`: the upsert of all five columns, period delete, raw / `date_trunc` bucketed reads of one field (a bucket's candle), the span and the picked points of a query; `point_count` moved under the series row's lock; `gaps`: `gap_pct` derived with `lag` in `numeric`, the largest / those over a threshold; `snapshot`: the summary of ≤ 50 series in one statement; `sync`: the connector columns, the leased claims, the record under the lease, the failed series), `service/` (`mod`: list, view, merge upsert, delete; `points`: write ≤ 10 000 / ≤ 1 000 000 per series, delete, read; `query`: one number of a field, `gap_max`, `gaps`; `snapshot`: the filters, the rows; `sync`: the connector merge, the claims, one run — key, fetch, points, record)), `staleness` (one set-based SQL query: join + `GROUP BY`; work queue), `search`; every upsert merges its input over the row it locked (`*Input::merge` → the validated fields, pure); shared: `kinds` (the text enums), `urls` (domain normalization, canonical URLs), `validate` (slugs, keywords, texts, URL / list size caps), `paging` (`Page`, `Paged`), `UPSERT_ATTEMPTS`; concurrency by row locks and unique keys: [Concurrency](architecture/data.md#concurrency) |
| `mcp/` | the MCP server `POST /api/mcp` ([`api/mcp.md`](api/mcp.md)), a route layer: `mod` (`serve`: the scope (viewer+) and the space's switches (`mcp_remove_tools`, `mcp_output_schemas`) resolved once — `scope::resolve_with_space` —, then `rmcp`'s Streamable HTTP service, stateless (`NeverSessionManager`, a fresh server per request) with JSON responses; `ServerHandler`: instructions, `tools/list` filtered by role + switch (output schemas only with `mcp_output_schemas`), `tools/call` (a hidden tool = an unknown tool, unknown arguments → `validation`)), `catalog/` (the tools, one table in `tools.rs`: name, `Access` (read / write / remove), description, key arguments, the REST `operationId`), `build` (every `Tool` built once — schemas, annotations — and trimmed per request; `output_schema` for the tests), `schema` (input / output JSON Schemas from the OpenAPI document: keys + the operation's query parameters / body properties; the `200` body without descriptions; components as `$defs`), `dispatch` (a call → the REST handler of the same operation with extractors built from the arguments — `Need::checked` re-checks the role —, so results are the REST DTOs and errors the REST bodies) |
| `entity/` | SeaORM entities, one per table (generated `tsv` columns are not mapped); named only by repositories, which re-export the row types (`SpaceModel`, `UserModel`, `TopicModel`, …) |
| `repo_util.rs` | for repositories only: the raw SQL statement builder (`Sql`: numbered binds, pagination), the recursive topic subtree |
| `mail.rs` | `Mailer` trait, SMTP (lettre) built per send from the space's decrypted settings after the egress check of its host, bilingual invitation and test texts, send in a spawned task |
| `ingest/` | the feed and article workers ([Ingest](architecture/ingest.md)): `mod` (the tasks, `drain`: claim one item per free slot, `off_runtime`: blocking work under a timeout, holding the item's slot), `fetch` (the egress-guarded HTTP client — no cookies, no `Referer`: limits, timeouts, feed / article slots, redirects, conditional GET; `fetch/content`: charset, article formats; `fetch/lines`: a large text streamed, only the wanted lines kept), `parse` (feed-rs → `news::FeedItem`, the `articles` setting), `convert` (the self-contained streaming HTML / markdown / text → safe markdown converter, a crate candidate: `emit` the markdown writer, `html` + `tokens` + `tags` the tokenizer side, `select` the CSS selector subset and its streaming matcher, `markdown` the pulldown-cmark side, `plain` plain text for titles, `escape`, `images` the post-pass rewriting a markdown text's images one by one; see [Converter](architecture/ingest.md#converter)), `markdown` (ingest's limits for articles, summaries and titles; the cut marks), `poll` (poll a feed, poll-now, the worker drain; a refused batch disables the feed), `articles` (claim, the site's settings, the `.md` variant, fetch, the images rewritten, store + media registered in one transaction; a PDF answer — by its signature, up to 50 MiB — extracted at once into an attachment (markdown only), the article then `ok` with its markdown), `repo` (the fair `SKIP LOCKED` claims, leases and result writes, database time) |
| `connectors/` | phase 12, self-contained ([`api/series.md`](api/series.md#connectors), [Ingest](architecture/ingest.md)): the kinds, providers and transforms (`kind`), `params` (validation per kind), the adapters with their fixed URLs (`cnb`, `csu`, `ecb`, `fred`, `arad`, `tiingo`, `twelvedata`) over the `Http` trait the app implements, `delimited` (the shared CSV / pipe parser: quotes, decimal comma, date forms), `transform` (`yoy_pct`), `schedule` (23:30 Europe/Prague, EU summer time), `fetch` (window, transform, one point per day) |
| `cleanup/` | hourly purge of expired sessions, pending logins, invitations, owner grants (7 days) and expired shares (`shares::service::purge_expired`); `repo`: the deletes |
| `shares/` | phase 9 ([`api/shares.md`](api/shares.md)): `mod` (wire types, `MAX_SHARES` 1000, `MAX_IMAGES` 100, `MAX_IMAGE_BYTES` 50 MiB), `snapshot` (pure: a record text made public — `plan` reads links and images once, `Plan::apply` writes non-`http(s)`/`mailto` links as their label (an autolink's escaped) and each image frozen or as its alt text, `settle` re-reads the text until only the frozen images remain; raw HTML defused; share-local `img/{sha256}.{ext}`; `safe_url`: a URL safe inside `<…>`), `html` (pure: the public page — pulldown-cmark with raw HTML escaped, safe links, only frozen images, inline CSS by hash in its CSP, cs / en labels by `Accept-Language`, OG description), `repo` (shares, their images and documents, every lookup unless expired, `touch` once a minute, the expired purge), `service/` (`mod`: create under the space row (cap), refresh, the expiry merge, revoke, list; `origin`: a record's current title / text / source by kind and key; `freeze`: the text's chart / mermaid blocks drawn through `render` and frozen as `img/{sha256}.svg` (a failed one as its message + `render_failed`), images read — media through `media::service::image`, figures through `attachments::service::figure` — 4 at a time; `document`: the mdcast document of a snapshot (header, assets); `public`: open by token, the frozen images, the PDF rendered once (public render lane, only the share's own images) and recorded `ON CONFLICT DO NOTHING` under the share `FOR SHARE`, `Failures`: a failed render not retried for 5 minutes per snapshot; `export`: the direct export), `routes` (`/api/shares…`, `GET /api/export/pdf`), `public` (`/s/{token}`, `/pdf`, `/img/{sha256}`: base host only, every other `/s/…` a JSON 404, `noindex`, the caching against the `/s/` rate limit) |
| `sharing/` | phase 11 ([`api/spaces.md`](api/spaces.md)), the modules in [`architecture/sharing.md`](architecture/sharing.md): `repo/` (grants, follows, `content`: what a publisher shares), `service` (the trust rules), `scope` (`ReadScope`, `Publisher`), `rewrite` (pure), `read/` (the shared views, `text`: a publisher's texts made readable, `cross_links`; `media`), `views`, `routes/`, `public/` (`/p/{space}/…`) |
| `render/` | phase 10 ([`api/series.md`](api/series.md)): `mod` (`Renderer`: a block → sanitized SVG or an error box, through the cache; `RenderKind`, `error_box`), `chart/` (`spec`: the ```` ```chart ```` body parser, pure, series as field paths; `mod`: the series' data read for it — ≤ 8 series, ≤ 2 units (a field's unit), `auto` buckets (≤ 250 candles), the axes (a unit, volumes, rebased lines), the connectors' credits —; `rebase`: the shared-base rebase; `svg`: our chart (frame, axes), pure and deterministic, snapshot-tested against `chart/snapshots/*.svg`; `marks`: lines, steps, bars, candles; `legend`: the legend and the credits line; `ticks`: nice value and calendar time ticks), `mermaid/` (`mod`: each diagram in a child process of this binary — `analysis render-mermaid`, hidden — killed past 10 s or 8 MiB of output, 2 slots, the failure classes (permanent / temporary), `negative` (sources that hit a limit, 10 min); `child`: the subcommand — `RLIMIT_AS` (`ANALYSIS__MERMAID_MEMORY_MB`), `RLIMIT_CPU` 5 s, no core, then stdin → SVG; `precheck`: pure, lines / nesting depth / gantt ticks), `sanitize/` (the allowlist SVG sanitizer over quick-xml tokens, `lists` the allowlists: elements, attributes, links, `url(#id)`, `style` declarations, per-document id prefix), `cache` (1024 entries / 32 MiB, the oldest out first, per-entry TTL: diagrams a day, charts 60 s; a series write drops the space's charts: `Renderer::forget_charts`), `fences` (pure: a markdown text's chart / mermaid blocks found and replaced; the shares' freeze), `routes` (`POST /api/render`) |
| `mdcast.rs` | the PDF renderer (mdcast-client 0.4.2 → mdcast-server; operator-set URL, no egress rule): `Renderer` (60 s per render in all, `ANALYSIS__MDCAST_CONCURRENCY` member render slots and `max(1, n / 2)` public ones (`Lane`), a 10 s wait), `Document` (title, date, markdown, images as an asset bundle), every failure `503 pdf_unavailable` with the cause logged |
| `media/` | article images ([`api/ingest.md`](api/ingest.md#article-images)): `mod` (pure: `key` = 16 hex of SHA-256(url) + image extension, `rewrite` = a source's `images` setting applied to a markdown text — `proxy`: `/api/media/{key}` for ≤ 100 images, `link`: plain links —, `sniff`: the raster signature check), `repo` (`media` rows: `ON CONFLICT DO NOTHING` inserts, lookups), `service` (`prepare` / `register`: called by the news writes and the article worker in the article's transaction; `image`: the key in the space → an on-demand fetch through the ingest `Fetcher` in one of its `slots`, 10 s, 5 MiB, raster only, else `502 media_unavailable`), `slots` (8 fetches per process, 4 per space, a 2 s wait), `store` (phase 8: the image store worker — claim, `service::download`, the blob written and recorded under the lease), `routes` (`GET /api/media/{key}`, viewer+: the image with `nosniff`, a sandbox CSP, `private` caching — a stored one from the storage with `ETag` and `If-None-Match` → 304 —; errors `no-store`) |
| `storage/` | the blob storage (phase 8): `Storage` over `object_store` (`fs`: `LocalFileSystem`, atomic fsynced writes; `s3`: path-style or virtual-hosted, 5 s connect / 30 s read timeouts, 2 retries within 15 s), `put` (replaces, renewing the modification time) / `get` / `stream` (unbuffered) / `delete` (idempotent) / `list` (streamed, with sizes and modification times); keys checked (no empty, `.` or `..` segment); `blob_key` = `{space_id}/blobs/{sha256}`, `parse_blob_key`, `sha256_hex`. No database |
| `attachments/` | documents (markdown only) and images of a space ([`api/attachments.md`](api/attachments.md)): `mod` (the wire types, `figure_path`), `file` (pure: the accepted kind by the bytes — PDF, text, HTML, raster image —, file names, `Content-Disposition`), `pdf` (pdf2md over a temporary file: pdfium bound by pdf2md once — `bind` —, the page count and page sizes over that binding, 60 s / 300 pages / 2.1 M pt² per page / 100 figures, a timed-out job watched until it ends, the markdown through the converter and the figures pointed to their paths), `temp` (the temporary copies: write, the start's probe and sweep of stale ones), `window` (the markdown window `offset` / `limit` of the detail view and the MCP tool), `repo` (attachments and figure rows), `service` (view, list, the metadata merge, delete, the file / figure reads, the article text of a fetched PDF; `service::save`: an upload stored — refused unless one of the four kinds, the existing attachment of these bytes, else a document extracted or an image's blob through `blobs::service`, then the attachment created under the space row), `extract` (the synchronous extraction: 2 process-wide slots with a 10 s wait, a PDF through `pdf`, text / HTML through the converter), `routes` (`routes/upload`: multipart and `from-url`; `routes/file`: the download and the figures) |
| `blobs/` | content-addressed blobs of a space ([data → Blobs and the GC](architecture/data.md#blobs-and-the-gc)): `service` (`put`: the row upserted and committed, then the object; `keep`: its row inserted or locked in the caller's transaction), `gc` (the daily run under the `jobs` lease, renewed per batch; `analysis gc`), `repo` (`blobs` rows: `register` / `keep`, the GC's key claim, garbage lock / delete / count, existence of a batch; the `jobs` lease) |
| `health/` | probes: `GET /api/live` (process only) and `GET /api/health` (DB ping in `repo`, 503 `unavailable` when the DB is down) |
| `openapi.rs` | utoipa `ApiDoc`, served at `GET /api/openapi.json` |
| `spa.rs` | rust-embed of `frontend/dist`: files, `index.html` fallback for client routes, cache headers |
| `migration/` | sea-orm-migration `Migrator`, `up_locked` (one transaction under a transaction advisory lock); `mYYYYMMDD_NNNNNN_<name>.rs` files on the schema builder (append-only once released: Database below); `ddl` (column / key / index helpers), `domain_idens` / `domain_tables` (the domain migration's names and tables): frozen with the migrations that use them |

### Layers

Every module that touches the database has three layers; `src/layering/` (a unit test) fails when code
outside a repository names the entities, SeaORM's query APIs (`EntityTrait`, `ActiveModelTrait`,
`ModelTrait`, `QueryFilter`, `Set(`, …), `Statement` / `execute_unprepared`, `sea_query` or `repo_util`, or
any `sea_orm::` path (also in a multi-line `use` group) off its allowlist: `ConnectionTrait`,
`DatabaseConnection` / `DatabaseTransaction` / `TransactionTrait`, `ConnectOptions` / `Database` (the pool),
`DbErr` / `RuntimeErr` / `sqlx::Error` (error mapping), `DeriveActiveEnum` / `EnumIter` / `ActiveEnum` /
`Iterable`, `FromQueryResult`; no glob imports. Only the one item after a `#[cfg(test)]` is skipped.
Services never use entity APIs or query builders; row models (the `*Model` aliases re-exported by repos)
are fine, and services return `AppError` / `anyhow`, never `DbErr`.

| Layer | Holds | Never |
|---|---|---|
| `repo.rs` / `repo/` | queries over `&impl ConnectionTrait` (so they run inside the caller's transaction), entity models or plain structs out; the row locks (`SELECT … FOR [NO KEY] UPDATE / KEY SHARE`) and `ON CONFLICT` inserts | business rules, HTTP types |
| `service.rs` / `service/` | validation, rules, transactions (`begin` / `commit`), lock order, composing repos (also of other modules) into views | axum types, entities, query builders |
| `routes.rs` / `routes/` | axum extractors, wire DTOs, one service call, the response; cache / mail side effects that need `AppState` | entities, query builders |

| Module | repo | service | routes |
|---|---|---|---|
| `auth` | `auth/repo.rs` | `auth/service.rs` | `auth/routes.rs`, `auth::layer` |
| `space` | `space/repo/` | `space/service/` | `space/routes/`, `space/cli.rs` (CLI) |
| `domain::{tags, topics, sources, feeds, news, pages, skills, staleness, search}` | `…/repo.rs` (`news/repo/`: + `ingest`, a feed's batch) | `…/service.rs` (`news/service/`: + `ingest`) | `…/routes.rs` |
| `domain::series` | `series/repo/` (+ `points`, `gaps`, `snapshot`) | `series/service/` (+ `points`, `query`, `snapshot`; pure `period.rs`, `points.rs`, `field.rs`, `query.rs`, `snapshot.rs`) | `series/routes.rs` |
| `domain::links` | `links/repo.rs` | `links/service.rs` (+ pure `links/extract.rs`) | — (fields of the other modules' views) |
| `domain::analyses` | `analyses/repo.rs` | `analyses/service/` (`read`, `write`) | `analyses/routes.rs` |
| `domain` (shared) | — | — | `domain::router` |
| `cleanup` | `cleanup/repo.rs` | `cleanup/mod.rs` (purge, hourly task) | — |
| `ingest` | `ingest/repo.rs` (claims, results) | `ingest/{poll,articles}.rs` (+ pure `fetch`, `parse`, `markdown`, `convert`), `ingest/mod.rs` (the tasks) | `domain::feeds::routes` (poll now), `news::routes::refetch` |
| `media` | `media/repo.rs` (+ the store queue) | `media/service.rs`, `media/store.rs` (the worker) (+ pure `media/mod.rs`) | `media/routes.rs` |
| `attachments` | `attachments/repo.rs`; the news side in `news/repo/pdf.rs` | `attachments/service/`, `attachments/extract.rs` (+ pure `file.rs`, `pdf.rs`) | `attachments/routes/` |
| `blobs` | `blobs/repo.rs` (+ the `jobs` lease) | `blobs/service.rs`, `blobs/gc.rs` | — (`analysis gc` in `main.rs`) |
| `render` | — (charts read through `domain::series::service`) | `render/mod.rs`, `render/chart/mod.rs` (+ pure `chart/{spec,svg,marks,legend,rebase,ticks}.rs`, `sanitize/`, `fences.rs`, `cache.rs`, `mermaid/`) | `render/routes.rs` |
| `shares` | `shares/repo.rs` | `shares/service/` (+ pure `snapshot.rs`, `html.rs`) | `shares/routes.rs`, `shares/public.rs` |
| `sharing` | `sharing/repo/` (+ `content`: a publisher's shared records) | `sharing/service.rs`, `sharing/scope.rs`, `sharing/read/` (+ pure `rewrite.rs`, `public/html.rs`) | `sharing/routes/`, `sharing/public/mod.rs` |
| `health` | `health/repo.rs` (ping) | — | `health/mod.rs` |

Rules every new route follows: handlers return `Result<_, AppError>`; a space route takes one of the role
extractors and scopes every query by its `space_id`; a new route is added to `openapi.rs` with a unique
`operation_id` (unit-tested: duplicates make the generated types merge routes) and the frontend types are
regenerated (`make frontend-api-types`; `make lint` fails on stale types).

### HTTP surface

The application routes (auth, spaces, members, invitations, tokens) are documented in [`api.md`](api.md),
the content routes in [`api/domain.md`](api/domain.md).

| Path | Answer |
|---|---|
| `GET /api/live` | 200 `{"status":"ok"}`, never touches the DB — k8s **liveness** probe |
| `GET /api/health` | 200 `{"status":"ok"}` / 503 `{"code":"unavailable"}` (DB ping) — k8s **readiness** probe |
| `GET /api/openapi.json` | OpenAPI 3.1 document |
| `POST /api/mcp` (space host) | the MCP server: [`api/mcp.md`](api/mcp.md) |
| `GET /api/media/{key}` (space host) | a registered article image, fetched on demand: [`api/ingest.md`](api/ingest.md#article-images) |
| `/api/attachments…` (space host) | files of a space, the upload with a 51 MiB body limit: [`api/attachments.md`](api/attachments.md) |
| `/api/shares…`, `GET /api/export/pdf` (space host) | shares and the direct export: [`api/shares.md`](api/shares.md) |
| `/api/series…`, `POST /api/render` (space host) | time series, charts and diagrams as SVG: [`api/series.md`](api/series.md) |
| `GET /s/{token}`, `/s/{token}/pdf`, `/s/{token}/img/{sha256}` (base host only) | a share's public page, PDF and images (other hosts: JSON 404, never the SPA): [`api/shares.md`](api/shares.md) |
| `/api/sharing…`, `/api/shared/{space}/…` (space host), `GET /api/directory` (base host) | trust between spaces, reads of followed spaces, the public spaces: [`api/spaces.md`](api/spaces.md) |
| `GET /p/{space}/…` (base host only) | a public space's pages, sitemap, drawings and images (other hosts: JSON 404, never the SPA): [`api/spaces.md`](api/spaces.md#public-pages-base-host) |
| a route above with another method | 405 `{"code":"method_not_allowed"}`, `Allow: GET,HEAD` |
| an application route on an unknown host | 404 `{"code":"not_found"}` (probes answer on any host) |
| any other `/api`, `/api/…` (any method) | 404 `{"code":"not_found"}` |
| `GET`/`HEAD /assets/*` (Vite, content-hashed) | file, `Cache-Control: public, max-age=31536000, immutable`; missing → 404 (never `index.html`, which a browser would parse as JS/CSS) |
| `GET`/`HEAD` other existing file (`/favicon.svg`) | file, `Cache-Control: no-cache` |
| `GET`/`HEAD` anything else (`/topics/node.js` too) | `index.html` (`no-cache`), resolved by the Vue router |
| other methods outside `/api` | 405 `{"code":"method_not_allowed"}`, `Allow: GET,HEAD` |

Liveness must not depend on the database: a DB outage would otherwise restart every pod instead of only
taking them out of the load balancer.

Request logging (`tower_http` TraceLayer): an INFO span `request{method, path}` — the path only, query strings
may carry tokens, and invitation tokens in paths (`/invite/…`, `/api/invitations/…/accept`) are redacted — and one INFO `finished processing request` line with `status` and `latency` (ms). A 5xx
is not logged again at ERROR: `AppError` already logs its cause (`internal` at ERROR, `unavailable` at WARN).

### Embedded SPA and builds without the frontend

`build.rs` creates an empty `frontend/dist` when it is missing and declares
`cargo:rerun-if-changed=frontend/dist`. So:

- the crate (clippy, unit tests, `cargo build`) compiles before the frontend was ever built — SPA paths then
  answer 503 `frontend not built`;
- a rebuilt SPA (new hashed file names) re-runs the build script and recompiles the crate, so a release
  binary never embeds a stale SPA;
- debug builds read `frontend/dist` from disk per request (rust-embed), release builds embed it.

`make build` and the Dockerfile build the SPA first. `make test-integration` builds it too, because the SPA
tests serve it.

### Database, concurrency

The schema, migrations, indexes and how concurrent writers are ordered (row locks, unique keys, advisory locks): [`architecture/data.md`](architecture/data.md).

## Ingest

The feed poller, the article fetcher, the series sync worker and the converter: [`architecture/ingest.md`](architecture/ingest.md).

## Configuration (env)

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `ANALYSIS__DATABASE_URL` | yes | — | `postgres://` / `postgresql://` URL (`serve` and `migrate`) |
| `ANALYSIS__PUBLIC_URL` | `serve`, `space` | — | `http(s)://host[:port]`, no path / query / credentials, a DNS name (not an IP); the base host, spaces on `{slug}.{host}` (each space's OIDC redirect URI: `{space origin}/api/auth/callback`) |
| `ANALYSIS__SECRET_KEY` | `serve`, `space` | — | 32 random bytes, standard base64 (`openssl rand -base64 32`); encrypts the spaces' OIDC client secrets, SMTP URLs and connector API keys (redacted). Changing it makes the stored secrets unreadable (see Recovery) |
| `ANALYSIS__LISTEN` | no | `0.0.0.0:3000` | socket address `IP:port` |
| `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` | no | `false` | `true` / `false`: a space's OIDC issuer / endpoints may be plain http on loopback and any https host, its SMTP, feeds and articles any host, private addresses included (`egress.rs`). Local development and tests only (`.env.example` sets it); in production an owner could otherwise point them at internal services (SSRF) |
| `ANALYSIS__STORAGE_KIND` | no | unset | `s3` / `fs`: the blob storage (pre-stored article images, attachments; [`api/ingest.md`](api/ingest.md#blob-storage)). Unset: none — `images: store` behaves like `proxy`, attachments answer `409 storage_not_configured` (PDF articles fail), no store worker, no GC |
| `ANALYSIS__STORAGE_DIR` | `fs` | — | the directory (created if missing; development and tests) |
| `ANALYSIS__TEMP_DIR` | no | the system's (`TMPDIR`, `/tmp`) | the PDF extraction's temporary copies (≤ 50 MiB each, 2 at once; uploads and fetched PDF articles); probed at start (an ERROR if not writable, the server still starts), our stale copies (> 1 h) removed. A read-only root filesystem needs a volume there ([`deploy.md`](deploy.md#blob-storage-phase-8)) |
| `ANALYSIS__S3__ENDPOINT` | no | AWS | `http(s)://…` of an S3-compatible service, without user info (the keys are their own settings) (Garage: `http://garage.services.svc.cluster.local:3900`) |
| `ANALYSIS__S3__BUCKET` | `s3` | — | the bucket |
| `ANALYSIS__S3__REGION` | no | `us-east-1` | Garage: `garage` |
| `ANALYSIS__S3__PATH_STYLE` | no | `false` | `true`: `{endpoint}/{bucket}/…` (Garage); else virtual-hosted `{bucket}.{endpoint host}` |
| `ANALYSIS__S3__ACCESS_KEY_ID` | `s3` | — | redacted |
| `ANALYSIS__S3__SECRET_ACCESS_KEY` | `s3` | — | redacted |
| `ANALYSIS__MDCAST_URL` | no | unset | `http(s)://…` of an mdcast-server (no credentials or query): share PDFs and exports. Operator-set (in-cluster), so the private-endpoints rule does not apply. Unset: PDFs answer `503 pdf_unavailable` |
| `ANALYSIS__MDCAST_TOKEN` | no | unset | its Bearer token (redacted) |
| `ANALYSIS__MDCAST_CONCURRENCY` | no | `4` | members' renders at once per process (1–64); anonymous share downloads get `max(1, n / 2)` slots of their own |
| `ANALYSIS__MERMAID_MEMORY_MB` | no | `512` | the address space (`RLIMIT_AS`) of one mermaid render's child process, MiB (128–8192); 2 run at once, so budget twice this on top of the server ([`api/series.md`](api/series.md#chart-blocks)) |
| `RUST_LOG` | no | `analysis=info,tower_http=info,sea_orm_migration=info` | tracing filter (one INFO line per request) |

The PDF extraction needs `libpdfium.so` on the dynamic loader's search path (not an env setting: pdf2md
binds it by name, and pdfium-render allows one binding per process, so no explicit path can be passed):
the image installs the pinned build into `/usr/local/lib`, `make pdfium` downloads it into `target/pdfium/`
for the tests and the dev server (the Makefile's `LD_LIBRARY_PATH`). Without it a PDF upload answers
`422` `PDF support unavailable` (logged at ERROR); restart after installing it.

An empty value counts as unset. Errors never echo a value (it may carry credentials). `.env.example`
documents the local setup; the Makefile sources `.env` with bash (shell quoting) for `dev-server`, `migrate`,
`space` and `test-integration`. OIDC and SMTP are not env settings: they are per space (CLI and settings UI).

## Frontend (`frontend/`)

Vue 3 (`<script setup>`) + TypeScript + Vite + Tailwind 4 + Pinia + vue-router + vue-i18n.

| Path | Role |
|---|---|
| `src/api/schema.d.ts` | **generated** from the OpenAPI document (`make frontend-api-types`) — never edit |
| `src/api/client.ts` | `get(path, {params, query})` and `send(method, path, {params, body})` typed by the generated `paths` (204 → `undefined`; empty query values left out); `sendStatus` = `send` with the status (the content stores' `save` return `{ saved, created }`: an upsert's `201` vs `200`); `send` also takes a `query` (`DELETE …/points?from=&to=`); `postText` posts JSON and returns a non-JSON answer as text with its headers (`POST /api/render`: the SVG + `X-Render-Status`); `sendForm` posts a `multipart/form-data` body with the status (the attachment upload; no progress events — `fetch`); `download` = a `GET` of a file → `{ blob, filename }` (`dispositionName`: `filename*` UTF-8 before `filename`; the PDF export); non-2xx → `ApiError(status, code, fields)`, network → status 0; `types.ts` names schema shapes and the list query types |
| `src/stores/` | Pinia stores: `context` (`/api/context`, loaded before the router: host kind, user, space, role, `can`, `loginUrl` = `/api/auth/login?return_to=<path>` on the same host), `space` (members, invitations + accept, tokens, `update` — the merge `PUT /api/space`: name, MCP switches —, delete), `settings` (the owner's OIDC / SMTP / access settings); phase 11: `sharing` (the owner's trust: `save` — the merge `PUT /api/sharing`, its `SpaceInfo` into the context —, grants given + `grant` / `revoke`, offers and the directory, followers, `follow` / `unfollow`), `follows` (`GET /api/sharing/follows`, any member, loaded once: the sidebar, the search's space filter and its hit labels), `shared` (a followed space's tree, open topic, overview page and analysis over `/api/shared/{space}/…`, each `latestOnly`) + `sharedAnalyses` (its analyses, a `pagedList`, emptied when the space changes), `directory` (the base host's `GET /api/directory`); content: `topics` (tree, loaded once, + the open topic), `pages` (the open overview page / review, its versions — a `pagedList` of 200 —, version bodies), `news`, `analyses`, `search`, `sources` (each a `pagedList`: "load more" by offset, deduplicated by key and a no-op while a request is in flight; only the latest request's answer or failure lands — so with `latestOnly` for single records; `useAction` likewise leaves `busy` / `error` to its latest run), `tags` and `feeds` (whole lists: chip colors, filter options, feed errors, the feeds page; `feeds.poll` reloads them after a poll now), `dashboard`, `skills` (list ≤ 200 in one page + the open skill), `notice` (the last save's `warnings` and `existed` — a create answered `200`: it merged into a record made meanwhile —, shown on the page the form went to); the content stores also hold the editor writes (`save` = merge `PUT`, `remove`; `topics.save` reloads the tree, `topics.setPosition` does not: a reorder reloads once after its writes, failed or not); `news` also `triage` (`PUT …/topics`), `save` (the manual upsert by URL), `refetch`, `remove` — a written item replaces its loaded list row in place (tags back to slugs), so scroll and loaded pages stay; `sources` the record of the open domain (or its defaults), `save` (merge), `remove`, `refetch` (→ `count`); `attachments` (a `pagedList` + the open attachment; `upload` (multipart: `file`, the optional `title` / `description` / one `tags` part per slug, blanks left out) and `fromUrl` → `{ saved, created }` — `200` = the space's existing attachment of these bytes, unchanged —, `update` (merge), `extract`, `dropFile`, `remove`, `find` (a picker's page, outside the list state)); `notice.show` takes the message key of `existed` (an upload's `200` is not a merge); `shares` (a `pagedList` of the space's shares — the shares page — and `record`: the shares of the record the share dialog is open on, one page of 200; `create` (heads both lists), `refresh` → `{ share, warnings }`, `setExpiry` (merge `PUT`, `null` = never), `revoke`; a written share replaces its row in both lists); `series` (a `pagedList` of the space's series — each item carries its `last` point, as the topic detail's `series` refs —, the open series, `points`: its table newest first, a page of 100, older ones by `to` = the oldest shown (inclusive, so that point is dropped from the answer; a period delete reloads it); `create` (create-only `POST`, the CSV import: a `409 exists` means made meanwhile, written into, never renamed), `save` (merge `PUT`), `remove`, `setTopic` (`PUT` / `DELETE …/topics/{topic}`, the topic page's link / unlink), `writePoints` (one request ≤ 10 000), `deletePoints` (period), `sync` (`POST …/sync`, `202`; phase 12 C), `changed` (a series' points changed: redraw); every write drops the client's cached charts (`forgetCharts`; the server drops the space's), a points write also bumps `revisions[slug]`, which makes the series' shown charts (`RenderedBlock`'s `revision`) draw again) |
| `src/markdown/render.ts`, `components/content/Markdown.vue` | the one markdown renderer: markdown-it, raw HTML off, linkify, GFM tables / strikethrough, no math / typographer. Links: `http(s)`, `mailto` and app paths (`/…`, never `//` or `/\`), anything else stays text; external links open in a new tab (`noopener noreferrer nofollow`, ↗); app paths but `/api/…` carry `data-internal` and the component routes their clicks through the router; a URL in the record's `linked_news` links to `/news/{id}` with the original beside it. Images: only `/api/media/…` and only in a news article's text (`images` prop), and the figures `/api/attachments/{id}/figures/{sha256}` of the one attachment named by the `figures` prop (its detail's extracted markdown; a PDF article's `article_attachment`), as `<img loading=lazy referrerpolicy=no-referrer>`; and, with the `shared` prop (a followed space's slug: its reader views), that space's `/api/shared/{space}/figures/{id}/{sha256}` and `/api/shared/{space}/media/{key}` as the server rewrote them; every other image becomes a link labelled by its alt text, or just that text inside a link (no nested `<a>`). `crossLinks` (a record's `cross_links`): a link whose normalized `/@…` path is unavailable renders as `span.md-unavailable` (muted, struck through, a tooltip and the same label visually hidden for screen readers), not a link. `snippetHtml` escapes search snippets but their `<b>` marks. Styled by `@tailwindcss/typography` (`prose`). ```` ```chart ```` / ```` ```mermaid ```` fences (the info string's first word, as the server's `RenderKind::of_info`) render as a placeholder `div[data-render]` holding the source in a hidden `pre`; `markdown/blocks.ts` fills them after each render (`hydrateBlocks`, called by `Markdown.vue` on mount and on every new HTML): `POST /api/render` (`?space=` with `shared`: the publisher's series; cached per space) through `acquire` — identical blocks share one request and its answer (charts 60 s, diagrams an hour; least recently used first past 200 answers or 16 MiB of SVG text, those in use kept; a failed request is not kept), a request nobody waits for any more is aborted on unmount —, the SVG parsed with `DOMParser` and filtered again by `markdown/svg.ts` (defence in depth over the server's sanitizer: only SVG-namespace elements, no `script` / `style` / `foreignObject` / `iframe` / `image` / `set` / `animateMotion` or animation of a link, no `on*` / `class` / namespaced attribute but `xlink:href`, `href` only `#id` or on `a` an `http(s)` URL / an app path without `.` / `..` segments), its links decorated as markdown's (`data-internal` → router, external in a new tab), its ids re-prefixed per inserted drawing with their `url(#…)` / `href="#…"` / aria references (the same SVG twice on a page), `role="img"` + `aria-label` (the root's own `<title>`, else Chart / Diagram) and inserted as a DOM node (markdown-it keeps `html: false`); loading line + `aria-busy` (a redraw clears `data-render-status`), the server's error box shown as is (`data-render-status="error"`), a failed request shows a message and unhides the source. `components/content/RenderedBlock` draws one block source outside markdown (series pages, topic series; `revision` draws it again); both route `a[data-internal]` clicks through `composables/useInternalLinks` |
| `src/components/editor/` | `MarkdownEditor` (`v-model` = the markdown string; tabs WYSIWYG (default) / raw textarea / preview through `Markdown.vue`; each tab mounts from the current string, so switching syncs both ways) and the lazily imported `WysiwygEditor` (its own chunk: reading pages never load tiptap): tiptap v3 with `@tiptap/markdown` (load: markdown → document; only user edits emit `getMarkdown()`, trailing blank lines trimmed, so opening a form never marks it changed — the texts keep to a small subset, tiptap's re-formatting on edit is accepted, docs/plan.md), StarterKit without underline, tables (`TableKit`), task lists; links (`extensions.ts`) obey the renderer's allow-list (`isAllowedUrl`); its own `marked` instance without the HTML rules (raw HTML is literal text, as in the reader; written back entity-escaped); images (`image.ts`) round-trip as `![alt](src "title")` and show as a chip (alt + target, never loaded); `EditorToolbar`: block type, bold, italic, code, lists, quote, code block, link (prompted, validated), table (+ row / column / delete), chart / diagram (a `chart` / `mermaid` code block from `BLOCK_TEMPLATES`, after a code block the cursor is in; tiptap's code block keeps the info string as `language`, so the fences round-trip), undo / redo; no image insertion. Beside the tabs (WYSIWYG and raw) "attachment link" opens `components/attachments/AttachmentPicker` (search by `q`, or add one inline through `AddAttachment`) and inserts `[title](/attachments/{id})` at the cursor (raw: the textarea selection; WYSIWYG: a link-marked text) |
| `src/forms/`, `src/components/form/`, `src/composables/use{Form,EditForm,UnsavedGuard}.ts` | the edit forms' plumbing: `buildPatch` (original vs edited in the input's shape → a merge body: an update sends only changed fields, blank text → `null`, a list as a whole incl. `[]`; a create every filled field), `moveStep` (up / down among siblings renumbers them 0…n, one position write per moved row), `bulk` (`runBulk`: one task per item, at most 4 at a time, failures collected in the items' order with the done / unchanged counts — the client-side bulk triage), `slug` (`slugify` suggestion from the title; `assertNewSlug`: a create first checks the slug is free — a `PUT` on a taken one would merge into that record — `422`-shaped `taken` / `required` field errors); `useForm` (field errors of a `validation` 422 next to their fields, paths like `sources[0].url` too), `useEditForm` (original + edited model, dirty — through an optional normalizer, e.g. the keyword list —, submit; an update whose patch is empty sends nothing and just navigates), `useUnsavedGuard` (route leave and a path change on the same form → `confirm`, `beforeunload`); a form's `init` drops a load for a record no longer open, inputs are disabled while saving; `Field` (`<label for>` + `aria-describedby` / `aria-invalid` through its `control` slot prop, a named group for composite widgets), `FormActions`, `TagSelect` (chips from the tags store), `TopicCheckboxes`, `ParentSelect` (the tree indented, without the topic's own subtree); `components/ConfirmButton` (a `<dialog>` before deletes), `SaveNotice` (dismissible save warnings: `unknown_tag`, `link_unknown`) |
| `src/content/` | pure helpers: `tree` (flat topics → tree by `parent_id`, position then title; ancestors, `flattenTree`, `siblingsOf`, `subtreeSlugs`; `sharedTopicRows`: a followed space's flat tree in order with depths), `diff` (`diffLines` → unified line diff), `links` (record kind + key → SPA path; `sharedPath` → `/@{space}/…`; `crossLinkKey`: a `/@…` href normalized like `cross_links[].path`), `attachments` (the 50 MiB limit, `formatSize`, attachment / file paths, the markdown link with its label escaped), `query` (URL query ↔ filters), `enums` (filter values, badge tones), `shares` (`expiryOf`: 7 / 30 / 90 days from the click, a custom day valid through its local end, or never; `isExpired`; `exportPdf` → `saveFile`, named by the server's `Content-Disposition`, else the title), `series` (`PERIODS` / `BUCKETS` of the series charts, `chartSource` → a ```` ```chart ```` body; `formatPointTime`: UTC, the date alone at 00:00 UTC; `formatValue` with the unit) |
| `src/components/layout/`, `src/components/content/` | the layout (`AppHeader`: sections Dashboard / News / Analyses / Attachments / Feeds / Sources / Series / Search / Tags / Skills + a Space menu by role (Members and Shares for every member); `TopicTree` (editors: a "new topic" button): the sidebar, collapsed nodes remembered in `localStorage` (`analysis.topics.collapsed`), the open topic's ancestors opened, a drawer below `lg`); shared content parts: `DetailHeader` (title, meta, a `share` slot for every member's share / export, an `actions` slot for edit actions), `LoadState` (loading / error / 404 → not-found view), `FilterBar`, `Backlinks`, `TagChips`, `TopicLinks`, `Badge`, `NewsItem`, `AnalysisItem` |
| `src/composables/` | `useAction` (busy + localized API error; `errorMessage` is the same mapping for one failure, e.g. a bulk item's), `useQueryFilters` (list filters in the URL query), `useFilterOptions` (topic / tag / enum options), `usePolling` (every 3 s while pending, at most 2 min, stops on unmount) |
| `src/i18n/`, `src/locales/{cs,en}/<namespace>.json` | vue-i18n; one file per top-level namespace, merged by `import.meta.glob` in `i18n/index.ts`; locale = stored choice → browser language → `en`; parity test (same namespaces and keys in both) |
| `src/router/`, `src/views/` | the route set is chosen by `context.kind` — base: `/` (landing page: where the spaces live, and the directory of public spaces from `GET /api/directory`, each linking its server-rendered `/p/{space}/` with a full page load); space: `/` (dashboard: work queue, untriaged news, stale pages / reviews, feed errors, recent analyses and news), the reading routes — exactly the record link paths of [`api/domain.md` → Links](api/domain.md#links) — `/news` (filters `status`, `topic`, `feed`, `domain`, `tag`, `q`, `sort` in the URL query), `/news/:id` (a `pending` article polled every 3 s for up to 2 min, then a refresh button; editors: triage, edit, refetch — polled again —, delete; the domain links to its source page; a PDF article links its attachment and shows its figures), the news triage for editors (`views/news/`: `triage.ts` builds the one `PUT /api/news/{id}/topics` of an edit — only what changed, topics as a set, the ignore toggle as `status` `ignored` / `new` — and each bulk item's — "add topics" sends the item's topics ∪ the new ones, an item it would not change gets no request; `TriagePanel` inline per row and on the detail, `BulkTriage`: checkboxes + select all loaded, add topics / ignore / restore one request per item through `runBulk`, progress, a summary and every failure's reason, failed items stay selected), `/attachments` (filters `q`, `tag`, `content_type` (PDF / image / text prefix) in the URL query, load more; title, file name, type, size, extraction status; editors add one — `components/attachments/AddAttachment`: a file picked or dropped (`accept`: PDF, text / markdown, HTML, raster images), checked against 50 MiB before sending, or a URL the server downloads, a "processing" busy state while the server extracts, `unsupported_type` and the extraction's fixed texts in words; optional title, description, tags; then the attachment opens, a `200` with the "this is the existing attachment, unchanged" notice) and `/attachments/:id` (metadata, an image shown and the file's download `/api/attachments/{id}/file` only while a file is stored — documents keep only markdown —, origin, description, the extracted markdown with its figures and its length, a legacy extraction's error, backlinks; editors: edit, delete), `/feeds` (state, last poll / error — `too_many_images` explained —, news link; editors create / edit inline, poll now with its counts, delete), `/sources` (the stored records, `relevance` filter, load more; any domain opens by name) and `/sources/:domain` (the record or its defaults; editors edit, delete, refetch the domain's articles), `/analyses` (filters `topic`, `status`, `tag`, `relevance`, `impact`, `q`; a timeline by day of `updated_at`), `/analyses/:slug`, `/topics/:slug` (also its series: `views/topics/TopicSeries` — each linked series with its last point and a chart of the last year (a `%` series as steps); editors link one by slug, suggestions from the first 200 series, or unlink it: a merge `PUT` of that series' `topics`, read first), `/topics/:slug/overview/:page` and `/topics/:slug/review` (one `PageView`, with the version history and a line diff against the previous version, fetched by offset past the loaded list), `/series` (filter `topic` in the URL query, load more; name, slug, unit, topics, point count, last point, the connector's kind and a failed sync's marker with its error) and `/series/:slug` (`views/series/`: metadata, first / last point, description, `SeriesConnector` (phase 12 C, `content/connectors.ts`: kind, params, transform, the linked credit, the sync state — last run, points written, error, next run, running, backfill pending —, a refresh; editors: change it in the series form, remove it (confirmed, `connector: null`, the points stay), `SyncButtons` — sync now, backfill (confirmed) —, `202` read again once after 5 s, `409` / `422` in words), `SeriesChart` — period `-1m` / `-6m` / `-1y` / `-5y` / all, bucket auto / none / day / week / month; a `%` series as steps, one whose last point has OHLC also as candles with its volume as bars —, `PointsTable` newest first with "older points"; editors: edit, import, `DeletePoints` — a period, bounds inclusive, confirmed, its bound errors in its own words —, delete with its points), `/search`, `/tags` (list; editors create / edit / delete inline), `/skills`, `/skills/:slug`; the edit routes (`meta.minRole: editor`; creates under `/new/…`, so no slug shadows them): `/new/topic?parent=`, `/topics/:slug/edit`, `/topics/:slug/new-page`, `/topics/:slug/overview/:page/edit`, `/topics/:slug/review/edit` (writes the first review too), `/new/analysis?topic=`, `/analyses/:slug/edit`, `/new/skill`, `/skills/:slug/edit`, `/new/series` + `/series/:slug/edit` (`SeriesForm`: name, unit, topics, description, `ConnectorFields` — kind, the kind's params, transform; the connector sent whole when changed, "none" offered only while none is stored; `connector.params.{name}` errors on their fields — a merge), `/import/series` (not under `/series`, a slug may be `import`; `?series=` prefills the header: `SeriesImport` — a CSV pasted or read from a file, parsed by `views/series/csv.ts` (header `date,<slug>,…`, `;` separator when the header has one, else `,`; `YYYY-MM-DD` or RFC 3339; empty cells skipped; decimal point only; quoted fields; errors per line and cell), `ImportPreview` (rows, separator, per column its points and whether the series exists — an unknown one is created, named by its slug, or its column skipped —, the first 10 rows, the errors), nothing written while any error is left; `importer.ts` writes series after series in batches of ≤ 10 000 points, a failure stops only its series; progress bar + per-series result), `/new/news` + `/news/:id/edit` (the manual upsert keyed by the URL: typed on create, the stored one on edit; a create answered `200` shows the "existed" notice), `/attachments/:id/edit` (title, description, tags: a merge), `/sources/:domain/edit` (`images` `proxy` / `store` / `link`; `views/sources/model.ts`: the merge body; "reset to default" sends `null` for a field while it stays at the default; selector rows are sent as edited so the server's `include[i]` / `exclude[i]` errors land on their rows) — a save goes to the record's page; write actions (edit, delete, move up / down of topics and overview pages, new subtopic / page / analysis / skill / tag) show only for `context.can("editor")`; a 404 from the API shows the not-found view; `/shares` (any member: every share of the space newest first — record (its `origin_path`), kind, public link, created, expiry / expired, last opened —, load more; per row `components/shares/ShareControls`: copy link, refresh (confirmed: the copy is replaced by the current version, same link; its warnings shown), change expiry, revoke (confirmed)); on an analysis, a news item, an overview page and a review every member gets `components/shares/ShareActions` in `DetailHeader`'s `share` slot: "Export PDF" (`GET /api/export/pdf`, `503 pdf_unavailable` explained) and "Share" → `ShareDialog` (a modal `<dialog>`: a new link with `ExpiryPicker` — default 30 days —, the created link with copy / open and `ShareWarnings` (each `ShareWarningCode` in words), the record's links with `ShareControls`); `/members`, `/invitations`, `/tokens`, `/settings` (tabs General — rename, the MCP switches `mcp_remove_tools` / `mcp_output_schemas` (admins), delete (owners); owners also Authentication, E-mail, Access in `views/space/settings/`), `/tokens` with "connect MCP" (`components/McpConnect`, `src/mcp.ts`: the space's `{origin}/api/mcp` and the `claude mcp add` command of [`api/mcp.md`](api/mcp.md) — unit-tested against it —, the token placeholder filled in only in the one-time secret dialog), `/invite/:token`; phase 11: the Sharing tab of `/settings` (owners; `views/space/settings/SharingSettings` + `sharing/`: visibility with the public URL, indexing (only in effect while public), the directory description ≤ 500; grants by reader slug with followed / pending and revoke (confirmed); the spaces that offer read or are public, follow; the follows with unfollow (confirmed); the followers), the reader views `/@:space/…` (`views/shared/`: `SharedSpaceView` frames them — "{name} · shared", Topics / Analyses, back to the own space; a 404 of the space = "not available: not followed or no longer shared" —, `/@:space/` the topic tree, `topics/:slug`, `topics/:slug/overview/:page`, `analyses` (filters `topic`, `q`), `analyses/:slug` (a superseded one with a banner naming its successors); read-only: no edit, review, tags, series or backlinks; `Markdown`'s `shared` shows that space's `/api/shared/{space}/…` images and draws its blocks with `POST /api/render?space=`); a `/@{own}/…` path is redirected to the own route by the router; the sidebar's `FollowedSpaces` (`aria-current` on the open space, also below its root; the list reloaded when a space answers 404 or a follow fails); `/search` has a `spaces` filter (own only / own + every followed `*` / one followed space; disabled with `topic` or `tag`, which drop followed spaces), a followed space's hit carries its name and opens under `/@{space}/…`; every own record view passes its `cross_links` to `Markdown`, which renders an unavailable one as muted text with a tooltip — with a `meta.minRole` guard (below it → not-found view); a space host without membership shows the no-access view (login button, or "signed in as … without access"), except on `/invite/:token`; with `space.managed_by_idp` role changes and invitation creation are hidden; `host.ts` derives the base host for leaving a deleted space |

Dev: `make dev-server` (backend on :3000) + `make dev-frontend` (Vite on `http://analysis.localhost:5173`,
proxies `/api` with the original `Host`); spaces are `http://{slug}.analysis.localhost:5173` (`*.localhost`
resolves to loopback in browsers), each with its own OIDC client (README: local development).

## Tests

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
`TestDb::app()` gives the full router; tests that never touch the database use `common::app_without_db()`
(lazy pool to a closed port, no schema). `common::get` / `common::send` send one request through the router in-process.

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

Phase 3 tests are the binary `tests/domain/` (`Ctx`: a schema, the router and a `Fixture` space; requests as
its editor): `topics.rs` (tree CRUD, cycles, depth, delete rules), `sources.rs` (relevance per exact
domain, the defaults without a record, list filter), `news.rs` (canonical dedup, ignore rule, triage, status changes, filters), `analyses.rs` (merge
upsert, links, supersede / restore, filters), `merge.rs` (per kind: omitted kept, `null` cleared / reset,
`[]` emptied, required on create; the triage with `status`; no version for an unchanged page / review),
`skills.rs` (CRUD, validation, the list without bodies, the 200 cap also under parallel creates, isolation),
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
page versions stay sequential, concurrent ingests store each entry once).
Phase 4 tests are the binary `tests/ingest/` (`Ctx`: a schema, the router, a `Fixture` space, a `Fetcher`
and `server::Server`, an in-process axum server on 127.0.0.1 serving RSS / Atom / RSS 1.0, ETag + 304, a
redirect chain, a failing, a slow, an oversized and a gzip-bomb feed, articles, a PDF, a markdown answer,
a heavy page and a feed with full content — `pages.rs`): `feeds.rs` (upsert / validation / delete keeping
news / the egress rule and ports with the flag off / isolation / 200 per space), `poll.rs` (formats,
conditional GET, redirects, backoff, limits, timeouts, dedup by GUID and canonical URL, ignore rule, triage
order), `articles.rs` (ok / failed, refetch, lease recovery, markdown answers and `Accept`, processing
timeout), `content.rs` (the `articles` setting), `claims.rs` (`SKIP LOCKED`: two claimers get disjoint
feeds; leases vs interval change and poll-now; fairness across spaces; the worker drain; an article claimed 3
times without a result fails `processing interrupted`, a stored one resets its attempts), `sites.rs` (source
records at fetch time against `site_pages.rs`: selectors, include miss, `.md` variant, its skips and
fallbacks, headers seen by the server, fetching disabled or `ignore`), `sites_api.rs` (records, validation,
the 500 cap, the domain-wide refetch of the exact domain, space isolation), `media.rs` / `media_limits.rs`
(the image proxy against `media_pages.rs`: registration, serving, the signature check; a feed with too many
images refused and disabled, the size cap after the rewrite, raw HTML and nested images, a refused redirect,
`no-store` failures), `media_store.rs` (phase 8, `images: store` with a per-test `fs` storage
under Cargo's `target/tmp` — `common::Scratch`, `Ctx::app_stored`: queued at registration, stored by the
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
with nothing created; an unwritable temp dir → `503`), `attachments_limits.rs` (the stale temp file sweep, equal bytes
and the cap under concurrent uploads), `pdf_articles.rs` (the article fetcher's PDFs against `pdf_pages.rs`: extracted
at once, one attachment shared by two articles, a failed one failing its article with nothing created, the 50 MiB / 5
MiB caps, without a storage, refetch, delete), `blob_gc.rs` (object ages through file modification times:
unreferenced old rows and objects without a row deleted, referenced / young / foreign kept, a deleted
space's objects, `--dry-run`, the `jobs` lease, a row held by a writer skipped), `article_links.rs` (a fetched article drops the links of the text it replaces). The role table has the feed,
refetch and sources routes. `tests/storage.rs` (no database) covers the `fs` backend: put / get / delete / list, modification times,
keys that cannot escape. `tests/migration.rs` also runs two migrations concurrently on an empty schema (each
migration applied once), injects a failing last migration (`up_locked_with`: nothing of the run is left, not even
`seaql_migrations`), rolls the domain, ingest, sources, MCP, media, links, blobs and attachments migrations back and
forth (a `store` source becomes `proxy`, a `pdf` article source `null`) and checks that the sources migration keeps the phase 3 relevance rows. `src/layering/` (unit tests) checks
the layering rule over the sources, that `ingest::convert` stays self-contained (`layering/converter.rs`) and
that reads across spaces go through `sharing::scope` only (`layering/sharing.rs`).
Phase 9 tests are the binary `tests/shares/` (`Ctx`: a schema, a space, an `fs` storage and the router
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
`tests/migration_series.rs` (the series migration rolled back, non-finite values refused by the table; the OHLCV migration: a partial OHLC and a negative volume refused, rolled back keeping the points); phase 12 A: `tests/domain/series_ohlcv.rs` (OHLCV written whole and validated, reads by field, a week's candle, `gap_pct` / `gap_max` / `gaps`, gaps of extreme values, chart field paths), `tests/domain/series_snapshot.rs` (the snapshot's changes, 52-week range, volume ratio and gap, a `%` series in percentage points with its last change, the topic / series filters, the reserved slug), `tests/mcp/series.rs` (`series_snapshot`'s table and JSON); `tests/migration_markdown.rs` (#13's data migration: an `ok` PDF loses its file, a pending one fails with its news, legacy files and images keep theirs; `news.article_attempts` added and dropped); the role table rows in `roles_series.rs`.
Unit tests: the period grammar, a write's points, `auto_bucket`, the series merge and query values, the chart block parser,
ticks and labels, the chart snapshots, the sanitizer's XSS vectors (`render/sanitize/tests.rs`), fences, the cache, the mermaid pre-checks, child outcomes and negative cache.
Phase 11 tests (`tests/sharing/`, `tests/mcp/shared.rs`, `tests/migration_sharing.rs`, `roles_sharing.rs`, unit
tests): [`architecture/sharing.md`](architecture/sharing.md#tests).
Phase 5 MCP tests are the binary `tests/mcp/` (`Ctx`, `Client`: JSON-RPC `POST /api/mcp` with a token or
session; `ok` checks every result against the tool's output schema with `jsonschema`): `access.rs`
(initialize, `tools/list` per role / credential and with the remove switch, hidden tools = unknown tools, 401
/ 404 / CSRF / 405, space isolation), `attachments.rs` (`get_attachment` = the REST view, the markdown in windows, the only attachment tool), `links.rs` (the get tools' backlinks and linked news,
the upserts' `link_unknown` warnings), `tools.rs` (every tool once, reads equal the REST responses, error
bodies, unknown arguments, protocol errors, merge). `src/mcp/tests.rs`: unique names, descriptions, the
schemas valid JSON Schema.

## Delivery

- `rust-toolchain.toml` (1.100.1) = CI (`dtolnay/rust-toolchain`) = `Dockerfile` (`rust:1.100.1-trixie`);
  Node `frontend/.nvmrc` (22) = `Dockerfile` (`node:22-…`); libpdfium (bblanchon/pdfium-binaries
  `chromium/8125`, linux-x64, SHA-256 pinned: the build pdfium-render 0.9's `pdfium_latest` binds to) in
  the Makefile (`PDFIUM_VERSION` / `PDFIUM_SHA256`, `make pdfium`) = `Dockerfile` (`ARG PDFIUM_*`, `ADD
  --checksum`). `make pins-check` (part of `make lint`) fails when they disagree.
- CI (`.github/workflows/ci.yml`, pull requests + reusable): Postgres 17 service (matches production; Debian 13 ships 17, 18 would need an external repo), `make frontend-install`, `make lint`, `make test`; on pull requests also a build-only `docker` job (no
  push), so a broken `Dockerfile` fails the PR. Every third-party action is pinned to a full commit SHA (tag
  in a trailing comment).
- Images (`.github/workflows/docker.yml`, one run per ref at a time; a running one is never cancelled, a newer push supersedes a pending one), each after the CI
  gate (reusable `ci.yml`): tag `vX.Y.Z` (must equal `Cargo.toml`'s version, be on master and not exist in
  GHCR yet; built without the layer cache) → `ghcr.io/<repo>:X.Y.Z`, `latest` only for a release,
  never for a prerelease (`v1.2.0-rc.1`); every push to master → `:master`, the immutable sortable
  `:master-<YYYYMMDDHHmmss>` (commit time, UTC) and `:sha-<short>`, never `latest` or a version. Prod
  follows the versions, the test instance the `master-…` tags ([`deploy.md`](deploy.md)).
- Image: node build → rust build → (pdfium: the pinned archive, checksum verified) → `debian:trixie-slim`
  with `libpdfium.so` in `/usr/local/lib` (`ldconfig`), non-root uid 10001, `ENTRYPOINT analysis`,
  `CMD serve`, port 3000. BuildKit cache mounts keep npm's cache and cargo's registry + `target/` between
  local builds (the binary is copied out of the mounted `target/`); in CI only the layer cache (gha) applies.
- k8s probes: liveness `GET /api/live`, readiness `GET /api/health`; `terminationGracePeriodSeconds` ≥ 30
  (the server drains for at most 25 s).
