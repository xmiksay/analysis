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

# libpdfium for the PDF extraction (pdf2md binds it from the loader's search path): the
# bblanchon/pdfium-binaries build pdfium-render's `pdfium_latest` binds to. Pinned with its
# checksum; the Dockerfile installs the same archive (`make pins-check` compares them).
PDFIUM_VERSION := 8125
PDFIUM_SHA256 := e1c3ce6e270cb5e0c20816b379ad9f2c1309972697c505f508de92bf5e7d6659
PDFIUM_URL := https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/$(PDFIUM_VERSION)/pdfium-linux-x64.tgz
PDFIUM_DIR := target/pdfium
PDFIUM_LIB := $(PDFIUM_DIR)/lib/libpdfium.so
# The tests and the dev server load it from there (ld.so reads this only at process start).
export LD_LIBRARY_PATH := $(CURDIR)/$(PDFIUM_DIR)/lib$(if $(LD_LIBRARY_PATH),:$(LD_LIBRARY_PATH))

.DEFAULT_GOAL := help

help: ## Show this help
	@grep -hE '^[a-zA-Z0-9_-]+:.*?## .*$$' $(MAKEFILE_LIST) \
		| awk 'BEGIN {FS = ":.*?## "} {printf "  \033[36m%-20s\033[0m %s\n", $$1, $$2}'

# ===== Build / run ===========================================================
build: frontend-build ## Build the SPA, then the release binary with the SPA embedded
	cargo build --release --locked

dev-server: pdfium ## Run the backend (debug build: serves frontend/dist from disk, migrates on start)
	$(DOTENV) cargo run -- serve

dev-frontend: ## Run the Vite dev server on analysis.localhost:5173 (proxies /api to :3000)
	npm --prefix frontend run dev

migrate: ## Apply pending migrations to ANALYSIS__DATABASE_URL and exit
	$(DOTENV) cargo run -- migrate

# Local dev only: wipes the database of ANALYSIS__DATABASE_URL (schema public: every table and
# the migration history; `unaccent` is recreated by the migrations), then migrates it afresh.
db-reset: ## Drop and re-migrate the local dev database (needed after an unreleased migration was rewritten)
	@$(DOTENV) case "$$ANALYSIS__DATABASE_URL" in \
		*@localhost[:/]*|*@127.0.0.1[:/]*) ;; \
		*) echo "db-reset refuses a non-local ANALYSIS__DATABASE_URL"; exit 1;; \
	esac; \
	psql "$$ANALYSIS__DATABASE_URL" -v ON_ERROR_STOP=1 -q -c 'DROP SCHEMA public CASCADE' -c 'CREATE SCHEMA public'
	$(DOTENV) cargo run -- migrate

space: ## Space CLI, e.g. make space ARGS='list' (create / oidc set / owner add / mode set / delete: see README)
	$(DOTENV) cargo run -- space $(ARGS)

pdfium: $(PDFIUM_LIB) ## Download the pinned libpdfium (checksum verified) into target/pdfium/

$(PDFIUM_LIB):
	@mkdir -p $(PDFIUM_DIR)
	curl -fsSL --retry 3 -o $(PDFIUM_DIR)/pdfium.tgz $(PDFIUM_URL)
	echo "$(PDFIUM_SHA256)  $(PDFIUM_DIR)/pdfium.tgz" | sha256sum -c --quiet -
	tar -xzf $(PDFIUM_DIR)/pdfium.tgz -C $(PDFIUM_DIR) lib/libpdfium.so
	rm $(PDFIUM_DIR)/pdfium.tgz

# ===== Frontend ==============================================================
frontend-install: ## Install frontend dependencies (npm ci)
	npm --prefix frontend ci

frontend-build: ## Build the SPA into frontend/dist
	npm --prefix frontend run build

# The installable app's PNG icons (committed; needs rsvg-convert from librsvg): `any` from the favicon,
# `maskable` and the apple-touch-icon from the full-bleed variant (the mark inside the maskable safe zone).
pwa-icons: ## Regenerate frontend/public/icons/*.png from the favicon (needs rsvg-convert)
	@mkdir -p frontend/public/icons
	rsvg-convert -w 192 -h 192 frontend/public/favicon.svg -o frontend/public/icons/icon-192.png
	rsvg-convert -w 512 -h 512 frontend/public/favicon.svg -o frontend/public/icons/icon-512.png
	rsvg-convert -w 512 -h 512 frontend/icons/full-bleed.svg -o frontend/public/icons/maskable-512.png
	rsvg-convert -w 180 -h 180 frontend/icons/full-bleed.svg -o frontend/public/icons/apple-touch-icon.png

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

