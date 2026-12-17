# Analysis — project brief

Topic analysis storage: RSS news → agent-written, sourced analyses → per-topic overview pages and review.
Multi-space (namespaces on subdomains), OIDC SSO, REST + MCP for an external agent. Rust/Axum + SeaORM/Postgres
backend, Vue 3 SPA embedded in the binary. The system never calls an LLM.

- Agreed scope, decisions and phases: [`docs/plan.md`](../docs/plan.md) — read before any feature work.
- Architecture and module layout: [`docs/architecture.md`](../docs/architecture.md).

## Commands

Everything goes through `make` (`make help` lists targets). `CARGO_BUILD_JOBS=4` is exported by the Makefile.

| Task | Command |
|---|---|
| Full gate (must be green before push) | `make lint` and `make test` |
| Database | local Postgres 18 on `localhost:5432`: `analysis` (dev), `analysis_test` (tests); see `.env.example` |

## Rules

- Default branch `master`. One PR per phase from `docs/plan.md`; work on a feature branch, fast-forward only,
  Conventional Commits, no Claude attribution lines.
- Toolchain is pinned: `rust-toolchain.toml` must match the CI workflow and the `rust:` image in `Dockerfile`;
  Node is `frontend/.nvmrc`. Bump them together.
- Integration tests need Postgres (`TEST_DATABASE_URL`); they fail, not skip, without it.
- Every domain query is scoped by `space_id`; never trust an id from the client without its space.
