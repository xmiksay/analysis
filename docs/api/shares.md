# Shares and export (phase 9)

Part of the API reference ([`../api.md`](../api.md)). Decisions: [`../plan.md`](../plan.md) → Share &
export (phase 9). The data are public (news) or analyses of them: a share's token is stored readable and
its link can be shown any time.

## Model

A **share** is a frozen markdown snapshot of one record of the space, opened without login by its token
on the base host. Any member (viewer+, API tokens too) creates, lists, refreshes, changes the expiry of
and revokes shares. No MCP tools.

| Kind | `key` | Title | Text |
|---|---|---|---|
| `analysis` | slug | the analysis' title | summary, body, `## Sources` (its cited sources as links) |
| `news` | id | the item's title | the article markdown (the summary without one); `source_url` = its URL |
| `overview_page` | `{topic}/{page}` | the page's title | summary, body |
| `review` | topic slug | the topic's title | summary, body |

The snapshot is the record's text made public:

- **Links**: absolute `http(s)` and `mailto:` links stay; every other link (record paths `/analyses/…`,
  `/news/…`, `/topics/…`, `/attachments/…`, cross-space links `/@{space}/…`, app paths, fragments,
  relative URLs) becomes its label as plain text. Raw HTML is defused (shown as text).
- **Images**: `/api/media/{key}` (its stored blob, else fetched through the image proxy's path: egress
  rule, slots, 10 s, 5 MiB, raster only) and attachment figures `/api/attachments/{id}/figures/{sha256}`
  are **frozen** into blobs of the share and written `![alt](img/{sha256}.{ext})`. Every other image
  (external URLs: the page's CSP allows only its own), one that cannot be read, those beyond 100 or
  beyond 50 MiB of images in all, and every image without a blob storage become their alt text, each
  with a warning.
- **No smuggled images**: a de-linked autolink (`<ab:…>`) becomes its text escaped, a `!` that a removed
  link leaves right before another link is escaped (as in a shared text, `api/spaces.md`), and the written text
  is read again until it settles — removing a link's syntax can join its neighbours into a new image —
  with every image but the snapshot's own frozen ones turned into its alt text. A share's PDF reads only
  the images recorded for it (`share_images`), never another blob of the space.
- **URLs written by the snapshot** (an analysis' `## Sources`, a news item's PDF `Source:` line) are the
  parsed URL's percent-encoded form (`\` too) in `<…>`: a `>` or a line break in a stored URL cannot
  close the brackets and inject markdown; a URL that does not parse as `http(s)` is plain escaped text.

- **Charts and diagrams** (phase 10, [`series.md`](series.md)): every ```` ```chart ```` and
  ```` ```mermaid ```` block is drawn when the snapshot is taken (and for a direct export), its sanitized
  SVG frozen like an image — `img/{sha256}.svg`, a `share_images` row, counted against the 100 images /
  50 MiB — and the block replaced by `![Chart](img/…)` / `![Diagram](img/…)`. A chart shows the data of
  the snapshot time (a refresh draws it again). A block that cannot be drawn for good (bad syntax, unknown
  series, too complex) becomes its message as text (`[Chart unavailable: unknown series …]`) with a
  `render_failed` warning; one that failed for a moment (renderer busy or timed out, the database down) is
  never frozen: the create, refresh or export answers `503 render_busy` (nothing stored; try again). A path `/api/render/{sha}.svg`
  written by hand is not an image (`image_unavailable`).

`warnings` of a create / refresh: `{code, value}` with `value` = the image source as written (≤ 300
characters; `render_failed`: the block's kind and message) and `code` one of `image_unavailable`,
`image_external`, `too_many_images`, `storage_not_configured`, `render_failed`.

## Routes (space hosts)

| Route | Answer |
|---|---|
| `GET /api/shares?kind=&key=&limit=&offset=` | `Paged<ShareSummary>`, newest first; `key` needs `kind` (422 `kind` = `required`; a news `key` not a UUID: `invalid`); expired shares are not listed |
| `POST /api/shares` `{kind, key, expires_at?}` | `201 {share: ShareView, warnings}`; 422 `key` = `unknown` (no such record) / `too_large` (snapshot over 2 MiB), `expires_at` = `in_past`, `too_many_shares` (1000 per space; at the cap the space's expired shares not purged yet are deleted first) |
| `GET /api/shares/{id}` | `ShareView` (with `markdown`); expired: 404 |
| `PUT /api/shares/{id}` `{expires_at?}` | a merge: omitted kept, `null` never expires, a time in the past 422 `in_past`; expired: 404 (an expiry cannot revive it) |
| `POST /api/shares/{id}/refresh` | `200 {share, warnings}`: a new snapshot of the record's current version, same token; the previous images and the stored PDF are dropped; `409 origin_gone` when the record was deleted; expired: 404 |
| `DELETE /api/shares/{id}` | `204`: revoked, the link answers 404 at once (an expired one not purged yet is deleted too) |
| `GET /api/export/pdf?kind=&key=` | the record's current version as a PDF download, made public as a snapshot (images in memory), rendered on each request, nothing stored; `Cache-Control: no-store`; 404 no such record; `503 pdf_unavailable` |

`ShareSummary`: `id`, `token`, `url` (`{base origin}/s/{token}`), `kind`, `key`, `origin_path` (the
record's path in the app), `title`, `source_url`, `snapshot_at`, `expires_at`, `last_used_at` (the last
public view or download, moved at most once a minute), `created_by` (`user_id` / `token_id` / `label`),
`created_at`. `ShareView` adds `markdown`.

**Expiry**: optional; an expired share is gone at once — 404 in public, and for members not listed, 404
on get, update and refresh — and the hourly cleanup deletes it (its images and documents cascade, the
blob GC collects the blobs a day later).

## Public routes (base host only)

| Route | Answer |
|---|---|
| `GET /s/{token}` | the page (below); unknown, revoked or expired: a small `404` HTML page |
| `GET /s/{token}/pdf` | the PDF (`attachment`, named after the title); `Cache-Control: private, max-age=300` |
| `GET /s/{token}/img/{sha256}` | a frozen image of the share (typed by its bytes — a frozen chart / diagram as `image/svg+xml`, safe in the page's `<img>` and under the sandbox CSP —, `nosniff`, sandbox CSP); `Cache-Control: private, max-age=86400` (browsers only: a shared cache must not outlive a revoke) |

On a space host or an unknown host they answer a JSON `404`, as does every other path under `/s` (`/s/`,
`/s/x/`, `/s/x/y/z`) on any host — never the SPA. Every answer carries `X-Robots-Tag: noindex,
nofollow`; the request log writes the path as `/s/<redacted>/…` (the token is a credential).
**Traefik rate-limits `/s/` per client IP (60/min, burst 30)**, the images included: their day of
browser caching keeps page reloads within it.

The page is server-rendered HTML (pulldown-cmark): raw HTML escaped, links only to `http(s)` /
`mailto:` (`rel="nofollow noopener noreferrer"`), images only the share's own frozen ones (lazy); minimal
inline CSS (light / dark) allowed by its SHA-256 in `Content-Security-Policy: default-src 'none'; img-src
'self'; style-src 'sha256-…'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`; `<meta
name="robots" content="noindex, nofollow">`, OG `title` / `description` (the text's first 200
characters); a header with the kind, the snapshot date, a news item's source and the PDF link (left
out when `ANALYSIS__MDCAST_URL` is unset). Labels in
Czech or English by `Accept-Language` (English by default). `Cache-Control: no-store`.

## PDF

Rendered by an mdcast-server through `mdcast-client` 0.4.2 (`ANALYSIS__MDCAST_URL`, `…_TOKEN`,
`…_CONCURRENCY`; [`../architecture.md`](../architecture.md#configuration-env)): mdcast's default layout,
title and date as document metadata, a header (title, kind, date, a news item's `Source:`; labels in
English), the text, its images as an asset bundle (negotiated by digest; AVIF, which typst cannot draw,
as alt text; frozen charts and diagrams as `.svg` assets, which typst draws). At most `…_CONCURRENCY` renders at once per process for members' exports; anonymous
share downloads have their own `max(1, …_CONCURRENCY / 2)` slots, so they cannot starve the members. A
render waits at most 10 s for its turn and takes at most 60 s in all (every HTTP exchange of it). Not
configured, busy, unreachable, refused or failing: `503 pdf_unavailable`, the cause only logged. A share
whose render failed (not merely busy) answers `503` without rendering for 5 minutes per snapshot (share
id + `snapshot_at`, remembered in memory per process; a refresh renders again). Images read for one PDF
stop at 50 MiB. mdcast is operator-set (in-cluster): the egress rule of fetched
content does not apply to it.

A share's PDF is rendered on its first download, stored as a blob (`{space_id}/blobs/{sha256}`) and
recorded per share and format (`share_documents`, `format` = `pdf`); later downloads are served from
the storage (a missing object is rendered again and the record replaced). Concurrent first downloads may each render; one is
recorded (`ON CONFLICT DO NOTHING`), the others serve their own bytes; a refresh meanwhile records
nothing. Refresh, revoke and expiry drop it. Without a blob storage it is rendered on every download.
