# Analysis — architecture

State after phase 4 (auth + spaces, every space with its own OIDC provider, SMTP and access policy; the
domain core: tags, topics, news, analyses, overview pages, reviews, staleness, search;
ingest: feeds, the feed poller and the article fetcher; phase 4b: sources — one space-global record per exact
domain with its relevance and the per-site fetch settings — REST only). Scope, decisions and the later phases: [`plan.md`](plan.md); the HTTP
routes, access model and role rules: [`api.md`](api.md).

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
analysis space mode set <slug> --mode invite_only|open|idp [--default-role viewer|editor] [--allowed-domain <d>]…
analysis space list | analysis space delete <slug> --yes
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
  `analysis space mode set <slug> --mode invite_only`, then an owner grant if needed.
- **Lost `ANALYSIS__SECRET_KEY`**: the stored OIDC client secrets and SMTP URLs cannot be decrypted: login
  and the SMTP test answer `503 unavailable` and each failure logs an ERROR naming the space and the field
  (`oidc_client_secret` / `smtp_url`, never a value); invitation mails are skipped. Set a new key and
  re-enter each space's secret with `space oidc set`; SMTP in the settings UI. Key rotation is not supported
  otherwise.

## Backend (`src/`)

| Module | Role |
|---|---|
| `main.rs` | clap CLI, tracing setup, `serve` / `migrate` / `openapi` / `space …`; `serve` also spawns the cleanup task and the ingest workers |
| `shutdown.rs` | SIGINT / SIGTERM, graceful drain capped at 25 s (under k8s' 30 s grace period) |
| `config/` | `ANALYSIS__*` env → `Config` (`serve`) / `CliConfig` (`space`), validated at start, every problem reported at once; `Secret` redacts credentials in `Debug` |
| `crypto.rs` | `SecretKey` (`ANALYSIS__SECRET_KEY`, redacted in `Debug`): AES-256-GCM of the spaces' secrets, random nonce per value, stored `nonce ‖ ciphertext ‖ tag`, associated data = space id + field name; `open_space_secret`: a failed decrypt → ERROR log (space, field) + 503 |
| `egress.rs` | SSRF rule for member-controlled endpoints (OIDC provider, SMTP; feeds and articles: `fetch_url_allowed`, http too, ports 80 / 443 / 8080 / 8443): https only, no loopback / private / link-local / CGNAT / ULA / site-local / reserved / benchmarking / unspecified / multicast / local NAT64 / Teredo `2001::/32` (IPv6 forms embedding IPv4 — mapped, compatible, NAT64, 6to4 — judged by the embedded address) — IP literals checked before connecting, names through `PublicResolver` (the DNS resolver of the OIDC client and the fetcher), the SMTP host resolved and checked before its transport is built; all of it off with `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` |
| `db.rs` | connection pool options (size 10, 5 s connect / acquire timeout) |
| `app.rs` | `AppState` (db, hosts, secret key, per-space OIDC client cache, the private-endpoints flag, the ingest `Fetcher`, test mail override), top-level router: probes on any host, every other `/api` route behind `auth::layer`; fallbacks (JSON 404 / 405 under `/api`, else SPA for `GET`/`HEAD`), hardening headers on every response (`X-Frame-Options: DENY`, CSP `frame-ancestors 'none'`, `nosniff`, `Referrer-Policy: same-origin`), request tracing, default log filter |
| `error.rs` | `AppError` → `{"code": "...", "fields"?}` (`bad_request` 400, `unauthenticated` 401, `forbidden` 403, `not_found` 404, `method_not_allowed` 405, rule codes 409, `validation` 422, `unavailable` / `busy` 503, `internal` 500); causes only logged (`into_body`, also the MCP tool errors); a 401 carries `WWW-Authenticate: Bearer`. Safety net for database errors: SQLSTATE 23503 / 23505 and `RecordNotUpdated` (the row vanished under an update) → 409 `conflict`, 40P01 / 40001 → 503 `busy` (also through `anyhow` context) |
| `patch.rs` | `Patch<T>` (`Missing` / `Null` / `Value`): one field of a partial write — every upsert input field (`#[serde(default)]`, OpenAPI `T \| null`, not required) — and its merge helpers (`or_default`, `or_keep`, `or_empty`, `required`); the merge semantics: [`api/domain.md`](api/domain.md#merge-writes) |
| `extract.rs` | `Body<T>` (JSON body, bad → 400 JSON, a field the input does not have (`deny_unknown_fields`) → 422 `unknown`; `from_value` is shared with the MCP arguments), `Params<T>` (query string, bad → 400 JSON), path ids, text / e-mail validation |
| `host.rs` | host classification (`Site::Base` / `Site::Space(slug)` / unknown), origins, CSRF `Origin` check (own space origin only), `return_to` validation (a path on the space host) |
| `token.rs` | random tokens, SHA-256 digests, constant-time comparison, PKCE challenge, API token format `an_{prefix}_{secret}` |
| `auth/` | `layer` (host → `Site`; on a space host Bearer / cookie of that space → `Auth`, CSRF, session refresh cookie; the base host has no credentials), `CurrentUser` / `SpaceHost` extractors; `session` (the cookies, pure: host-only session cookie — `__Host-analysis_session` on https, `analysis_session` on http —, 30-day sliding expiry or 24 h absolute in `idp` mode; the `analysis_login` cookie binding a login to its browser), `service` (session create / lookup — valid only for a user of the space's current issuer — / end, the database side of a login: pending login, user upsert, access policy, session in one transaction), `repo` (sessions, pending logins), `oidc` (`OidcConfig`, issuer rule, discovery with its endpoints checked by `egress`, discovery / JWKS cached 1 h, a failed discovery cached 60 s, code + PKCE exchange, ID token verification against JWKS: issuer, audience / `azp`, `exp`, `nbf`, nonce), `claims` (the ID token claims incl. `roles`, the `azp` rule), `clients` (one `Oidc` per space, cached and rebuilt when the space row's settings differ — also after a change on another replica; an entry is evicted when its slug is looked up and missing, or taken by another space), `routes` (login, callback, logout, me, context) |
| `space/` | pure rules: `slug`, `role`, `access` (access modes, the role a login gets, `idp` role mapping, domain list); `scope` (`SpaceScope` + `Viewer` / `Editor` / `Admin` / `Owner` extractors — the only way a handler gets a space id — and `UserViewer` / `UserAdmin` / `UserOwner`, which also refuse API tokens: management is for people); `repo/` (spaces, `users`, `invitations`, `tokens`, `grants` = owner grants); `service/` (scope lookup, `update` (name, `mcp_remove_tools`: a merge) / delete, `members`, `invitations`, `tokens` incl. Bearer authentication, `settings`, `login` = owner grant + policy applied at login, `admin` = the CLI's operations); `routes/` (`PUT` / `DELETE /api/space`, `members`, `invitations`, `tokens`, `settings`); `cli` (flag validation and output of `analysis space …`, over `service::admin`) |
| `domain/` | the content of a space ([`api/domain.md`](api/domain.md)); per module `repo` (data access), `service` (functions over a connection + space id, ) and thin `routes` (which the MCP tools call), the module root holds its types and pure rules: `feeds` (CRUD: upsert by URL, the URL / interval rules; the workers are `ingest`), `tags` (CRUD; `soft`: soft references — `service::keep` drops unknown slugs at write with a `Warning`, `service::merge` the tags of a partial write, `Lookup` / `repo::live_slugs` resolve stored arrays at read, `service::filter` checks a `tag=` filter; `Saved<T>` = a record + `warnings`), `topics` (+ `tree`: depth / cycle rules in memory), `sources` (one record per exact domain: relevance + fetcher settings; merge upsert (`SourceInput` over the stored `SourceSettings`), `validate`: selector / header validation, `rules`: `SiteRules` (`fetches()`: not disabled, not `ignore`) + `Sites` (the exact-domain map a poll uses); a domain without a record gets the defaults; `repo::queue_refetch`: the domain-wide refetch in one `UPDATE` over rows locked in id order), `news` (`input`: the upsert and triage inputs; `service::triage`: topics, tags and status in one transaction — the status route is the triage with only `status`; `service::ingest`: a feed's items — dedup by `(feed, guid)` and canonical URL, also against a concurrent writer (`ON CONFLICT DO NOTHING`), the ignore rule —, `refetch`), `analyses` (`service/write`: upsert / delete + supersede bookkeeping, `service/read`: view and list), `pages` (overview pages and reviews + versions), `skills` (procedures the agent loads: CRUD, ≤ 200 per space), `staleness` (one set-based SQL query: join + `GROUP BY`; work queue), `search`; every upsert merges its input over the row it locked (`*Input::merge` → the validated fields, pure); shared: `kinds` (the text enums), `urls` (domain normalization, canonical URLs), `validate` (slugs, keywords, texts, URL / list size caps), `paging` (`Page`, `Paged`), `UPSERT_ATTEMPTS`; concurrency by row locks and unique keys: [Concurrency](#concurrency) |
| `mcp/` | the MCP server `POST /api/mcp` ([`api/mcp.md`](api/mcp.md)), a route layer: `mod` (`serve`: the scope (viewer+) and the space's `mcp_remove_tools` resolved once — `scope::resolve_with_space` —, then `rmcp`'s Streamable HTTP service, stateless (`NeverSessionManager`, a fresh server per request) with JSON responses; `ServerHandler`: instructions, `tools/list` filtered by role + switch, `tools/call` (a hidden tool = an unknown tool, unknown arguments → `validation`)), `catalog` (the tools: name, `Access` (read / write / remove), description, key arguments, the REST `operationId`), `schema` (input / output JSON Schemas from the OpenAPI document: keys + the operation's query parameters / body properties; the `200` body without descriptions; components as `$defs`), `dispatch` (a call → the REST handler of the same operation with extractors built from the arguments — `Need::checked` re-checks the role —, so results are the REST DTOs and errors the REST bodies) |
| `entity/` | SeaORM entities, one per table (generated `tsv` columns are not mapped); named only by repositories, which re-export the row types (`SpaceModel`, `UserModel`, `TopicModel`, …) |
| `repo_util.rs` | for repositories only: the raw SQL statement builder (`Sql`: numbered binds, pagination), the recursive topic subtree |
| `mail.rs` | `Mailer` trait, SMTP (lettre) built per send from the space's decrypted settings after the egress check of its host, bilingual invitation and test texts, send in a spawned task |
| `ingest/` | the feed and article workers ([Ingest](#ingest)): `mod` (the tasks, `drain`: claim one item per free slot, `off_runtime`: blocking work under a timeout, holding the item's slot), `fetch` (the egress-guarded HTTP client: limits, timeouts, feed slots, redirects, conditional GET, charset, article formats), `parse` (feed-rs → `news::FeedItem`, the `articles` setting), `convert` (the self-contained streaming HTML / markdown / text → safe markdown converter, a crate candidate: `emit` the markdown writer, `html` + `tokens` + `tags` the tokenizer side, `select` the CSS selector subset and its streaming matcher, `markdown` the pulldown-cmark side, `plain` plain text for titles, `escape`; see [Converter](#converter)), `markdown` (ingest's limits for articles, summaries and titles; the cut marks), `poll` (poll a feed, poll-now, the worker drain), `articles` (claim, the site's settings, the `.md` variant, fetch, store), `repo` (the fair `SKIP LOCKED` claims, leases and result writes, database time) |
| `cleanup/` | hourly purge of expired sessions, pending logins, invitations and owner grants (7 days); `repo`: the deletes |
| `health/` | probes: `GET /api/live` (process only) and `GET /api/health` (DB ping in `repo`, 503 `unavailable` when the DB is down) |
| `openapi.rs` | utoipa `ApiDoc`, served at `GET /api/openapi.json` |
| `spa.rs` | rust-embed of `frontend/dist`: files, `index.html` fallback for client routes, cache headers |
| `migration/` | sea-orm-migration `Migrator`, `up_locked` (runs it under an advisory lock); `mYYYYMMDD_NNNNNN_<name>.rs` files on the schema builder (append-only once released: Database below); `ddl` (column / key / index helpers), `domain_idens` / `domain_tables` (the domain migration's names and tables): frozen with the migrations that use them |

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
| `domain::{tags, topics, sources, feeds, news, pages, skills, staleness, search}` | `…/repo.rs` (`news/repo/`: + `ingest`, a feed's batch) | `…/service.rs` | `…/routes.rs` |
| `domain::analyses` | `analyses/repo.rs` | `analyses/service/` (`read`, `write`) | `analyses/routes.rs` |
| `domain` (shared) | — | — | `domain::router` |
| `cleanup` | `cleanup/repo.rs` | `cleanup/mod.rs` (purge, hourly task) | — |
| `ingest` | `ingest/repo.rs` (claims, results) | `ingest/{poll,articles}.rs` (+ pure `fetch`, `parse`, `markdown`, `convert`), `ingest/mod.rs` (the tasks) | `domain::feeds::routes` (poll now), `news::routes::refetch` |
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

### Database

- Migrations run on `serve` start and with `analysis migrate`. They are append-only once released (a `v*`
  tag, or deployed anywhere). Before the first release a migration may be rewritten in place only if
  `pg_dump --schema-only` of a migrated database stays identical, or the migration is not on `master` yet; a
  local dev database that applied the earlier version is then reset with `make db-reset`.
- `migration::up_locked` runs them on a dedicated connection holding the session advisory lock
  `hashtext('analysis:migrate:' || current_schema())`, so concurrently starting replicas and migrate jobs
  wait for each other instead of racing. The key is per schema: parallel test schemas do not serialize.
  Closing the connection releases the lock, also after a failed migration.
- `m20261217_000001_unaccent`: `CREATE EXTENSION unaccent` in schema `public` (a trusted extension: the
  database owner may create it). Pinned to `public` so phase 3 can call `public.unaccent` whatever the
  `search_path`; created under an advisory lock because parallel test schemas share one database. Its
  `down()` is a no-op: the extension is shared by every schema of the database.
- Migrations are written with the schema builder (`Table::create`, `ColumnDef` with checks and defaults,
  composite `ForeignKey`s, `Index::create` incl. GIN, partial and expression indexes, generated `tsv` columns
  via `.generated(…)`); constraint names are Postgres' defaults, standalone index names explicit. Raw SQL only
  where the builder has no form: `CREATE EXTENSION`, the full-text functions and text search configuration,
  `ON DELETE SET NULL (col)` foreign keys and the `DEFERRABLE` page → version key.
- `m20261220_000001_ingest`: `feeds` (below); `news (space_id, feed_id) → feeds` with `ON DELETE SET NULL
  (feed_id)` (deleting a feed keeps its news); the partial unique index `news_feed_guid (space_id, feed_id,
  guid) WHERE feed_id IS NOT NULL AND guid IS NOT NULL`; `news.article_lease_until` (the article fetcher's
  lease), `news.article_source` (`html | markdown | feed`) and the partial index `news_article_pending (created_at) WHERE article_status = 'pending'`;
  `feeds_due (next_poll_at) WHERE enabled` for the poller's claim.
- `m20261221_000001_sources`: renames `source_relevance` to `sources` (rows and their relevance kept,
  constraints renamed to the `sources_*` defaults of Postgres 17), adds the fetch settings columns with their defaults
  (`created_at` of a kept row = its `updated_at`), drops `topic_source_relevance` and adds the index
  `news_space_domain (space_id, domain)` for a domain-wide refetch.
- `m20261222_000001_mcp` (phase 5): `spaces.mcp_remove_tools` (`boolean NOT NULL DEFAULT false`) and the
  table `skills` (below).
- `m20261218_000001_auth_spaces` (uuid keys, `timestamptz`):

| Table | Holds |
|---|---|
| `spaces` | `slug` (unique, DB check of the label shape), `name`; `mcp_remove_tools` (phase 5: the MCP server's `remove_*` tools on); OIDC `oidc_issuer`, `oidc_client_id`, `oidc_client_secret` (encrypted); `smtp_url` (encrypted) + `smtp_from` (both or neither); `access_mode` (`invite_only` / `open` / `idp`), `default_role` (viewer / editor), `allowed_email_domains` (`text[]`) |
| `users` | per space: `(space_id, issuer, subject)` unique = the identity; e-mail, `email_verified`, name refreshed on each login; `last_login_at` (each successful login); `role` (`NULL` = logged in, no access) |
| `sessions` | `user_id`, `token_digest` (SHA-256 of the cookie), `created_at` (the login: `idp` mode's 24 h limit), `last_seen_at`, `expires_at` |
| `login_states` | pending OIDC logins: `state` (key), `space_id`, nonce, PKCE verifier, `return_to`, 10-minute expiry |
| `owner_grants` | `(space_id, email)` (lowercase), `created_at`: pending CLI owner grants, consumed by a verified login within 7 days of `created_at` (renewed by granting again), purged after |
| `invitations` | `space_id`, e-mail, role, `token_digest`, `created_by`, `expires_at` (7 days) |
| `api_tokens` | `space_id`, name, role (DB check: never `owner`), `prefix` (unique), `token_digest`, `created_by`, `last_used_at` |

  Our credentials exist only as digests; the spaces' own secrets only encrypted. `created_by` of
  invitations and tokens is a composite FK `(space_id, created_by) → users (space_id, id)` (`ON DELETE SET
  NULL (created_by)`): the creator is a user of the same space, so a row can never point into another space.
  Deleting a space cascades to all of it; removing a member deletes their user row (and sessions).
  Demoting or removing a member — also by the IdP at login in `idp` mode — deletes their pending
  invitations and API tokens above the new role (all on removal / no role) first, in the same transaction.
- `m20261219_000001_domain`: every table has `space_id`, every cross-row reference is a composite
  `(space_id, id)` foreign key (no link can cross spaces), enumerations are `text` + `CHECK`, slugs have a DB
  check of their shape. Tags are the exception: `tags text[]` (≤ 20 slugs) on topics, news, analyses and
  pages are soft references without a foreign key — writers keep only existing slugs, a tag delete leaves
  the arrays alone, reads resolve them against `tags`.

| Table | Holds |
|---|---|
| `tags` | space-global: `(space_id, slug)` key (slug immutable, DB check of its shape, 1–40), `name`, `description` (≤ 4 KiB), `color` (`#rrggbb`) |
| `topics` | tree: `parent_id` → `(space_id, id)` (`NO ACTION`: no delete with children), `slug` unique per space, `title`, `description`, `position`, `tags text[]` (GIN) |
| `sources` | per exact source domain: `(space_id, domain)` key (normalized, ≤ 500 per space), `relevance`, `include` / `exclude` (`text[]`, ≤ 20 each; selectors parsed by the API), `try_md_variant`, `user_agent` (≤ 200) / `accept_language` (≤ 100; printable ASCII checks), `fetch_articles`, `created_at` / `updated_at` (phase 3 created it as `source_relevance`, with `topic_source_relevance` for topic overrides; phase 4b merged and dropped them) |
| `news` | `url`, `canonical_url` (unique per space; both ≤ 2048 bytes, a `CHECK` that keeps the btree key small), `domain`, `title`, `summary`, `published_at`, `status`, article markdown / status / error / source, `article_lease_until` (phase 4), `feed_id` (FK to `feeds`, set null on delete) + `guid` (≤ 1024 bytes; unique per feed), `tags text[]` (GIN), `tsv` |
| `feeds` | `url` unique per space (≤ 2048 bytes, ≤ 200 feeds per space), `title` (≤ 500, empty = from the feed), `poll_interval_minutes` (5–1440), `enabled`, `articles` (`auto` / `feed` / `fetch`), `etag` / `last_modified` (≤ 1024 bytes), `last_polled_at`, `next_poll_at` (due time), `poll_lease_until` (a poll in progress), `last_error` (≤ 1024 bytes) / `last_error_at`, `consecutive_failures` |
| `news_topics` | triage links (cascade from both sides) |
| `analyses` | `slug` unique per space, texts, `status`, `supersedes_id` (`ON DELETE SET NULL`), `relevance`, `impact`, `confidence`, `tags text[]` (GIN), `keywords text[]` (≤ 30), `tsv` |
| `analysis_topics`, `analysis_sources` (ordered by `position`), `analysis_news` | an analysis' links, cascade with it |
| `pages` | overview pages (`kind = 'page'`, `slug` unique per topic, `title`) and reviews (`kind = 'review'`, one per topic): `position`, the **current** `summary` / `body` (so the search index covers only current versions), `version_id` (deferred FK to its version) / `version_at`, `tags text[]` (GIN; on the page, not the version), `tsv` |
| `skills` | phase 5: `(space_id, slug)` key (the topic slug shape), `name` (1–200), `description` (1–300, one line: a DB check), `body` (≤ 200 KiB), `created_at` / `updated_at`; ≤ 200 per space (an app rule) |
| `page_versions` | every version: `summary`, `body`, author user / token id (no FK: history outlives them) + label, `created_at` |

  **Search**: `fts_unaccent(text)` (IMMUTABLE wrapper over `public.unaccent`) and `fts_doc(text | text[],
  weight)` = `setweight(to_tsvector('simple', fts_unaccent(…)), weight)` feed the stored generated `tsv`
  columns (GIN): analyses title A, summary B, keywords B, body C (tags are filters, not indexed); news title A, summary B, article C (first
  200 000 chars: a tsvector is capped at 1 MB); pages title A, summary B, body C. Queries use
  `websearch_to_tsquery('simple', fts_unaccent(q))`. The text search configuration `fts_headline` (simple +
  the unaccent dictionary) is used only by `ts_headline`, so snippets keep the original diacritics and
  still highlight unaccented matches. Nothing here blocks a later pgvector column. Later, if search over
  large spaces gets slow: `btree_gin` indexes on `(space_id, tsv)` (now the space filter runs after the
  GIN match).

### Concurrency

Concurrent writers — replicas, the CLI, the workers — are ordered by the database alone, inside each
write's transaction (READ COMMITTED): row locks and unique keys, no advisory locks and no in-process
mutexes (they would not span replicas or the CLI). The only advisory locks left are the migration runner's
and the `unaccent` migration's (Database above): schema DDL, not data. A row lock is taken before the read
that decides the write, so the decision holds until commit.

**Lock order** (a transaction takes its locks in this order, each set of rows of one table in one
statement in one global order — `ORDER BY id`, or the canonical URL for an ingest's inserts): **spaces
row → topics → feed (its delete) → news → analyses → pages** (tags, sources and skills stand alone: no write
locks them together with another kind). Two rules keep a write from locking rows after others it already
holds, the classic deadlock: a multi-row statement takes its rows in that one order, and a write whose
row set depends on rows other writers change (the supersede edges) takes the space row instead of the
rows. Whatever a `DELETE` cascades to (`SET NULL` / `CASCADE` over many rows, in scan order) is locked in
id order first, or is guarded by a lock taken before it (below).

**What waits on the spaces row** (`FOR NO KEY UPDATE`): topic upserts and deletes, feed, source and skill
creates, every analysis upsert and delete, member role changes and removals (also a demotion at login),
token and invitation creates. Writes of different records otherwise never wait for each other.

| Write | Locks | Why it is enough |
|---|---|---|
| tag upsert | `INSERT … ON CONFLICT DO NOTHING`; else the row `FOR NO KEY UPDATE`, update | the key decides created (201) vs replaced (200); a delete in between: another round (`UPSERT_ATTEMPTS`, then `409 conflict`) |
| news upsert (manual) | the same on `(space_id, canonical_url)` | as tags |
| feed ingest | its inserts: the rows sorted by canonical URL, `ON CONFLICT DO NOTHING` (any unique key) | a concurrent writer's entry is a duplicate, the counts come from `RETURNING id`; an insert holds the unique key of each row it stored until commit, and two feeds sharing entries take them in one order (the guid key is per feed, and one feed is polled under a lease) |
| news triage / status / refetch | the item `FOR NO KEY UPDATE` (triage: its topics `FOR KEY SHARE` first) | status rules are read-modify-write of one row |
| topic upsert / delete | the **spaces row** `FOR NO KEY UPDATE` | the tree rules (no cycle, delete without children) span rows |
| writes linking topics (triage, analysis) | the topics `FOR KEY SHARE` while resolving the slugs | what the FK check takes, but before deciding: a topic delete waits for the write, or the write finds the topic gone (`422 unknown`); topic edits do not wait |
| analysis upsert / delete | the **spaces row** `FOR NO KEY UPDATE`; then (upsert) its topics `FOR KEY SHARE`, its news `FOR NO KEY UPDATE` (gone: `422 news unknown`); no analysis row lock | which analysis rows a write touches (the record, the one it supersedes, its target, the ones superseding it — a delete nulls their `supersedes_id`) depends on the supersede edges other writers change: locked row by row, a row found later would be locked after rows held, out of order. Analysis writes of a space run one at a time, so the edges, the statuses (`held`, restore) and the cycle check hold; a news delete waits or makes it a 422 |
| page / review write | the page `FOR NO KEY UPDATE`; a new one: the topic `FOR NO KEY UPDATE` first, then look again | versions of a page are sequential; creates of a topic take turns (key, next position); a deleted topic is a 404 |
| feed / source / skill upsert | the row by key `FOR NO KEY UPDATE`; a new one: the **spaces row** first, then look again and count | the caps (200 feeds, 500 sources, 200 skills) are exact |
| member role change / removal, a demotion at login | the **spaces row** `FOR NO KEY UPDATE` | "at least one owner" spans the members' rows; chosen over locking the owner rows: one row whatever the members, and the set of owner rows itself changes under a promotion |
| token / invitation create | the **spaces row** `FOR NO KEY UPDATE`, then the creator's role re-read and the cap checked against it | a demotion drops the grants above the new role under the same lock: a create in flight waits for it and is refused, never left above the role |
| feed delete | the feed `FOR UPDATE` (an ingest's inserts of it wait), its news `ORDER BY id FOR NO KEY UPDATE`, then the delete | the FK's `SET NULL (feed_id)` would update the news in scan order, against writers holding them in id order |
| domain-wide refetch, an analysis marking news `analyzed` | the news rows `ORDER BY id FOR NO KEY UPDATE` | multi-row updates in id order |
| feed / article claims | `FOR UPDATE SKIP LOCKED` + leases (Ingest) | |

`FOR NO KEY UPDATE` on the spaces row excludes the other lockers of the space row but not the `KEY SHARE`
of the foreign key checks: ordinary inserts of the space never wait for it.

**Deletes and their cascades**: a single-row delete is ordered by its own row lock; what it cascades to
must not be taken in scan order against writers that lock those rows in id order. The feed delete
locks its news first (table above). The others need nothing more: a topic delete holds the spaces row,
and its writers lock the topic first (`KEY SHARE` of a link, a new page) or hold one page only; a news
delete cascades to link rows whose writers lock the item first; an analysis delete holds the spaces
row like every analysis write; a member removal drops the member's tokens and invitations before the
row (the `SET NULL (created_by)` finds none). The space delete (CLI only, `space delete <slug> --yes`)
cascades to everything and is not ordered against live writers: run it on a space no one uses.

**Reads after a commit**: a delete waiting on a writer's lock runs the moment the writer commits, so
a response that must see the written rows is read inside the write's transaction (a page write
reads its view before the commit). A read outside a transaction that finds one row and then misses
its dependent (a page without its current version) treats it as deleted meanwhile: 404, not 500.

A race no rule covers (a constraint changed under a writer) is still `409 conflict`; a deadlock or
serialization failure (`40P01` / `40001`) remains the fallback as `503 busy` (retry), never a 500.

## Ingest

`serve` spawns two Tokio tasks next to the cleanup (`ingest::spawn`); tests never start them and drive the
same functions directly. Tunables are constants in `ingest/` (not env): tick 30 s (feeds) / 10 s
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
- **Article worker**: the same drain over `pending` articles (lease `article_lease_until`, fair across
  spaces, oldest first within one), 4 at a time, and writes the result only `WHERE article_status =
  'pending' AND article_lease_until = <its lease>`: a refetch, a manual article or a newer claim meanwhile
  wins over a late result. A crashed worker's rows are claimed again after 10 minutes. No other lock: it
  updates one row. Per claim one query looks up the source record of now (exactly `news.domain`; none →
  the defaults): `fetch_articles = false` or `ignore` stores `none` without fetching; otherwise
  the `.md` variant is tried first when set (any failure falls back to the page), the site's
  `User-Agent` / `Accept-Language` go with both requests and its selectors filter the HTML. A feed whose `articles` setting takes the entry's own content (`auto` from 1500
  characters of text, `feed`) stores it at ingest (`article_source: feed`) and never queues a fetch.
- **Egress** (`ingest::fetch::Fetcher`, one reqwest client in `AppState`, with its `Timeouts` and the feed
  slots): the URL and every redirect target (≤ 5) pass `egress::fetch_url_allowed` (http / https, ports 80 /
  443 / 8080 / 8443, no credentials, IP literals public), names resolve through `PublicResolver`; no proxy;
  `User-Agent: analysis-feed/<version>` (an article fetch may replace it and add `Accept-Language` from the
  site's settings; nothing else). Feeds: 20 s, 5 MiB; articles: 15 s, 5 MiB, HTML or markdown
  (`Accept: text/markdown, text/html;q=0.9, …`). The timeout covers the body; the cap counts decompressed
  bytes (gzip bombs stop at it). `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` lifts the address and port rule (tests,
  local feeds).
- **Untrusted content**: feed XML through feed-rs / quick-xml (no DTD, no external entities). Input caps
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

### Converter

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

## Configuration (env)

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `ANALYSIS__DATABASE_URL` | yes | — | `postgres://` / `postgresql://` URL (`serve` and `migrate`) |
| `ANALYSIS__PUBLIC_URL` | `serve`, `space` | — | `http(s)://host[:port]`, no path / query / credentials, a DNS name (not an IP); the base host, spaces on `{slug}.{host}` (each space's OIDC redirect URI: `{space origin}/api/auth/callback`) |
| `ANALYSIS__SECRET_KEY` | `serve`, `space` | — | 32 random bytes, standard base64 (`openssl rand -base64 32`); encrypts the spaces' OIDC client secrets and SMTP URLs (redacted). Changing it makes the stored secrets unreadable (see Recovery) |
| `ANALYSIS__LISTEN` | no | `0.0.0.0:3000` | socket address `IP:port` |
| `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` | no | `false` | `true` / `false`: a space's OIDC issuer / endpoints may be plain http on loopback and any https host, its SMTP, feeds and articles any host, private addresses included (`egress.rs`). Local development and tests only (`.env.example` sets it); in production an owner could otherwise point them at internal services (SSRF) |
| `RUST_LOG` | no | `analysis=info,tower_http=info,sea_orm_migration=info` | tracing filter (one INFO line per request) |

An empty value counts as unset. Errors never echo a value (it may carry credentials). `.env.example`
documents the local setup; the Makefile sources `.env` with bash (shell quoting) for `dev-server`, `migrate`,
`space` and `test-integration`. OIDC and SMTP are not env settings: they are per space (CLI and settings UI).

## Frontend (`frontend/`)

Vue 3 (`<script setup>`) + TypeScript + Vite + Tailwind 4 + Pinia + vue-router + vue-i18n.

| Path | Role |
|---|---|
| `src/api/schema.d.ts` | **generated** from the OpenAPI document (`make frontend-api-types`) — never edit |
| `src/api/client.ts` | `get(path)` and `send(method, path, {params, body})` typed by the generated `paths` (204 → `undefined`); non-2xx → `ApiError(status, code, fields)`, network → status 0; `types.ts` names schema shapes |
| `src/stores/` | Pinia stores: `context` (`/api/context`, loaded before the router: host kind, user, space, role, `can`, `loginUrl` = `/api/auth/login?return_to=<path>` on the same host), `space` (members, invitations + accept, tokens, rename, delete), `settings` (the owner's OIDC / SMTP / access settings) |
| `src/i18n/`, `src/locales/{cs,en}.json` | vue-i18n; locale = stored choice → browser language → `en`; parity test |
| `src/router/`, `src/views/` | the route set is chosen by `context.kind` — base: `/` (static landing page); space: `/members` (also `/`), `/invitations`, `/tokens`, `/settings` (tabs General; owners also Authentication, E-mail, Access in `views/space/settings/`), `/invite/:token` — with a `meta.minRole` guard (below it → not-found view); a space host without membership shows the no-access view (login button, or "signed in as … without access"), except on `/invite/:token`; with `space.managed_by_idp` role changes and invitation creation are hidden; `host.ts` derives the base host for leaving a deleted space |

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
(`test_<pid>_<nanos>_<n>`), runs every migration into it (`up_locked`) with that schema as `search_path`, and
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
review, analysis and news item seeded per space) in `roles_domain.rs`.

Phase 3 tests are the binary `tests/domain/` (`Ctx`: a schema, the router and a `Fixture` space; requests as
its editor): `topics.rs` (tree CRUD, cycles, depth, delete rules), `sources.rs` (relevance per exact
domain, the defaults without a record, list filter), `news.rs` (canonical dedup, ignore rule, triage, status changes, filters), `analyses.rs` (merge
upsert, links, supersede / restore, filters), `merge.rs` (per kind: omitted kept, `null` cleared / reset,
`[]` emptied, required on create; the triage with `status`; no version for an unchanged page / review),
`skills.rs` (CRUD, validation, the list without bodies, the 200 cap also under parallel creates, isolation), `pages.rs` (versions, no-op writes, staleness, review, work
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
feeds; leases vs interval change and poll-now; fairness across spaces; the worker drain), `sites.rs` (source
records at fetch time against `site_pages.rs`: selectors, include miss, `.md` variant, its skips and
fallbacks, headers seen by the server, fetching disabled or `ignore`), `sites_api.rs` (records, validation,
the 500 cap, the domain-wide refetch of the exact domain, space isolation). The role table has the feed,
refetch and sources routes. `tests/migration.rs` also rolls the domain, ingest, sources and MCP migrations back and
forth and checks that the sources migration keeps the phase 3 relevance rows. `src/layering/` (unit tests) checks
the layering rule over the sources, and that `ingest::convert` stays self-contained (`layering/converter.rs`).
Phase 5 MCP tests are the binary `tests/mcp/` (`Ctx`, `Client`: JSON-RPC `POST /api/mcp` with a token or
session; `ok` checks every result against the tool's output schema with `jsonschema`): `access.rs`
(initialize, `tools/list` per role / credential and with the remove switch, hidden tools = unknown tools, 401
/ 404 / CSRF / 405, space isolation), `tools.rs` (every tool once, reads equal the REST responses, error
bodies, unknown arguments, protocol errors, merge). `src/mcp/tests.rs`: unique names, descriptions, the
schemas valid JSON Schema.

## Delivery

- `rust-toolchain.toml` (1.100.1) = CI (`dtolnay/rust-toolchain`) = `Dockerfile` (`rust:1.100.1-trixie`);
  Node `frontend/.nvmrc` (22) = `Dockerfile` (`node:22-…`). `make pins-check` (part of `make lint`) fails
  when they disagree.
- CI (`.github/workflows/ci.yml`): Postgres 17 service (matches production; Debian 13 ships 17, 18 would need an external repo), `make frontend-install`, `make lint`, `make test`.
- Release (`.github/workflows/docker.yml`): tag `v*` → runs the CI gate (reusable `ci.yml`), then
  `ghcr.io/<repo>:<semver>`; `latest` moves only for a release tag, never for a prerelease (`v1.2.0-rc.1`).
- Image: node build → rust build → `debian:trixie-slim`, non-root uid 10001, `ENTRYPOINT analysis`,
  `CMD serve`, port 3000. BuildKit cache mounts keep npm's cache and cargo's registry + `target/` between
  local builds (the binary is copied out of the mounted `target/`); in CI only the layer cache (gha) applies.
- k8s probes: liveness `GET /api/live`, readiness `GET /api/health`; `terminationGracePeriodSeconds` ≥ 30
  (the server drains for at most 25 s).
