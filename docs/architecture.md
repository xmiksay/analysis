# Analysis — architecture

State after phase 2 (auth + spaces). Scope, decisions and the later phases: [`plan.md`](plan.md); the HTTP
routes, access model and role rules: [`api.md`](api.md).

## Overview

One Rust binary (`analysis`) serves a JSON API under `/api` and the Vue SPA, which is embedded in the
binary, on every other path. State lives in PostgreSQL 18 (SeaORM). The system never calls an LLM.

```
analysis serve    migrate, then HTTP on ANALYSIS__LISTEN until SIGTERM / SIGINT (drains ≤ 25 s)
analysis migrate  apply pending migrations and exit (k8s Job / init container)
analysis openapi  print the OpenAPI document (source of the frontend's wire types)
analysis space create <slug> --name <name> --owner-email <email>
                  create a space + an owner invitation (link printed, e-mailed with SMTP)
analysis space list | analysis space delete <slug> --yes
```

`space` commands need `ANALYSIS__DATABASE_URL`, `ANALYSIS__PUBLIC_URL` (for the link) and optionally SMTP,
not the OIDC settings; they run pending migrations first. No HTTP route creates a space.

## Backend (`src/`)

| Module | Role |
|---|---|
| `main.rs` | clap CLI, tracing setup, `serve` / `migrate` / `openapi` / `space …`; `serve` also spawns the cleanup task |
| `shutdown.rs` | SIGINT / SIGTERM, graceful drain capped at 25 s (under k8s' 30 s grace period) |
| `config/` | `ANALYSIS__*` env → `Config` (`serve`) / `CliConfig` (`space`), validated at start, every problem reported at once; `Secret` redacts credentials in `Debug` |
| `db.rs` | connection pool options (size 10, 5 s connect / acquire timeout) |
| `app.rs` | `AppState` (db, hosts, OIDC client, optional mailer), top-level router: probes on any host, every other `/api` route behind `auth::layer`; fallbacks (JSON 404 / 405 under `/api`, else SPA for `GET`/`HEAD`), hardening headers on every response (`X-Frame-Options: DENY`, CSP `frame-ancestors 'none'`, `nosniff`, `Referrer-Policy: same-origin`), request tracing, default log filter |
| `error.rs` | `AppError` → `{"code": "...", "fields"?}` (`bad_request` 400, `unauthenticated` 401, `forbidden` 403, `not_found` 404, `method_not_allowed` 405, rule codes 409, `validation` 422, `unavailable` 503, `internal` 500); causes only logged |
| `extract.rs` | `Body<T>` (JSON body, bad → 400 JSON), path ids, text / e-mail validation |
| `host.rs` | host classification (`Site::Base` / `Site::Space(slug)` / unknown), origins, CSRF `Origin` check, `return_to` validation |
| `token.rs` | random tokens, SHA-256 digests, constant-time comparison, PKCE challenge, API token format `an_{prefix}_{secret}` |
| `auth/` | `layer` (host → `Site`, Bearer / cookie → `Auth`, CSRF, session refresh cookie), `CurrentUser` / `BaseHost` extractors; `session` (session cookie, sliding expiry; the `analysis_login` cookie binding a login to its browser), `oidc` (discovery, code + PKCE exchange, ID token verification against JWKS: issuer, audience / `azp`, `exp`, `nbf`, nonce), `routes` (login, callback, logout, me, context) |
| `space/` | `slug` and `role` rules (pure), `scope` (`SpaceScope` + `Viewer` / `Editor` / `Admin` / `Owner` extractors — the only way a handler gets a space id — and `UserViewer` / `UserAdmin` / `UserOwner`, which also refuse API tokens: management is for people), "my spaces" / rename / delete, `members`, `invitations`, `tokens`, `cli` |
| `entity/` | SeaORM entities, one per table |
| `mail.rs` | `Mailer` trait, SMTP (lettre) implementation, bilingual invitation text, send in a spawned task |
| `cleanup.rs` | hourly purge of expired sessions, pending logins and invitations |
| `health.rs` | probes: `GET /api/live` (process only) and `GET /api/health` (DB ping, 503 `unavailable` when the DB is down) |
| `openapi.rs` | utoipa `ApiDoc`, served at `GET /api/openapi.json` |
| `spa.rs` | rust-embed of `frontend/dist`: files, `index.html` fallback for client routes, cache headers |
| `migration/` | sea-orm-migration `Migrator`, `up_locked` (runs it under an advisory lock); append-only `mYYYYMMDD_NNNNNN_<name>.rs` files |

Rules every new route follows: handlers return `Result<_, AppError>`; a space route takes one of the role
extractors and scopes every query by its `space_id`; a new route is added to `openapi.rs` with a unique
`operation_id` (unit-tested: duplicates make the generated types merge routes) and the frontend types are
regenerated (`make frontend-api-types`; `make lint` fails on stale types).

### HTTP surface

The application routes (auth, spaces, members, invitations, tokens) are documented in [`api.md`](api.md).

| Path | Answer |
|---|---|
| `GET /api/live` | 200 `{"status":"ok"}`, never touches the DB — k8s **liveness** probe |
| `GET /api/health` | 200 `{"status":"ok"}` / 503 `{"code":"unavailable"}` (DB ping) — k8s **readiness** probe |
| `GET /api/openapi.json` | OpenAPI 3.1 document |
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

- Migrations run on `serve` start and with `analysis migrate`. They are append-only.
- `migration::up_locked` runs them on a dedicated connection holding the session advisory lock
  `hashtext('analysis:migrate:' || current_schema())`, so concurrently starting replicas and migrate jobs
  wait for each other instead of racing. The key is per schema: parallel test schemas do not serialize.
  Closing the connection releases the lock, also after a failed migration.
- `m20261217_000001_unaccent`: `CREATE EXTENSION unaccent` in schema `public` (a trusted extension: the
  database owner may create it). Pinned to `public` so phase 3 can call `public.unaccent` whatever the
  `search_path`; created under an advisory lock because parallel test schemas share one database. Its
  `down()` is a no-op: the extension is shared by every schema of the database.
- `m20261218_000001_auth_spaces` (raw SQL, uuid keys, `timestamptz`):

| Table | Holds |
|---|---|
| `users` | `(issuer, subject)` unique = the identity; e-mail, `email_verified` and name refreshed on each login |
| `sessions` | `token_digest` (SHA-256 of the cookie), `last_seen_at`, `expires_at` |
| `login_states` | pending OIDC logins: `state` (key), nonce, PKCE verifier, `return_to`, 10-minute expiry |
| `spaces` | `slug` (unique, DB check of the label shape), `name` |
| `space_members` | `(space_id, user_id)` key, `role` (`viewer`…`owner`; one or more owners) |
| `invitations` | `space_id`, e-mail, role, `token_digest`, `created_by`, `expires_at` (7 days) |
| `api_tokens` | `space_id`, name, role (DB check: never `owner`), `prefix` (unique), `token_digest`, `last_used_at` |

  Secrets exist only as digests. `created_by` of invitations and tokens is a composite FK
  `(space_id, created_by) → space_members` (`ON DELETE SET NULL (created_by)`): the creator is a member of
  the same space, so a row can never point into another space. Deleting a space cascades to all of it.
  Demoting or removing a member deletes their pending invitations and API tokens above the new role (all on
  removal) first, in the same locked transaction — so `created_by` NULL means a CLI invitation.

## Configuration (env)

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `ANALYSIS__DATABASE_URL` | yes | — | `postgres://` / `postgresql://` URL (`serve` and `migrate`) |
| `ANALYSIS__PUBLIC_URL` | `serve`, `space` | — | `http(s)://host[:port]`, no path / query / credentials, a DNS name (not an IP); the base host, spaces on `{slug}.{host}`; cookie `Domain`; OIDC redirect URI `{PUBLIC_URL}/api/auth/callback` |
| `ANALYSIS__OIDC_ISSUER` | `serve` | — | issuer URL exactly as the provider names itself (https; http only on localhost / 127.0.0.1) |
| `ANALYSIS__OIDC_CLIENT_ID` | `serve` | — | client id (= expected ID token audience) |
| `ANALYSIS__OIDC_CLIENT_SECRET` | `serve` | — | client secret (redacted) |
| `ANALYSIS__SMTP_URL` | no | — | `smtp://` / `smtps://user:pass@host:port` (redacted); with `SMTP_FROM`, both or neither |
| `ANALYSIS__SMTP_FROM` | with `SMTP_URL` | — | sender, `Analysis <noreply@example.com>` |
| `ANALYSIS__LISTEN` | no | `0.0.0.0:3000` | socket address `IP:port` |
| `RUST_LOG` | no | `analysis=info,tower_http=info,sea_orm_migration=info` | tracing filter (one INFO line per request) |

An empty value counts as unset. Errors never echo a value (it may carry credentials). `.env.example`
documents the local setup; the Makefile sources `.env` with bash (shell quoting) for `dev-server`, `migrate`,
`space` and `test-integration`.

## Frontend (`frontend/`)

Vue 3 (`<script setup>`) + TypeScript + Vite + Tailwind 4 + Pinia + vue-router + vue-i18n.

| Path | Role |
|---|---|
| `src/api/schema.d.ts` | **generated** from the OpenAPI document (`make frontend-api-types`) — never edit |
| `src/api/client.ts` | `get(path)` and `send(method, path, {params, body})` typed by the generated `paths` (204 → `undefined`); non-2xx → `ApiError(status, code, fields)`, network → status 0; `types.ts` names schema shapes |
| `src/stores/` | Pinia stores: `context` (`/api/context`, loaded before the router: host kind, user, space, role, `can`, `loginUrl`), `space` (members, invitations, tokens, rename, delete), `spaces` (my spaces, accept invitation) |
| `src/i18n/`, `src/locales/{cs,en}.json` | vue-i18n; locale = stored choice → browser language → `en`; parity test |
| `src/router/`, `src/views/` | the route set is chosen by `context.kind` — base: `/`, `/invite/:token`; space: `/members` (also `/`), `/invitations`, `/tokens`, `/settings` — with a `meta.minRole` guard (below it → not-found view); a space host without membership shows the no-access view; `views/base/`, `views/space/`, `components/` |

Dev: `make dev-server` (backend on :3000) + `make dev-frontend` (Vite on `http://analysis.localhost:5173`,
proxies `/api` with the original `Host`). Browsers reject a cookie `Domain=localhost`, hence the
`analysis.localhost` base host; spaces are `http://{slug}.analysis.localhost:5173` (`*.localhost` resolves
to loopback in browsers).

## Tests

| Kind | Where | Run |
|---|---|---|
| Rust unit | `#[cfg(test)] mod tests` next to the code | `make test-unit` |
| Rust integration | `tests/*.rs`, harness `tests/common/` | `make test-integration` |
| Frontend | `frontend/src/**/*.test.ts` (Vitest, jsdom) | `make test-frontend` |

Integration harness: `TestDb::new()` connects to `TEST_DATABASE_URL`, creates a unique schema
(`test_<pid>_<nanos>_<n>`), runs every migration into it (`up_locked`) with that schema as `search_path`, and
drops it on `Drop` (a failed drop is printed to stderr). Tests run in parallel; without Postgres they fail
with a pointer to `.env.example`, never skip. `TestDb::app()` gives the full router; tests that never touch
the database use `common::app_without_db()` (lazy pool to a closed port, no schema). `common::get` /
`common::send` send one request through the router in-process.

Phase 2 tests live in one binary, `tests/access/` (one link step): `common::request::req` sends a request
with `Host` and a session cookie (+ the page's `Origin` on mutations) or a Bearer token; `common::seed`
creates users, spaces, members, sessions and tokens, and `Fixture` a space with one member per role, an
outsider and tokens; `common::oidc::OidcMock` is an in-process OpenID provider on 127.0.0.1 (discovery,
JWKS, a token endpoint checking client secret + redirect URI + PKCE, ES256 ID tokens with keys generated per
run; extra JWKS keys, key rotation, raw tokens, JWKS fetch count); `common::mail::Captured` records mails
instead of sending; `common::logs::capture` records log output. `roles.rs` asserts the access decision of
every space route for every kind of caller in one table, and that every OpenAPI operation is in it or in its
list of non-space routes; `oidc.rs` covers rejected ID tokens, `grants.rs` what a demotion / removal revokes.

## Delivery

- `rust-toolchain.toml` (1.100.1) = CI (`dtolnay/rust-toolchain`) = `Dockerfile` (`rust:1.100.1-trixie`);
  Node `frontend/.nvmrc` (22) = `Dockerfile` (`node:22-…`). `make pins-check` (part of `make lint`) fails
  when they disagree.
- CI (`.github/workflows/ci.yml`): Postgres 18 service, `make frontend-install`, `make lint`, `make test`.
- Release (`.github/workflows/docker.yml`): tag `v*` → runs the CI gate (reusable `ci.yml`), then
  `ghcr.io/<repo>:<semver>`; `latest` moves only for a release tag, never for a prerelease (`v1.2.0-rc.1`).
- Image: node build → rust build → `debian:trixie-slim`, non-root uid 10001, `ENTRYPOINT analysis`,
  `CMD serve`, port 3000. BuildKit cache mounts keep npm's cache and cargo's registry + `target/` between
  local builds (the binary is copied out of the mounted `target/`); in CI only the layer cache (gha) applies.
- k8s probes: liveness `GET /api/live`, readiness `GET /api/health`; `terminationGracePeriodSeconds` ≥ 30
  (the server drains for at most 25 s).
