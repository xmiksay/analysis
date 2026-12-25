# Analysis

Durable memory for following topics over time (a stock, a product, a stream of bugs): news flow in from RSS,
an external agent (Claude over MCP) writes small, sourced, ADR-like **analyses**, and from them keeps each
topic's **overview** pages and **review** current. Analysis itself is storage + RSS ingest + REST/MCP + a web
UI; it never calls an LLM.

Rust (Axum, SeaORM, PostgreSQL 17) with the Vue 3 SPA embedded in the binary. Scope and phases:
[`docs/plan.md`](docs/plan.md); module layout, env vars and tests: [`docs/architecture.md`](docs/architecture.md);
HTTP routes and the access model: [`docs/api.md`](docs/api.md); deployment: [`docs/deploy.md`](docs/deploy.md).

Status: phases 1–10 complete (the latest, 10: time series, charts and mermaid diagrams with their UI) — spaces on subdomains (created by the CLI), each autonomous: its own OIDC
provider, SMTP, users and access policy (invite only / open / roles from the IdP); sessions, members and
roles, invitations, API tokens; UI for all of it. The content REST API (in the UI: dashboard,
topic tree sidebar, news, analyses timeline, overview pages and reviews with version diffs, search; editors
write topics, overview pages, reviews, analyses, tags and skills with a markdown editor, triage news inline and
in bulk, add news by hand, manage feeds and sources, upload attachments (or add them from a URL), read their
extracted markdown with its figures and link them from any text; every member shares an analysis, news item,
overview page or review as a public link (expiry, refresh, revoke; a Shares page lists them all) and exports it as a PDF; editors keep time series (a list, a page per series with its chart and points, CSV import, the series of a topic on its page) and every text draws ```` ```chart ```` and ```` ```mermaid ```` blocks inline; admins switch the MCP remove tools and output schemas;
the tokens page shows how to connect Claude Code over MCP): topic tree,
sources (relevance per exact domain), news, analyses with supersede, versioned overview pages and reviews with
staleness, the agent's work queue and full-text search ([`docs/api/domain.md`](docs/api/domain.md)); RSS /
Atom feeds polled by a background worker, full articles fetched as markdown, per-site fetch settings
on the source record (CSS selectors, `.md` variant, headers, fetching off), article images proxied or —
phase 8 — stored in an S3 / directory blob storage with a daily GC ([`docs/api/ingest.md`](docs/api/ingest.md));
attachments: documents kept as markdown only (PDF with its figures, text / markdown, HTML — the original is
not stored) and images (≤ 50 MiB, deduplicated), fetched PDF articles extracted the same way ([`docs/api/attachments.md`](docs/api/attachments.md));
time series with bucketed reads and queries, chart / mermaid blocks drawn as sanitized SVG on the server
([`docs/api/series.md`](docs/api/series.md));
phase 11: public and shared spaces — a space's visibility and indexing, read
grants and follows between spaces, reads of a followed space's topics, overview pages and analyses, the
merged search, cross-space links `/@{space}/…`, MCP `space`, and public pages `/p/{space}/` on the base
host ([`docs/api/spaces.md`](docs/api/spaces.md)); in the UI: the owner's Sharing settings tab, read-only views of a
followed space under `/@{space}/`, followed spaces in the sidebar, a space filter in the search, and the
public spaces listed on the base host's landing page;
skills (procedures for the agent) and merge semantics for every upsert (omitted kept, `null` cleared, `[]`
emptied); the MCP server for the agent at `/api/mcp` on a space host ([`docs/api/mcp.md`](docs/api/mcp.md):
tools, auth, connecting Claude Code).

## Development setup

Requirements: Rust (the toolchain in `rust-toolchain.toml` is picked up automatically), Node 22
(`frontend/.nvmrc`), PostgreSQL ≥ 17 on `localhost:5432` (production and CI run 17).

```sh
# one-time, as a Postgres superuser
psql -U postgres -c "create role analysis login password 'analysis'" \
  -c "create database analysis owner analysis" \
  -c "create database analysis_test owner analysis"

make frontend-install
cp .env.example .env # then set ANALYSIS__SECRET_KEY=$(openssl rand -base64 32)
make dev-server      # backend on :3000 (migrates on start)
make dev-frontend    # Vite on http://analysis.localhost:5173, proxies /api to :3000
```

### A space against a dev identity provider

