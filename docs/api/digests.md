# Run digests (phase 14 A)

Part of the API reference ([`../api.md`](../api.md)); conventions, merge writes and links:
[`domain.md`](domain.md). Decisions: [`../plan/digests.md`](../plan/digests.md) → A. Module:
`src/domain/digests/` ([`../architecture.md`](../architecture.md)).

A **digest** records what one routine run of the agent changed: a short text, the overview pages / reviews it
refreshed (each with the page version written), the analyses it wrote, the series worth a look, and the markets
table frozen at the write. One per run, keyed by **`run`** (the run's start). No versions; kept until an editor
deletes it. The server never decides whether a run deserves one (the skill does).

## Fields

| Field | |
|---|---|
| `run` | the key: RFC 3339 with any offset (`2026-12-25T07:00:00+01:00`), stored in **UTC, whole seconds** (a fraction is cut), years 1970–9999. Its **key form** `YYYY-MM-DDTHH:MM:SSZ` is what the API answers, the search key and the link key; any RFC 3339 form of the same second addresses the same digest |
| `title` | one line (line breaks become spaces), 1–200 chars; *required* for a new digest |
| `summary` | ≤ 300 chars; `null` → empty |
| `body` | markdown (record links, ```` ```chart ```` / ```` ```mermaid ```` blocks), ≤ 200 KiB, not blank; *required* for a new digest |
| `pages` | ≤ 100 `[{topic, page?, version_id?}]`, in order: `page` omitted / `null` = the topic's **review**; `version_id` = the page version the run wrote (the `version_id` of the page write's answer), omitted = the page's **current version at this write**. A page listed twice counts once when both entries name the same version after resolving (an omitted `version_id` is the current one); two different versions of one page → `422 pages[i] invalid` |
| `analyses` | ≤ 200 analysis slugs (deduplicated, in order) |
| `series` | ≤ 200 series slugs (deduplicated, in order) |
| `markets` | read only: the snapshot of the space's **pinned** series (`GET /api/series/snapshot?pinned=true&spark=true`, [`series.md`](series.md#snapshot): rows with `polarity` and `spark`, `as_of`) frozen at the last write |

**Page versions**: a reference names a page by its natural key (topic slug + page slug, or the topic for a review)
plus a page version id — the same id `PageView.version_id` and `…/versions/{id}` use. A version of another page
(or of another space) → `422 pages[i].version_id unknown`; an unknown page / review → `422 pages[i] unknown`.
On read each page says whether that version is still `current`, when it was written (`version_at`), and its
title; a page deleted since keeps its key with `title` / `version_at` `null` (its versions went with it).

**Unknown targets** are refused at the write (`422` on `pages[i]`, `pages[i].version_id`, `analyses[i]`,
`series[i]`, `i` as sent; a slug of a bad shape is `unknown` too). They are keys, not foreign keys, and not
locked: a target deleted later stays listed with `title` / `name` / `status` `null`.

**The markets table** is frozen at **every** write, also a merge write of an existing run: the latest write of
a run reflects the run's end, and a run usually writes its digest last. It never changes otherwise (series
writes after it leave it alone). The snapshot is read through the snapshot cache (≤ 10 minutes old; every
series write drops it), once, before the write's transaction (no lock held while it runs); `as_of` says when it
was computed. Of two concurrent writes of one run, the one that commits last may so carry a table a few seconds
older than the other's (accepted). Without pinned series it has no rows.

The table is **stored and served as written**: opaque JSON in the snapshot's shape of that day (`GET` passes
it through; the public page reads only the fields it shows, each optional). A later change of the snapshot
type never breaks an older digest.

## Routes

