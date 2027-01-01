# Analysis — plan

Agreed scope, decisions and phases. Read before any feature work. A change of a decision here is a change of
this file in the same PR.

## Motivation

Following a topic over time (a stock like NVIDIA, a product, the stream of PHP bugs, …) means reading a lot of
news, digging for context and keeping a current picture in your head. Notes rot, chat answers are forgotten.

Analysis is the durable memory for that work:

- **News** flow in from RSS feeds as short items (+ the full article as markdown).
- An **agent** (Claude over MCP — not part of this system) triages the news to topics, researches on the web and
  writes **analyses**: small, sourced, ADR-like records (what happened, why it matters, how sure we are,
  what it supersedes).
- From the analyses the agent keeps each topic's **overview** (multi-page picture of the current state) and
  **review** (short digest of current trends) up to date. The system tracks what is stale.
- Questions like "is it a good time to buy?" or "how does the CEO leaving affect the stock?" are answered by
  the agent from the overview, review and the relevant analyses, found through search.

The system itself is **storage + RSS ingest + MCP/REST interface + a web UI to read and manage**. It never
calls an LLM. Automatic jobs beyond feed polling (and possibly an in-system agent) come later.

## Decisions

### Tenancy, auth

- **Spaces** (namespaces) like invoiceapp, but a fresh minimal implementation (no code copied): a space lives at
  `{slug}.{PUBLIC_HOST}` (prod `{slug}.analysis.sourcelab.cz`). Every space is **autonomous**: its own OIDC
  provider, its own SMTP, its own users and access policy. The base host `analysis.sourcelab.cz` is a static
  landing page only ("open your space at {slug}.{host}"); it has no login and no API besides the probes,
  the OpenAPI document and `/api/context` (`{kind: "base"}`). Every domain row carries `space_id`; no query
  crosses spaces.
- Spaces are created **only by the instance admin via CLI**: `analysis space create <slug> --name …
  --oidc-issuer … --oidc-client-id … (--oidc-client-secret … | --oidc-client-secret-stdin | env
  OIDC_CLIENT_SECRET) --owner-email … [--skip-oidc-check]`. The OIDC settings are validated by discovery
  first (skippable offline). It creates a **pending owner grant** for the e-mail: the first login of that
  space within 7 days whose ID token carries the e-mail **verified** becomes owner (the grant is consumed; an
  unverified e-mail gets nothing; an expired grant is purged, granting again renews it).
- **Login = SSO through the space's own generic OIDC provider** (discovery + authorization code + PKCE),
  e.g. an oauth.cz tenant per space. No local passwords; recovery is SSO + CLI only. Login starts and finishes
  on the space host (`{space}/api/auth/login`, redirect URI `{space}/api/auth/callback`, registered at the
  provider). A user belongs to exactly one space: identity = `(space_id, issuer, sub)`, membership (role) lives
  on the user row. Changing a space's issuer leaves the old users unable to log in (they keep their rows and
  roles) and ends their open sessions at once (a session is valid only for a user of the space's current
  issuer; the settings UI warns). The same issuer configured in two spaces still gives two independent users.
- **Owner-controlled endpoints** (OIDC issuer and its discovery endpoints, SMTP host) are an SSRF surface:
  https only and no loopback / private / link-local / CGNAT / ULA / multicast addresses, enforced at
  connect time for OIDC (filtering DNS resolver) and before the transport for SMTP (DNS rebinding between
  check and connect accepted). `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS=true` lifts it for local development.
- **Sessions**: a host-only cookie per space (no `Domain`; `__Host-` prefixed on https against cookie
  tossing from sibling spaces), `HttpOnly`, `SameSite=Lax`, `Secure` on https, 30 days sliding (24 h absolute
  in `idp` mode); CSRF by `Origin` = the request's own space origin on
  mutations. `return_to` is a path on the same space host.
- **Per-space settings** (owners only, people only, in the UI): OIDC issuer / client id / client secret
  (discovery-validated before saving), SMTP URL + sender (+ a test mail to oneself), access policy. The client
  secret and the SMTP URL are stored **AES-256-GCM encrypted** under `ANALYSIS__SECRET_KEY` (32 bytes,
  base64; random nonce per value; the space id and field name as associated data, so a ciphertext cannot be
  moved to another row or column) and are **write-only** over the API (`client_secret_set`, `smtp_set`).
  Key rotation is out of scope: a new key makes the stored secrets unreadable (`503 unavailable`, ERROR log
  naming space and field); re-enter them (CLI `space oidc set`, settings UI).
- **Access policy** per space: `invite_only` (default; a login without an invitation or owner grant gets a
  "no access" page, no membership), `open` (a user without a role gets `default_role` — viewer or editor —
  at login; with `allowed_email_domains` only verified e-mails of exactly those domains; a removed member
  regains the default role at the next login — open means open) or `idp` (see below). A policy change
  applies from each user's next login and never lowers a role, except in `idp` mode.
- **`idp` mode (OIDC role mapping)**: at every login the role is the ID token claim `roles` (an array of
  strings or one string): `viewer`, `editor`, `admin`, `owner` map 1:1 (exact, case-sensitive), other values
  are ignored, the highest wins. No mapped value → no access (the user row stays; their sessions and API
  tokens are revoked at that login). A lower role revokes grants above it like a demotion. The IdP is the
  authority: member role change / removal and invitation create / accept answer 409 `managed_by_idp`, and
  the last-owner rule does not apply to IdP-driven changes. The app sees roles only at login, so an IdP
  change reaches it with a delay: sessions end 24 h after login (no sliding beyond), so a session follows
  the IdP within a day; an API token works only while its creator still exists, holds a role ≥ the token's
  and logged in within the last 30 days (a token without a creator never works in `idp` mode), so a role
  revoked at the IdP of someone who stops logging in reaches their tokens within 30 days, not at once.
  Switching to `idp` keeps the current roles until each member's next login. A CLI owner grant still works
  as break-glass: owner for that login, the next login re-syncs from the claim. With oauth.cz: app roles
  named viewer / editor / admin / owner, assigned to users, and `id_token_roles=assigned` on the client.
- **Recovery** (CLI, instance admin): `space oidc set <slug> --issuer … --client-id … --client-secret…`
  (broken provider configuration), `space owner add <slug> --email …` (pending owner grant, 7 days: nobody
  has owner any more; `space owner list <slug>`, `space owner revoke <slug> --email …`), `space mode set <slug> --mode invite-only|open|idp [--default-role …] [--allowed-domain …]`
  (e.g. out of a misconfigured `idp` mode); `space list`, `space delete <slug> --yes`.
- **Roles** per space: `viewer < editor < admin < owner`. viewer reads; editor writes content (tags, topics,
  news, analyses, overview, review, feeds, sources, skills); admin manages members, invitations, API tokens
  and the MCP switches (`mcp_remove_tools`, `mcp_output_schemas`);
  owner can delete the space and manage its settings. A space may have **several owners**; ownership is just
  a role: an owner may raise a member up to owner, nobody sets a role above their own, admins cannot change
  or remove owners. A space always keeps at least one owner (demoting / removing the last owner, or the last
  owner leaving, is refused with 409 `last_owner`; not in `idp` mode, where the IdP decides).