# Rust: rust-toolchain.toml = CI's toolchain = Dockerfile's rust image; Node: .nvmrc = node image;
# pdfium: this Makefile = the Dockerfile.
pins-check: ## Fail when the Rust / Node / pdfium version pins disagree
	@rust=$$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml); \
	node=$$(cat frontend/.nvmrc); \
	grep -q "^FROM rust:$$rust-" Dockerfile || { echo "Dockerfile rust image != $$rust"; exit 1; }; \
	grep -q "toolchain: $$rust$$" .github/workflows/ci.yml || { echo "ci.yml toolchain != $$rust"; exit 1; }; \
	grep -q "^FROM node:$$node-" Dockerfile || { echo "Dockerfile node image != $$node (.nvmrc)"; exit 1; }; \
	grep -q "^ARG PDFIUM_VERSION=$(PDFIUM_VERSION)$$" Dockerfile || { echo "Dockerfile pdfium != $(PDFIUM_VERSION)"; exit 1; }; \
	grep -q "^ARG PDFIUM_SHA256=$(PDFIUM_SHA256)$$" Dockerfile || { echo "Dockerfile pdfium checksum != Makefile's"; exit 1; }

lint: pins-check lint-backend lint-frontend api-types-check ## Full lint: version pins, backend, frontend, API types

# ===== Test ==================================================================
test-unit: ## Rust unit tests (no database)
	cargo test --lib --bins

# The SPA tests serve frontend/dist, so the SPA is built first.
test-integration: frontend-build pdfium ## Rust integration tests (Postgres at TEST_DATABASE_URL, builds the SPA, libpdfium)
	$(DOTENV) cargo test --test '*'

test-frontend: ## Frontend tests (Vitest)
	npm --prefix frontend run test

test: test-unit test-integration test-frontend ## All tests

# Each test drops its schema, and a run drops those older than 1 h; this drops all of them (not
# while tests run). One commit per schema: a single transaction would run out of lock slots.
test-db-clean: ## Drop every test_* schema left in the TEST_DATABASE_URL database
	@$(DOTENV) PGOPTIONS=-cclient_min_messages=warning psql "$$TEST_DATABASE_URL" -v ON_ERROR_STOP=1 -q -c "DO \$$\$$ DECLARE s text; BEGIN \
		FOR s IN SELECT nspname FROM pg_namespace WHERE nspname LIKE 'test\_%' LOOP \
		EXECUTE format('DROP SCHEMA %I CASCADE', s); COMMIT; END LOOP; END \$$\$$"
	@$(DOTENV) psql "$$TEST_DATABASE_URL" -Atc "SELECT count(*) || ' test schemas left' FROM pg_namespace WHERE nspname LIKE 'test\_%'"

# ===== Docker / housekeeping =================================================
docker-build: ## Build the Docker image (tag with IMAGE=...)
	docker build -t $(IMAGE) --build-arg ANALYSIS_BUILD_COMMIT=$$(git rev-parse HEAD)$$(git diff --quiet HEAD || echo -dirty) \
		--build-arg ANALYSIS_BUILD_DATE=$$(date -u +%Y-%m-%d) .

# Size cap of target/ in GiB for `make trim`: incremental caches and old test binaries pile up.
TRIM_GIB ?= 15

trim: ## cargo clean when target/ is over TRIM_GIB GiB (default 15)
	@size=$$(du -s --block-size=1G target 2>/dev/null | cut -f1); \
	if [ "$${size:-0}" -gt "$(TRIM_GIB)" ]; then echo "target/ is $$size GiB > $(TRIM_GIB): cargo clean"; cargo clean; \
	else echo "target/ is $${size:-0} GiB (cap $(TRIM_GIB))"; fi

clean: ## Remove build artifacts
	cargo clean
	rm -rf frontend/dist frontend/.tsbuild-node frontend/tsconfig.tsbuildinfo

.PHONY: help build dev-server dev-frontend migrate db-reset space pdfium frontend-install frontend-build pwa-icons \
	frontend-api-types api-types-check fmt fmt-check clippy lint-backend lint-frontend pins-check lint \
	test-unit test-integration test-frontend test test-db-clean docker-build trim clean
