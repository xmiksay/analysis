# Time series, charts and diagrams (phase 10)

Part of the API reference ([`../api.md`](../api.md)). Decisions: [`../plan.md`](../plan.md) → Time series,
charts and diagrams (phase 10). Space hosts only; reads need `viewer`, writes `editor`, API tokens act with
their role (as every content route, [`domain.md`](domain.md#conventions)).

## Series

A **series** is space-global and keyed by `slug` (the topic slug shape): `name` (1–200 characters, one
line), `unit` (free text, one line, ≤ 40 characters: `CZK`, `%`, `USD bn`; empty = none), `description`
(markdown, ≤ 2000 characters), `topics` (M:N, ≤ 100 slugs), `point_count`, `created_at` / `updated_at` (a
points write moves `updated_at`). At most **1000 series per space** (`422 too_many_series`).

| Route | Min | Notes |
|---|---|---|
| `GET /api/series?topic=&limit=&offset=` | viewer | `Paged<SeriesSummary>` by slug (`slug, name, unit, topics, point_count, last, updated_at`; `last`: the latest point `{ts, value}` or `null`, read for the whole page in one statement); `topic` includes its subtopics (unknown → `422 topic unknown`) |
| `POST /api/series` | editor | **create only**: `{slug, name, unit?, description?, topics?}` → `201` + `Series`; a series of that slug exists → `409 exists`, nothing changed (the CSV import uses it, so it never renames a series); otherwise the `422`s of a new series' `PUT` (`slug` = `invalid_chars` …, `name` = `required`, `too_many_series`) |
| `GET /api/series/{slug}` | viewer | `Series`: + `description`, `first` / `last` point |
| `PUT /api/series/{slug}` | editor | `{name?, unit?, description?, topics?}` — a merge ([`domain.md`](domain.md#merge-writes)): `name` required for a new series; `unit` / `description` `null` → empty; `topics` sent replaces the links (`null` / `[]`: none; an unknown slug → `422 topics unknown`); `201` / `200` + `Series` |
| `DELETE /api/series/{slug}` | editor | `204`, with its points and topic links |
| `PUT /api/series/{slug}/topics/{topic}` | editor | links one topic, idempotent → `204`; under the series row lock and the topic `FOR KEY SHARE`, one `ON CONFLICT DO NOTHING` insert (no read-modify-write of `topics`); an unknown series or topic → `404`, the series' 101st topic → `422 topics too_many` |
| `DELETE /api/series/{slug}/topics/{topic}` | editor | unlinks one topic (not linked: unchanged) → `204`; an unknown series or topic → `404` |

Topics show their series: `GET /api/topics` items and the detail's `topic` carry `series` (slugs), the
detail `GET /api/topics/{slug}` also `series: [{slug, name, unit, last}]` (the series linked to the topic
itself; `last` as in the list).
A topic delete removes its links, never the series.

## Points

A point is `(ts, value)`: `ts` a `timestamptz`, `value` a finite `f64` with |value| ≤ 1e300 (so no
aggregate overflows). Several points per day are fine; a series holds at most **1 000 000** points.

| Route | Min | Notes |
|---|---|---|
| `POST /api/series/{slug}/points` | editor | `{points: [{ts, value}]}`, 1–10 000 per write, **upserted by time** (a time sent twice: the last wins) → `{written, created, point_count}` (`written`: distinct times; `created`: new ones). `422`: `points` = `required` / `too_many`, `points[i].ts` = `invalid`, `points[i].value` = `out_of_range`, `too_many_points` (the series would pass 1 000 000; nothing written) |
| `DELETE /api/series/{slug}/points?from=&to=` | editor | the points of the period (inclusive) → `{deleted, point_count}`; at least one bound (`422 from required`) |
| `GET /api/series/{slug}/points?from=&to=&bucket=&fn=&limit=` | viewer | the **latest** `limit` points (1–10 000, default 1000) of the period, oldest first, `truncated: true` when earlier ones were left out. `bucket` `none` (default) / `day` / `week` (ISO, from Monday) / `month`, all UTC; a bucket's `ts` is its start, its value by `fn`: `avg` (default), `min`, `max`, `first`, `last`, `sum` → `{series, unit, bucket, fn, from, to, points, truncated}` |
| `GET /api/series/{slug}/query?fn=&from=&to=` | viewer | one number over the period: `fn` `avg`, `min`, `max`, `first`, `last`, `change` (last − first), `change_pct` ((last − first) / \|first\| × 100; `null` from 0 or when the ratio is beyond a finite number, e.g. 1e-300 → 1e300) → `{series, unit, fn, from, to, value, count, first, last, at}`: `first` / `last` are the period's first and last point (what a change rests on), `at` the point of a `min` / `max` (the earliest of equal values) — so the agent can cite the dates. No point in the period: `value: null`, `count: 0` |

A point write holds the series row (`FOR NO KEY UPDATE`): the writes of one series take turns and its
`point_count` stays exact ([data → Concurrency](../architecture/data.md#concurrency)).

### Time grammar

- A point's `ts`: an RFC 3339 timestamp (`2026-03-01T10:30:00+01:00`) or a plain date `YYYY-MM-DD` = 00:00
  UTC of that day.
- A period bound (`from`, `to`; also in chart blocks): the same, `now`, or **relative to now**:
  `-<n><unit>`, `n` 1–100 000, unit `h` (hours), `d` (days), `w` (weeks), `m` (calendar months, the day
  clamped to the month's end), `y` (calendar years) — `-30d`, `-6m`, `-1y`.
- Periods are **inclusive** at both ends; a plain date as `to` covers that whole day (through
  23:59:59.999999 UTC). Omitted: open at that end. `to` before `from` → `422 to before_from`; an unreadable
  bound `422 from|to invalid`. The resolved bounds come back as `from` / `to`.

## Chart blocks

Anywhere markdown is rendered (analyses, overview pages, reviews, …) a fenced code block with the info
string `chart` draws a line chart of the space's series:

````markdown
```chart
series: cnb-eur-buy, cnb-eur-sell
from: -1y        # or a date
to: 2026-12-01   # optional
bucket: auto     # auto | none | day | week | month
fn: avg          # avg | min | max | first | last | sum
title: EUR rates
area: false      # optional: fill under the lines
```
````

- `key: value` lines; `#` at a line's start or after a blank starts a comment (so `title: Top #1` is
  `Top`; write `Top#1` or no `#`). Keys lowercase, each at most once; `series` required.
- ≤ 8 series, ≤ 2 distinct units: the first unit is the left axis, the second the right one.
- `bucket: auto` (default) keeps ≤ ~1000 points per series: every point when they fit, else days, weeks or
  months (the coarsest any of the series needs); each series draws at most its latest 1000 points or
  buckets.
- Our own SVG renderer (no JS chart library): lines (optionally filled), "nice" value ticks (1, 2, 5 ×
  10ⁿ; k / M / G / T suffixes from 10 000), calendar time ticks (hours … decades), a legend with the units,
  the title, "No data" when empty. Deterministic output.
- An unknown series, bad syntax, more than 8 series or 2 units: an **error box** (an SVG with the
  message), never an error status.

```` ```mermaid ```` blocks are drawn on the server by **mermaid-svg 0.8** (pure Rust, the renderer mdcast
uses). Their source is untrusted and the renderer's cost is not bounded (an 80-byte gantt built a 600 MB
string, 4000 nested states burn minutes of CPU), so each render runs in a **child process** — the server's
own binary, `analysis render-mermaid` (hidden), source on stdin, SVG on stdout — with hard limits:

| Limit | Value |
|---|---|
| Source | ≤ 64 KiB |
| Pre-checks (no process) | ≤ 2000 lines; blocks (`{…}`, `subgraph` / `loop` / `alt` / `opt` / `par` / `critical` / `break` / `rect` / `box` … `end`) nested ≤ 32 deep; a gantt with `YYYY-MM-DD` dates and a `tickInterval` ≤ 5000 axis ticks |
| Address space (`RLIMIT_AS`, set by the child before it reads) | `ANALYSIS__MERMAID_MEMORY_MB`, default 512 MiB (normal diagrams use 16–22 MB; a 3000-edge flowchart works under 64 MiB) |
| CPU (`RLIMIT_CPU`) | 5 s (`SIGXCPU`, `SIGKILL` a second later); no core files (`RLIMIT_CORE` 0) |
| Wall clock | 10 s, then the server kills it |
| Output | 8 MiB (the sanitizer's input cap), more and the server kills it |
| At once | 2 children per server process; a render waits ≤ 5 s for a slot |

A syntax error → an error box with the parser's message; a limit hit → `diagram too complex to render`; a
source that hit a limit or timed out is remembered (by SHA-256, 10 minutes, ≤ 4096 sources) and answered
without a process when sent again. The child needs no shell, no writable file system and no environment
(it runs with an empty one): the image's read-only root and non-root user are enough.

## Render endpoint

`POST /api/render` `{kind: "chart" | "mermaid", source}` (viewer+, API tokens allowed) → `200
image/svg+xml`, the block's **sanitized** SVG (`source` is the block's body without the fences, ≤ 64 KiB).
A block that cannot be drawn is an error box SVG with `X-Render-Status: error` (else `ok`); a body that is
not the expected JSON is `400`. `Cache-Control: no-store`, the image CSP (`sandbox; default-src 'none'`).
Results are cached in memory per process (1024 entries / 32 MiB, the oldest first): diagrams a day, charts
60 s per space and source — and every write of a series of the space (series create / upsert / delete,
points write / delete) drops that space's charts at once, so a chart redraws immediately. A temporary
failure (renderer busy or timed out, the database down) is not cached. The SPA inlines the SVG
(reader and editor preview). Phase 11: `?space={slug}` (a followed space) draws a chart with **that**
space's series, but only a chart block one of its shared texts holds (another is an error box, so its
series stay unlisted); a space not followed → `404` ([`spaces.md`](spaces.md)). The public pages
`/p/{space}/…` draw their blocks as images on request (`…/blocks/{n}`).

### The SVG sanitizer

Every SVG sent to a client (charts, diagrams, error boxes; the share images below) is rewritten from an
allowlist (`render::sanitize`, quick-xml tokens — no DTD, only the predefined entities):

- Elements: drawing, text, structure, markers, gradients, clip paths, masks, patterns, the common filter
  primitives, `a`, `animate` / `animateTransform` of a harmless attribute (opacity, geometry, transform,
  dash offset). Dropped **with their subtree**: `script`, `style`, `foreignObject`, `iframe`, `image`,
  `set`, `animateMotion`, any unknown or prefixed element. One `<svg>` root; anything after it is dropped.
- Attributes: presentation, geometry, accessibility (`role`, `aria-label`, …) by name; never `on*`,
  `class` (the app's CSS classes could restyle the page) or a namespaced one but `xlink:href` (written as
  `href`); no `overflow`. Values of geometry / presentation attributes are plain (no quotes, `<`, `>`,
  `&`, `=`, `\`); no value may contain `javascript:`, `vbscript:`, `data:` or `expression(`, and `url(…)`
  only as `url(#id)`. An attribute is written once (`href` and `xlink:href` both: the first).
- CSS calls in presentation values and `style`: only `url(#id)`, `rgb` / `rgba` / `hsl` / `hsla` and the
  transforms (`matrix`, `translate`, `scale`, `rotate`, `skewX`, `skewY`) — never `image()`, `image-set()`,
  `cross-fade()`, `element()`, `src()`, `var()`, which could load or reference outside.
- `href`: on `a` an absolute `http(s)` URL or an app record path (`/analyses/…`, `/news/…`, `/topics/…`;
  no `.` / `..` segment and no `%2e` / `%2f` / `%5c`, so `/analyses/../../api/x` is refused); everywhere
  `#id`; nothing else.
- `style` attributes keep only allowlisted properties (fill / stroke / font / text / opacity / `max-width`
  / `cursor` …) with plain values — no `position`, `z-index`, `overflow`, margins or transforms that could
  lay the drawing over the page; quotes only in `font-family`.
- Ids and `#id` references are prefixed per document (`s{8 hex of its SHA-256}-`): two SVGs on one page do
  not collide and none can shadow an element id of the app (DOM clobbering).

The SPA's default CSP backs it: `script-src 'self'; object-src 'none'; base-uri 'self'` ([`../api.md`](../api.md#authentication)).

## Shares and PDFs

A share snapshot and a direct PDF export draw the text's chart and mermaid blocks, freeze each sanitized SVG
as an image of the share (`img/{sha256}.svg`, counted against the snapshot's 100 images / 50 MiB) and
replace the block by that image; a block that cannot be drawn for good (bad syntax, unknown series, too
complex) becomes its message as text (`[Chart unavailable: …]`) with a `render_failed` warning. A block that
failed for a moment (renderer busy or timed out, the database down) is never frozen: the snapshot, refresh
or export answers `503 render_busy` (try again). Details: [`shares.md`](shares.md).

## MCP

`list_series`, `get_series`, `get_points`, `query_series` (viewer), `upsert_series`, `write_points`
(editor), `delete_points` and `remove_series` (editor, only with the space's `mcp_remove_tools` on):
[`mcp.md`](mcp.md).
