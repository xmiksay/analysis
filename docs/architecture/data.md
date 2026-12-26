# Analysis — database and concurrency

Part of the architecture ([`../architecture.md`](../architecture.md)): the schema, its migrations and how
concurrent writers are ordered.

## Database

- Migrations run on `serve` start and with `analysis migrate`. They are append-only once released (a `v*`
  tag, or deployed anywhere). Before the first release a migration may be rewritten in place only if
  `pg_dump --schema-only` of a migrated database stays identical, or the migration is not on `master` yet; a
  local dev database that applied the earlier version is then reset with `make db-reset`.
- `migration::up_locked` runs every pending migration in **one transaction** that first takes the
  transaction advisory lock `pg_advisory_xact_lock(hashtext('analysis:migrate:' || current_schema()))`, so
  concurrently starting replicas and migrate jobs wait for each other instead of racing; the waiter then
  finds nothing pending. `SET LOCAL lock_timeout = 5min` (`migration::LOCK_TIMEOUT`) bounds every lock wait of
  the run, this one included: a run stuck behind another fails instead of hanging. The key is per schema: parallel test schemas do not serialize. Commit or rollback
  releases the lock — no session state, so it works through PgBouncer in transaction pooling (production).
  A failure rolls back every migration of the run together with its `seaql_migrations` rows; a migration
  therefore must not use what cannot run in a transaction (`CREATE INDEX CONCURRENTLY`, a new enum value
  used in the same run, `VACUUM`).
- The pool of `serve` (requests and workers), `gc` and the `space` CLI (`db::connect`, `db::serve_options`)
  sets Postgres' `statement_timeout = 30s` (`db::STATEMENT_TIMEOUT`) in its startup packet: a runaway
  statement — its lock waits included — cannot hold a pooled connection for long; it fails with SQLSTATE
  57014, a `503 unavailable` (`error.rs`). The longest legitimate statements stay far below it: a
  10 000-point upsert (the series write and sync chunks), a GC batch of 500 rows, a space's staleness query
  or search scan. A transaction that really needs longer raises it with `SET LOCAL statement_timeout`
  (none does). The migrations' connection (`db::options`) has no statement timeout. Through PgBouncer the
  parameter must be tracked (`track_extra_parameters`, [`../deploy.md`](../deploy.md)).
- `m20261217_000001_unaccent`: `CREATE EXTENSION unaccent` in schema `public` (a trusted extension: the
  database owner may create it). Pinned to `public` so phase 3 can call `public.unaccent` whatever the
  `search_path`; created under a transaction advisory lock (held until the run commits) because parallel
  test schemas share one database. Its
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
- `m20261222_000001_mcp` (phase 5): `spaces.mcp_remove_tools` and `spaces.mcp_output_schemas` (both
  `boolean NOT NULL DEFAULT false`) and the table `skills` (below).
- `m20261223_000001_media` (phase 6): the table `media` (below) and `sources.images` (`link | proxy`,
  default `proxy`).
