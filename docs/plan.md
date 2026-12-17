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
  `{slug}.{PUBLIC_HOST}` (prod `{slug}.analysis.sourcelab.cz`), the base host `analysis.sourcelab.cz` serves
  login and "my spaces". Every domain row carries `space_id`; no query crosses spaces.
- Spaces are created **only by the instance admin via CLI** (`analysis space create <slug> --name … --owner-email …`),
  which creates the space and an owner invitation (link printed, e-mailed when SMTP is configured).
- **Login = SSO through generic OIDC** (discovery + authorization code + PKCE), configured for an oauth.cz tenant.
  No local passwords. Users are created on first login (`sub` + issuer is the identity; e-mail is informational).
  The session cookie is set for the base host's domain so it covers every space subdomain; `SameSite=Lax`,
  CSRF by `Origin` check on mutations.
- **Roles** per space: `viewer < editor < admin < owner`. viewer reads; editor writes content (topics, news,
  analyses, overview, review, feeds, source relevance); admin manages members, invitations and API tokens;
  owner can delete the space. A space may have **several owners**; ownership is just a role: an owner may
  raise a member up to owner, nobody sets a role above their own, admins cannot change or remove owners.
  A space always keeps at least one owner (demoting / removing the last owner, or the last owner leaving,
  is refused with 409 `last_owner`).
- **Invitations**: admin+ invites by e-mail with a role ≤ their own (so owners may invite owners); the
  single-use link (7 days) is shown in the UI and e-mailed when SMTP is configured. Accepting requires login;
  the invite binds to whoever accepts it.
- **E-mail (SMTP)** is used only for invitations in the MVP. SMTP is optional; without it links are only shown.
- **MCP / API auth**: Bearer API tokens per space with a role (`an_{prefix}_{secret}`, only the digest stored),
  valid only on their space's host. Tokens are for content access (MCP / agents), not administration: a
  token gets 403 on member, invitation and token management and on space rename / delete. A member's
  demotion or removal deletes their pending invitations and revokes their tokens above the new role (all of
  them on removal); an invitation whose creator no longer holds its role is refused at accept (CLI
  invitations stay valid). OAuth for claude.ai connectors via oauth.cz comes later.

### Domain (inside a space)

- **Topic** — a tree (`parent_id`), unique `slug` per space, title, short description (markdown). A parent
  "sees" its descendants: listings, search filters and staleness of a topic include its subtopics. A topic with
  subtopics cannot be deleted (409); deleting a topic removes its links, never the linked news/analyses.
- **Feed** — space-wide RSS/Atom URL (unique per space), title, `poll_interval_minutes` (default 60, min 5),
  enabled flag, conditional GET state (ETag / Last-Modified), last error. Feeds are shared by all topics.
- **News** — one feed item: title, summary (RSS text → markdown), URL, source domain, published time, the
  full article converted to markdown, and a status: `new → triaged | ignored → analyzed`. Deduplicated per
  space by feed GUID and by canonical URL. Linked M:N to topics (by triage). News is **never deleted** by the
  system. News can also be inserted manually (UI / MCP) without a feed.
- **Full article** — fetched and converted to markdown **at ingest for every non-ignored item** (readability
  extraction + HTML → markdown). Article state: `pending | ok | failed` + error; failures do not block the news
  item and can be retried (UI / MCP `refetch_article`). Fetching refuses private / loopback / link-local
  addresses (SSRF), has a timeout (15 s), a size cap (5 MiB) and bounded concurrency.
- **Source relevance** — credibility of a source domain: `ignore | low | normal | high | primary`. A source is
  the hostname without `www.`; a lookup matches the longest configured suffix (`zpravy.hn.cz` → `hn.cz`).
  Space default per domain, **override per topic, inherited by subtopics**; effective value = nearest topic
  (self, then ancestors) with an override, else the space default, else `normal`. News whose domain is `ignore`
  by the space default is stored directly as `ignored` (visible in the UI, restorable); topic overrides apply
  from triage on.
