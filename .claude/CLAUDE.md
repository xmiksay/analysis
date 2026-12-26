# Analysis — project brief

Topic analysis storage: RSS news → agent-written, sourced analyses → per-topic overview pages and review.
Multi-space (namespaces on subdomains, each with its own OIDC provider, SMTP and users), REST + MCP for an external agent. Rust/Axum + SeaORM/Postgres
backend, Vue 3 SPA embedded in the binary. The system never calls an LLM.

- Agreed scope, decisions and phases: [`docs/plan.md`](../docs/plan.md) — read before any feature work.
- Architecture and module layout: [`docs/architecture.md`](../docs/architecture.md); database + concurrency
  [`docs/architecture/data.md`](../docs/architecture/data.md), ingest workers + converter
  [`docs/architecture/ingest.md`](../docs/architecture/ingest.md), public and shared spaces (the `sharing` module, its tests)
  [`docs/architecture/sharing.md`](../docs/architecture/sharing.md), what the tests cover
  [`docs/architecture/tests.md`](../docs/architecture/tests.md).
- HTTP routes, access model, role rules: [`docs/api.md`](../docs/api.md); the content routes (tags, topics, news,
  analyses, overview, search): [`docs/api/domain.md`](../docs/api/domain.md); attachments (markdown-only documents,
  images, the extraction): [`docs/api/attachments.md`](../docs/api/attachments.md); feeds, article fetching, article images + the `/api/media/{key}` proxy, sources (relevance + fetch settings + images), triage:
  [`docs/api/ingest.md`](../docs/api/ingest.md); run digests (one per routine run: links to pages with the
  version written / analyses / series, the frozen markets table, sharing): [`docs/api/digests.md`](../docs/api/digests.md); feed tokens and the digest feeds (Atom, widget JSON, rate limit):
  [`docs/api/feeds.md`](../docs/api/feeds.md); the MCP server (`/api/mcp`, tools, connecting Claude Code):
  [`docs/api/mcp.md`](../docs/api/mcp.md); shares and export (snapshots, the public `/s/{token}` on the base
  host, PDFs through mdcast): [`docs/api/shares.md`](../docs/api/shares.md); time series and their connectors / sync, ```` ```chart ```` /
  ```` ```mermaid ```` blocks, `POST /api/render` and the SVG sanitizer: [`docs/api/series.md`](../docs/api/series.md);
  public and shared spaces (visibility, grants, follows, `/api/shared/{space}/…`, cross-space links
  `/@{space}/…`, the public pages `/p/{space}/…`): [`docs/api/spaces.md`](../docs/api/spaces.md).
- Deployment (prod `analysis.sourcelab.cz` on release tags, test `analysis.sc-l.eu` on master builds; Argo CD,
  ansible, DNS, first space, upgrade / rollback / recovery): [`docs/deploy.md`](../docs/deploy.md).

## Commands

Everything goes through `make` (`make help` lists targets). `CARGO_BUILD_JOBS=4` is exported by the Makefile.