- `m20261224_000001_links` (phase 6): the table `links` (below), its index `links_target (space_id,
  to_kind, to_key)` (backlinks) and the partial indexes `links_analysis` / `links_page` / `links_news`
  (`(space_id, x_id) WHERE x_id IS NOT NULL`: the cascades' lookups).
- `m20261225_000001_blobs` (phase 8): the tables `blobs` and `jobs` (below); on `media` the store queue
  columns `store_status`, `store_lease_until`, `store_error`, `blob_sha256` (the composite foreign key
  `(space_id, blob_sha256) → blobs`, `NO ACTION`) and `stored_at`, the check `media_check` (`blob_sha256`
  set exactly when `stored`) and the partial indexes `media_store_pending (created_at) WHERE store_status =
  'pending'` (the claim) and `media_blob (space_id, blob_sha256) WHERE blob_sha256 IS NOT NULL` (the GC and
  the foreign key); `sources.images` gains `store` (raw SQL: the builder cannot replace a column's check;
  `down()` turns `store` sources into `proxy`).
- `m20261226_000001_attachments` (phase 8 part B): the tables `attachments` and `attachment_figures`
  (below; indexes: `attachments_extract_pending (created_at) WHERE extract_status = 'pending'` (the claim; dropped by #13),
  `attachments_space_created (space_id, created_at DESC)` (the list), `attachments_blob (space_id,
  blob_sha256) WHERE blob_sha256 IS NOT NULL` (the GC and the foreign key), GIN on `tags` and `tsv`,
  `attachment_figures_blob (space_id, sha256)`); `news.article_attachment` (→ `attachments`, `ON DELETE SET
  NULL (article_attachment)`, partial index `news_article_attachment`) and `news.article_source` `pdf`; on
  `links` `attachment` as `from_kind` and `to_kind` and the generated `attachment_id` cascading from it
  (partial index `links_attachment`). Raw SQL for the `SET NULL (col)` key and the replaced checks; `down()`
  sets `pdf` article sources to `NULL` and drops the attachment links.
- `m20261228_000001_series` (phase 10, [`../api/series.md`](../api/series.md)): the tables `series`,
  `series_topics` and `series_points` (below) and the index `series_topics_topic (space_id, topic_id)` (a
  topic's series); `down()` drops them.
- `m20261229_000001_sharing` (phase 11, [`../api/spaces.md`](../api/spaces.md)): `spaces.visibility`
  (`private | public`, default `private`), `spaces.indexable` (default `false`), `spaces.description`
  (≤ 500 chars, default `''`) and the partial index `spaces_public (visibility) WHERE visibility =
  'public'` (the directory); the tables `space_grants` and `space_follows` (below) with the indexes
  `space_grants_reader (reader_space_id)` (offers, the cascade) and `space_follows_publisher
  (publisher_space_id)` (followers, the cascade); `links.to_space` (raw SQL: the primary key is replaced
  to include it). `down()` deletes the cross-space links, drops the tables and columns.
- `m20261230_000001_markdown_only` (#13, [`../api/attachments.md`](../api/attachments.md)): attachments
  still `pending` become `failed` (`processing interrupted`, the news items awaiting them too); every `ok`
  extraction drops its file (`blob_sha256` → `NULL`, `file_deleted_at` set: the GC frees the blob); the
  columns `extract_lease_until` / `extract_attempts` and the index `attachments_extract_pending` go,
  `extract_status` loses `pending` (raw SQL: data updates, the replaced check). Images and legacy files
  keep theirs. `news.article_attempts smallint NOT NULL DEFAULT 0` (`CHECK >= 0`): the article fetcher's
  claims of a `pending` article without a recorded result (failed at 3, `processing interrupted`).
  `down()` restores the schema (drops `article_attempts`), not the dropped files.
- `m20261231_000001_series_ohlcv` (phase 12 A, [`../api/series.md`](../api/series.md#points)):
  `series_points.open` / `high` / `low` / `volume`, nullable `double precision`, finite (`BETWEEN -f64::MAX
  AND f64::MAX`, `volume` from 0), and the table check `series_points_ohlc`: `open`, `high`, `low` all three
  or none (raw SQL: the builder cannot add a table check to an existing table). The order rules (`low ≤
  open, value ≤ high`) are the app's (a 422 per field). `down()` drops the columns.
- `m20270101_000001_series_connectors` (phase 12 A, [`../api/series.md`](../api/series.md#connectors)): the
  connector and sync columns of `series` (below), the table check `series_connector` (kind, params,
  transform all three or none; params a JSON object — raw SQL: a table check on an existing table, and
  `jsonb_typeof`), the index `series_sync_due (connector_kind, sync_due_at)` and the table
  `connector_keys`; `down()` drops them.
- `m20270103_000001_skill_versions` (phase 13, [`../api/domain.md`](../api/domain.md#skills)): the table
  `skill_versions` (below, index `(space_id, skill_slug, created_at DESC)`), `skills.version_id` (`NOT NULL`
  after the seed) and its `DEFERRABLE INITIALLY DEFERRED` key to `skill_versions (space_id, id)` (raw SQL, as
  the pages'); every existing skill gets one version of its text at its `updated_at`, author unknown (`null`
  ids, label `unknown`). `down()` drops the column and the table.
- `m20270104_000001_series_polarity` (phase 13, [`../api/series.md`](../api/series.md)): `series.polarity`
  `text NOT NULL DEFAULT 'neutral'`, one of `up_good` / `up_bad` / `neutral` (a column check); existing
  series become `neutral`. `down()` drops the column.
- `m20270105_000001_connector_key_meta` ([`../api/series.md`](../api/series.md#connectors)): the unencrypted
  metadata of `connector_keys` the UI shows — `last4` (exactly 4 characters, a column check), `set_by_user_id`,
  `set_by_token_id`, `set_by_label` (no foreign keys: the label stays when the user / token is gone), all
  nullable: an existing key has none of them. `down()` drops the columns.
- `m20270106_000001_digests` (phase 14 A, [`../api/digests.md`](../api/digests.md)): the table `digests`
  (below; GIN on `tsv` and on `refs`; the list reads `UNIQUE (space_id, run)` backwards); on `links` `digest` as
  `from_kind` (the generated `digest_id` cascading from it, partial index `links_digest`) and `series` /
  `digest` as `to_kind` (raw SQL: the builder cannot replace a column's check). `down()` deletes those link
  rows, drops the column and the table.
- `m20270107_000001_feed_tokens` (phase 14 B, [`../api/feeds.md`](../api/feeds.md)): the table `feed_tokens` —
  `space_id`, `user_id`, `name` (1–100), `prefix` (unique, the lookup key), `token_digest` (unique, SHA-256),
  `created_at`, `last_used_at`; `(space_id, user_id) → users (space_id, id) ON DELETE CASCADE` (a token is a
  member's of the same space and dies with the user row), index `feed_tokens_user (space_id, user_id)`; ≤ 20 per
  member (an app rule, under the space lock). `down()` drops the table.
- `m20270108_000001_article_skipped` ([`../api/ingest.md`](../api/ingest.md#ignored-items)): `news.article_status`
  gains `skipped` (raw SQL: the builder cannot replace a column's check); the `pending` articles of items already
  `ignored` become `skipped` (lease cleared); the check `news_ignored_not_pending` (`status <>
  'ignored' OR article_status <> 'pending'`). `down()` drops the check, makes `skipped` articles `pending` and
  restores the old value list.
- `m20270109_000001_share_news` (phase 15, [`../api/spaces.md`](../api/spaces.md#shared-news)):
  `spaces.share_news` (`boolean not null default false`). `down()` drops the column.
- `m20261218_000001_auth_spaces` (uuid keys, `timestamptz`):

| Table | Holds |
|---|---|
| `spaces` | `slug` (unique, DB check of the label shape), `name`; `mcp_remove_tools`, `mcp_output_schemas` (phase 5: the MCP server's `remove_*` tools on; `tools/list` with output schemas); `visibility`, `indexable`, `description` (phase 11); `share_news` (phase 15); OIDC `oidc_issuer`, `oidc_client_id`, `oidc_client_secret` (encrypted); `smtp_url` (encrypted) + `smtp_from` (both or neither); `access_mode` (`invite_only` / `open` / `idp`), `default_role` (viewer / editor), `allowed_email_domains` (`text[]`) |
| `users` | per space: `(space_id, issuer, subject)` unique = the identity; e-mail, `email_verified`, name refreshed on each login; `last_login_at` (each successful login); `role` (`NULL` = logged in, no access) |
| `sessions` | `user_id`, `token_digest` (SHA-256 of the cookie), `created_at` (the login: `idp` mode's 24 h limit), `last_seen_at`, `expires_at` |
| `login_states` | pending OIDC logins: `state` (key), `space_id`, nonce, PKCE verifier, `return_to`, 10-minute expiry |
| `owner_grants` | `(space_id, email)` (lowercase), `created_at`: pending CLI owner grants, consumed by a verified login within 7 days of `created_at` (renewed by granting again), purged after |
| `invitations` | `space_id`, e-mail, role, `token_digest`, `created_by`, `expires_at` (7 days) |
| `api_tokens` | `space_id`, name, role (DB check: never `owner`), `prefix` (unique), `token_digest`, `created_by`, `last_used_at` |
| `space_grants` | phase 11: `(publisher_space_id, reader_space_id)` key (a check: never itself), `created_at`, `created_by` (a user of the publisher, no foreign key); both spaces `ON DELETE CASCADE`; ≤ 100 per publisher (an app rule) |
| `space_follows` | phase 11: `(reader_space_id, publisher_space_id)` key (never itself), `created_at`, `created_by` (a user of the reader, no foreign key); both spaces cascade; ≤ 100 per reader (an app rule); valid while a grant exists or the publisher is public — the writes that end that delete it in their transaction, and every read joins the condition again |

  Our credentials exist only as digests; the spaces' own secrets only encrypted. `created_by` of
  invitations and tokens is a composite FK `(space_id, created_by) → users (space_id, id)` (`ON DELETE SET
  NULL (created_by)`): the creator is a user of the same space, so a row can never point into another space.
  Deleting a space cascades to all of it; removing a member deletes their user row (and sessions).
  Demoting or removing a member — also by the IdP at login in `idp` mode — deletes their pending
  invitations and API tokens above the new role (all on removal / no role, with their feed tokens) first, in
  the same transaction.
- `m20261219_000001_domain`: every table has `space_id`, every cross-row reference is a composite
  `(space_id, id)` foreign key (no link can cross spaces), enumerations are `text` + `CHECK`, slugs have a DB
  check of their shape. Tags are the exception: `tags text[]` (≤ 20 slugs) on topics, news, analyses and
  pages are soft references without a foreign key — writers keep only existing slugs, a tag delete leaves
  the arrays alone, reads resolve them against `tags`.

| Table | Holds |
|---|---|
| `tags` | space-global (≤ 500 per space): `(space_id, slug)` key (slug immutable, DB check of its shape, 1–40), `name`, `description` (≤ 4 KiB), `color` (`#rrggbb`) |
| `topics` | tree (≤ 1000 per space): `parent_id` → `(space_id, id)` (`NO ACTION`: no delete with children), `slug` unique per space, `title`, `description`, `position`, `tags text[]` (GIN) |
| `sources` | per exact source domain: `(space_id, domain)` key (normalized, ≤ 500 per space), `relevance`, `include` / `exclude` (`text[]`, ≤ 20 each; selectors parsed by the API), `try_md_variant`, `user_agent` (≤ 200) / `accept_language` (≤ 100; printable ASCII checks), `fetch_articles`, `images` (`link` / `proxy`; phase 6), `created_at` / `updated_at` (phase 3 created it as `source_relevance`, with `topic_source_relevance` for topic overrides; phase 4b merged and dropped them) |
| `news` | `url`, `canonical_url` (unique per space; both ≤ 2048 bytes, a `CHECK` that keeps the btree key small), `domain`, `title`, `summary`, `published_at`, `status`, article markdown / status / error / source, `article_lease_until` (phase 4), `article_attempts` (#13: claims without a recorded result), `article_attachment` (phase 8: the attachment a fetched PDF was extracted into), `feed_id` (FK to `feeds`, set null on delete) + `guid` (≤ 1024 bytes; unique per feed), `tags text[]` (GIN), `tsv` |
| `feeds` | `url` unique per space (≤ 2048 bytes, ≤ 200 feeds per space), `title` (≤ 500, empty = from the feed), `poll_interval_minutes` (5–1440), `enabled`, `articles` (`auto` / `feed` / `fetch`), `etag` / `last_modified` (≤ 1024 bytes), `last_polled_at`, `next_poll_at` (due time), `poll_lease_until` (a poll in progress), `last_error` (≤ 1024 bytes) / `last_error_at`, `consecutive_failures` |
| `news_topics` | triage links (cascade from both sides) |
| `analyses` | `slug` unique per space, texts, `status`, `supersedes_id` (`ON DELETE SET NULL`), `relevance`, `impact`, `confidence`, `tags text[]` (GIN), `keywords text[]` (≤ 30), `tsv` |
| `analysis_topics`, `analysis_sources` (ordered by `position`), `analysis_news` | an analysis' links, cascade with it |
| `pages` | overview pages (`kind = 'page'`, `slug` unique per topic, ≤ 100 per topic, `title`) and reviews (`kind = 'review'`, one per topic): `position`, the **current** `summary` / `body` (so the search index covers only current versions), `version_id` (deferred FK to its version) / `version_at`, `tags text[]` (GIN; on the page, not the version), `tsv` |
| `skills` | phase 5: `(space_id, slug)` key (the topic slug shape), `name` (1–200), `description` (1–300, one line: a DB check), `body` (≤ 200 KiB), `version_id` (phase 13: the current `skill_versions` row, deferred key), `created_at` / `updated_at`; ≤ 200 per space (an app rule) |
| `skill_versions` | phase 13: every version of a skill: `name`, `description`, `body`, author user / token id (no FK) + label, `created_at`; `(space_id, skill_slug) → skills` `ON DELETE CASCADE` |
| `digests` | phase 14 A: one per routine run, `id`, `(space_id, id)` and `(space_id, run)` unique (`run` in whole seconds: an app rule), `title` (1–200, one line), `summary` (≤ 300 chars), `body` (≤ 200 KiB), `pages` (`jsonb` array ≤ 100: `{topic, page, version_id}`, the version id without a foreign key — the page's versions may go, the digest stays), `analyses` / `series` (`text[]` ≤ 200 slugs, keys like `links`), `markets` (`jsonb` object: the pinned series' snapshot frozen at the last write, opaque: served as stored), `refs` (`text[]`, GIN: the image paths and `chart:` blocks its texts show — the shared image / chart checks), `created_at` / `updated_at`, generated `tsv` (title A, summary B, body C) |
| `media` | phase 6: the article images served by `/api/media/{key}`: `id`, `key` (16 hex digits + an image extension, DB check; unique per space), `url` (≤ 2048 bytes; unique per space), `created_at`. Registered with the article that shows it, never deleted with news (rows are shared by URL). Phase 8, a `store` source's images: `store_status` (`NULL` = not to be stored, `pending`, `stored`, `failed`), `store_lease_until` (the store worker's lease), `store_error` (≤ 1024 bytes), `blob_sha256` (→ `blobs`, set exactly when `stored`), `stored_at` |
| `blobs` | phase 8: one row per stored object, `(space_id, sha256)` key (64 lowercase hex: the object `{space_id}/blobs/{sha256}`), `size` (≥ 0), `content_type` (≤ 255 bytes, as detected), `created_at`. Referenced by `media.blob_sha256`, `attachments.blob_sha256`, `attachment_figures`, `share_images` and `share_documents` (each `NO ACTION`); unreferenced rows and objects without a row are the GC's |
| `attachments` | phase 8: a document (markdown only, #13) or image of a space, `id`, `(space_id, sha256)` unique (deduplication), `title` (1–200), `description` (≤ 20 000 chars), `filename` (1–255), `content_type` (detected), `size` (0–50 MiB), `blob_sha256` (→ `blobs`: images and legacy files; `NULL` exactly when `file_deleted_at` is set — every document from its creation —, else equal to `sha256`: a table check), `tags text[]` (≤ 20, GIN), `source` (`upload | url | fetch`), `origin_url` (≤ 2048 bytes), `extract_status` (`ok | failed | none`: documents `ok`, `failed` only legacy PDFs), `extract_error` (≤ 1024 bytes), `markdown` (≤ 1 MiB), `created_by_user_id` / `created_by_token_id` / `created_by_label` (no foreign key, as page versions), `created_at` / `updated_at`, `tsv`; ≤ 1000 per space (an app rule) |
| `attachment_figures` | phase 8: the figures of an extracted PDF, `(space_id, attachment_id, sha256)` key, cascading with the attachment, each → `blobs` |
| `shares` | phase 9: a frozen snapshot of a record ([`../api/shares.md`](../api/shares.md)): `id`, `(space_id, id)` unique (the children's scoped keys), `token` (43 base64url chars, unique, stored readable), `kind` (`analysis \| news \| overview_page \| review`), `origin` (1–200 chars: the record's key, no foreign key — the share outlives it), `title` (1–500), `markdown` (≤ 2 MiB), `source_url` (≤ 2048 bytes), `snapshot_at`, `expires_at` (nullable; partial index for the purge), `last_used_at`, `created_by_user_id` / `created_by_token_id` / `created_by_label` (no foreign key), `created_at`; indexes `(space_id, created_at DESC)`, `(space_id, kind, origin)`; ≤ 1000 per space (an app rule; at the cap a create first deletes the space's expired shares, in id order, as the hourly purge does) |
| `share_images` | phase 9: a share's frozen images, `(space_id, share_id, sha256)` key, cascading with the share, each → `blobs` |
| `share_documents` | phase 9: a share's generated documents, `(space_id, share_id, format)` key (`format` `^[a-z0-9]{1,16}$`: `pdf` now, another format needs no migration), `sha256` → `blobs`, `created_at`; cascading with the share |
| `series` | phase 10: a time series, `id`, `(space_id, id)` and `(space_id, slug)` unique (the topic slug shape), `name` (1–200), `unit` (0–40 chars, one line), `description` (≤ 2000 chars), `point_count` (≥ 0: kept by the point writes under the series row's lock, so the 1 000 000 cap needs no count), `created_at` / `updated_at`; ≤ 1000 per space (an app rule). Phase 12: `connector_kind` (one of the 9 kinds), `connector_params` (`jsonb` object), `connector_transform` (`none` / `yoy_pct`), all or none; `connector_version` (moved by every connector change: a run writes and records only for its own); `sync_due_at` (`NULL` without a connector), `sync_backfill`, `sync_lease_until` (the sync's lease), the last run's `synced_at`, `sync_error` (1–500 chars, `NULL` = success), `synced_points` (≥ 0). Phase 12 C: `pinned`. Phase 13: `polarity` (`up_good` / `up_bad` / `neutral`, default `neutral`) |
| `connector_keys` | phase 12: `(space_id, provider)` key (`fred`, `arad`, `tiingo`, `twelvedata`), `secret` (AES-256-GCM like the OIDC secret, the provider in the associated data), `created_at` / `updated_at` (= when it was last set), `last4` (the key's last 4 characters in the clear, only of a key of ≥ 16), `set_by_user_id` / `set_by_token_id` / `set_by_label` (the CLI: `null` ids, label `CLI`); cascading with the space; written by a space admin (`PUT /api/space/connector-keys/{provider}`) or the CLI |
| `series_topics` | phase 10: `(space_id, series_id, topic_id)` key, cascading from both the series and the topic |
| `series_points` | phase 10: `(space_id, series_id, ts)` key (`timestamptz`), `value` `double precision` with a check `BETWEEN -f64::MAX AND f64::MAX` (NaN and ±infinity outside it; the app takes \|value\| ≤ 1e300), cascading with the series; phase 12: nullable `open`, `high`, `low` (all three or none), `volume` (≥ 0), finite like `value` (which is then the close); `gap_pct` is derived at read (window `lag`), never stored |
| `jobs` | phase 8: the lease row of an instance-wide job, `name` key (`gc`), `lease_until`, `last_run_at` (the last completed run): one replica runs the daily GC |
| `links` | phase 6: the internal links of the records' markdown ([`../api/domain.md`](../api/domain.md#links)): `(space_id, from_kind, from_id, to_space, to_kind, to_key)` key (phase 11: `to_space` = the target space's slug of a cross-space link `/@{space}/…`, `''` for the own space; backlinks read `to_space = ''` only); `from_kind` `analysis \| overview_page \| review \| news \| attachment` (phase 8) `\| digest` (phase 14: its texts' links and its structured links) + `from_id` (the row), `to_kind` `analysis \| news \| topic \| overview_page \| review \| attachment \| series \| digest` (phase 14) + `to_key` (1–161 chars: a slug, a news / attachment id, `{topic}/{page}`, a run `YYYY-MM-DDTHH:MM:SSZ`). The target is a key, **no foreign key** (resolved at read time; a missing target stays). The source cascades: the stored generated columns `analysis_id`, `page_id` (pages and reviews), `news_id`, `attachment_id`, `digest_id` are `from_id` for their kind only (else `NULL`, which a foreign key does not check), each a scoped FK `ON DELETE CASCADE` — every delete of a source (also a topic delete's pages, the space delete) takes its rows along, with no code per delete path |
| `page_versions` | every version: `summary`, `body`, author user / token id (no FK: history outlives them) + label, `created_at` |

  **Search**: `fts_unaccent(text)` (IMMUTABLE wrapper over `public.unaccent`) and `fts_doc(text | text[],
  weight)` = `setweight(to_tsvector('simple', fts_unaccent(…)), weight)` feed the stored generated `tsv`
  columns (GIN): analyses title A, summary B, keywords B, body C (tags are filters, not indexed); news title A, summary B, article C (first
  200 000 chars: a tsvector is capped at 1 MB); pages title A, summary B, body C; attachments title A, description B, markdown C (first 200 000 chars). Queries use
  `websearch_to_tsquery('simple', fts_unaccent(q))`. The text search configuration `fts_headline` (simple +
  the unaccent dictionary) is used only by `ts_headline`, so snippets keep the original diacritics and
  still highlight unaccented matches. Nothing here blocks a later pgvector column. Later, if search over
  large spaces gets slow: `btree_gin` indexes on `(space_id, tsv)` (now the space filter runs after the
  GIN match).

## Blobs and the GC

Object storage (`storage/`, optional) holds a space's blobs under `{space_id}/blobs/{sha256}`; `blobs` rows
say which ones the space keeps. A writer (`blobs::service::put`, every blob write: stored images, uploads,
`from-url`, fetched PDFs, figures) first **upserts the row** in a statement of its own — `INSERT … ON
CONFLICT (space_id, sha256) DO UPDATE` setting its `size`, `content_type` and `created_at = now()` —
and commits it, then writes the **object** (always, even when an equal one exists), then, in the
transaction that references it, inserts or locks the row again (`keep`). Precisely:

- a `blobs` row is **garbage** when no row references it (no `media.blob_sha256`, no attachment's
  `blob_sha256`, no `attachment_figures`, `share_images` or `share_documents` row)
  and its `created_at` is more than 24 h ago;
- an object is **garbage** when its key is `{uuid}/blobs/{64 hex}`, no `blobs` row has that space and SHA-256,
  and its last modification is more than 24 h ago (the app's clock against the storage's); other keys are
  never touched.

The GC (`blobs::gc`) deletes the garbage rows first, then lists every object and deletes the garbage ones
(rows looked up 500 objects at a time). A blob that lost its last reference loses its row and then, being
at least as old, its object in the same run. A deleted space's rows cascade with the space, so its objects
go at the next run (no extra step at the delete). It runs once a day — every replica checks hourly, the
`jobs` lease (1 h, renewed after every batch of 500 rows or objects; a lost lease ends the run) and
`last_run_at` decide — and on `analysis gc` (`--dry-run`: counts only, no lease, the rows the run would
delete counted as gone; a held lease is an error). It logs (prints) the rows and objects deleted, the
objects kept (with a row), young (without a row, < 24 h), other and failed. An object the storage fails to
delete (permissions, a transient S3 error) is logged as a warning with its key, counted as failed and kept;
its claim is released as usual and the run goes on with the next object, so one undeletable object never
blocks the rest. The run still completes (`last_run_at` set; the next daily run tries again), but
`analysis gc` exits non-zero once it has finished. A database error (begin, lock, commit, the lease) ends
the run.

Concurrent uploads: the row step takes up to 500 garbage rows `FOR UPDATE SKIP LOCKED` (a row a writer
holds is skipped), then deletes those still unreferenced in a second statement of the same transaction —
its fresh snapshot sees a reference committed in between, so the `NO ACTION` keys never fail the run. A
writer's upsert resets `created_at`, so its row is young until the reference commits. The object step
deletes each object under a **claim** of its key: one transaction inserts a row `ON CONFLICT DO NOTHING
RETURNING` (`size` 0, `content_type` `application/x-gc-claim`); inserted — no row and no writer's
uncommitted insert (that one is waited for) — the object is deleted and the transaction **rolled back**, so
the claim row never commits and no reader ever sees it; not inserted, the object is kept — unless its
space is gone (no writer can add a row for it), then it is deleted without a claim. A writer's upsert
of a claimed key waits for that rollback, then inserts its row and writes the object after the delete: an
upload never loses its object to the GC. A writer whose reference never commits (a lost lease, a failed
request) leaves a young unreferenced row: the GC takes the row a day later, the object in the same run.

## Concurrency

Concurrent writers — replicas, the CLI, the workers — are ordered by the database alone, inside each
write's transaction (READ COMMITTED): row locks and unique keys, no advisory locks and no in-process
mutexes (they would not span replicas or the CLI). The only advisory locks left are the migration runner's
and the `unaccent` migration's (Database above): schema DDL, not data. A row lock is taken before the read
that decides the write, so the decision holds until commit.

**Lock order** (a transaction takes its locks in this order, each set of rows of one table in one
statement in one global order — `ORDER BY id`, or the canonical URL for an ingest's inserts): **spaces
row → topics → feed (its delete) → attachments → news → analyses → pages → digests → links → blobs → media /
attachment figures** (a record's link rows, after the
record; media rows inserted last, sorted by URL, `ON CONFLICT DO NOTHING`, then the existing ones of a `store` source locked in URL order to queue them; a `blobs` row before the row that references it, several of one write in one statement in SHA-256 order (`blobs::service::keep_all`: a share's images, a PDF's figures); tags, sources and skills stand alone: no write locks them together with another kind; a series write takes
its series row, for a new one the spaces row first, then its topics `KEY SHARE`, its link and point rows —
nothing else locks series rows). Phase 11's trust writes lock only spaces rows (a follow both of its
spaces, in id order in one statement; a grant, a revoke or a visibility change the publisher's own),
then their grant / follow rows; nothing else holds two spaces rows. Two rules keep a write from locking rows after others it already
holds, the classic deadlock: a multi-row statement takes its rows in that one order, and a write whose
row set depends on rows other writers change (the supersede edges) takes the space row instead of the
rows. Whatever a `DELETE` cascades to (`SET NULL` / `CASCADE` over many rows, in scan order) is locked in
id order first, or is guarded by a lock taken before it (below).

**What waits on the spaces row** (`FOR NO KEY UPDATE`): topic upserts and deletes, feed, source, skill and series
creates, every analysis upsert and delete, member role changes and removals (also a demotion at login),
token and invitation creates, grant creates / revokes, visibility changes and follows (phase 11). Writes of different records otherwise never wait for each other.

| Write | Locks | Why it is enough |
|---|---|---|
| news upsert (manual) | `INSERT … ON CONFLICT DO NOTHING` on `(space_id, canonical_url)`; else the row `FOR NO KEY UPDATE`, update | the key decides created (201) vs replaced (200); a delete in between: another round (`UPSERT_ATTEMPTS`, then `409 conflict`) |
| feed ingest | its inserts: the rows sorted by canonical URL, `ON CONFLICT DO NOTHING` (any unique key) | a concurrent writer's entry is a duplicate, the counts come from `RETURNING id`; an insert holds the unique key of each row it stored until commit, and two feeds sharing entries take them in one order (the guid key is per feed, and one feed is polled under a lease) |
| media registration (an article stored) | `INSERT … ON CONFLICT DO NOTHING` (any unique key), the rows sorted by URL, in the article's transaction, its last write (a feed batch: ≤ 1000 distinct URLs, one statement) | a URL registered concurrently is kept; shared URLs are taken in one order |
| news triage / status / refetch | the item `FOR NO KEY UPDATE` (triage: its topics `FOR KEY SHARE` first) | status rules are read-modify-write of one row |
| topic upsert / delete | the **spaces row** `FOR NO KEY UPDATE` | the tree rules (no cycle, delete without children) span rows; the cap (1000) is exact |
| writes linking topics (triage, analysis) | the topics `FOR KEY SHARE` while resolving the slugs | what the FK check takes, but before deciding: a topic delete waits for the write, or the write finds the topic gone (`422 unknown`); topic edits do not wait |
| analysis upsert / delete | the **spaces row** `FOR NO KEY UPDATE`; then (upsert) its topics `FOR KEY SHARE`, its news `FOR NO KEY UPDATE` (gone: `422 news unknown`); no analysis row lock | which analysis rows a write touches (the record, the one it supersedes, its target, the ones superseding it — a delete nulls their `supersedes_id`) depends on the supersede edges other writers change: locked row by row, a row found later would be locked after rows held, out of order. Analysis writes of a space run one at a time, so the edges, the statuses (`held`, restore) and the cycle check hold; a news delete waits or makes it a 422 |
| page / review write | the page `FOR NO KEY UPDATE`; a new one: the topic `FOR NO KEY UPDATE` first, then look again | versions of a page are sequential; creates of a topic take turns (key, next position, the cap of 100 pages per topic); a deleted topic is a 404 |
| feed / source / skill / tag upsert | the row by key `FOR NO KEY UPDATE`; a new one: the **spaces row** first, then look again and count | the caps (200 feeds, 500 sources, 200 skills, 500 tags) are exact |
| page / review / skill version restore (phase 13) | the record's row `FOR NO KEY UPDATE` (it must exist: no create, no topic or spaces row), then the write as above | a restore is an ordinary write: versions stay sequential |
| series upsert | the series row by slug `FOR NO KEY UPDATE`; a new one: the **spaces row** first, then look again and count; then its sent topics `FOR KEY SHARE`, its `series_topics` rows replaced | the cap (1000) is exact; a topic delete waits for the write or makes it `422 topics unknown`; a topic delete's cascade of `series_topics` holds the topic, the series write a topic `KEY SHARE`: no cycle |
| points write / period delete | the series row `FOR NO KEY UPDATE`; then the existing times counted, `INSERT … SELECT unnest … ON CONFLICT (space_id, series_id, ts) DO UPDATE` of all five value columns (distinct times: one statement touches a row once; an empty `open` … `volume` travels as NaN in its array, which sea-orm cannot bind with NULLs, and `nullif` restores it) / `DELETE` of the period, and `point_count` moved | the series' writers take turns, so `point_count` and the 1 000 000 cap are exact; a series delete (`DELETE`, cascading its points) waits for them |
| member role change / removal, a demotion at login | the **spaces row** `FOR NO KEY UPDATE` | "at least one owner" spans the members' rows; chosen over locking the owner rows: one row whatever the members, and the set of owner rows itself changes under a promotion |
| token / invitation create | the **spaces row** `FOR NO KEY UPDATE`, then the creator's role re-read and the cap checked against it | a demotion drops the grants above the new role under the same lock: a create in flight waits for it and is refused, never left above the role |
| grant create / revoke, visibility change (phase 11) | the publisher's **spaces row** `FOR NO KEY UPDATE`; then count (create), insert `ON CONFLICT DO NOTHING`; a revoke deletes the grant and the reader's follow, a turn to private the follows without a grant | the grant cap (100) is exact; a follow being made holds this row too, so it waits or sees the change |
| follow (phase 11) | both **spaces rows** `ORDER BY id FOR NO KEY UPDATE` (one statement), then the grant and the publisher's visibility read again, count, insert `ON CONFLICT DO NOTHING` | two follows in opposite directions take the rows in one order; a revoke or a turn to private waits or comes first: never a follow without a grant of a private space; the follow cap (100) is exact |
| feed delete | the feed `FOR UPDATE` (an ingest's inserts of it wait), its news `ORDER BY id FOR NO KEY UPDATE`, then the delete | the FK's `SET NULL (feed_id)` would update the news in scan order, against writers holding them in id order |
| domain-wide refetch, an analysis marking news `analyzed` | the news rows `ORDER BY id FOR NO KEY UPDATE` | multi-row updates in id order |
| feed / article / image-store claims | `FOR UPDATE SKIP LOCKED` + leases (Ingest) | |
| series sync | claim: the series row `FOR UPDATE SKIP LOCKED` (worker; a manual sync waits instead) setting `sync_lease_until`; then no lock across the fetches; points written in chunks, each a transaction locking the series by id `FOR NO KEY UPDATE` only while `sync_lease_until` and `connector_version` are the run's, then the points write (above); the record an `UPDATE … WHERE sync_lease_until = <its lease>`, its state only for its `connector_version` | one run per series across processes; a connector change or removal keeps the lease (no second run) and moves the version: the old run writes nothing and its record only ends the lease |
| media registration of a `store` source | after the inserts, the existing rows of its URLs that are neither stored nor queued `ORDER BY url FOR NO KEY UPDATE`, set `pending` | the inserts' order; rows inserted by a concurrent writer are not visible to it, and nothing else locks several media rows |
| an image stored (store worker) | the blob written first (`blobs::service::put`: its row committed, then the object); then `blobs` `INSERT … ON CONFLICT (space_id, sha256) DO UPDATE` (inserted or locked: a concurrent GC delete is waited for, then it inserts), then the media row's result `WHERE` its lease, one row | the blob row is held until the reference commits, so the GC (below) skips it; a lost lease rolls both back (the blob is the GC's) |
| attachment stored (upload, `from-url`, a fetched PDF) | equal bytes known: that attachment, nothing else. Else the document extracted (no lock held), then the blobs first (an image, a PDF's figures: `blobs::service::put`, each row committed, then its object); then the attachment of these bytes `FOR NO KEY UPDATE` — none: the **spaces row** `FOR NO KEY UPDATE`, look again, count; the `blobs` rows inserted or locked (`blobs::service::keep_all`: one statement, in SHA-256 order), then the new attachment, its figure rows, its links | the cap (1000) is exact and two uploads of equal bytes converge on one row (the loser's blobs are the GC's); the blob rows are held until the reference commits |
| a fetched PDF's article | after the attachment's own transaction: in the article's, the attachment `FOR SHARE` (gone: the article `failed`, `attachment deleted`), then the news row's result under its lease, its links | the attachment before the news row, as every attachment → news writer orders them |
| attachment metadata (`PUT`) | the attachment `FOR NO KEY UPDATE`, then its links | one row |
| attachment delete | the attachment `FOR UPDATE`, then the news items referencing it `ORDER BY id FOR NO KEY UPDATE`, then the delete (`SET NULL` on those news, figures and links cascade) | the `SET NULL` cascade finds its rows held in id order; attachment before news as everywhere |
| blob GC (daily, `analysis gc`) | the `jobs` row `gc`: `INSERT … ON CONFLICT DO UPDATE … WHERE` the lease ran out (and the last run is a day old) `RETURNING`, renewed per batch `WHERE lease_until` is still its own; per transaction up to 500 unreferenced `blobs` rows older than 24 h `ORDER BY` key `FOR UPDATE SKIP LOCKED`, then `DELETE` of those still unreferenced; per object without a row its claim (`INSERT … ON CONFLICT DO NOTHING RETURNING`, the object deleted, rolled back), alone | one run at a time across replicas and the CLI; a row a writer holds is left for the next run; the second statement's snapshot sees a reference committed after the lock, never a dangling reference or an FK failure; a writer's upsert waits for a claim (above) |
| blob row of a write (`blobs::service::put`) | `INSERT … ON CONFLICT (space_id, sha256) DO UPDATE` (size, type, `created_at`), alone, committed before the object is written | waits for a GC claim, a row delete of the key, or a writer holding the row (`keep`) until its commit; holds nothing else, so no cycle; from its commit the GC keeps the object |
| digest upsert (phase 14) | the markets snapshot read once, first, outside the transaction (no lock, no second connection inside it; a concurrent write of the run may so store a table a few seconds older — accepted); then the digest by `(space_id, run)` `FOR NO KEY UPDATE`, a new one `INSERT … ON CONFLICT DO NOTHING` (a concurrent create of the run waits for it, then the next round updates the row it made; `UPSERT_ATTEMPTS`, then `409 conflict`); its link targets read without locks (keys: a target deleted after the check stays listed); then its link rows | concurrent writes of one run converge on one row (one `201`, the rest `200`); the last commit's text, links and markets win; a digest delete (one row, its links cascade) waits for the row lock |
| a record's links (analysis, page / review, news, digest write; a fetched article stored) | none of their own: `DELETE` of the record's rows, then one `INSERT … SELECT unnest(…)`, after the record's row was written in the same transaction (an analysis: after its news, supersede and restore writes; skipped when the texts are unchanged) | the record's own lock (the space row for analyses, the page row, the news row's update or insert) orders the writers of one record's links; nothing else locks link rows. Link rows are written after the record they belong to, only media after them |

`FOR NO KEY UPDATE` on the spaces row excludes the other lockers of the space row but not the `KEY SHARE`
of the foreign key checks: ordinary inserts of the space never wait for it.

**Deletes and their cascades**: a single-row delete is ordered by its own row lock; what it cascades to
must not be taken in scan order against writers that lock those rows in id order. The feed delete
locks its news first (table above). The others need nothing more: a topic delete holds the spaces row,
and its writers lock the topic first (`KEY SHARE` of a link, a new page) or hold one page only; a news
delete cascades to link rows whose writers lock the item first (also its `links` rows: their writers hold
the record's row; a topic delete's pages cascade to theirs the same way); an analysis delete holds the spaces
row like every analysis write; a member removal drops the member's tokens and invitations before the
row (the `SET NULL (created_by)` finds none). The space delete (CLI only, `space delete <slug> --yes`)
cascades to everything and is not ordered against live writers: run it on a space no one uses.

**Reads after a commit**: a delete waiting on a writer's lock runs the moment the writer commits, so
a response that must see the written rows is read inside the write's transaction (a page write
reads its view before the commit). A read outside a transaction that finds one row and then misses
its dependent (a page without its current version) treats it as deleted meanwhile: 404, not 500.

A race no rule covers (a constraint changed under a writer) is still `409 conflict`; a deadlock or
serialization failure (`40P01` / `40001`) remains the fallback as `503 busy` (retry), never a 500.
