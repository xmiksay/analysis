# Series connectors, OHLCV and chart styles (phase 12)

Part of the plan ([`../plan.md`](../plan.md)); grilled 2026-12-24. Builds on phase 10
([`../api/series.md`](../api/series.md)). Goal: about 20–30 **sparse daily** series (stocks, rates, FX,
mortgages, macro) kept current by the server itself, for long-term trends — no intraday data. The agent
reads them as a compact table, not as raw points.

Phase 12 = **A** backend (OHLCV points, connectors, the sync worker, gaps, snapshot), **B** chart styles,
**C** the UI, **D** the starter series and the agent's skills. One PR per part, in that order.

## A — backend

### OHLCV points

- `series_points` gets nullable `open`, `high`, `low`, `volume` (`f64`, the same finite / ≤ 1e300 rule).
  `value` stays and means **close** for such a point, so every phase 10 read, query and chart works
  unchanged on any series. No series kind: a scalar series simply has the four columns empty.
- `write_points` / `POST …/points` accept them optionally per point. Validation (`422`, per point): open,
  high, low all three or none; with them `low ≤ min(open, value)` and `high ≥ max(open, value)`;
  `volume ≥ 0`; `volume` alone is allowed. The upsert by time overwrites all five columns (an omitted field
  becomes `NULL`: a point is written whole).
- Field paths: `{slug}.{field}` with `field` = `close` (= `value`), `open`, `high`, `low`, `volume`,
  `gap_pct`; a bare slug is `close`. Used by `get_points` (`field`), chart blocks and `query_series`.
- Bucketed reads keep their `fn` for a single field; the OHLC of a bucket (candles) is always open =
  first, high = max, low = min, close = last, volume = sum.
- **Gap**: `gap_pct(t) = (open(t) − close(prev)) / |close(prev)| × 100`, `prev` the series' previous point;
  derived in SQL (window `lag`), never stored; `null` without an open or a previous point, or when the
  previous close is 0. `query_series` gets `fn = gap_max` (the largest |gap| of the period with its date
  and both points) and `fn = gaps` with `threshold` (%, default 2): every gap with |gap| ≥ threshold,
  newest first, ≤ 100.

### Connectors

- A series has at most **one connector**: `connector: {kind, params, transform}` inside `upsert_series` /
  `PUT /api/series/{slug}` (a merge field; `null` removes it, the points stay). **Editor** sets it, REST,
  MCP and UI alike.
- **Named kinds**, fixed URLs (no user-given URL, every request through the egress guard), each `params`
  field validated:

  | Kind | Params | Source | Writes | Key |
  |---|---|---|---|---|
  | `cnb_fx` | `currency` (ISO 4217) | ČNB daily rates (`denni_kurz.txt`, yearly `rok.txt`) | close per day, per 1 unit | — |
  | `cnb_repo` | — | ČNB 2T repo history (`vyvoj_repo_historie.txt`) | a point per change | — |
  | `cnb_pribor` | `tenor` (`1d` … `1y`) | ČNB PRIBOR files | close per day | — |
  | `csu_cpi` | `index` (default: total) | ČSÚ open data `CEN0101E` CSV | a point per month | — |
  | `ecb` | `key` (Data Portal series key) | ECB Data Portal API (CSV) | as published | — |
  | `fred` | `id` | FRED API (JSON) | as published | `fred` |
  | `arad` | `indicator` | ČNB ARAD API (JSON) | as published | `arad` |
  | `tiingo` | `symbol` | Tiingo EOD (adjusted OHLCV, split factor) | OHLCV per day | `tiingo` |
  | `twelvedata` | `symbol` | Twelve Data `time_series` 1day (adjusted) | OHLCV per day | `twelvedata` |

  The CSV / pipe-separated sources share one parser (separator, decimal comma, date format).
- `transform`: `none` (default) or `yoy_pct` — the value becomes the change against the point 12 months
  (monthly) / one year (other) earlier, in %; points without such a base are not written. A raw index is a
  second series.
- **API keys per space**, encrypted like the OIDC secret (`crypto.rs`), set by the **owner over the CLI
  only**: `space connector-key set <slug> <provider> --stdin`, `… unset`, `… list` (names only). A
  connector whose key is missing fails with `error: key_missing`. (Superseded 2026-12-25: also in the UI,
  see the end of this file.)
- **Attribution** per kind, a fixed text drawn under every chart that shows the series (B) and on the series
  page: `Zdroj: ČNB` (`cnb_*`), `Zdroj: ČNB ARAD` (linked), `Source: ECB statistics`, `Source: FRED,
  Federal Reserve Bank of St. Louis` (+ `Freddie Mac` for `MORTGAGE30US`), `Zdroj: ČSÚ`, `Source: Tiingo`,
  `Source: Twelve Data`. Publishing data whose licence forbids display (free stock tiers) is the
  operator's responsibility; the app does not restrict it.