- **Invitations**: admin+ invites by e-mail with a role ≤ their own (so owners may invite owners); the
  single-use link (7 days) on the space host is shown in the UI and e-mailed when the space has SMTP.
  Accepting requires logging in through that space's provider; the invite binds to whoever accepts it.
- **E-mail (SMTP)** per space, optional, used for invitations (and the settings' test mail). Without it
  links are only shown.
- **MCP / API auth**: Bearer API tokens per space with a role (`an_{prefix}_{secret}`, only the digest stored),
  valid only on their space's host. Tokens are for content access (MCP / agents), not administration: a
  token gets 403 on member, invitation, token and settings management and on space rename / delete. A
  member's demotion or removal deletes their pending invitations and revokes their tokens above the new role
  (all of them on removal); an invitation whose creator no longer holds its role is refused at accept (CLI
  grants have no creator). OAuth for claude.ai connectors via oauth.cz comes later.

### Domain (inside a space)

- **Tags** — space-global (`slug` immutable, `name`, `description` telling the agent when to use it,
  `color`), managed by editors. Topics, news, analyses, overview pages and reviews carry tag slugs as
  **soft references** (no foreign key): a write keeps only tags that exist at save time, an unknown one is
  **dropped with a warning** in the response (the write succeeds); deleting a tag leaves the references,
  reads show only existing tags. Tags are filters (lists, search), not full-text indexed; analyses get
  free-form **keywords** for search instead.
- **Topic** — a tree (`parent_id`), unique `slug` per space, title, short description (markdown). A parent
  "sees" its descendants: listings, search filters and staleness of a topic include its subtopics. A topic with
  subtopics cannot be deleted (409); deleting a topic removes its links, never the linked news/analyses.
- **Feed** — space-wide RSS/Atom URL (http or https, unique per space), title, `poll_interval_minutes`
  (default 60, 5–1440), enabled flag, `articles` (`auto | feed | fetch`: where the full articles come from),
  conditional GET state (ETag / Last-Modified), last error; a failing feed backs off (`interval ×
  2^failures`, ≤ 24 h). At most 200 feeds per space. Feeds are shared by all topics; deleting one keeps its
  news.
- **News** — one feed item: title, summary (RSS text → markdown), URL, source domain, published time, the
  full article converted to markdown, and a status: `new → triaged | ignored → analyzed`. Deduplicated per
  space by feed GUID and by canonical URL. Linked M:N to topics (by triage). News is **never deleted** by the
  system. News can also be inserted manually (UI / MCP) without a feed.
- **Full article** — for every non-ignored item: the feed entry's own full content (`content:encoded` /
  Atom `<content>`) when the feed's `articles` setting takes it (`auto`: ≥ 1500 characters of text; `feed`:
  always, never fetched), else **fetched** at ingest (`Accept: text/markdown, text/html`). The whole page
  (`<body>`, no readability; reduced only by the source record's selectors) is converted to safe markdown by a streaming converter
  (html5ever's tokenizer, no tree builder: linear, hard limits; `ingest::convert`, a crate candidate); a
  markdown answer is re-emitted through the same converter. Article state: `pending | ok | failed | none | skipped` (`skipped`: an ignored item's, never fetched) + error
  + source (`html | markdown | feed`); failures do not block the news item and can be retried (UI / MCP
  `refetch_article`). Fetching refuses private / loopback / link-local addresses and unusual ports (SSRF), has
  a timeout (15 s), a size cap (5 MiB), a processing timeout (10 s) and bounded concurrency.
- **Sources** — one space-global record per source domain (phase 3 had the relevance, phase 4b merged the
  fetch settings into it; ≤ 500 per space). A source is the hostname normalized (lowercase, IDN → punycode,
  no trailing dot, without `www.`; no ports, no IP addresses) and matched **exactly**: no suffix inheritance
  (`zpravy.hn.cz` does not use `hn.cz`'s record). A domain without a record has the defaults. Fields:
  - `relevance` — credibility: `ignore | low | normal | high | primary` (default `normal`). It is
    **space-global**: no per-topic overrides (an article that is off for a topic gets its analysis' own
    relevance instead). News whose domain is `ignore` is stored directly as `ignored` (visible in the UI,
    restorable), and `ignore` disables article fetching like `fetch_articles = false`.
  - What the article fetcher does for the site: CSS `include` / `exclude` selectors (≤ 20 each, a subset:
    tag / `*`, `#id`, `.class`, `[attr]`, `[attr=value]`, descendant and child combinators; evaluated
    streaming in the converter; exclude wins; no include match with text → the whole page, still without
    the excluded, stored `ok` with a note), `try_md_variant` (request the page's `.md` URL first, fall back
    to the page; not for a URL with a query string or a path already ending in `.md`), a custom
    `user_agent` / `accept_language` (article fetches and polls of a feed on the domain), `fetch_articles = false` (never fetched:
    `none`, feed content still taken per the feed's `articles`). Defaults: no selectors, no variant, no
    custom headers, fetched. Selectors apply to fetched HTML, HTML feed content gets the exclude ones only;
    never to markdown answers or summaries; looked up when an article is fetched, so a change applies to later fetches. A domain-wide
    refetch queues the articles of every non-ignored item of exactly that domain.
  - `images` (phase 6) — what becomes of the images of the site's articles (fetched, feed content, or
    written via `PUT /api/news`), applied when the article is stored: `proxy` (default) registers each image
    URL (`media` table, ≤ 100 an article; a feed poll whose new items carry more than 1000 is refused and
    the feed disabled: `too_many_images`) and points it to `/api/media/{key}`, fetched on demand through the
    egress guard (raster formats only, by magic bytes; nothing stored); `link` makes them plain links.
    Only registered URLs are fetched: no open proxy. `store` (phase 8): like `proxy`, and each image is
    downloaded once and served from the blob storage (Media below).
- **Analysis** — ADR-like markdown record, unique `slug` per space; upsert / get / remove.
  - `status`: `active | superseded | retracted`; `supersedes` (another analysis) — writing an analysis that
    supersedes X sets X to `superseded`.
  - `relevance` to its topics (set by the agent): `low | normal | high | critical`.
  - `impact`: `positive | negative | neutral | mixed`; `confidence`: `low | medium | high`.
  - title, short summary, body (markdown), tags (see Tags), keywords (free-form descriptors, ≤ 30,
    indexed for full-text search), topics (M:N, ≥ 1),
    sources (ordered list: URL, title, published date; the UI shows the relevance of each source's domain),
    news that triggered it (linking marks the news `analyzed`).
- **Overview** — per topic, a set of free **pages** (unique slug per topic, title, position, short summary,
  markdown body), created by the agent or the user. Each upsert of a page stores a new **version**; the agent
  rewrites only the page a change concerns. A page is **stale** when an active analysis of the topic or its
  subtopics was created/updated after the page's current version.
- **Review** — per topic, one short markdown digest of current trends, versioned, staleness as for pages.
- **Skills** — per space, procedures the agent loads (e.g. "how to triage", "how to write an analysis"):
  `slug` (the topic slug rules), `name`, `description` (one line, ≤ 300 chars: when to load it), `body`
  (markdown, the analysis / page body limits), timestamps; ≤ 200 per space. Versioned like overview pages
  since phase 13 (a version per changed name / description / body with its author; editors restore one).
  Editors write them (UI / REST); over MCP the agent lists, reads and, with an editor token, writes them
  (`upsert_skill`, phase 13; no MCP delete or restore), and the MCP server's instructions point it to them.
- All texts are **markdown**, stored raw, rendered and sanitized in the UI.
- **Links between records** (phase 6) — markdown links with relative UI paths (`/analyses/{slug}`,
  `/news/{id}`, `/topics/{slug}`, `/topics/{slug}/overview/{page}`, `/topics/{slug}/review`) are the
  internal links. Each write of an analysis, overview page, review or news item (summary, article: manual
  or fetched; feed content never links a record) that changes its texts replaces its rows in a `links` table, which stores the target by **key**, not by foreign
  key: a link to a missing record is kept, the write answers a `link_unknown` warning (it still succeeds),
  and the link resolves once the record exists. Deleting a source record deletes its rows (cascade). Detail
  reads add **backlinks** (the records whose current text links there) and map the external URLs of the
  texts to stored news by canonical URL (`linked_news`, computed on read, not stored).
- **Writes are merges** (phase 5): every upsert (REST `PUT`, MCP `upsert_*`, triage) changes only the fields
  sent — an **omitted** field keeps its stored value (on create: the default; a field required on create
  stays required only there), **`null`** clears an optional field or resets one with a default to it (a
  field without a default — a title, a body, an analysis' relevance — answers `422 required`), **`[]`**
  empties a list. Validation runs on the merged record, read under the row's lock in the write's
  transaction. A page / review write whose merged summary and body equal the current version stores no
  new version. So an agent changes one field without resending (or first reading) the whole record.

### Search

- Postgres full-text search: `tsvector` with the `simple` config over `unaccent`-ed text (works for cs and en),
  over analyses (title, summary, body, keywords), news (title, summary, article) and overview pages; filters:
  topic (incl. descendants), kind, status, tag (every kind), relevance, date range. Ranked with `ts_rank`.
- Semantic search (embeddings / pgvector, hybrid ranking) is a **later** phase; the schema must not block it.

### Interfaces

- **REST** `/api/...` (JSON, OpenAPI via `utoipa`; the frontend's wire types are generated from it).
- **MCP** `/api/mcp` on a space host: `rmcp` Streamable HTTP, stateless. Read tools need `viewer`, write tools
  `editor`. Upserts are keyed by natural keys (slugs, feed URL) so the agent never needs internal ids, and
  merge like the REST writes (omitted kept, `null` cleared, `[]` emptied). The tools call the same
  services as the routes. The server's instructions tell the agent to list the space's skills and load the
  one that fits the task.
  - read: `list_skills`, `get_skill`, `list_tags`, `list_topics` (tree), `get_topic` (topic + overview page
    summaries + review + staleness), `get_overview_page`, `list_news`, `get_news`, `list_analyses`,
    `get_analysis`, `search`, `work_queue` (untriaged news, stale pages / reviews), `list_feeds`,
    `list_sources`, `get_source`; phase 10: `list_series`, `get_series`, `get_points`, `query_series`
  - write: `upsert_tag`, `upsert_topic`, `triage_news` (topics, tags and / or status `ignored` / back to
    `new` in one call), `upsert_news`, `refetch_article`, `upsert_analysis`, `upsert_overview_page`,
    `upsert_review`, `upsert_feed`, `set_source`, `refetch_source_articles`; phase 10: `upsert_series`,
    `write_points`
  - remove (optional): `remove_tag`, `remove_topic`, `remove_analysis`, `remove_overview_page`,
    `remove_feed`, `remove_source`; phase 10: `remove_series`, `delete_points` — listed and allowed only when the space's **`mcp_remove_tools`** is on
    (default **off**; admin+ sets it, people only, REST `PUT /api/space`). The system is primarily
    append-only and deleting is mainly the user's; REST deletes do not depend on the switch.
  - output schemas (optional): `tools/list` carries each tool's `outputSchema` only when the space's
    **`mcp_output_schemas`** is on (default **off**; set like the remove switch). The full list is ~13k
    tokens and the output schemas are about half of it; results are `structuredContent` either way.
- **UI** (Vue 3, cs + en): read everything (topic tree, overview pages with history, review, analyses timeline,
  news with article), manage topics, feeds, news (triage, restore, refetch) and sources, members,
  invitations, API tokens (+ "connect MCP" instructions). Analyses/overview/review are written mainly by the
  agent, but the same upsert / remove operations are available in the UI. Phase 6 decisions:
  - Layout: the topic tree as a sidebar + top navigation sections. Home is a **dashboard**: work queue,
    recent analyses, recent news, feed errors.
  - Markdown editing: **tiptap** WYSIWYG (default) + raw + preview tabs; the content keeps to a small
    markdown subset, so tiptap's reformatting is acceptable.
  - Reading: **markdown-it**, raw HTML off, link allow-list (http, https, mailto, relative), no math. Images
    in **articles** go through `/api/media/{key}` (registered at ingest by the source's `images`); images
    in every other text render as links.
  - Overview page / review history: the version list + a line diff against the previous version.
  - News list: filters in the URL query (`status`, `topic`, `feed`, `domain`, `tag`, `q`) + "load more"
    (offset); inline and bulk triage (client-side, one request per item; `GET /api/news` gained the
    `feed` and `domain` filters for it).
  - Topic move / reorder via a form (parent select + up / down).
  - An article `pending` on the open detail is polled every 3 s, up to ~2 min.

### Stack, delivery

- Rust (Axum, Tokio, SeaORM + Postgres 17 (the production version; 18 waits for Debian 14), `anyhow`, `tracing`, `clap`), Vue 3 + TS + Vite + Tailwind + Pinia,
  SPA embedded in the binary. One binary (`analysis serve | migrate | space …`), one image.
- Feed polling is a Tokio task inside the binary (single replica in the MVP; the poller claims due feeds with
  `FOR UPDATE SKIP LOCKED` so a second replica would not double-poll).
- **Concurrency is the database's** (phase 4c): writers are ordered by transactional queries — row locks
  (`SELECT … FOR [NO KEY] UPDATE / KEY SHARE`, one lock order, multi-row locks by id) and unique keys (`ON
  CONFLICT`) —, invariants without a row of their own (caps, topic tree, supersede graph, last owner) by
  locking the space row. No advisory locks (they serialized every write of a kind per space) and no
  Rust-side mutexes or channels: replicas and the CLI write the same database, and only the transaction
  makes the check and the write atomic. Migrations keep their advisory lock (DDL, not data; transaction-scoped
  since phase 7).
- Image `ghcr.io/xmiksay/analysis` built on tag `v*`. Deployed to k8s by Argo CD from `Sourcelab/deploy`
  (chart + Application), Postgres database and Secrets via the `ansible` repo (role per app), like invoiceapp.
- Phase 7 (deploy) decisions; the runbook is [`deploy.md`](deploy.md):
  - **Migrations in one transaction**: `up_locked` runs every pending migration in a single transaction that
    first takes `pg_advisory_xact_lock(hashtext('analysis:migrate:' || current_schema()))` (waiting at most
    5 min, `lock_timeout`); any failure rolls
    the whole run back (bookkeeping included). No session state, so the app runs through PgBouncer in
    transaction pooling (production: `max_db_connections = 5`, `max_prepared_statements = 200`,
    `ignore_startup_parameters = extra_float_digits`,
    `sslmode=require` with a snakeoil cert). No migration may use what cannot run in a transaction.
  - **Two instances** like xmiksay/oauth, namespace `sites`, Argo CD project `sourcelab`: prod
    `analysis.sourcelab.cz` + `*.analysis.sourcelab.cz` (Application `analysis`, image `X.Y.Z` from tag
    `vX.Y.Z`, `latest` only for releases), test `analysis.sc-l.eu` + `*.analysis.sc-l.eu` (Application
    `analysis-test`, every green master push → `master` + immutable `master-<YYYYMMDDHHmmss>` (commit time,
    UTC), Image Updater `allowTags: regexp:^master-\d{14}$`). The image is public.
  - Per instance (ansible role `analysis`): database (`analysis` / `analysis_test`, NAS backup), Secret
    `<release>-env` (`ANALYSIS__DATABASE_URL` through PgBouncer
    `postgres.services.svc.cluster.local:5432`, `ANALYSIS__SECRET_KEY`), ConfigMap `<release>`
    (`ANALYSIS__PUBLIC_URL`, `RUST_LOG`); `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` unset.
  - **Certificates: one DNS-01 wildcard per instance** (acme_dns, `apex: true`, the shared acme-dns account;
    `wildcard-analysis.sourcelab.cz` / `wildcard-analysis.sc-l.eu`, the chart's `wildcardSecret`): base host
    and every space; a new space needs no deploy or DNS change ([`deploy.md`](deploy.md) → Certificates and
    DNS). Until #17 they were HTTP-01 per host, each space slug listed in its Application.
  - Traefik rate limit on `/api/auth/*`: 10/min average, burst 20, per client IP.
- Toolchain pinned: `rust-toolchain.toml` = CI = Dockerfile; Node from `frontend/.nvmrc`.
- Default branch `master`; one PR per phase, the next phase starts after the previous one is merged.

### Media (phase 8)

Phase 8 = blob storage + stored images + attachments, in three parts: **A** backend storage + `images:
store` + GC, **B** attachments (backend), **C** the UI of both.

- **Blob storage**: instance-wide, optional, through the `object_store` crate (`storage::Storage`): `s3`
  (Garage per instance: buckets `analysis` / `analysis-test`, endpoint
  `http://garage.services.svc.cluster.local:3900`, region `garage`, path style) or `fs` (development,
  tests); env as invoiceapp's (`ANALYSIS__STORAGE_KIND`, `ANALYSIS__STORAGE_DIR`, `ANALYSIS__S3__*`), the
  key id / secret in the Secret, the rest in the ConfigMap. Unset = no storage.
- **Blobs** are content-addressed per space: object `{space_id}/blobs/{sha256-hex}` (the same bytes once
  per space) + a `blobs` row `(space_id, sha256, size, content_type, created_at)` that the records holding
  it reference (`media` now, attachments in part B), so one GC serves both. A writer puts the object first,
  then inserts / locks the row in the transaction that references it.
- **`images: store`**: registered and rewritten like `proxy` and queued (`media.store_status`); a
  background worker (lease, `SKIP LOCKED`, like the article fetcher — the ingest stays fast) downloads each
  image once through the egress-guarded `Fetcher` with the proxy's checks (raster by magic bytes, ≤ 5 MiB,
  10 s) and records the blob (`blob_sha256`, `stored_at`) or the error (`failed`, `store_error`; a later
  registration retries it). `GET /api/media/{key}` serves the blob when stored (`ETag` = SHA-256, 7 days
  `private` caching, `304`), else the on-demand proxy. **No quota** (user decision). Without a storage,
  `store` is accepted and behaves like `proxy` (the queue waits for a storage).
- **GC**: daily (one replica through a `jobs` lease row; every replica checks hourly) and `analysis gc
  [--dry-run]`: unreferenced `blobs` rows older than 24 h (`FOR UPDATE SKIP LOCKED`), then objects without a
  row older than 24 h (their modification time); the age guard covers an upload's object-before-row gap.
  Counts are logged.
- **Space delete**: rows cascade; its objects are left to the next GC run (simpler than a best-effort
  prefix delete after the commit).
- **Part B, attachments** (built; [`api/attachments.md`](api/attachments.md)): any file ≤ 50 MiB, ≤ 1000
  per space, typed by its bytes, deduplicated by SHA-256 per space (blobs above; equal bytes return the
  existing attachment unchanged, `200`); linked only through `/attachments/{id}` markdown links (+ backlinks,
  like the record links; an attachment's description links too, its extracted markdown cannot); PDF text
  extracted asynchronously with pdf2md (git dependency xmiksay/pdfparser v0.1.0, libpdfium
  bblanchon/pdfium-binaries `chromium/8125` pinned with its checksum: on the loader's path — pdf2md binds it
  by name, so no `ANALYSIS__PDFIUM_PATH`), 60 s, 300 pages; the markdown through the converter, ≤ 1 MiB; its
  figures to blobs in their own table (`attachment_figures`, cascading with the attachment — not `media`
  rows, which are never deleted), served at `/api/attachments/{id}/figures/{sha256}`; a "keep only markdown"
  action (drop the file, keep the extracted text; only after an `ok` extraction; superseded by #13 below); search over title,
  description and markdown; MCP read-only `get_attachment` only; the article fetcher turns a PDF answer (by
  its signature, ≤ 50 MiB) into an attachment (`source: fetch`) + the article's markdown once extracted
  (`pending` until then), linked by `article_attachment`. The UI is part C.
- **Attachments are markdown-only (#13, decided after phase 11)**: the system keeps markdown, not original
  documents. Accepted are only a PDF (pdf2md), plain text / markdown and HTML (the converter's markdown resp.
  HTML side; HTML by `<!doctype html` / `<html` at the start or a `.html` / `.htm` / `.xhtml` name) — all
  extracted **synchronously** while the upload / `from-url` request (or the article fetcher's job) waits,
  under the same limits and the 2 extraction slots (none free within 10 s → `503 busy`); only the markdown
  and a PDF's figures are kept, never the bytes (SHA-256 + size still recorded, dedup per space unchanged)
  — and raster images, stored as files. Anything else → `422 file unsupported_type`; a failed extraction →
  `422` with its fixed text; nothing created either way. A fetched PDF that fails fails its news item, no
  attachment. Gone: the asynchronous extraction worker and its queue, re-extraction (`POST …/extract`) and
  "keep only the markdown" (`DELETE …/file`). The migration `m20261230_000001_markdown_only` drops the file
  of every `ok` extraction, fails the rows still `pending` (`processing interrupted`, with their news) and
  leaves everything else (images, ZIPs, plain files, failed PDFs) as read-only legacy. Texts still cannot
  embed image attachments (only `/api/media/` and PDF figures render): images are stored and downloadable,
  the attachment page shows them.
- **Part C, the UI** (built): `/attachments` in the navigation (list with `q` / `tag` / type filters, load
  more; editors upload — file input or drag & drop of one file (several files or a folder are refused before
  sending), 50 MiB checked before sending, no progress bar (`fetch`), aborted when the form goes away — or
  add from a URL, then land on the attachment; a `200` says it is the existing one, unchanged),
  `/attachments/:id` (download, description, extracted markdown with its figures, status / error, backlinks;
  editors edit — merge —, extract again, "keep only markdown" behind a confirmation that warns the file is
  gone for good and the markdown may be truncated, delete; the last two removed by #13). Figure images render only in their own
  attachment's markdown and in a PDF article (which also links its attachment and the PDF download);
  every other image stays a link (only exact figure / `/api/media/{key}` paths show). The markdown editor gets
  an "attachment link" picker (a non-modal dialog: search or upload inline) that inserts
  `[title](/attachments/{id})` (title on one line, punctuation escaped; in a WYSIWYG code block, after it). The sources form offers `images: store`.

### Share & export (phase 9)

Phase 9 = **A** backend (shares, public pages, PDFs through mdcast, direct export), **B** their UI.

- **Premise**: the system collects and analyzes **public** data (news, articles); analyses are internal but
  not secret, built over public data. Private or secret data live in another system. That is why share
  tokens are stored **readable** (the link can be shown any time) and why a share needs no login.
- **Shareable kinds**: an analysis (summary, body and its cited sources), a news item (title, article
  markdown — the summary without an article — and its original URL), an overview page, a topic review.
  A share is a **frozen markdown snapshot** + metadata (kind, record key, title, snapshot time, the news
  item's source URL) in `shares` (space-scoped); later changes of the record do not alter it.
- **Token**: 32 random bytes base64url (43 characters), unique, readable; `last_used_at` moved by public
  views and downloads at most once a minute.
- **Expiry** optional (`expires_at`, set / changed / cleared, always in the future when set); an expired
  share answers 404 and the hourly cleanup deletes it. **Revoke = delete** at once. **1000 shares per
  space** (the space row lock orders the cap).
- **Roles**: any member (viewer+; API tokens too) creates, lists, refreshes, changes the expiry of and
  revokes shares, and exports. **No MCP tools** for shares.
- **Refresh**: a new snapshot of the record's current version under the same token; the old images'
  references and the stored PDF are dropped (the GC collects the blobs). A deleted record: `409
  origin_gone` (the share itself stays until revoked).
- **Links**: every link but absolute `http(s)` / `mailto:` (record paths `/analyses/…`, `/news/…`,
  `/topics/…`, `/attachments/…`, app paths, fragments, relative URLs) becomes its label as plain text;
  raw HTML is defused (shown as text).
- **Images** are frozen at share time: `/api/media/{key}` from its stored blob or fetched through the
  image proxy's path (egress rule, slots, raster only), figures `/api/attachments/{id}/figures/{sha}` from
  their blob; written as blobs (row, then object) and referenced by `share_images` in the share's
  transaction (the blob GC counts them); in the markdown as `img/{sha256}.{ext}`, served at
  `/s/{token}/img/{sha256}`. At most 100 and 50 MiB per snapshot. An image that cannot be read, an external image
  (CSP `img-src 'self'`) and every image without a blob storage become their alt text with a warning in
  the create / refresh answer (`image_unavailable`, `image_external`, `too_many_images`,
  `storage_not_configured`).
- **PDF** through **mdcast-client 0.4.2 → mdcast-server** (the deployed 0.4.2 protocol;
  `ANALYSIS__MDCAST_URL`, `ANALYSIS__MDCAST_TOKEN`, `ANALYSIS__MDCAST_CONCURRENCY` default 4 renders per
  process for members, anonymous share downloads in their own `max(1, n / 2)` slots, 10 s queue wait, 60 s
  per render in all; a failed share render answers 503 without rendering for 5 minutes per snapshot): default mdcast layout, no branding; title and date as document metadata, a
  header (title, kind, snapshot date, a news item's source URL; labels in English — one stored document
  per share), images as an asset bundle (AVIF, which typst cannot draw, as alt text). mdcast is
  operator-set (in-cluster `http://mdcast.services`): the egress rule of fetched content does not apply
  to it. Unconfigured, busy or failing → `503 pdf_unavailable`, the cause only logged. Only PDF now;
  `share_documents.format` is a free key, so DOCX needs no migration.
- **Share PDF** rendered lazily on its first download, stored as a blob and recorded in `share_documents`
  (share + format) with `ON CONFLICT DO NOTHING` under the share row `FOR SHARE` and the snapshot time
  compared (concurrent first downloads each render, one is stored; a refresh meanwhile stores nothing);
  served from the storage afterwards; dropped on refresh, revoke and expiry. Without a blob storage it is
  rendered on every download.
- **Direct export** for members: `GET /api/export/pdf?kind=&key=` renders the record's current version
  with the same link / image handling (images in memory only); nothing is stored.
- **Public page on the base host only**: `GET /s/{token}` (server-rendered HTML: pulldown-cmark, raw HTML
  escaped, safe link schemes, only the share's own images; minimal inline CSS allowed by its hash in a
  strict CSP; `noindex`; OG title / description; labels cs / en by `Accept-Language`; a PDF link),
  `/s/{token}/pdf`, `/s/{token}/img/{sha256}`. On a space host (or an unknown one) they answer a JSON 404
  and never reach the SPA. Traefik rate-limits `/s/` per IP (60/min, burst 30): frozen images are cached
  `private, max-age=86400` (a shared cache must not outlive a revoke), the PDF `private, max-age=300`.
- **UI** (part B): on an analysis, a news item, an overview page and a review every member gets **Share**
  and **Export PDF** (the direct export downloaded; `pdf_unavailable` explained). Share opens a dialog: a
  new link with an expiry (7 / **30** (preselected) / 90 days, a custom day valid through its end, never),
  the created link with copy / open and the snapshot's warnings in words, and the record's existing links,
  each with copy, refresh (confirmed: same link, current version), change expiry and revoke (confirmed).
  The space menu's **Shares** page lists every share of the space (record link, kind, public link,
  created, expiry / expired, last opened) with the same per-link actions.

### Time series, charts and diagrams (phase 10)

Phase 10 = **A** backend (series, points, queries, chart / mermaid rendering, sanitizer, CSP, shares), **B**
the UI (charts inline in the reader and editor preview, series pages). Reference:
[`api/series.md`](api/series.md).

- **Series**: space-global, unique `slug`; `name`, `unit` (free text: `CZK`, `%`, `USD bn`), `description`;
  **M:N to topics**. Upsert by slug, a merge like every write. Delete cascades points and topic links.
  **1000 series per space**. Topic detail and listing show their series.
- **Points** = (series, `timestamptz`, `f64`): input an RFC 3339 timestamp or a plain date (00:00 UTC);
  several per day allowed; upsert by (series, ts); delete by period (`from` / `to`). **10 000 points per
  write, 1 000 000 per series**; NaN / infinity refused (and |value| ≤ 1e300, so sums cannot overflow).
- **Reads**: `get_points(slug, from, to, bucket = none | day | week | month, fn = avg | min | max | first |
  last | sum, limit)`; `query_series(slug, fn = avg | min | max | first | last | change | change_pct, from,
  to)` → the number **and the points it rests on** (first / last, the min / max point), so the agent cites
  dates. Periods: dates, RFC 3339, `now`, relative `-30d` / `-6m` / `-1y` (h, d, w, m, y), inclusive.
- **REST** (reads viewer+, writes editor+, tokens allowed) and **MCP**: `list_series`, `get_series`,
  `get_points`, `query_series`, `upsert_series`, `write_points`; `delete_points` and `remove_series`
  behind `mcp_remove_tools` (deleting stays mainly the user's).
- **Chart block** in any markdown: a fence ```` ```chart ```` with `series`, `from`, `to`, `bucket`
  (`auto` keeps ≤ ~1000 points per series), `fn`, `title`, `area`; ≤ 8 series, ≤ 2 units (left / right
  axis). **Our own SVG line chart** in Rust (axes with nice ticks, date labels, legend, units, title, empty
  state; deterministic, snapshot-tested), no JS chart library. Unknown series / bad syntax → an error box,
  never a 500.
- **Mermaid**: ```` ```mermaid ```` → **mermaid-svg 0.8** (pure Rust, as mdcast) on the server; untrusted
  input: ≤ 64 KiB, cheap pre-checks (lines, nesting, gantt ticks), then a child process of the server's
  own binary (`render-mermaid`) under `RLIMIT_AS` / `RLIMIT_CPU`, killed past its wall clock or output
  cap; a source that hit a limit is remembered 10 min; errors → error box ([`api/series.md`](api/series.md)).
- **SVG sanitizer** (server, allowlist, quick-xml) on every SVG sent: allowlisted elements and attributes,
  no scripts / `foreignObject` / `style` elements / handlers / `class`, links only `http(s)` or the app's
  record paths, `url(#id)` only, ids prefixed per document.
- **`POST /api/render`** `{kind, source}` (viewer+) → sanitized `image/svg+xml`, cached in memory (mermaid
  a day, charts 60 s); the SPA inlines it (part B).
- **SPA CSP**: `script-src 'self'; object-src 'none'; base-uri 'self'` added to the default policy (the
  built SPA has no inline script or `eval`); styles stay unrestricted.
- **Shares / PDF**: a snapshot (and a direct export) draws the blocks and freezes them as images
  (`img/{sha}.svg`, `share_images`, counted with the images), served by `/s/{token}/img/{sha}` as
  `image/svg+xml` (CSP unchanged) and given to mdcast as assets; a failed block → its message as text + a
  `render_failed` warning.
- **UI** (part B): a **Series** section (list with unit, topics, point count and last point; a page per series
  with its metadata, a chart with period `-1m` / `-6m` / `-1y` / `-5y` / all and bucket, the points newest
  first page by page; editors: metadata form (a merge), delete a period or the series, confirmed); **CSV
  import** (editor+: a file ≤ 50 MiB or pasted text; header `date,<slug>,…`, `,` or `;` separator from the
  header, decimal point (with `;` also a decimal comma), quoted fields may span lines, empty cells skipped; a
  preview with the errors per line, nothing written while any is left; unknown series created on request
  (create-only, named by the slug; one made meanwhile is written into, never renamed) or skipped; batches of
  ≤ 10 000 points, progress, a result per series; leaving the page stops it before the next request); the topic page lists its series with the last point and a chart of the last year (editors link /
  unlink); chart and mermaid fences in every rendered text and the editor preview are drawn inline (the SVG
  inserted as a DOM node, markdown-it's HTML stays off; identical blocks share one request; loading / error
  states; `role="img"` + a label); the WYSIWYG toolbar inserts a chart or diagram template block.
- Later: **connectors** (phase 12, [`plan/series-connectors.md`](plan/series-connectors.md)).

### Public and shared spaces (phase 11)

Phase 11 = **A** backend (visibility, read grants, follows, reads across spaces, cross-space links, MCP,
public pages on the base host), **B** the UI. Motivation: analyses are built on public data, and a group that
trusts each other should not pay the agent's work twice — a space can read another space's results.

- **Only results are shared**: topics (the tree), the topics' overview pages and analyses. Never the source
  material — news, articles, attachments, feeds, sources, triage — nor reviews, skills, series or tags as
  records. A shared analysis still draws its ```` ```chart ```` blocks from the publisher's series and its
  embedded images from the publisher's attachments (rendered for the reader, never listed).
- **Visibility**: a space is `private` (default) or `public` (owner). Public = readable by anyone: on the web
  (below) and by any space that follows it without a grant. Back to private ends the follows that had no
  grant.
- **Read grant** (publisher's decision): the publisher's owner grants read to another space by slug
  (`space_grants`, publisher → reader). Revoking it ends the follow.
- **Follow** (reader's decision, nobody is ever a member automatically): the reader's owner accepts a grant
  offered to it or follows a public space (`space_follows`, reader → publisher). Only an accepted follow brings
  the publisher's results into the reader's UI, search and MCP. The reader may unfollow anytime.
- The **publisher always sees the list** of spaces that follow it (granted or public). Trust is **owner
  only** (grants, follows, visibility, indexing), over REST + UI, never over MCP or API tokens.
- **Reader**: read-only views under `/@{space}/` (topic tree, topic, overview page, analysis) inside its own
  host and session; the search merges the followed spaces' topics, pages and analyses (labelled by space,
  a filter by space); MCP read tools take an optional `space` (a followed one), the search a `spaces` list
  (default: own only, so the agent stays focused); no write ever reaches another space.
- **Cross-space links**: `/@{space}/analyses/{slug}`, `/@{space}/topics/{slug}`,
  `/@{space}/topics/{slug}/overview/{page}` in any markdown are recorded in `links` with the target space and
  resolved at read time with the reader's permission; when the follow or grant ends they render as
  "unavailable" text (nothing is copied; no forks).
- **Publisher's internal links** inside a shared text, seen by a reader or on the public web: links to news
  become the news item's **original URL**, links to attachments plain text, links to topics / pages /
  analyses point into the same space's `/@{space}/…` (reader) or `/p/{space}/…` (web) view.
- **Public web on the base host** (server-rendered like `/s/`, the same renderer, CSP, cs / en, OG):
  `/p/{space}/` (topic tree + latest analyses), `/p/{space}/topics/{slug}`, `…/overview/{page}`,
  `/p/{space}/analyses/{slug}` (active and superseded with a banner; retracted not shown); the landing page
  lists the public spaces (name, description). **Indexing** per space (owner): default `noindex`; indexable
  = `index`, canonical URLs and `/p/{space}/sitemap.xml`. Sources keep their external URLs. Rate-limited on
  the ingress like `/s/` (Sourcelab/deploy).
- **Code**: reads of topics, pages and analyses take a `ReadScope` (own space + followed ones); every write
  keeps one `space_id`; a layering test keeps cross-space reads behind `ReadScope`.
- **Identity** stays per space; reading through a follow needs no account in the publisher's space.
- Partly answers [#16](https://github.com/xmiksay/analysis/issues/16): public results live on the main
  domain; a whole space there is still open.

## Phases

| # | Phase | Content |
|---|---|---|
| 1 | Skeleton | Cargo crate, config (env `ANALYSIS__*`), tracing, `serve` / `migrate` CLI, health + OpenAPI, SeaORM migrations scaffold, integration test harness (schema per test), Vue skeleton embedded in the binary, Makefile, CI, Dockerfile, release workflow, docs |
| 2 | Auth + spaces | host classification (base / space), per-space OIDC login + SMTP + access policy (encrypted settings), sessions, per-space users, spaces + `space` CLI (bootstrap, recovery), members + roles, invitations, API tokens, role extractors |
| 3 | Domain core | tags (space-global, soft references), topics (tree), source relevance, news table + manual news REST (upsert by canonical URL, ignore rule, triage, status), analyses (+ sources, tags, keywords, news links, supersede), overview pages + versions, review + versions, staleness + work queue, full-text search, REST |
| 4 | Ingest | feeds CRUD (+ the `news.feed_id` foreign key), poller (conditional GET, GUID + canonical URL dedup, ignore rule), article fetch + markdown, refetch |
| 4b | Sources | source relevance and the per-domain fetch settings merged into one space-global `sources` record (exact domain, topic overrides dropped, `ignore` disables fetching): CSS include/exclude selectors, `.md` URL variant, custom User-Agent/Accept-Language, disable article fetching; REST now, MCP in phase 5 |
| 4c | Row locks | no advisory locks: row locks and `ON CONFLICT` upserts per record, the space row for the space-wide rules; one documented lock order |
| 5 | MCP (+ partial upserts, skills, optional remove tools) | A: merge semantics for every upsert (omitted / `null` / `[]`), skills (entity + REST), the space switch `mcp_remove_tools`, triage sets status too; B: the MCP server, tools above over the phase 3–5 services |
| 6 | UI | all screens above, cs + en |
| 7 | Deploy | chart + Application in `Sourcelab/deploy`, DB + Secrets in `ansible`, first release; Traefik rate-limit middleware on `/api/auth/*` |
| 8 | Media | A: blob storage (S3 / fs, `object_store`), `blobs` table, sources' `images: store` + the image store worker, `GET /api/media` from the storage, the daily GC + `analysis gc`; B: attachments (upload / download, PDF extraction, fetched PDFs); C: their UI (Media above) |
| 9 | Share & export | A: shares (frozen snapshots, frozen images, expiry, refresh, revoke, 1000 per space), the public page `/s/{token}` on the base host, PDFs through mdcast (stored per share, direct export for members), cleanup + GC; B: their UI (Share & export above) |
| 10 | Time series, charts, diagrams | A: series + points (merge upsert, caps, period delete), bucketed reads and queries citing their points, REST + MCP, ```` ```chart ```` blocks with our SVG line chart, ```` ```mermaid ```` through mermaid-svg, the SVG sanitizer, `POST /api/render` with its cache, the SPA CSP, blocks frozen in shares / PDFs; B: the UI (Time series above) |
| 11 | Public and shared spaces | A: visibility, read grants (publisher) + follows (reader), `ReadScope` reads of topics / pages / analyses, `/@{space}/` reads + merged search + MCP `space`, cross-space links, public pages `/p/{space}/` + the landing directory + indexing; B: the UI (Public and shared spaces above) |
| 12 | Series connectors | A: OHLCV points, connectors + per-space keys, the daily sync worker, gaps, `series_snapshot`; B: step / rebase / bar / candle charts + attribution; C: the UI; D: starter series + skills ([`plan/series-connectors.md`](plan/series-connectors.md)); done: v0.5.0 with 25 series on prod, v0.5.1 snapshot rounding + 1d rule |
| 13 | Skill writes over MCP and versions | MCP `upsert_skill` (editor, the REST merge write; no MCP delete); skill versions as the overview pages' (a version per changed name / description / body with its author, list / detail, kept until the skill is deleted; existing skills seeded with one version by an unknown author); "restore this version" (editors, REST + UI, not MCP) for skills, overview pages and reviews through the normal write ([below](#skill-writes-over-mcp-and-versions-phase-13)) |
| 14 | Run digests, feed, Kindle | A: the `digest` record per routine run (merge by `run`, links to pages / analyses / series, a frozen markets table), REST + MCP + UI; B: member feed tokens, the Atom feed, the widget JSON; C: the daily Kindle EPUB through mdcast (waits on mdcast#124; finishing it releases version **1.0.0**); D: the routine writes digests; E: the SPA as an installable app (PWA) opening on a compact Today view ([`plan/digests.md`](plan/digests.md)) |
| 15 | Shared news | the owner's switch `share_news` (default off): a followed space's triaged news as metadata + link, REST `/api/shared/{space}/news`, MCP `space` on `list_news` / `get_news`, the public `/p/{space}/news`, the UI ([below](#shared-news-phase-15)) |

Later (not planned in detail): semantic search, OAuth for MCP, scheduled jobs / in-system agent, notifications.

### Known follow-ups

- pdfium / pdf2md: residual parser risks documented; upstream issue
  [xmiksay/pdfparser#1](https://github.com/xmiksay/pdfparser/issues/1) — bump pdf2md when a fixed version
  is released ([#14](https://github.com/xmiksay/analysis/issues/14)); since #13 only new uploads benefit
  (no original PDF is kept to extract again).
- Deploy: move from namespace `sites` to `sourcelab` ([#15](https://github.com/xmiksay/analysis/issues/15)).
- Deploy: a space on the main domain ([#16](https://github.com/xmiksay/analysis/issues/16)).
- ~~Deploy: DNS-01 wildcard certificates~~ — done: `_acme-challenge.analysis` CNAMEs to the shared acme-dns
  account instead of a web4you DNS API key ([#17](https://github.com/xmiksay/analysis/issues/17)).
- Export: DOCX ([#18](https://github.com/xmiksay/analysis/issues/18)).
- Export: per-space PDF design (phase 9 ships PDF with the default mdcast design)
  ([#19](https://github.com/xmiksay/analysis/issues/19)).

### Time series connectors (phase 12)

Detailed in [`plan/series-connectors.md`](plan/series-connectors.md): OHLCV points, per-series connectors
(ČNB, ČSÚ, ECB, FRED, ARAD, Tiingo, Twelve Data) synced daily by the server, gaps, `series_snapshot` for the
agent, step / rebase / bar / candle charts, the 26 starter series (25 created on prod, `hypo-objem-nove`
waits on its ARAD indicator).

### Skill writes over MCP and versions (phase 13)

Decided 2026-12-24 ([`api/domain.md`](api/domain.md#skills), [`api/mcp.md`](api/mcp.md#skills)):

- The agent may correct a procedure itself: MCP `upsert_skill` calls `PUT /api/skills/{slug}` (editor).
  Deleting a skill stays UI-only; restoring is not over MCP.
- Skills keep every version like overview pages (`skill_versions`, `skills.version_id`); a write that does
  not change name, description or body stores none. The migration seeds one version per existing skill
  (author unknown).
- `POST …/versions/{id}/restore` on skills, overview pages and reviews writes the version's text through the
  normal write path: a new version by the restorer, none when it equals the current text; the record as the
  answer. The UI's history (shared `VersionHistory`, a line diff) gets an editor-only, confirmed "Restore
  this version".

### Run digests, feed and Kindle edition (phase 14)

Detailed in [`plan/digests.md`](plan/digests.md): a digest per routine run (what changed, linked
pages / analyses / series, a frozen markets table), a public Atom feed and widget JSON behind members' named
tokens, and a daily Kindle EPUB of the last 24 h with the linked texts as chapters (mdcast EPUB,
[mdcast#124](https://github.com/xmiksay/mdcast/issues/124)); the SPA installable from the browser (PWA) on a
compact Today view (the latest digest, the pinned series).

Part C, the Kindle edition, waits on mdcast#124; finishing it releases version **1.0.0**.

### Shared news (phase 15)

Decided 2026-12-26: a space may share its triaged news with the spaces that follow it, so a group does not
triage the same feeds twice. An exception to "only results are shared" (phase 11), behind the owner's switch.

- **Switch** (owner, people only like the rest of trust): `share_news` on the space, default `false`;
  `PUT /api/sharing` `{share_news?}`, `SpaceInfo` / `GET /api/context` carry it. Read per request: turning it
  off hides the news at once, nothing is copied.
- **What**: only items in status `triaged` or `analyzed` (never `new` / `ignored`), as **metadata + link**:
  title, original URL, domain, published / created time, the feed's summary (rewritten as a shared text),
  status, the publisher's topics (slugs + titles) and the shared analyses that link the item. Never the
  article, its attachment, the feed, the source settings or the tags.
- **Reader** (viewer+, API tokens too): `GET /api/shared/{space}/news?topic=&q=&since=&until=&limit=&offset=`
  (newest published first; `topic` incl. descendants) and `GET /api/shared/{space}/news/{id}`; a publisher
  that does not share news answers `404` like an unknown item. MCP `list_news` / `get_news` take `space`
  (with it only the filters above; the own filters are refused like `list_analyses`).
- **Public web**: `/p/{space}/news`, the 50 latest items, each linking to its original, linked from the index
  only while shared; not in the sitemap (the items are external URLs).
- **Unchanged**: `/news/{id}` in a shared text still becomes the original URL; `/@{space}/news/…` stays a
  malformed cross-space path; the merged search does not include shared news (later, if needed).
- **UI**: the switch in the Sharing settings; the reader list `/@{space}/news` (topic filter, search, each
  item opening its original), linked from the shared space's views.

### Later: site settings

Agreed direction, to be detailed before the phase starts:

- Per-site CSS selectors, the `.md` URL variant, a custom User-Agent / Accept-Language and disabling
  article fetching moved to **phase 4b** (Sources above). Still later: other custom headers (e.g. a
  cookie consent; no cookies or auth headers in 4b), XPath selectors.
- More source types per site: **`llms.txt` / `llms-full.txt`** as a source (also set per domain over MCP).
- **JS rendering (headless browser) is postponed indefinitely** — only if a measured need appears (many
  `failed` or near-empty articles). Reasons: the egress guard (`egress.rs`) does not apply to the requests a
  browser makes, and the cluster's flannel CNI does not enforce NetworkPolicy, so isolating a browser would
  need a separate service outside the cluster or an external rendering API. Meanwhile the agent fills in a
  JS-only article itself over MCP (it reads the page and writes `article_markdown`).
- Not part of phases 1–7.

### Later: media

Detailed and scheduled as phase 8 (Media above): PDF articles become attachments (part B), images
pre-stored in S3 are sources' `images: store` (part A).

### Later: share & export

Detailed and scheduled as phase 9 (Share & export above); still later: DOCX and per-space PDF designs
(Known follow-ups).

### Later: topic relations

Agreed direction, to be detailed before the phase starts:

- The topic tree stays: one **primary parent** per topic (`parent_id`), which drives listings, filters and
  staleness of the ancestors.
- Other connections between topics (e.g. NVIDIA under Stocks and related to AI) come as separate **typed
  relations** between topics, possibly of several types; whether a relation type propagates listings or
  staleness is decided per type when the phase is grilled.
- Not part of phases 1–7.

### Later: shared public data

Agreed direction (2026-12), to be grilled before a phase starts:

- **Shared fetch cache**: a public feed is polled and an article fetched once for all spaces. The cache holds
  the raw response (HTML / PDF bytes per URL and fetch profile), images by hash and the PDF extraction. Each
  space keeps its own `news` row and converts with its own source settings: conversion is cheap, fetching
  and extraction are not.
- **Agent work queue**: unprocessed public items leased by the agents of a trusting group, so their LLM
  work is not done twice.
- **Identity across spaces**: global identities `(issuer, subject)` + memberships and one login across
  subdomains, only when writers in several spaces find the per-space accounts painful.
- **Threat intelligence** (CVE / NVD / KEV / EPSS, MITRE ATT&CK, STIX 2.1 / TAXII): a **separate service**
  with its own database, sync, REST and MCP, like mdcast. It is global machine data of enormous volume and
  irrelevant to most spaces, so not in this project; the agent uses both MCP servers. At most, analysis
  links or embeds cards from that service later.
