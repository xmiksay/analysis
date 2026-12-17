# Analysis

Durable memory for following topics over time (a stock, a product, a stream of bugs): news flow in from RSS,
an external agent (Claude over MCP) writes small, sourced, ADR-like **analyses**, and from them keeps each
topic's **overview** pages and **review** current. Analysis itself is storage + RSS ingest + REST/MCP + a web
UI; it never calls an LLM.

Rust (Axum, SeaORM, PostgreSQL 18) with the Vue 3 SPA embedded in the binary. Scope and phases:
[`docs/plan.md`](docs/plan.md); module layout, env vars and tests: [`docs/architecture.md`](docs/architecture.md);
HTTP routes and the access model: [`docs/api.md`](docs/api.md).

Status: phase 2 (auth + spaces) — OIDC login, sessions, spaces on subdomains (created by the CLI), members
and roles, invitations (+ SMTP), API tokens; minimal UI for all of it.

## Development setup

Requirements: Rust (the toolchain in `rust-toolchain.toml` is picked up automatically), Node 22
(`frontend/.nvmrc`), PostgreSQL 18 on `localhost:5432`.

```sh
# one-time, as a Postgres superuser
psql -U postgres -c "create role analysis login password 'analysis'" \
  -c "create database analysis owner analysis" \
  -c "create database analysis_test owner analysis"

make frontend-install
cp .env.example .env # then set ANALYSIS__OIDC_* to a client of your OpenID provider
make dev-server      # backend on :3000 (migrates on start)
make dev-frontend    # Vite on http://analysis.localhost:5173, proxies /api to :3000
make space ARGS='create demo --name "Demo" --owner-email you@example.com'
```

Open `http://analysis.localhost:5173`, log in, then open the printed invitation link to become the owner of
`http://demo.analysis.localhost:5173`. Browsers reject a cookie for `Domain=localhost`, hence the
`analysis.localhost` base host. Register `http://analysis.localhost:5173/api/auth/callback` as the redirect
URI at the provider. The Makefile defaults match the setup above; put overrides into `.env`.

## Make targets

`make help` lists them all.

| Target | What it does |
|---|---|
| `build` | build the SPA, then the release binary with the SPA embedded |
| `dev-server` / `dev-frontend` | run the backend / the Vite dev server |
| `migrate` | apply pending migrations and exit |
| `space` | space CLI: `make space ARGS='create <slug> --name … --owner-email …'`, `ARGS=list`, `ARGS='delete <slug> --yes'` |
| `frontend-install` / `frontend-build` | `npm ci` / build the SPA into `frontend/dist` |
| `frontend-api-types` | regenerate `frontend/src/api/schema.d.ts` from the backend's OpenAPI document |
| `fmt` | `cargo fmt` |
| `lint` | `pins-check` (Rust / Node versions agree), `lint-backend` (fmt check + clippy `-D warnings`), `lint-frontend` (ESLint + vue-tsc), `api-types-check` |
| `test` | `test-unit`, `test-integration` (needs Postgres, builds the SPA), `test-frontend` |
| `docker-build` | build the image (`IMAGE=…` to tag) |
| `clean` | remove build artifacts |

`make lint` and `make test` are the gate CI runs; both must be green before a push.

## Running

```sh
ANALYSIS__DATABASE_URL=postgres://… ANALYSIS__PUBLIC_URL=https://analysis.example.com \
ANALYSIS__OIDC_ISSUER=https://id.example.com ANALYSIS__OIDC_CLIENT_ID=… ANALYSIS__OIDC_CLIENT_SECRET=… \
  analysis serve
analysis space create acme --name "Acme" --owner-email boss@example.com   # → https://acme.analysis.example.com
```

DNS / ingress must route both `analysis.example.com` and `*.analysis.example.com` to the service. SMTP
(`ANALYSIS__SMTP_URL`, `ANALYSIS__SMTP_FROM`) is optional; see `.env.example`.

The image (`ghcr.io/xmiksay/analysis`, built on tags `v*` after the CI gate passes) runs `analysis serve` on
port 3000 as a non-root user. `analysis migrate` applies migrations and exits; concurrent runs wait on an
advisory lock. Probes: liveness `GET /api/live`, readiness `GET /api/health` (pings the database).