### Sync

- A **worker** like the feed poller: the series row carries `sync_due_at`, a lease and the last run's
  `synced_at`, `sync_error` (text, `null` on success), `synced_points`. Due series are claimed with a
  lease, so one server process syncs a series at a time.
- Schedule: **daily at 23:30 Europe/Prague** (after the US close; ČNB and ECB publish earlier). Each run
  rewrites the **last 10 days** (late corrections). A new connector (or a changed `kind` / `params` /
  `transform`) is due at once and **backfills 10 years**. A split reported by the provider (Tiingo split
  factor ≠ 1, Twelve Data split event) inside the window → the whole history is fetched again (prices are
  adjusted).
- Per provider at most one request at a time per process and a pause between requests (stays under Twelve
  Data's 8/min, Tiingo's 50/h); a provider's `429` stops its remaining series for this run (`error:
  rate_limited`, due again next day).
- **Manual**: `POST /api/series/{slug}/sync` `{backfill?: bool}` (editor) and MCP `sync_series` →
  `202`; `409 sync_in_progress` while leased; no connector → `422 connector required`.
- Failures: the series shows `sync_error`; the **`work_queue`** lists series whose last sync failed
  (`failed_series: [{slug, error, synced_at}]`).

### Snapshot for the agent

- `GET /api/series/snapshot?topic=&series=` (viewer) and MCP **`series_snapshot`**: one row per series
  (a topic includes its subtopics; ≤ 50 rows), computed in SQL, rounded for reading:
  last value (date), change **1d / 1m / 1y / 5y**, **52w min–max**, and for OHLCV series volume vs. its
  3-month average (×) and the largest gap of the last month (with date). A series with unit `%` shows
  changes in **percentage points** (`pb`) and the date of its last change instead of %.
- MCP returns a **markdown table** and below it the same values as JSON; REST returns the JSON.

## B — chart styles

Chart block keys (all optional; series may be field paths):

- `style: line | step | candle` (default `line`); `step` draws a constant value until the next point (rates
  that change by decision); `candle` needs one OHLCV series, ≤ 1 per chart.
- `rebase: true` — each series as % change from its first point in the period (one `%` axis), for
  comparing stocks.
- `bars: a.volume, a.gap_pct` — these series as bars (with a candle or line chart, on the right axis).
- The attribution line of the drawn series' connectors under the legend.
- Deterministic snapshot tests for each style; the ≤ 8 series / ≤ 2 units rules stay (`rebase` counts as
  one unit `%`).
- Decided in the implementation (reference: [`../api/series.md`](../api/series.md#chart-blocks)): the
  candle is the first series of `series` (a bare slug), the others lines; rising candles hollow green,
  falling filled red; ≤ 250 candles (`auto` picks the bucket, the read keeps the latest 250); a candle
  series without OHLC is an error box; `rebase` rebases all lines at one shared base date (the latest
  first point) onto their own `% change` axis, a series that is 0 there is an error box naming it (no
  silent skip); `bars` are further series (not repeated in `series`), counted in the 8 series, on the
  right axis unless they share the first one; a volume bar sums its bucket; volumes never share a price
  axis.

## C — UI

Series page: connector form (kind, params by kind, transform), sync state (`synced_at`, error, points
written), buttons **Sync** and **Backfill** (editor); the attribution; candle / bar / step charts in the
reader and editor preview; the topic page's series chart uses `step` for `%` series.

Decided 2026-12-24 (an extension of C):

- **Pinned series**: `pinned: bool` (default `false`), a merge field of the series write (REST, MCP, the series
  form's "Pin to dashboard"); the list marks pinned series.
- **Snapshot**: `pinned=true` (only pinned, with the other filters) and `spark=true` (per row the last value of
  each week of the last 52, oldest first, ≤ 53 — one extra bounded statement, no per-series query); each row
  carries its linked topics `{slug, title}`; the MCP table ignores the sparkline. ≤ **200** rows by slug (was
  50), with `total` (the series matched) beside `truncated`.
- **Snapshot cache**: per process, 10 minutes, keyed by space and normalized query, ≤ 256 entries; dropped for the
  space by every series / points / sync / topic-link write and every topic write; a read that started before such
  a write is not stored (a generation per space); a failure is never kept.
- **Markets overview** (`/markets` — not under `/series/`, where it would shadow a series of that slug; no slug is
  reserved for it —, nav "Markets" next to Series, linked from the series list): one snapshot with sparklines, grouped along the topic tree from the SPA's topic store — a top-level topic whose
  subtree has series is a group, a subtopic with series of its own a subgroup with a breadcrumb (`Trhy › ČNB`), in
  tree order, the parent's own series first; a series under each of its most specific linked topics (a link that
  is an ancestor of another of its links is skipped; unrelated links: listed under each); series without a known
  topic in "Other", last. Columns: name, topic, last (date; `%` series: the date of the last change), 1d / 1m / 1y
  / 5y with arrows (pp for `%`), 52w min–max, volume ×3m, max gap 1m, a client-side SVG sparkline; topic, 5y,
  52w, volume and gap hide below `lg`; past 200 series a note says how many are not shown.
- **Dashboard widget** "Markets": the pinned series (name, last, 1d, 1m, sparkline) and "Full overview →";
  without pinned series hidden from viewers, a one-line hint for editors; a failed read shows its error.

Decided 2026-12-25: **polarity**. Whether a rise is good depends on the viewpoint (a higher mortgage rate is bad
for a borrower, good for a bank), so the space sets it per series: `polarity` `up_good` / `up_bad` / `neutral`
(default; `null` → `neutral`), a merge field of the series write (REST, MCP `upsert_series`, the series form's
select), in the list, the detail and every snapshot row; the MCP table's last column `Rise` (`good` / `bad` /
`neutral` — not `—`, which means "no data"). The SPA colors every change by it (markets overview, dashboard
widget): `up_good` a rise green and a fall red, `up_bad` the reverse, `neutral` muted both ways, keeping the arrow;
a zero change is always neutral; favourable / unfavourable is also said in words (tooltip, screen-reader text), never
by color alone. Existing series start `neutral` after the upgrade (the migration's default); their polarity is set
by hand on prod right after the deploy. Released with phase 13 as 0.6.0.

Decided 2026-12-25: **connector keys in the UI** — only the server operator has the CLI, so a space **admin** sets,
replaces and deletes the keys in the settings ("Connector keys" tab; REST `GET` / `PUT` / `DELETE
/api/space/connector-keys[/{provider}]`, people only, not over MCP); the CLI stays. Editors (and tokens) see only
which providers have a key. A key is never readable back; beside it, unencrypted (migration
`m20270105_000001_connector_key_meta`): its last 4 characters (only of a key of ≥ 16), when and by whom it was set
(the author label; `CLI` for the CLI). The UI and the CLI take 8–500 printable ASCII characters without spaces (the CLI took any 1–500 before). Saving makes
the provider's `key_missing` / `key_unreadable` series due at once, as the CLI does; a series' such error links an
admin to the tab. Reference: [`../api/series.md`](../api/series.md#connectors).

Decided 2026-12-25 (after v0.7.2): **sparklines back on phones**. PR #46 hid the sparkline below `md` and the Today
widget fetched none (`spark=false`), so a phone showed no trend at all. A phone's overview row is now name, last, 1d
and a **narrow sparkline (60 px) right after 1d** (`COLUMNS` `sparkNarrow`, hidden from `md`, where the wide one at
the end takes over); 1m / 1y stay hidden below `sm`. The dashboard and Today widgets fetch sparklines again and keep
a row on one line (name truncated with an ellipsis, the full name in its `title`): name, last, 1d, the narrow
sparkline; the dashboard adds 1m from `sm`, Today never shows it.

Decided 2026-12-25 (after v0.7.2): **charts readable on phones**. A chart was one 800 × 400 SVG, scaled on a phone
to ~45 % (axis labels ~5 px). Each chart is now drawn in two layouts — **wide** (unchanged, byte for byte) and
**narrow** (400 × 340, 14 px labels, ≤ 4 time ticks, ~4 value steps, a day's tick without its year, legend and
credits cut with `…`) —; `POST /api/render` takes `layout` (default `wide`; part of the render cache's key) and
the SPA fetches both, each in its own wrapper, the narrow one shown below 640 px by CSS (no script, nothing in the
sanitized SVG changes; switching on rotation needs no request). Considered and left: one request answering both
(a new response type for one saved request; the two share the series reads' warm database cache), picking one by
`matchMedia` (a rotation would redraw). The public pages `/p/…` hold a chart as two images
(`…/blocks/{n}` and `?layout=narrow`) and their inline CSS (allowed by its hash) shows one. The Atom feed, PDF
export and share snapshots (`/s/`: frozen images, counted against the share's limits) keep the wide one. Mermaid
unchanged: its layout is the renderer's own. Review: both drawings are fetched (twice the render requests, each cached
per layout; a failed one leaves the other shown at every width, not a failed block); a public page's hidden image
still loads — `<picture>` would load one, but the pages' markdown renderer escapes raw HTML, so it waits for a
post-processing step.

Decided 2026-12-25 (after v0.7.2): **change windows anchored at the last point**. 1m / 1y / 5y counted from now
showed a monthly series' 1m as `+0.00` (its last point was the base) and a stale one as no move. The change over a
window is now the last value against the last point on or before (**the last point's UTC date − the window**, the
whole day: a time of day — a month-start series stored at local midnight, 22:00 / 23:00 UTC the day before across
DST — never pushes the base a month further), `null` without one; a last point on a month's last day counts back to the earlier month's last day (Nov 30 → Oct 31, not
Oct 30, which would pick Sep 30 for a series dated at month ends). A series dated on varying days (a release on the
10th, then the 13th) may still reach two months back — the rule as agreed. The window starts are computed in Rust
(`snapshot::windows`, unit-tested), their bases read by a second bounded statement (one primary-key probe per
window and series). 1d keeps its rule (the previous point ≤ 5 days before the last — already anchored at the last
point, no conflict); the ranges (52w, volume 3m, max gap 1m) still count from now (review: a stale series' 1m and
"max gap 1m" then cover different months — accepted, as the brief named only the changes; the extra statement
over computing the starts in SQL — accepted for the rule being pure, tested Rust). Everywhere the snapshot is used
(REST, MCP, `/markets`, dashboard and Today widgets, `widget.json`, the Atom feed, newly frozen digest tables;
stored digests stay as written); rounding unchanged.

## D — starter series and the routine

- The 26 starter series, created over MCP with connectors and topic links (after A–C are deployed):

  | Group | Series (connector) | Topics |
  |---|---|---|
  | Stocks, OHLCV daily | `nvda`, `msft`, `aapl`, `googl`, `meta`, `amzn`, `tsm`, `amd`, `spy` (`tiingo`, Twelve Data as fallback) | their company topics, `spy` → `sp500` |
  | ČNB | `cnb-repo-2t` (`cnb_repo`), `eur-czk`, `usd-czk` (`cnb_fx`), `pribor-3m` (`cnb_pribor`) | `cnb` |
  | Mortgages CZ, monthly | `hypo-sazba-nove`, `hypo-objem-nove` (`arad`) | `hypoteky` |
  | CZ inflation | `cz-cpi-yoy` (`csu_cpi`, `yoy_pct`) | `cnb` |
  | ECB | `estr`, `ecb-deposit` (`ecb`) | `trhy` |
  | US (FRED) | `us-fed-funds` (DFF), `us-10y` (DGS10), `us-2y` (DGS2), `us-30y-mortgage` (MORTGAGE30US), `us-cpi-yoy` (CPIAUCSL, `yoy_pct`), `us-unrate` (UNRATE), `brent` (DCOILBRENTEU), `vix` (VIXCLS) | `sp500`, `trhy` |

  Before D: confirm the PRIBOR publication (the research found the daily file stuck on one fixing) — if
  ČNB no longer publishes it daily, `pribor-3m` is dropped; and look up the ARAD indicator codes.
- Skills (stored in the space, not in the repo): **`psani-analyzy`** — read `series_snapshot` of the topic,
  cite numbers through `query_series` (with dates), add a ```` ```chart ```` where a trend matters;
  **creating series** — when a new company or rate topic appears, the agent creates its series with a
  connector and links the topic.
- The local systemd timer `triage-beh` (06 / 12 / 18) stays unchanged: the server fetches, the routine only
  reads. Failed connectors show in `work_queue`.

**Done 2026-12-24.** v0.5.0 released; 25 starter series created on prod. Left out / open:

- `hypo-objem-nove` is left out until the ARAD key exists (its indicator code is unknown).
- `hypo-sazba-nove` uses the unverified candidate indicator `SMIRNOOBUVMIRS405CZK011111`.
- The ČNB PRIBOR daily file has been stuck on the 16 Dec 2026 fixing since then; `pribor-3m` stays, to be
  checked.
- The FRED, Tiingo and ARAD series wait on their keys (`key_missing`).
- v0.5.1: the snapshot rounds values to 4 decimals, `yoy_pct` writes 2 decimals (the `cz-cpi-yoy` history
  is rewritten by a manual backfill), `change_1d` only against a point ≤ 5 days old.

## Not in this phase

Intraday data; a generic CSV / URL connector; indices from a paid source (EODHD — `spy` stands in for the
S&P 500); a live table block in markdown; a shared fetch cache across spaces (Later: shared public data).