| Task | Command |
|---|---|
| Full gate (must be green before push) | `make lint` and `make test` |
| First setup | `make frontend-install`; `make pdfium` (pinned libpdfium into `target/pdfium/`, also a prerequisite of `dev-server` / `test-integration`) |
| Run locally | `.env` with `ANALYSIS__SECRET_KEY`; a space with its own OIDC client (`make space ARGS='create …'`, README); `make dev-server` (backend :3000, migrates on start) + `make dev-frontend` (Vite, `http://analysis.localhost:5173`; spaces `http://{slug}.analysis.localhost:5173`) |
| Spaces (CLI only) | `make space ARGS='create <slug> --name … --owner-email … --oidc-issuer … --oidc-client-id … --oidc-client-secret-stdin'`; recovery `oidc set`, `owner add` / `list` / `revoke`, `mode set`; series connector keys `connector-key set <slug> <provider> --stdin` / `unset` / `list` (also in the UI for space admins); `list`, `delete <slug> --yes` (`docs/architecture.md`) |
| Release build (SPA embedded) | `make build` |
| Format | `make fmt` |
| Lint parts | `make pins-check`, `make lint-backend`, `make lint-frontend`, `make api-types-check` |
| Test parts | `make test-unit`, `make test-integration` (Postgres; builds the SPA), `make test-frontend`; `make test-db-clean` drops leftover `test_*` schemas |
| After changing an API route / schema | `make frontend-api-types` (generated `frontend/src/api/schema.d.ts`) |
| After changing the favicon | `make pwa-icons` (the installable app's committed PNG icons; needs `rsvg-convert`) |
| Migrations | `make migrate`; new file in `src/migration/`, append-only once released (Rules); `make db-reset` re-creates the dev DB |
| Image | `make docker-build` |
| Disk | `make trim` (`cargo clean` when `target/` > 15 GiB, `TRIM_GIB=…`); run before each phase and after heavy test loops |
| Database | local Postgres ≥ 17 (production + CI: 17) on `localhost:5432`: `analysis` (dev), `analysis_test` (tests); see `.env.example` |

## Rules

- Default branch `master`. One PR per phase from `docs/plan.md`; work on a feature branch, fast-forward only,
  Conventional Commits, no Claude attribution lines.
- Toolchain is pinned: `rust-toolchain.toml` must match the CI workflow and the `rust:` image in `Dockerfile`;
  Node is `frontend/.nvmrc` = the `node:` image. Bump them together (`make pins-check`).
- Integration tests need Postgres (`TEST_DATABASE_URL`); they fail, not skip, without it.
- Every domain query is scoped by `space_id`; never trust an id from the client without its space. A handler
  gets the space only through the `Viewer` / `Editor` / `Admin` / `Owner` extractors (`space/scope.rs`; the digest feeds: its `FeedReader`, a feed token's space);
  another space's records only through `sharing::scope` (a `ReadScope` or a public space: the `Publisher`
  is built there alone, `src/layering/sharing.rs`). Writes never cross spaces.
- Layers (`docs/architecture.md` → Layers): only a **repository** (`repo.rs` or a `repo/` directory) touches the
  database — `crate::entity`, SeaORM query builders / `ActiveModel`, `Statement` / raw SQL, `repo_util` (SQL
  builder), row locks (`SELECT … FOR [NO KEY] UPDATE / KEY SHARE`) and `ON CONFLICT` inserts. Elsewhere a `sea_orm::` path must be on the allowlist in `src/layering/`
  (connections, transactions, `DbErr`, the enum derives); no globs. Repos are plain data access over
  `&impl ConnectionTrait` (they work inside a transaction). A **service** holds the rules, validation, transactions and lock order, no HTTP types. **Routes** are axum only: extractors, wire DTOs, call the service. The **MCP** tools
  (`src/mcp/`, a route layer) call the REST handlers with extractors built from the tool arguments. The unit test `src/layering/` fails on
  a violation. Repositories use the SeaORM query builders; raw SQL (`Statement`, `repo_util::Sql`) only for what
  SeaORM cannot express (e.g. recursive CTEs, `FOR … SKIP LOCKED`, window functions), each with a one-line why. Migrations use the sea-orm-migration schema builder; raw SQL only for what it cannot express,
  each with a one-line why.
- Migrations are append-only once released (a `v*` tag, or deployed anywhere). Before the first release a
  migration may be rewritten in place only if `pg_dump --schema-only` of a migrated database stays identical,
  or the migration is not on `master` yet; a local dev database that applied the earlier version is then
  reset with `make db-reset`.
- Every utoipa path has a unique `operation_id` (unit-tested). Schema names are the bare type names: two
  `ToSchema` types of one name silently overwrite each other (name them apart).
- Upserts merge (`docs/api/domain.md` → Merge writes): every input field but a key is a `crate::patch::Patch`
  with `#[serde(default)]` + `#[schema(value_type = Option<T>)]`; the service merges it over the row it
  locked and validates the merged record. A new `*Input` goes into the OpenAPI unit test of optional fields.
- `src/ingest/convert/` (the HTML / markdown → safe markdown converter, a crate candidate) stays self-contained:
  paths (`use` and inline, e.g. `serde_json::…`) only from `std`, `html5ever` / `markup5ever` (tokenizer,
  never the tree builder), `pulldown_cmark`, `url`, its own modules; never `crate::`
  (`src/layering/converter.rs` checks it).