| Route | Min | Notes |
|---|---|---|
| `PUT /api/digests/{run}` | editor | a merge ([`domain.md`](domain.md#merge-writes)): the texts and link lists sent replace the stored ones, the others are kept (`null` / `[]` empties a list); `created_at` kept, `updated_at` = now; `201` / `200`; answers `DigestView` + `warnings` (`link_unknown` of the texts' links, [`domain.md`](domain.md#links)). `422 run invalid` for a run that does not parse |
| `GET /api/digests/{run}` | viewer | `DigestView`: the fields, `pages: [{topic, kind: page\|review, page, title, version_id, version_at, current}]`, `analyses: [{slug, title, status}]`, `series: [{slug, name}]` (resolved now), `markets`, `backlinks`, `backlinks_total`, `linked_news`, `cross_links`, `created_at`, `updated_at`; a path that is no run → `404` |
| `GET /api/digests?from=&to=&limit=` | viewer | newest run first, without bodies, links or markets: `{items: [{run, title, summary, created_at, updated_at}], total}`; `from` / `to` inclusive bounds on `run` (RFC 3339, else `400`), `limit` 1–200 (default 50). Older pages: `to` = the oldest run shown − 1 s |
| `DELETE /api/digests/{run}` | editor | `204` / `404`; its link rows go with it |

MCP ([`mcp.md`](mcp.md)): `upsert_digest` (editor; `run` + the body), `get_digest`, `list_digests` (viewer; both
take `space`, a followed space). Deleting is the UI's / REST's only (no `remove_digest`).

## Links and backlinks

- The structured links and the record links of `summary` and `body` are stored together in `links` (`from_kind
  = digest`), replaced at every write in its transaction, deleted with the digest (`ON DELETE CASCADE`). So a
  digest is a **backlink** of every page, review, analysis and series it links — structured or in its text
  (`{kind: digest, key: <run key>, title}`).
- **Series** get backlinks (phase 14): `GET /api/series/{slug}` answers `backlinks` and `backlinks_total`. Only a
  digest's `series` links a series: there is no markdown record path for one.
- A **digest is a link target**: `/digests/{run}` (any RFC 3339 form; one trailing `/`, a `#fragment` and the case
  of `digests` as for the other record paths) in any record's markdown is a record link — `link_unknown` when no
  digest of that run exists, a backlink of the digest, rewritten for readers like an analysis link
  (`/@{space}/digests/{run}`, `/p/{space}/digests/{run}`). It is not a cross-space path: `/@{space}/digests/…`
  is malformed.

## Search

`GET /api/search` ([`domain.md`](domain.md#search)) also finds digests: `kind: digest`, `key` the run key, title A,
summary B, body C; `since` / `until` by `run`; the snippet from summary + body. Digests have no topic or tags: a
`topic` or `tag` filter rules them out, as does a `status` or `relevance` filter. Followed spaces' digests are
searched with `spaces` like their analyses.

## Sharing

A public or followed space shares its digests read-only ([`spaces.md`](spaces.md)):
`GET /api/shared/{space}/digests?from=&to=&limit=` (`SharedDigestItem`: `run`, `title`, `summary` rewritten,
`cross_links`, `updated_at`) and `GET /api/shared/{space}/digests/{run}` (`SharedDigest`: texts rewritten, `pages`
only the overview pages that exist — reviews are not shared —, `analyses` only those not retracted, no `series`
links (series are not shared, but the frozen `markets` table is part of the digest), `cross_links`). The public
pages `/p/{space}/digests` (the latest 50) and `/p/{space}/digests/{run}` (the text with its charts as
`…/blocks/{n}`, the shared links, the markets table), digests in the sitemap, a link from `/p/{space}/`. A
digest's chart blocks draw with the publisher's series (`POST /api/render?space=`, the public blocks).

**What a digest shows** (its article images, attachment figures and chart blocks) is extracted at each write
into `digests.refs` (GIN-indexed): the shared image routes and `POST /api/render?space=` check a digest by that
lookup (`refs @> {reference}`), never by scanning digest bodies — digests are kept forever, so a scan would grow
without end. (The analyses', pages' and topics' texts are still scanned, the known limit in
[`spaces.md`](spaces.md#public-pages-base-host).)

## UI

`/digests`: a timeline grouped by day; `/digests/{run}`: the rendered body, the frozen markets table (the
markets components with the polarity colours), the links as lists (a page whose written version is no longer
current is marked), the backlinks, an editor's delete with a confirmation. The dashboard shows the latest digest
beside the markets widget; the series detail its backlinks. Followed spaces: `/@{space}/digests`,
`/@{space}/digests/{run}`. No editing in the UI.