- **Analysis** — ADR-like markdown record, unique `slug` per space; upsert / get / remove.
  - `status`: `active | superseded | retracted`; `supersedes` (another analysis) — writing an analysis that
    supersedes X sets X to `superseded`.
  - `relevance` to its topics (set by the agent): `low | normal | high | critical`.
  - `impact`: `positive | negative | neutral | mixed`; `confidence`: `low | medium | high`.
  - title, short summary, body (markdown), tags (free strings per space), topics (M:N, ≥ 1),
    sources (ordered list: URL, title, published date; the UI shows each source's effective relevance),
    news that triggered it (linking marks the news `analyzed`).
- **Overview** — per topic, a set of free **pages** (unique slug per topic, title, position, short summary,
  markdown body), created by the agent or the user. Each upsert of a page stores a new **version**; the agent
  rewrites only the page a change concerns. A page is **stale** when an active analysis of the topic or its
  subtopics was created/updated after the page's current version.
- **Review** — per topic, one short markdown digest of current trends, versioned, staleness as for pages.
- All texts are **markdown**, stored raw, rendered and sanitized in the UI.

### Search

- Postgres full-text search: `tsvector` with the `simple` config over `unaccent`-ed text (works for cs and en),
  over analyses (title, summary, body, tags), news (title, summary, article) and overview pages; filters: topic
  (incl. descendants), kind, status, tag, relevance, date range. Ranked with `ts_rank`.
- Semantic search (embeddings / pgvector, hybrid ranking) is a **later** phase; the schema must not block it.

### Interfaces

- **REST** `/api/...` (JSON, OpenAPI via `utoipa`; the frontend's wire types are generated from it).
- **MCP** `/api/mcp` on a space host: `rmcp` Streamable HTTP, stateless. Read tools need `viewer`, write tools
  `editor`. Upserts are keyed by natural keys (slugs, feed URL) so the agent never needs internal ids.
  - read: `list_topics` (tree), `get_topic` (topic + overview page summaries + review + staleness),
    `get_overview_page`, `list_news`, `get_news`, `list_analyses`, `get_analysis`, `search`,
    `work_queue` (untriaged news, stale pages / reviews), `list_feeds`, `get_source_relevance`
  - write: `upsert_topic`, `remove_topic`, `triage_news`, `upsert_news`, `refetch_article`, `upsert_analysis`,
    `remove_analysis`, `upsert_overview_page`, `remove_overview_page`, `upsert_review`,
    `set_source_relevance`, `remove_source_relevance`, `upsert_feed`, `remove_feed`
- **UI** (Vue 3, cs + en): read everything (topic tree, overview pages with history, review, analyses timeline,
  news with article), manage topics, feeds, news (triage, restore, refetch) and source relevance, members,
  invitations, API tokens (+ "connect MCP" instructions). Analyses/overview/review are written mainly by the
  agent, but the same upsert / remove operations are available in the UI.

### Stack, delivery

- Rust (Axum, Tokio, SeaORM + Postgres 18, `anyhow`, `tracing`, `clap`), Vue 3 + TS + Vite + Tailwind + Pinia,
  SPA embedded in the binary. One binary (`analysis serve | migrate | space …`), one image.
- Feed polling is a Tokio task inside the binary (single replica in the MVP; the poller claims due feeds with
  `FOR UPDATE SKIP LOCKED` so a second replica would not double-poll).
- Image `ghcr.io/xmiksay/analysis` built on tag `v*`. Deployed to k8s by Argo CD from `Sourcelab/deploy`
  (chart + Application), Postgres database and Secrets via the `ansible` repo (role per app), like invoiceapp.
- Toolchain pinned: `rust-toolchain.toml` = CI = Dockerfile; Node from `frontend/.nvmrc`.
- Default branch `master`; one PR per phase, the next phase starts after the previous one is merged.

## Phases

| # | Phase | Content |
|---|---|---|
| 1 | Skeleton | Cargo crate, config (env `ANALYSIS__*`), tracing, `serve` / `migrate` CLI, health + OpenAPI, SeaORM migrations scaffold, integration test harness (schema per test), Vue skeleton embedded in the binary, Makefile, CI, Dockerfile, release workflow, docs |
| 2 | Auth + spaces | host classification (base / space), OIDC login, sessions, users, spaces + `space` CLI, members + roles, invitations + SMTP, API tokens, role extractors |
| 3 | Domain core | topics (tree), source relevance, analyses (+ sources, tags, news links, supersede), overview pages + versions, review + versions, staleness, full-text search, REST |
| 4 | Ingest | feeds CRUD, poller (conditional GET, dedup, ignore rule), article fetch + markdown, news REST + triage |
| 5 | MCP | tools above over the phase 3–4 services |
| 6 | UI | all screens above, cs + en |
| 7 | Deploy | chart + Application in `Sourcelab/deploy`, DB + Secrets in `ansible`, first release; Traefik rate-limit middleware on `/api/auth/*` |

Later (not planned in detail): semantic search, OAuth for MCP, scheduled jobs / in-system agent, notifications.

### Later: time series (charts)

Agreed direction only, to be detailed (grilled) before the phase starts:

- A topic has **time series** (NVIDIA share price, NVIDIA debt, …), shown as charts in the UI.
- Every series has a **connector** — the adapter that fetches its data points from an external source
  (market data API, financial statements, …) on its own schedule.
- Simple **queries** over a series for a function and a period (e.g. `avg / min / max / last / change` over
  the last 30 days), exposed over REST and MCP so the agent can ground its analyses in numbers.
- Not part of phases 1–7.

### Later: share & export

Agreed direction, to be detailed before the phase starts:

- **Anything can be shared**: an overview page, a review, an analysis, a news item. A "study guide" (e.g.
  everything about k8s) is just an analysis composed by the agent — no special document type.
- A share is a **frozen markdown snapshot** (text + metadata: kind, title, origin, time) taken when sharing;
  later changes of the original do not alter it.
- It is identified by a **token with an expiry**, revocable, last use shown; the token opens a public read-only
  page without login.
- **Export** of a snapshot to a document (PDF / DOCX) through **mdcast**, with an instance-wide default design;
  per-space design overrides come later.
- **Storage is S3** (Garage, per-app bucket, `object_store`). A document is generated **lazily** on its first
  download, stored in S3 next to its snapshot (one object per snapshot + format) and served from S3 on every
  further download while the share is valid.
- When a share expires or is revoked, a cleanup job deletes the share, its snapshot and its generated
  documents in S3; documents no longer referenced by any valid share can be purged.
- Not part of phases 1–7.