Every space logs in through its own OpenID provider. For local development create an OIDC client at a dev
IdP, e.g. a test tenant at [test.oauth.cz](https://test.oauth.cz), with the redirect URI
`http://demo.analysis.localhost:5173/api/auth/callback` (scopes `openid email profile`); `<issuer>` below is
the tenant's issuer exactly as its `/.well-known/openid-configuration` names it. Then create the
space with that client; the secret is read from stdin so it stays out of the shell history:

```sh
read -rs SECRET    # paste the client secret, Enter
ARGS='create demo --name Demo --owner-email you@example.com --oidc-issuer <issuer>'
printf '%s\n' "$SECRET" | make space ARGS="$ARGS --oidc-client-id <client id> --oidc-client-secret-stdin"
```

The command checks the issuer's discovery document first (`--skip-oidc-check` when offline). A local IdP on
`http://localhost:…` needs `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS=true` (the Makefile and `.env.example` set it). Open
`http://demo.analysis.localhost:5173` and log in: the first login whose ID token carries `you@example.com`
**verified** becomes the owner. The space's settings page (owners) changes the provider, adds SMTP and sets
the access policy. For the `idp` access mode, create app roles named `viewer` / `editor` / `admin` /
`owner` in the tenant, assign them and enable `id_token_roles=assigned` on the client.

Recovery when a space is locked out (broken provider settings, no owner, misconfigured policy) is CLI only:
`space oidc set`, `space owner add` / `list` / `revoke`, `space mode set` — see
[`docs/architecture.md`](docs/architecture.md#recovery-no-local-passwords-sso--cli-only).

The Makefile defaults match the setup above; put overrides into `.env`.

## Make targets

`make help` lists them all.

| Target | What it does |
|---|---|
| `build` | build the SPA, then the release binary with the SPA embedded |
| `dev-server` / `dev-frontend` | run the backend / the Vite dev server |
| `migrate` | apply pending migrations and exit |
| `db-reset` | local dev only: drop the dev database's schema `public` and migrate afresh (after an unreleased migration was rewritten) |
| `space` | space CLI: `ARGS='create <slug> --name … --owner-email … --oidc-issuer … --oidc-client-id … --oidc-client-secret-stdin'`, `ARGS='oidc set <slug> …'`, `ARGS='owner add <slug> --email …'` (also `owner list <slug>`, `owner revoke <slug> --email …`), `ARGS='mode set <slug> --mode …'`, `ARGS='connector-key set <slug> <provider> --stdin'` (the series connectors' API keys: `fred`, `arad`, `tiingo`, `twelvedata`; also `connector-key unset <slug> <provider>`, `connector-key list <slug>` — names only; a space admin can also set them in the UI, settings → Connector keys), `ARGS=list`, `ARGS='delete <slug> --yes'` |
| `pdfium` | download the pinned `libpdfium.so` (checksum verified) into `target/pdfium/` — the PDF extraction loads it; `dev-server` and `test-integration` depend on it and set `LD_LIBRARY_PATH` |
| `frontend-install` / `frontend-build` | `npm ci` / build the SPA into `frontend/dist` |
| `frontend-api-types` | regenerate `frontend/src/api/schema.d.ts` from the backend's OpenAPI document |
| `pwa-icons` | regenerate the installable app's PNG icons in `frontend/public/icons/` from the favicon (needs `rsvg-convert`; the PNGs are committed) |
| `fmt` | `cargo fmt` |
| `lint` | `pins-check` (Rust / Node versions agree), `lint-backend` (fmt check + clippy `-D warnings`), `lint-frontend` (ESLint + vue-tsc), `api-types-check` |
| `test` | `test-unit`, `test-integration` (needs Postgres, builds the SPA), `test-frontend` |
| `test-db-clean` | drop every leftover `test_*` schema in the test database (not while tests run) |
| `docker-build` | build the image (`IMAGE=…` to tag) |
| `trim` | `cargo clean` when `target/` is over `TRIM_GIB` GiB (default 15) |
| `clean` | remove build artifacts |

`make lint` and `make test` are the gate CI runs; both must be green before a push.

## Running

```sh
ANALYSIS__DATABASE_URL=postgres://… ANALYSIS__PUBLIC_URL=https://analysis.example.com \
ANALYSIS__SECRET_KEY=… analysis serve
OIDC_CLIENT_SECRET=… analysis space create acme --name "Acme" --owner-email boss@example.com \
  --oidc-issuer https://id.example.com --oidc-client-id acme   # → https://acme.analysis.example.com
```

DNS / ingress must route both `analysis.example.com` and `*.analysis.example.com` to the service. OIDC, SMTP
and the access policy are per space (CLI, settings UI); `ANALYSIS__SECRET_KEY` encrypts their secrets at rest
— keep it in the deployment's secrets, it cannot be rotated without re-entering them. Leave
`ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` unset in production: it lets space members point OIDC / SMTP / feeds at
internal addresses (it exists for a local IdP on `localhost`). `serve` also runs the feed poller and the
article fetcher (outbound http(s) to the feeds' and articles' hosts).

The blob storage is optional: `ANALYSIS__STORAGE_KIND=s3` with `ANALYSIS__S3__ENDPOINT` / `BUCKET` /
`REGION` / `PATH_STYLE` / `ACCESS_KEY_ID` / `SECRET_ACCESS_KEY` (any S3-compatible service; Garage needs
path style), or `fs` with `ANALYSIS__STORAGE_DIR` for development. With it, a source's `images: store`
keeps its article images (downloaded once by a background worker), image attachments and PDF figures are stored there (uploads
extract PDFs while they wait: `libpdfium.so` must be on the loader's search path — the image has it, locally `make pdfium`; temporary copies go to `ANALYSIS__TEMP_DIR`, default the system temp directory)
and a daily GC deletes the blobs nothing references (`analysis gc [--dry-run]` runs it now); without it
`store` behaves like `proxy` and attachments are off.

PDFs of shares and exports go through an mdcast-server: `ANALYSIS__MDCAST_URL` (+ `ANALYSIS__MDCAST_TOKEN`,
`ANALYSIS__MDCAST_CONCURRENCY`, default 4); unset, they answer `503 pdf_unavailable`. Shares
([`docs/api/shares.md`](docs/api/shares.md)) are public on the base host at `/s/{token}`; their images and
stored PDFs need the blob storage.

The image `ghcr.io/xmiksay/analysis` is built after the CI gate passes: `X.Y.Z` (+ `latest`) from a tag
`vX.Y.Z`, `master` + `master-<YYYYMMDDHHmmss>` from every push to master (never `latest`). It runs
`analysis serve` on port 3000 as a non-root user. `serve` and `analysis migrate` apply all pending
migrations in one transaction (a failure rolls all of them back); concurrent runs wait on a transaction
advisory lock, so PgBouncer in transaction pooling is fine. Probes: liveness `GET /api/live`, readiness
`GET /api/health` (pings the database).

Production (`https://analysis.sourcelab.cz`, release tags) and the test instance
(`https://analysis.sc-l.eu`, every green master build): [`docs/deploy.md`](docs/deploy.md) — the runbook
for the first deploy, a space, upgrades, rollback and recovery.
