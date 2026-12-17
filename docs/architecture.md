# Analysis — architecture

State after phase 1 (skeleton). Scope, decisions and the later phases: [`plan.md`](plan.md).

## Overview

One Rust binary (`analysis`) serves a JSON API under `/api` and the Vue SPA, which is embedded in the
binary, on every other path. State lives in PostgreSQL 18 (SeaORM). The system never calls an LLM.

```
analysis serve    migrate, then HTTP on ANALYSIS__LISTEN until SIGTERM / SIGINT
analysis migrate  apply pending migrations and exit (k8s Job / init container)
analysis openapi  print the OpenAPI document (source of the frontend's wire types)
```

## Backend (`src/`)

| Module | Role |
|---|---|
| `main.rs` | clap CLI, tracing setup, `serve` (graceful shutdown) / `migrate` / `openapi` |
| `config.rs` | `ANALYSIS__*` env → `Config`, validated at start; every problem reported at once |
| `db.rs` | connection pool options (size 10, 5 s connect / acquire timeout) |
| `app.rs` | `AppState`, top-level router: `/api/*` routes, one fallback (`/api/*` → JSON 404, else SPA), request tracing |
| `error.rs` | `AppError` → `{"code": "..."}` (`not_found` 404, `unavailable` 503, `internal` 500); causes only logged |
| `health.rs` | `GET /api/health`: DB ping → `{"status":"ok"}`, 503 `unavailable` when the DB is down |
| `openapi.rs` | utoipa `ApiDoc`, served at `GET /api/openapi.json` |
| `spa.rs` | rust-embed of `frontend/dist`: files, `index.html` fallback for client routes, cache headers |
| `migration/` | sea-orm-migration `Migrator`; append-only `mYYYYMMDD_NNNNNN_<name>.rs` files |

Rules every new route follows: handlers return `Result<_, AppError>`; a new route is added to
`openapi.rs` and the frontend types are regenerated (`make frontend-api-types`; `make lint` fails on stale
types).

### HTTP surface

| Path | Answer |
|---|---|
| `GET /api/health` | 200 `{"status":"ok"}` / 503 `{"code":"unavailable"}` |
| `GET /api/openapi.json` | OpenAPI 3.1 document |
| any other `/api`, `/api/…` | 404 `{"code":"not_found"}` |
| `/assets/*` (Vite, content-hashed) | file, `Cache-Control: public, max-age=31536000, immutable` |
| other existing file (`/favicon.svg`) | file, `Cache-Control: no-cache` |
| missing path with an extension | 404 (never `index.html`, which a browser would parse as JS/CSS) |
| anything else | `index.html` (`no-cache`), resolved by the Vue router |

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
- `m20261217_000001_unaccent`: `CREATE EXTENSION unaccent` in schema `public` (a trusted extension: the
  database owner may create it). Pinned to `public` so phase 3 can call `public.unaccent` whatever the
  `search_path`; created under an advisory lock because parallel test schemas share one database.

## Configuration (env)

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `ANALYSIS__DATABASE_URL` | yes | — | `postgres://` / `postgresql://` URL (`serve` and `migrate`) |
| `ANALYSIS__PUBLIC_URL` | `serve` | — | `http(s)://host[:port]`, no path / query / credentials; base host of the spaces (phase 2) |
| `ANALYSIS__LISTEN` | no | `0.0.0.0:3000` | socket address `IP:port` |
| `RUST_LOG` | no | `analysis=info,tower_http=info,sea_orm_migration=info` | tracing filter |

An empty value counts as unset. `.env.example` documents the local setup.

## Frontend (`frontend/`)

Vue 3 (`<script setup>`) + TypeScript + Vite + Tailwind 4 + Pinia + vue-router + vue-i18n.

| Path | Role |
|---|---|
| `src/api/schema.d.ts` | **generated** from the OpenAPI document (`make frontend-api-types`) — never edit |
| `src/api/client.ts` | `get(path)` typed by the generated `paths`; non-2xx → `ApiError(status, code)`, network → status 0 |
| `src/stores/` | Pinia stores (`health`) |
| `src/i18n/`, `src/locales/{cs,en}.json` | vue-i18n; locale = stored choice → browser language → `en`; parity test |
| `src/router/`, `src/views/` | routes (`/`, catch-all not-found) and views |

Dev: `make dev-server` (backend on :3000) + `make dev-frontend` (Vite, proxies `/api` with the original
`Host`).

## Tests

| Kind | Where | Run |
|---|---|---|
| Rust unit | `#[cfg(test)] mod tests` next to the code | `make test-unit` |
| Rust integration | `tests/*.rs`, harness `tests/common/` | `make test-integration` |
| Frontend | `frontend/src/**/*.test.ts` (Vitest, jsdom) | `make test-frontend` |

Integration harness: `TestDb::new()` connects to `TEST_DATABASE_URL`, creates a unique schema
(`test_<pid>_<nanos>_<n>`), runs every migration into it with that schema as `search_path`, and drops it on
`Drop`. Tests run in parallel; without Postgres they fail with a pointer to `.env.example`, never skip.
`TestDb::app()` gives the full router; `common::get` sends one request through it in-process.

## Delivery

- `rust-toolchain.toml` (1.100.1) = CI (`dtolnay/rust-toolchain`) = `Dockerfile` (`rust:1.100.1-trixie`);
  Node from `frontend/.nvmrc` (22). CI checks that the pins agree.
- CI (`.github/workflows/ci.yml`): Postgres 18 service, `make frontend-install`, `make lint`, `make test`.
- Release (`.github/workflows/docker.yml`): tag `v*` → `ghcr.io/<repo>:<semver>` + `latest`.
- Image: node build → rust build → `debian:trixie-slim`, non-root uid 10001, `ENTRYPOINT analysis`,
  `CMD serve`, port 3000.
