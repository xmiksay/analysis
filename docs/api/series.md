# Time series, charts and diagrams (phase 10)

Part of the API reference ([`../api.md`](../api.md)). Decisions: [`../plan.md`](../plan.md) → Time series,
charts and diagrams (phase 10); OHLCV points, gaps, the snapshot, connectors and their sync: phase 12 A
([`../plan/series-connectors.md`](../plan/series-connectors.md)). Space hosts only; reads need `viewer`, writes `editor`, API tokens act with
their role (as every content route, [`domain.md`](domain.md#conventions)).

## Series

A **series** is space-global and keyed by `slug` (the topic slug shape): `name` (1–200 characters, one
line), `unit` (free text, one line, ≤ 40 characters: `CZK`, `%`, `USD bn`; empty = none), `description`
(markdown, ≤ 2000 characters), `topics` (M:N, ≤ 100 slugs), `point_count`, `created_at` / `updated_at` (a
points write moves `updated_at`). At most **1000 series per space** (`422 too_many_series`).

| Route | Min | Notes |
|---|---|---|
| `GET /api/series?topic=&limit=&offset=` | viewer | `Paged<SeriesSummary>` by slug (`slug, name, unit, topics, point_count, last, connector, sync, pinned, polarity, updated_at`; `last`: the latest point `{ts, value}` or `null`, read for the whole page in one statement); `topic` includes its subtopics (unknown → `422 topic unknown`) |
| `POST /api/series` | editor | **create only**: `{slug, name, unit?, description?, topics?, connector?, pinned?, polarity?}` → `201` + `Series`; a series of that slug exists → `409 exists`, nothing changed (the CSV import uses it, so it never renames a series); otherwise the `422`s of a new series' `PUT` (`slug` = `invalid_chars` … / `reserved`, `name` = `required`, `too_many_series`) |
| `GET /api/series/snapshot?topic=&series=&pinned=&spark=` | viewer | the summary of ≤ 200 series for the agent, the markets overview and the dashboard ([Snapshot](#snapshot)); a digest write freezes the pinned one (phase 14, [`digests.md`](digests.md)) |
| `GET /api/series/{slug}` | viewer | `Series`: + `description`, `first` / `last` point, `connector`, `attribution`, `sync` ([Connectors](#connectors)), `pinned`, `polarity`, `backlinks` / `backlinks_total` (phase 14: the digests whose `series` name it, [`digests.md`](digests.md#links-and-backlinks)) |
| `PUT /api/series/{slug}` | editor | `{name?, unit?, description?, topics?, connector?, pinned?, polarity?}` — a merge ([`domain.md`](domain.md#merge-writes)): `name` required for a new series (the slug `snapshot` is the route above: a new series of it → `422 slug reserved`, through `POST` or MCP `upsert_series`); `unit` / `description` `null` → empty; `topics` sent replaces the links (`null` / `[]`: none; an unknown slug → `422 topics unknown`); `connector` replaces the stored one whole (`null`: none, the points stay; a bad param → `422 connector.params.{name}` = `required` / `invalid` / `unknown`); `pinned` (phase 12 C: shown on the dashboard's markets widget; `null` → `false`); `polarity` (phase 13: whether a rise is good from the space's viewpoint — `up_good`, `up_bad` or `neutral`, the default; `null` → `neutral`; another value is a malformed body, `400 bad_request`, as every typed enum); `201` / `200` + `Series` |
| `DELETE /api/series/{slug}` | editor | `204`, with its points and topic links |
| `PUT /api/series/{slug}/topics/{topic}` | editor | links one topic, idempotent → `204`; under the series row lock and the topic `FOR KEY SHARE`, one `ON CONFLICT DO NOTHING` insert (no read-modify-write of `topics`); an unknown series or topic → `404`, the series' 101st topic → `422 topics too_many` |
| `DELETE /api/series/{slug}/topics/{topic}` | editor | unlinks one topic (not linked: unchanged) → `204`; an unknown series or topic → `404` |
| `POST /api/series/{slug}/sync` | editor | `{backfill?: bool}` → `202 {series, backfill}`: a sync now, in the background (the last 10 days; `backfill` or a pending one: 10 years); a run in progress → `409 sync_in_progress`, no connector → `422 connector_required`, an unknown series → `404` |

Topics show their series: `GET /api/topics` items and the detail's `topic` carry `series` (slugs), the
detail `GET /api/topics/{slug}` also `series: [{slug, name, unit, last}]` (the series linked to the topic
itself; `last` as in the list).
A topic delete removes its links, never the series.

## Connectors

A series has at most one **connector**, `{kind, params, transform}`: a named source with a fixed URL (no
user-given URL; every request through the fetcher's egress rule, timeout and size cap) that the server
syncs itself. `transform`: `none` (default) or `yoy_pct` — each value as its change in % against the value
one year earlier (the latest within 7 days before that date: a monthly series finds the same month);
values without such a base are not written.

| `kind` | `params` | Source (fetched) | Writes | Key |
|---|---|---|---|---|
| `cnb_fx` | `currency` (ISO 4217, not CZK) | ČNB yearly FX file `rok.txt?rok=` per year of the window | CZK per 1 unit, per day | — |
| `cnb_repo` | — | ČNB `vyvoj_repo_historie.txt` | a point per change; a backfill also the last change before the window | — |
| `cnb_pribor` | `tenor`: `1d` `1w` `2w` `1m` `2m` `3m` `6m` `9m` `1y` | ČNB yearly PRIBOR file `rok.txt?year=` (the daily file answers the last fixing for any later date) | PRIBOR per day | — |
| `csu_cpi` | `index`: COICOP code, default `0` (total) | ČSÚ open data `CEN0101E` CSV (~70 MB, streamed, only the wanted rows kept; a daily run reads it only once the last point is ≥ 60 days old — a month is published ~40 days after its first day) | the base index of the latest base year, a point per month | — |
| `ecb` | `key`: `FLOW.DIMENSIONS` (`EST.B.EU000A2X2A25.WT`) | ECB Data Portal SDMX CSV, data only | as published (daily / monthly / quarterly / annual) | — |
| `fred` | `id` (`DGS10`) | FRED `series/observations` JSON | as published (`.` skipped) | `fred` |
| `arad` | `indicator` | ČNB ARAD REST `/data` (`;`-separated, windows-1250, per ARAD-REST-API 1.4) | as published | `arad` |
| `tiingo` | `symbol` | Tiingo EOD prices (adjusted OHLCV) | OHLCV per day | `tiingo` |
| `twelvedata` | `symbol` | Twelve Data `time_series` 1day `adjust=all` | OHLCV per day | `twelvedata` |

Params are normalized (codes upper-case) and validated per kind. **Keys** are per space, encrypted like the
OIDC secret, write-only (never returned, never logged, never in an error), set by a space **admin** in the
UI (settings → Connector keys) or by the instance admin over the CLI (`analysis space connector-key set
<slug> <provider> --stdin`, `unset`, `list` — names only; the key rule of the `PUT` below); a keyed connector without its key fails with
`key_missing`. Not over MCP. Kept in the clear beside a key: its **last 4 characters** (only of a key of
≥ 16 characters), when and by whom it was set (an [author](domain.md) — the label at the time; `CLI` for the
CLI); a key stored before they were kept has none of them.

| Route | Role | |
|---|---|---|
| `GET /api/space/connector-keys` | editor, token ok | every keyed provider (`fred`, `arad`, `tiingo`, `twelvedata`, in that order) `[{provider, set, last4, set_at, set_by}]`; `last4`, `set_at` and `set_by` only for an admin person, else `null` — editors and tokens see only which providers have a key |
| `PUT /api/space/connector-keys/{provider}` | admin, no token | `{key}`: trimmed, 8–500 printable ASCII characters without spaces (`422 validation` `key`: `required`, `too_short`, `too_long`, `invalid`) → `{key: {provider, set, last4, set_at, set_by}, series_due}`; replaces a stored key; another provider → `404`. The provider's series that failed with `key_missing` / `key_unreadable` are due at once (`series_due`: how many), in one transaction with the write |
| `DELETE /api/space/connector-keys/{provider}` | admin, no token | `204`; none stored or another provider → `404`; the provider's series then fail with `key_missing` |

**`attribution`** `{text, url}` per kind (drawn under charts — [Chart blocks](#chart-blocks) — and on the series page):
`Zdroj: ČNB` (`cnb_*`), `Zdroj: ČNB ARAD` (url `https://www.cnb.cz/arad/`), `Zdroj: ČSÚ`, `Source: ECB
statistics`, `Source: FRED, Federal Reserve Bank of St. Louis` (`; Freddie Mac` for `MORTGAGE30US`),
`Source: Tiingo`, `Source: Twelve Data`.

**Sync** (`sync` of a series with a connector): `{due_at, backfill, in_progress, synced_at, error, points}`
— the next run, whether it fetches 10 years, a run holding the series (its lease), the last run's end,
its error (`null`: success) and the points it wrote. A worker syncs due series **daily at 23:30
Europe/Prague**, rewriting the **last 10 days** — reaching back to the series' last stored point when that
is older (a monthly or quarterly value is dated the first of its period and published weeks later); a new or
changed connector (kind, params or transform) is due at once with a **10-year backfill**, which stays pending
until a run of it succeeds; a split since the last stored point (Tiingo `splitFactor` ≠ 1 dated after it; Twelve
Data: the stored close of a day in the window moved by more than 20 % by the new adjustment — no split
endpoint is asked) fetches the whole 10 years again, once. Setting a provider's key makes the series that
failed with `key_missing` / `key_unreadable` due at once. A run whose connector was changed or removed
meanwhile writes nothing (`superseded`, not stored). Per provider one request at a time per process with a pause
(Tiingo 75 s, Twelve Data 8 s, ARAD 5 s, others 1–2 s); a provider's `429` fails its remaining series of
the round with `rate_limited` (due again the next day). Errors: `key_missing`, `key_unreadable`,
`rate_limited`, `HTTP {status}`, `timed out`, `connection failed`, `invalid response: …`, a refused points
write (`points[3].low invalid`, `too_many_points`). The work queue lists series whose last run failed
(`failed_series: [{slug, error, synced_at}]`).

## Points

A point is `(ts, value)`: `ts` a `timestamptz`, `value` a finite `f64` with |value| ≤ 1e300 (so no
aggregate overflows). Several points per day are fine; a series holds at most **1 000 000** points.

**OHLCV** (phase 12): a point may also carry `open`, `high`, `low` (all three or none) and `volume` (also
alone), each finite and ≤ 1e300 in magnitude, `volume` ≥ 0. `value` is then the **close**, so every read,
query and chart works unchanged on any series; a scalar series simply has none of them. No series kind.

| Route | Min | Notes |
|---|---|---|
| `POST /api/series/{slug}/points` | editor | `{points: [{ts, value, open?, high?, low?, volume?}]}`, 1–10 000 per write, **upserted by time** and **whole** (an omitted `open` … `volume` is stored empty; a time sent twice: the last wins) → `{written, created, point_count}` (`written`: distinct times; `created`: new ones). `422`: `points` = `required` / `too_many`, `points[i].ts` = `invalid`, `points[i].{value,open,high,low,volume}` = `out_of_range` (not finite, beyond 1e300, a negative volume), `points[i].{open,high,low}` = `required` (one or two of the three sent: the first missing), `points[i].low` = `invalid` (`low > min(open, value)`), `points[i].high` = `invalid` (`high < max(open, value)`), `too_many_points` (the series would pass 1 000 000; nothing written) |
| `DELETE /api/series/{slug}/points?from=&to=` | editor | the points of the period (inclusive) → `{deleted, point_count}`; at least one bound (`422 from required`) |
| `GET /api/series/{slug}/points?from=&to=&bucket=&fn=&limit=&field=` | viewer | the **latest** `limit` points (1–10 000, default 1000) of the period that have the `field` ([Fields](#fields)), oldest first, `truncated: true` when earlier ones were left out. `bucket` `none` (default) / `day` / `week` (ISO, from Monday) / `month`, all UTC; a bucket's `ts` is its start, its `value` by `fn` over the field: `avg` (default), `min`, `max`, `first`, `last`, `sum` → `{series, unit, field, bucket, fn, from, to, points, truncated}` (`unit`: the field's — the series' for prices, none for `volume`, `%` for `gap_pct`). Each point `{ts, value}` also carries the OHLCV it has — `open`, `high`, `low`, `close` (= the close, with an open), `volume`; keys absent when empty —; a **bucket's candle**, whatever `fn`: open = the first open, high = the max, low = the min, close = the last close (of its points with OHLC), volume = the sum |
| `GET /api/series/{slug}/query?fn=&from=&to=&field=&threshold=` | viewer | one number over the period of a field ([Query](#query)) |

### Fields

A **field path** `{slug}.{field}` names one field of a series' points: `close` (= `value`), `open`, `high`,
`low`, `volume`, `gap_pct`; a bare slug is `close`. Chart blocks take field paths in `series`
(`nvda, nvda.volume`); `GET …/points` and `…/query` take the field as `field` (default `close`; an unknown
one `400`). Points without the field are left out of a read (a `volume` read lists the points with a volume).

**Gap**: `gap_pct(t) = (open(t) − close(prev)) / |close(prev)| × 100`, `prev` the series' previous point
(also one before the period: the window starts there), derived in SQL with the window `lag`, never stored;
`null` (the point has no gap) without an open or a previous point, or when the previous close is 0. Computed
in `numeric` — float8 would raise on 1e300 / 1e-300 —, rounded to 1e-10 %, and beyond ±1e300 it is
`null` in `gap_pct` (still found by `gap_max` / `gaps`).

### Query

`GET /api/series/{slug}/query` → `{series, unit, fn, field, from, to, value, count, first, last, at,
threshold?, gaps?}`:

- `fn` `avg`, `min`, `max`, `first`, `last`, `change` (last − first), `change_pct` ((last − first) /
  \|first\| × 100; `null` from 0 or when the ratio is beyond a finite number, e.g. 1e-300 → 1e300) over
  `field` (default `close`): `first` / `last` are the period's first and last point that have the field
  (what a change rests on; their `value` is the field's), `at` the point of a `min` / `max` (the earliest
  of equal values) — so the agent can cite the dates. `count`: the period's points that have the field. No
  point: `value: null`, `count: 0`.
- `fn=gap_max`: the largest |gap| of the period (the earliest of equal ones): `value` = that gap (signed,
  %), `at` = its point with `value` = the gap, `gaps: [{ts, gap_pct, prev, point}]` — `prev` the previous
  point `{ts, value}` (the close the gap starts from), `point` the point that opened apart (`value` = its
  close, with its OHLCV) —, `[]` without a gap. `field` is `gap_pct` (another one sent: `422 field
  invalid`); `count`, `first`, `last` are the gap points'.
- `fn=gaps&threshold=` (%, 0–1000, default 2; else `422 threshold out_of_range`): `value` = how many gaps of
  the period reach |gap| ≥ `threshold`, `threshold` as applied, `gaps` the **latest 100** of them, newest
  first (each as above).
- `threshold` and `gaps` are absent for the other functions.

A point write holds the series row (`FOR NO KEY UPDATE`): the writes of one series take turns and its
`point_count` stays exact ([data → Concurrency](../architecture/data.md#concurrency)).

### Snapshot

`GET /api/series/snapshot?topic=&series=&pinned=&spark=` (viewer; MCP `series_snapshot`): the series linked to
`topic` or one of its subtopics (unknown → `422 topic unknown`) and / or the slugs of `series` (comma-separated,
≤ 200; `422 series unknown` / `too_many`), every series of the space without either; `pinned=true`: only pinned
series (all filters apply together); **the first 200 by slug** → `{as_of, rows, total, truncated}` (`total`: the
series that matched, counted in the same statement; `truncated: true` when more than the rows). The MCP output
grows with the rows (a 200-row table is large but bounded); filter by `topic` / `series` to keep it short. A row, computed in **one statement** (per
series a few primary-key probes and short range scans: 52 weeks, 3 months, the last month; a second one probes the bases of 1m / 1y / 5y). Rounded for
reading: values (`last` and `min_52w` / `max_52w`, their value and OHLC; not the volume) to at most **4
decimals** (an FX quote like 22.915 stays exact; the MCP table drops trailing zeros: `4`, `2.3928`), derived
numbers to **2 decimals** — the changes are computed from the unrounded values:

| Field | Meaning |
|---|---|
| `series`, `name`, `unit` | the series |
| `last` | the latest point (with its OHLCV), `null` without points |
| `change_1d` | against the **previous point, only when it lies at most 5 days before the last one** (a weekend or a holiday of a daily series); otherwise `null` (`—` in the table): a monthly or a rarely changing series (the repo rate) has no 1d change |
| `change_1m`, `change_1y`, `change_5y` | against the last point **on or before the last point's UTC date − 1 month / 1 year / 5 years** (the whole day, whatever the time of day) — anchored at the last point, not at now, so a monthly series' 1m compares with the previous month and a stale series still shows its moves (calendar months, the day clamped to the month's end; a last point on a month's **last day** counts back to the earlier month's last day: Nov 30 → Oct 31, so a series dated at month ends compares with its previous point, not the one before). `null` without a point that old |
| `change_unit` | `pct` (% of \|base\|; `null` from 0) or, for a series of unit `%`, `pp` (percentage points: the difference) |
| `min_52w`, `max_52w` | the lowest / highest point of the last 52 weeks (the earliest of equal ones) |
| `last_change` | `%` series only: when its value last changed — the first point of the current run of equal values |
| `volume_ratio` | the last point's volume ÷ the average volume of the last 3 months (×) |
| `max_gap_pct`, `max_gap_at` | the largest \|gap\| of the last month and its date |
| `pinned` | the series is pinned (phase 12 C) |
| `polarity` | whether a rise is good: `up_good`, `up_bad`, `neutral` (phase 13); the SPA colors the changes by it — `up_good` a rise green and a fall red, `up_bad` the reverse, `neutral` and a zero change muted, the arrow always shown, a favourable / unfavourable move also said in words (tooltip, screen-reader text) — and the MCP table's last column `Rise` says `good` / `bad` / `neutral` (`—` stays "no data") |
| `topics` | the linked topics `{slug, title}`, by slug (the SPA groups the overview along its topic tree) |
| `spark` | only with `spark=true`: the **last value of each ISO week** (UTC) of the last 52 weeks that has points, oldest first (≤ 53; `[]` without any) — one extra statement for all rows, a bounded scan of the period |

**Cache**: a snapshot is kept per process for **10 minutes** (its 52-week, 3-month and 1-month ranges count back from now), keyed by the
space and the normalized query (`topic`, the `series` slugs as a set, `pinned`, `spark`), ≤ 256 entries (the oldest
insert goes first); every series write of the space (create, upsert, delete, points write / delete, a sync run that
wrote points, topic link / unlink) and every topic write (upsert, delete) drops the space's snapshots, as the chart
cache. Each write also moves the space's generation: a read that started before it (and so may have read the old
data) is not stored. A failed read (`422`, a database error) is not kept. `as_of` tells when it was computed; a
cached snapshot is served shared, without a copy.

MCP `series_snapshot` returns the same JSON as structured content; its text is a **markdown table**
(`Series | Unit | Last | Date | 1d | 1m | 1y | 5y | 52w min–max | Changed | Vol ×3m | Max gap 1m`,
changes as `+1.25 %` / `-0.25 pb`; no sparkline; when truncated a last line "{total} series matched: the first
{n} by slug are shown.") followed by that JSON on the last line.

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
string `chart` draws a chart of the space's series:

````markdown
```chart
series: cnb-eur-buy, cnb-eur-sell   # or field paths: nvda, nvda.volume
from: -1y        # or a date
to: 2026-12-01   # optional
bucket: auto     # auto | none | day | week | month
fn: avg          # avg | min | max | first | last | sum
title: EUR rates
area: false      # optional: fill under the lines and steps
style: line      # line | step | candle
rebase: false    # optional: lines as % change from their first point
bars: nvda.volume  # optional: these series as bars
```
````

- `key: value` lines; `#` at a line's start or after a blank starts a comment (so `title: Top #1` is
  `Top`; write `Top#1` or no `#`). Keys lowercase, each at most once; `series` required.
- ≤ 8 series together with `bars` (field paths: `nvda.volume` draws that field as a line, named "NVDA volume"; a field's unit
  is as in [Fields](#fields)), ≤ 2 axes: the first is the left axis, the second the right one. An axis is
  a unit, or **volumes** (never on a price axis, even of a unit-less series), or the rebased lines.
- `bucket: auto` (default) keeps ≤ ~1000 points per series: every point when they fit, else days, weeks or
  months (the coarsest any of the series needs); each series draws at most its latest 1000 points or
  buckets.
- `style` (phase 12 B): `line` (default); `step` holds each value until the next point (across, then up /
  down; rates that change by decision), also with `area`; `candle` draws the **first** series as candles
  from its OHLC (it must be a bare slug; a field path → error box), the other `series` as lines. Points
  without OHLC draw no candle; a series that has points in the period but none with OHLC → error box
  (`` `x` has no OHLC data in the period ``; no points at all: "No data"). Rising (close ≥ open) candles are **hollow** green, falling ones **filled**
  red — told apart by the fill, not only the color; the other series then skip green and red in the
  palette. Bucketed candles are the buckets' OHLC ([Points](#points)); `bucket: auto` keeps a candle
  series to **≤ 250 candles** (every point, else days, weeks or months — the coarsest any series needs),
  and a candle series draws at most its **latest 250** points or buckets (also with a fixed bucket).
- `rebase: true`: every series of `series` as % change from **one shared base date** — the latest of the
  lines' first drawn points (buckets) —, `(v − base) / |base| × 100`, the base being each series' value at
  that date (its last point at or before it); points before it are not drawn, so all lines start there.
  The rebased lines share one axis, `% change`, which counts as one unit and never merges with a level in
  `%` (a rate, `gap_pct`). A series that is **0** at the base date (or whose change is beyond a finite
  number) cannot be rebased → error box naming it. Not with `style: candle` (error box). Bars are not
  rebased.
- `bars: a.volume, a.gap_pct`: further series (field paths, not also in `series` — error box) drawn as
  bars from 0, either way for a signed field (`gap_pct`; a baseline at 0), side by side in their slot
  (the median time between neighbouring points, so one close pair does not thin them all), under the other
  series. Bucketed, a `volume` bar is the bucket's **sum** whatever `fn`; other bars take `fn` (a
  bucket's mean gap with the default `avg`; `bucket: none` draws each gap). They count against the 8
  series and the 2 axes: a bar axis other than the first of `series` is the right one, the same one is
  shared.
- Under the legend the **credits** of the drawn series' connectors ([Connectors](#connectors)`→ attribution`),
  distinct, in series order (`series`, then `bars`); with a url as a link (`<a href>`, absolute http(s)).
  Series without a connector add none.
- Our own SVG renderer (no JS chart library): lines, steps (optionally filled), bars, candles, "nice" value ticks (1, 2, 5 ×
  10ⁿ; k / M / G / T suffixes from 10 000), calendar time ticks (hours … decades), a legend with the units,
  the title, "No data" when empty. Deterministic output.
- Two **layouts** (`render::chart::layout`): **wide** 800 × 400 (12 px labels, ≤ 7 time ticks, about 5 value
  steps) and **narrow** 400 × 340 for phones (taller when the legend needs it: a plot keeps ≥ 120 px) — drawn at half the width, so on a phone (scaled to ~330 px) its
  14 px labels read at ~11.5 px instead of ~5 px —: ≤ 4 time ticks, about 4 value steps, a day's tick without its
  year (`03-02`), an hour's without its month (`01 12:00`), legend labels cut to 40 and credits to 50 characters with `…`. The SPA draws a chart in both
  and shows the narrow one below 640 px (CSS); the public pages `/p/…` likewise (two images, their CSS picks).
  Shares, PDF exports and the Atom feed keep the wide one (no viewport reaches them).
- An unknown series, bad syntax, more than 8 series or 2 units, the style / rebase / bars errors above: an **error box** (an SVG with the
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

`POST /api/render` `{kind: "chart" | "mermaid", source, layout?}` (viewer+, API tokens allowed; `layout`: a
chart's `wide` — the default — or `narrow` drawing, ignored by a diagram) → `200
image/svg+xml`, the block's **sanitized** SVG (`source` is the block's body without the fences, ≤ 64 KiB).
A block that cannot be drawn is an error box SVG with `X-Render-Status: error` (else `ok`); a body that is
not the expected JSON is `400`. `Cache-Control: no-store`, the image CSP (`sandbox; default-src 'none'`).
Results are cached in memory per process (1024 entries / 32 MiB, the oldest first): diagrams a day, charts
60 s per space, source and layout — and every write of a series of the space (series create / upsert / delete,
points write / delete) drops that space's charts at once, so a chart redraws immediately; it also moves the space's generation, so a chart
drawn from data read before the write is not stored. A temporary
failure (renderer busy or timed out, the database down) is not cached. The SPA inlines the SVG
(reader and editor preview). Phase 11: `?space={slug}` (a followed space) draws a chart with **that**
space's series, but only a chart block one of its shared texts holds (another is an error box, so its
series stay unlisted); a space not followed → `404` ([`spaces.md`](spaces.md)). The public pages
`/p/{space}/…` draw their blocks as images on request (`…/blocks/{n}`, a chart also `?layout=narrow`).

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

A share snapshot and a direct PDF export draw the text's chart (the wide layout) and mermaid blocks, freeze each sanitized SVG
as an image of the share (`img/{sha256}.svg`, counted against the snapshot's 100 images / 50 MiB) and
replace the block by that image; a block that cannot be drawn for good (bad syntax, unknown series, too
complex) becomes its message as text (`[Chart unavailable: …]`) with a `render_failed` warning. A block that
failed for a moment (renderer busy or timed out, the database down) is never frozen: the snapshot, refresh
or export answers `503 render_busy` (try again). Details: [`shares.md`](shares.md).

## MCP

`list_series`, `get_series`, `get_points`, `query_series`, `series_snapshot` (viewer), `upsert_series`, `write_points`,
`sync_series` (editor), `delete_points` and `remove_series` (editor, only with the space's `mcp_remove_tools` on):
[`mcp.md`](mcp.md).
