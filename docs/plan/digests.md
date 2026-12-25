# Run digests, feed and Kindle edition (phase 14)

Part of the plan ([`../plan.md`](../plan.md)); grilled 2026-12-24/25. Goal: after each routine run the agent
writes **what changed** — a digest linking the overview pages it refreshed, the analyses it wrote and the
series worth a look — read in the app, a feed reader, a phone widget and, once a day, on a Kindle.

Phase 14 = **A** the digest record (REST, MCP, UI), **B** feed tokens, the Atom feed and the widget JSON,
**C** the Kindle edition (needs mdcast EPUB, [xmiksay/mdcast#124](https://github.com/xmiksay/mdcast/issues/124)),
**D** the routine writes digests, **E** the installable app (PWA). One PR per part.

## A — the digest

- A space record **`digest`**, one per routine run, keyed by **`run`** (the run's start, a timestamp):
  `upsert_digest` (MCP) / `PUT /api/digests/{run}` (editor) is a merge write — a repeated write within the run
  replaces it. No versions. Editors may delete one. Kept forever (small; the daily record of what happened).
- Fields: `run`, `title` (one line), `summary` (≤ 300 chars), `body` (markdown: links, ```` ```chart ````
  blocks allowed), and structured **links**: `pages` (overview pages / reviews it refreshed, each with the
  page **version** written), `analyses` (new or updated, by slug), `series` (by slug). Unknown targets →
  `422`; links also count as backlinks on their targets (as markdown links do today).
- **Markets table**: at the write the server freezes the snapshot of the space's **pinned** series (the
  `series_snapshot` row values, `as_of`) into the digest; it never changes afterwards.
- No digest when a run changed nothing (the skill decides; the server does not enforce it).
- Reads: `GET /api/digests?from=&to=&limit=` (newest first, without bodies), `GET /api/digests/{run}`;
  MCP `list_digests`, `get_digest`. Search indexes title, summary and body.
- Sharing like analyses: a public / followed space shares its digests read-only (`ReadScope`, `/@{space}/…`,
  public pages `/p/{space}/digests`).
- UI: `/digests` (a timeline by day) and the detail (the frozen table, the links as a list with the
  backlinks); the dashboard shows the latest digest beside the markets widget.

### Decided in the implementation (A)

- **`run`**: RFC 3339 with any offset, stored in UTC and cut to whole seconds (years 1970–9999); its key
  `YYYY-MM-DDTHH:MM:SSZ` is the path the API answers, the search key and the link key. A run that does not
  parse: `422 run invalid` on a write, `404` on a read or delete.
- **Required**: `title` (one line, ≤ 200) and `body` (≤ 200 KiB, not blank) for a new digest; `summary` ≤ 300.
- **A page reference** is `{topic, page?, version_id?}`: the natural key of the page (no `page` = the topic's
  review) plus the id of a page version, the same id the page write answers (`version_id`) and the version
  routes use. Omitted, it is the page's current version at the digest's write (the routine usually writes the
  page first). A version of another page → `422 pages[i].version_id unknown`. The reference is stored with the
  digest (`jsonb`, no foreign key: a page deleted later takes its versions, the digest keeps the key and shows
  it as gone); on read each page says whether its version is still `current`.
- **Unknown targets** → `422` on the element (`pages[i]`, `analyses[i]`, `series[i]`, `i` as sent); targets are
  not locked (keys, as markdown links): one deleted after the write stays listed without a title.
- **Backlinks**: the structured links are stored with the body's links in `links` (`from_kind = digest`), so the
  backlink machinery serves them unchanged; series gained backlinks (`GET /api/series/{slug}`) and `series` became
  a link target kind (only a digest links a series — no markdown path). A digest is itself a link target,
  `/digests/{run}` in any markdown (so the detail's backlinks mean something), rewritten for readers like an
  analysis link; not a cross-space path.
- **Markets**: every write — a merge of an existing run too — freezes the pinned snapshot anew (the latest
  write of a run reflects its end; the routine writes the digest last). The snapshot includes the sparklines,
  is read once through the snapshot cache, before the transaction (`as_of` tells its time; a concurrent write
  of the same run may so store a table a few seconds older — accepted), and stays as written when series
  change later. It is stored and served as opaque JSON (the snapshot's shape at the write), never parsed back
  into the live type, so changing that type never breaks an older digest.
- **Shared images and charts of a digest**: checked against `digests.refs` (image paths and chart blocks
  extracted at the write, GIN-indexed), not by scanning bodies that grow forever.
- **Duplicate pages**: entries are de-duplicated after their versions are resolved (an omitted version and the
  current one are the same entry); two different versions of one page → `422 pages[i] invalid`.
- **Concurrency**: the digest row by `(space_id, run)` — `FOR NO KEY UPDATE`, a new one `INSERT … ON CONFLICT DO
  NOTHING` then updated (as tags / news); then its link rows. Concurrent writes of one run make one digest (one
  `201`).
- **Sharing**: a follower / the web sees the texts rewritten, only the linked overview pages that exist (no
  reviews) and analyses not retracted, no series links, but the frozen markets table (part of the digest).
  Followed spaces' digests are searched with `spaces`. Public pages `/p/{space}/digests` (50 latest, linked from
  the index), `…/digests/{run}`, digests in the sitemap.
- **MCP**: `upsert_digest`, `get_digest`, `list_digests` (the reads take `space`); no remove tool (deleting is
  the UI's). Search: `kind: digest`; a `topic` / `tag` / `status` / `relevance` filter rules digests out.

## B — feed tokens, Atom, widget

- **Feed tokens**: every member creates their own named read-only tokens for the space's digests (list with
  the last use, revoke; a member revokes only theirs, an admin any). The secret is shown once and stored
  hashed, like API tokens. A token dies with its member's membership.
- **Atom**: `GET /feeds/{space}/digests.atom?token=…` (space host): the latest 50 digests, each entry the
  **full rendered text** (the sanitized HTML of the body, the frozen markets table, charts as inline SVG
  rendered at write of the feed — the render cache applies), absolute links into the app.
- **Widget JSON**: `GET /feeds/{space}/widget.json?token=…`: the latest digest (`title`, `summary`, `run`,
  url) and the pinned series (name, last, 1d, polarity). Cached like the snapshot.
- Rate limited per token; a revoked or unknown token → `404`.

### Decided in the implementation (B)

Reference: [`../api/feeds.md`](../api/feeds.md).

- **Token**: `af_{8}_{40}` (the API token's shape, its own tag), table `feed_tokens` keyed to the member's user
  row `(space_id, user_id)` `ON DELETE CASCADE`: removal and leaving delete it through the foreign key; losing
  the role at an `idp` login deletes it with the other grants; a member without a role (or, in `idp` mode, not
  logged in for 30 days — the API tokens' rule) cannot use it. A demotion keeps it (viewer suffices). Looked
  up by its public prefix, the whole token's digest compared in constant time. ≤ **20 per member** (`422
  too_many_feed_tokens`). REST `/api/feed-tokens` (every member, people only — `UserViewer`): a member's list
  is their own, an admin's everyone's (`mine`, `member`); revoking another's as a non-admin is `404`.
  `POST` answers the secret **and the ready URLs** once. **No MCP tools** (a human feature, like API tokens).
- **Feeds**: `/feeds/{space}/…` on the space host only (outside `/api`: no session, CSRF or `Authorization`;
  never the SPA); `{space}` must be the host's. Every refusal — host, path, missing / malformed / unknown /
  revoked / foreign token, an API token — is one identical `404 not_found`. The token in the query is never
  logged (the request log has the path only) and never in the document (`rel="self"` is token-less).
- **Rate limit**: an in-process token bucket per feed token, 20 requests refilled by one a minute, both feeds
  together; `429 too_many_requests` + `Retry-After`; per replica; bounded (idle buckets dropped past 10 000).
- **Atom**: 50 latest by run; feed `updated` = the latest `updated_at` (an older run's merge write moves it);
  entry `published` = the run, `updated` = `updated_at`; `summary` the digest's summary; `content` the summary
  + body HTML (the public pages' renderer: raw HTML as text; links `http(s)` / `mailto:` kept, app paths
  absolute on the space origin; **images as alt text** — a reader has no session for `/api/media`), chart **and
  mermaid** blocks inline SVG (sanitized, render cache), then the structured links by key (no lookups) and the
  frozen markets table (the public page's). Labels follow `Accept-Language` (cs / en). `Cache-Control: private,
  max-age=300`, `Vary: accept-language`. No per-feed cache or `ETag` beyond the render cache: the charts draw
  the series as they are now, so a digest-based validator would freeze them; the rate limit bounds the work.
- **Widget**: `{space, digest|null, as_of, series: [{slug, name, unit, change_unit, last: {ts, value}|null,
  change_1d, polarity}]}` — `unit` / `change_unit` added (a `pp` change is not a percent); the pinned
  snapshot through the snapshot cache (the "cached like the snapshot"), the latest digest read per request;
  `Cache-Control: private, max-age=60`.
- **UI**: `/feed-tokens` in the Space menu for every member (not settings: admins-only there).

## C — the Kindle edition

- Space settings (admin): the send time (default **07:30 Europe/Prague**) and **0..N Kindle addresses**
  (each can be switched off; the last send or its error shown per address). Sent through the space's SMTP;
  the sender address must be approved in the Amazon account (the settings page says so).
- A server worker at that time builds one **EPUB** from the digests of the last 24 h (none → nothing sent):
  the digests in order, then the **full text of the linked analyses and overview pages** (the linked
  version) as chapters, with links between them pointing inside the book; charts rendered by our SVG
  renderer, rasterized by mdcast for e-ink. Converted by mdcast (`epub`; `azw3` when the deployed mdcast has
  it — both optional components there).
- A failed build or send is shown in the settings and in `work_queue`; it is not retried that day.

## D — the routine

- `triage-beh` (skill in the space) ends by writing the run's digest: what the run changed (the slugs
  returned by `psani-analyzy` and `prehledy`), a short "what happened" text, notable series moves from
  `series_snapshot` (polarity-aware), charts where a trend matters. The systemd timer stays as it is.

## E — installable app (PWA)

Goal: the space on a phone's home screen in one click — Android Chrome "Install", iOS Safari "Add to Home
Screen" — with nothing to publish or maintain: no native app. A live home-screen widget is not possible for a
PWA on Android or iOS and is out of scope (the widget JSON of B serves native widget apps).

- **Manifest** `GET /api/space/manifest` (space host, any member, API tokens too; `401` / `404` like every
  space route — the space's name is not told to others): `name` = `short_name` = the space's name, `id` `/`
  (stable when `start_url` changes), `start_url` `/today`, `scope` `/`, `display: standalone`, background and
  theme `#f8fafc` (the page background, `slate-50`), icons 192 / 512 `any` + 512 `maskable`;
  `application/manifest+json`, `Cache-Control: private, no-cache`. Linked from the SPA only for a member
  (`src/pwa.ts`), with `crossorigin="use-credentials"`: browsers fetch a manifest without cookies otherwise.
- **Icons**: PNGs committed in `frontend/public/icons/` (no runtime image dependency), made by
  `make pwa-icons` (rsvg-convert) from `favicon.svg` (`any`) and `frontend/icons/full-bleed.svg` (the same mark
  on a full square inside the maskable safe zone: `maskable` and the 180 px `apple-touch-icon`). `index.html`
  carries the apple-touch-icon and `theme-color` for light (`#f8fafc`) and dark (`#020617`); iOS takes the
  home-screen name from `apple-mobile-web-app-title`, set to the space's name by `src/pwa.ts`.
- **Service worker** `frontend/public/sw.js` (plain script, scope `/`, registered for members in production
  builds only): it caches **only** `/offline.html` (bilingual, no script) and answers it to an SPA navigation
  when the network fails. It caches no `/api` answer (data stays fresh and authenticated), sends no push, and
  never touches what is not an SPA navigation of its own origin: `/api` (the OIDC login and callback
  included), `/feeds/…` (the digest feeds; `/feeds` alone is the SPA page), `/s/…`, `/p/…`, every non-GET and
  every sub-resource request. Navigation preload is on (a navigation does not wait for the worker to boot).
  The cache is renamed with every change of `offline.html` (its hash is pinned to the name in
  `src/pwa.test.ts`: a browser reinstalls a worker only when `sw.js` changes); the new name drops the old cache
  on activate. "Try again" on the offline page retries the URL that failed.
- **Backend**: no new header. The default CSP has no `default-src`, so `script-src 'self'` admits the worker
  and nothing restricts the manifest (unit-tested); `sw.js`, `offline.html` and the icons are ordinary SPA files
  (`no-cache`: a changed worker is picked up on the next visit).
- **Today** `/today` (menu, the manifest's start page): phone first — today's date, the latest digest
  (`LatestDigest`: title linking the detail, run time, summary) and the pinned series (`MarketsWidget compact`:
  name, last value, the 1d change colored by polarity, a narrow sparkline — since 2026-12-25, see
  [`series-connectors.md`](series-connectors.md); no 1m), then a link to the dashboard.
  The normal session (never a feed token), the existing stores and endpoints, cs + en, dark mode.

## Not in this phase

Push notifications; per-member Kindle addresses; MOBI / KFX; editing digests in the UI (delete only).
