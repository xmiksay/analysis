# MCP server

The agent's interface: an [MCP](https://modelcontextprotocol.io) server over the same services and rules as
the REST API. Module: `src/mcp/` ([`../architecture.md`](../architecture.md), module table).

## Endpoint

`POST /api/mcp` on a **space host** (`https://{slug}.{base}/api/mcp`): MCP Streamable HTTP (`rmcp`),
**stateless** — no `Mcp-Session-Id`, every request stands alone, answers are `application/json` (the
client must send `Accept: application/json, text/event-stream` and `Content-Type: application/json`).
`GET` (an SSE stream) and `DELETE` (session end) answer `405`. Bodies up to 2 MiB.

## Auth

The request passes the same host classification and authentication as every `/api` route
([`../api.md`](../api.md#authentication)):

- **API token** (the intended credential): `Authorization: Bearer an_…`, valid only on its own space host;
  the tools act with the token's role (`viewer`, `editor` or `admin`).
- **Session cookie** of the space (a browser), with the CSRF `Origin` check of any cookie-authenticated
  `POST`.

| Case | Answer |
|---|---|
| no credential; malformed, unknown, revoked token, or a token of another space | `401 {"code":"unauthenticated"}`, `WWW-Authenticate: Bearer` |
| base host, unknown host, a session of a non-member | `404 {"code":"not_found"}` |
| a member (any role) | the MCP protocol |

The caller's role and the space's switches (`mcp_remove_tools`, `mcp_output_schemas`) are read once per
request.

## Tools

`tools/list` returns only the tools the caller may call; a tool it does not list — unknown, above the
caller's role, or a remove tool while the switch is off — is refused alike with JSON-RPC `-32602 tool
not found`.

Arguments are natural keys plus the fields of the REST operation's query string or body: same names,
validation, limits and defaults (lists: `limit` 1–200, default 50, `offset`; `search`: 1–50, default
20). Writes **merge** ([`domain.md`](domain.md#merge-writes)): an omitted field keeps its value, `null`
clears it (or resets it to its default), `[]` empties a list. The input schema of each tool is built from
the OpenAPI document; its output schema is the REST operation's `200` (`sync_series`: `202`) body, listed only while the space's
`mcp_output_schemas` is on (see below). Both are built once per process.

| Tool | Role | Keys | What (REST equivalent) |
|---|---|---|---|
| `list_skills` | viewer | | skills without bodies (`GET /api/skills`) |
| `get_skill` | viewer | `slug` | a skill with its body |
| `list_tags` | viewer | | every tag |
| `list_topics` | viewer | | the topic tree, flat; `space`: a followed space's (`GET /api/shared/{space}/topics`) |
| `get_topic` | viewer | `slug` | topic + overview page summaries + review + staleness + backlinks; `space`: a followed space's topic |
| `get_overview_page` | viewer | `topic`, `slug` | current version + staleness + backlinks, linked news; `space`: a followed space's page |
| `list_news` | viewer | | filters `status`, `topic`, `tag`, `feed`, `domain`, `since`, `until`, `q`, `sort`; `space`: a followed space's shared news (phase 15: only while it shares them), then only `topic`, `q`, `since`, `until`, `limit`, `offset` — any other filter is refused (`validation`, `unknown`) |
| `get_news` | viewer | `id` | with article, topics, analyses, backlinks, linked news; `space`: a followed space's shared item (metadata + original link, no article) |
| `get_attachment` | viewer | `id` | an attachment's metadata, backlinks and a document's extracted markdown (`GET /api/attachments/{id}`; documents keep only markdown, #13) in windows: `offset` / `limit` in characters (`limit` default **40 000**, max 100 000; REST without `limit`: the whole text), with `markdown_total` and `next_offset` (`null` at the end); never the file — the only attachment tool |
| `list_analyses` | viewer | | filters `topic`, `status`, `tag`, `relevance`, `impact`, `since`, `until`, `q`; `space`: a followed space's, then only `topic` (its slug), `q`, `limit`, `offset` — any other filter is refused (`validation`, `unknown`), never dropped |
| `get_analysis` | viewer | `slug` | with topics, sources, news, supersede links, backlinks, linked news; `space`: a followed space's |
| `list_digests` | viewer | | run digests newest first, without bodies (`GET /api/digests`: `from`, `to`, `limit`; [`digests.md`](digests.md)); `space`: a followed space's |
| `get_digest` | viewer | `run` | a digest with its links resolved, the frozen markets table, backlinks (`GET /api/digests/{run}`); `space`: a followed space's |
| `search` | viewer | | full-text over analyses, news, overview pages, attachments, topics, digests; `spaces`: followed spaces too (comma-separated slugs or `*`; default the own space only) |
| `list_followed_spaces` | viewer | | the spaces this one follows (`GET /api/sharing/follows`): the `space` / `spaces` values |
| `work_queue` | viewer | | untriaged news, stale pages / reviews, series whose last sync failed (`failed_series`) |
| `list_feeds` | viewer | | every feed with its poll state |
| `list_sources` | viewer | | source records (`relevance` filter) |
| `get_source` | viewer | `domain` | the record or its defaults |
| `list_series` | viewer | | time series (`topic` filter incl. subtopics; [`series.md`](series.md)) |
| `get_series` | viewer | `slug` | a series with topics, point count, first / last point, its connector, attribution and sync state |
| `get_points` | viewer | `slug` | `GET /api/series/{slug}/points`: `from`, `to` (dates, RFC 3339, `now`, `-30d` / `-6m` / `-1y`), `bucket`, `fn`, `limit`, `field` (`close` / `open` / `high` / `low` / `volume` / `gap_pct`); points with their OHLCV, buckets with their candle |
| `query_series` | viewer | `slug` | `GET /api/series/{slug}/query`: one number (`fn`) of a `field` over a period with the first / last (min / max) point it rests on; `gap_max`, `gaps` (`threshold` %, default 2: ≤ 100 newest first) |
| `series_snapshot` | viewer | | `GET /api/series/snapshot`: `topic` (incl. subtopics) and / or `series` (`a,b`), `pinned`, `spark`, ≤ 200 rows with `total`; the text is a markdown table (its last column `Rise`: whether a rise is good), then the JSON ([`series.md`](series.md#snapshot)) |
| `upsert_skill` | editor | `slug` | `PUT /api/skills/{slug}` (phase 13; a changed text stores a version; no MCP delete or restore) |
| `upsert_tag` | editor | `slug` | `PUT /api/tags/{slug}` |
| `upsert_topic` | editor | `slug` | `PUT /api/topics/{slug}` |
| `triage_news` | editor | `id` | topics, tags and / or status (`ignored`, `new` = restore): `PUT /api/news/{id}/topics` |
| `upsert_news` | editor | (`url` in the body) | `PUT /api/news` |
| `refetch_article` | editor | `id` | `POST /api/news/{id}/refetch` |
| `upsert_analysis` | editor | `slug` | `PUT /api/analyses/{slug}` |
| `upsert_digest` | editor | `run` | `PUT /api/digests/{run}` (phase 14: `title` and `body` required for a new run; `pages` `[{topic, page?, version_id?}]`, `analyses`, `series` replace the links; the pinned series' snapshot is frozen at every write; no MCP delete) |
| `upsert_overview_page` | editor | `topic`, `slug` | `PUT /api/topics/{topic}/overview/{slug}` |
| `upsert_review` | editor | `topic` | `PUT /api/topics/{topic}/review` |
| `upsert_feed` | editor | (`url` in the body) | `PUT /api/feeds` |
| `set_source` | editor | `domain` | `PUT /api/sources/{domain}` |
| `refetch_source_articles` | editor | `domain` | `POST /api/sources/{domain}/refetch` |
| `upsert_series` | editor | `slug` | `PUT /api/series/{slug}` (`name` required for a new series; `topics` replaces the links; `connector` `{kind, params, transform}`: [`series.md`](series.md#connectors); `pinned`: on the dashboard; `polarity`: `up_good` / `up_bad` / `neutral`) |
| `write_points` | editor | `slug` | `POST /api/series/{slug}/points` (≤ 10 000 points `{ts, value, open?, high?, low?, volume?}`, upserted by time, whole) |
| `sync_series` | editor | `slug` | `POST /api/series/{slug}/sync` (`backfill`): starts a sync in the background → `{series, backfill}`; `get_series` shows the outcome |
| `remove_tag` | editor + switch | `slug` | `DELETE /api/tags/{slug}` |
| `remove_topic` | editor + switch | `slug` | `DELETE /api/topics/{slug}` |
| `remove_analysis` | editor + switch | `slug` | `DELETE /api/analyses/{slug}` |
| `remove_overview_page` | editor + switch | `topic`, `slug` | `DELETE /api/topics/{topic}/overview/{slug}` |
| `remove_feed` | editor + switch | `url` | the feed of that URL (`DELETE /api/feeds/{id}`) |
| `remove_source` | editor + switch | `domain` | `DELETE /api/sources/{domain}` |
| `remove_series` | editor + switch | `slug` | `DELETE /api/series/{slug}` (with its points) |
| `delete_points` | editor + switch | `slug` | `DELETE /api/series/{slug}/points` (`from` / `to`): a deletion, so behind the switch like the removes; it answers `{deleted, point_count}` |

Tool annotations: read tools `readOnlyHint`; every write and remove `destructiveHint` (a merge clears data
with `null` / `[]`) and `idempotentHint` (the same arguments twice leave the same state), except the two
`refetch_*` (each call queues a fetch that replaces the stored article) and `sync_series` (each call
fetches again): not idempotent. None is
open-world.

### The remove switch

The `remove_*` tools and `delete_points` exist only while the space's `mcp_remove_tools` is on (default **off**). Only a person
with admin+ switches it (`PUT /api/space`, never an API token): an agent cannot enable its own deletes.
REST deletes do not depend on it.

### Output schemas

`tools/list` carries each tool's `outputSchema` only while the space's `mcp_output_schemas` is on (default
**off**; admin+, people only, `PUT /api/space`, like the remove switch). The list is about 23 KB without
them and 51 KB with them (an editor with the remove tools; roughly 6k vs. 13k tokens): an agent that does
not validate results saves half. Results are the same either way (`structuredContent` + the text).

### Skills

The space's procedures for the agent (how to triage, how to write an analysis, …) are stored as skills,
written by editors over REST / UI and, with an editor token, by the agent itself (`upsert_skill`, a merge:
e.g. a corrected procedure; each changed text is a [version](domain.md#skills) authored by the token, which
a person can restore in the UI). Deleting a skill and restoring a version stay UI / REST only. The server's `instructions` (in `initialize`) say what the system is,
that it never runs an LLM, that writes merge, to start with `list_skills` and load the relevant one
with `get_skill`, to link records in markdown by their relative paths, `/attachments/{id}` and
`/digests/{run}` included ([`domain.md`](domain.md#links)), to record a routine run's changes with
`upsert_digest` ([`digests.md`](digests.md)), and records of followed spaces by `/@{space}/…` (read with `space` /
`spaces`, writes never reach another space), and that numbers over time live in series (`series_snapshot` for a
topic's numbers at a glance, `query_series` to cite a value with its dates), drawn in markdown with ```` ```chart ```` blocks, diagrams with ```` ```mermaid ````
([`series.md`](series.md)).

### Followed spaces

With `space` (phase 11, [`spaces.md`](spaces.md)) the five read tools above — and `list_digests` /
`get_digest` (phase 14), `list_news` / `get_news` (phase 15, while the publisher shares its news) — answer the reader routes
`/api/shared/{space}/…` — the publisher's shared records, their texts rewritten for the reader — and a
space this one does not follow is `not_found`, like an unknown one. The output schema of these tools is
`anyOf` the own and the shared answer. No tool manages trust (grants, follows, visibility), and no write
tool takes a space: writes stay in the own space.

## Results and errors

- **Success**: `structuredContent` is exactly the REST response DTO (with `warnings` where REST has them,
  e.g. unknown tags dropped, links that do not resolve), and one text content with the same JSON, compact. A remove answers
  `{"removed": true}`.
- **Domain error** (what REST answers with 4xx / 5xx): a tool result with `isError: true`, the REST error
  body (`{"code": …, "fields"?: …}`) as `structuredContent` and as text. Internal causes never leave the
  server (`{"code":"internal"}`).
- **Unknown argument**: `isError`, `{"code":"validation","fields":{"<path>":"unknown"}}` — as REST's `422`
  for an unknown body field (`nope`; inside a list item: `sources[0].nope`).
- **Protocol error** (JSON-RPC): an unknown or hidden tool, a missing or non-string key, an argument of
  the wrong type → `-32602`.

## Connecting

Claude Code (create an API token on the space's Tokens page, role `editor` for writing):

```sh
claude mcp add --transport http analysis https://{slug}.analysis.sourcelab.cz/api/mcp \
  --header "Authorization: Bearer an_…"
```

claude.ai custom connectors need OAuth on the MCP server; that is a later phase.
