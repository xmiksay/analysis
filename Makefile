# Analysis — run `make` (or `make help`) for the target list.

SHELL := /usr/bin/env bash

# Parallel rustc jobs overload the dev machines (stalls, OOM); CI uses the same value.
export CARGO_BUILD_JOBS ?= 4

# Local overrides (see .env.example): recipes that run the app or the integration tests source
# .env with bash and export it, so its values win over the process environment and use shell
# quoting (make's own `include` would mangle `#`, `$` and quotes). The defaults below (local
# Postgres setup) apply when neither sets a variable.
DOTENV = set -a; if [ -f .env ]; then . ./.env; fi; set +a;
export ANALYSIS__DATABASE_URL ?= postgres://analysis:analysis@localhost:5432/analysis
# Browsers reject a cookie `Domain=localhost`: dev runs on analysis.localhost (Vite's port), spaces on
# {slug}.analysis.localhost:5173. ANALYSIS__SECRET_KEY has no default: set it in .env.
export ANALYSIS__PUBLIC_URL ?= http://analysis.localhost:5173
# A local IdP on http://localhost (dev only; production leaves it unset: SSRF protection).
export ANALYSIS__ALLOW_PRIVATE_ENDPOINTS ?= true
export TEST_DATABASE_URL ?= postgres://analysis:analysis@localhost:5432/analysis_test

IMAGE ?= analysis:dev

.DEFAULT_GOAL := help

help: ## Show this help
	@grep -hE '^[a-zA-Z0-9_-]+:.*?## .*$$' $(MAKEFILE_LIST) \
		| awk 'BEGIN {FS = ":.*?## "} {printf "  \033[36m%-20s\033[0m %s\n", $$1, $$2}'

# ===== Build / run ===========================================================
build: frontend-build ## Build the SPA, then the release binary with the SPA embedded
	cargo build --release --locked

dev-server: ## Run the backend (debug build: serves frontend/dist from disk, migrates on start)
	$(DOTENV) cargo run -- serve

dev-frontend: ## Run the Vite dev server on analysis.localhost:5173 (proxies /api to :3000)
	npm --prefix frontend run dev

migrate: ## Apply pending migrations to ANALYSIS__DATABASE_URL and exit
	$(DOTENV) cargo run -- migrate

space: ## Space CLI, e.g. make space ARGS='list' (create / oidc set / owner add / mode set / delete: see README)
	$(DOTENV) cargo run -- space $(ARGS)

# ===== Frontend ==============================================================
frontend-install: ## Install frontend dependencies (npm ci)
	npm --prefix frontend ci

frontend-build: ## Build the SPA into frontend/dist
	npm --prefix frontend run build

# The SPA's wire types are generated from the backend's OpenAPI document (`analysis openapi`).
API_SCHEMA := frontend/src/api/schema.d.ts
# openapi-typescript resolves paths from frontend/; flags go after the input.
OPENAPI_TS = @mkdir -p target && cargo run --quiet -- openapi > target/openapi.json && \
	npm --prefix frontend run --silent api-types -- ../target/openapi.json --empty-objects-unknown -o

frontend-api-types: ## Regenerate frontend/src/api/schema.d.ts from the backend's OpenAPI document
	$(OPENAPI_TS) ../$(API_SCHEMA)

api-types-check: ## Fail when frontend/src/api/schema.d.ts is stale
	$(OPENAPI_TS) ../target/schema.d.ts
	@diff -u $(API_SCHEMA) target/schema.d.ts \
		|| { echo "$(API_SCHEMA) is stale: run 'make frontend-api-types'"; exit 1; }

# ===== Lint ==================================================================
fmt: ## Format Rust sources
	cargo fmt --all

fmt-check: ## Check Rust formatting
	cargo fmt --all -- --check

clippy: ## Clippy on all targets, warnings are errors
	cargo clippy --all-targets -- -D warnings

lint-backend: fmt-check clippy ## Backend lint (fmt-check + clippy)

lint-frontend: ## Frontend lint (ESLint) + type-check (vue-tsc)
	npm --prefix frontend run lint
	npm --prefix frontend run type-check

# Rust: rust-toolchain.toml = CI's toolchain = Dockerfile's rust image; Node: .nvmrc = node image.
pins-check: ## Fail when the Rust / Node version pins disagree
	@rust=$$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml); \
	node=$$(cat frontend/.nvmrc); \
	grep -q "^FROM rust:$$rust-" Dockerfile || { echo "Dockerfile rust image != $$rust"; exit 1; }; \
	grep -q "toolchain: $$rust$$" .github/workflows/ci.yml || { echo "ci.yml toolchain != $$rust"; exit 1; }; \
	grep -q "^FROM node:$$node-" Dockerfile || { echo "Dockerfile node image != $$node (.nvmrc)"; exit 1; }

lint: pins-check lint-backend lint-frontend api-types-check ## Full lint: version pins, backend, frontend, API types

# ===== Test ==================================================================
test-unit: ## Rust unit tests (no database)
	cargo test --lib --bins

# The SPA tests serve frontend/dist, so the SPA is built first.
test-integration: frontend-build ## Rust integration tests (Postgres at TEST_DATABASE_URL, builds the SPA)
	$(DOTENV) cargo test --test '*'

test-frontend: ## Frontend tests (Vitest)
	npm --prefix frontend run test

test: test-unit test-integration test-frontend ## All tests

# ===== Docker / housekeeping =================================================
docker-build: ## Build the Docker image (tag with IMAGE=...)
	docker build -t $(IMAGE) .

clean: ## Remove build artifacts
	cargo clean
	rm -rf frontend/dist frontend/.tsbuild-node frontend/tsconfig.tsbuildinfo

.PHONY: help build dev-server dev-frontend migrate space frontend-install frontend-build \
	frontend-api-types api-types-check fmt fmt-check clippy lint-backend lint-frontend pins-check lint \
	test-unit test-integration test-frontend test docker-build clean
