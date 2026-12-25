# Run digests, feed and Kindle edition (phase 14)

Part of the plan ([`../plan.md`](../plan.md)); grilled 2026-12-24/25. Goal: after each routine run the agent
writes **what changed** — a digest linking the overview pages it refreshed, the analyses it wrote and the
series worth a look — read in the app, a feed reader, a phone widget and, once a day, on a Kindle.

Phase 14 = **A** the digest record (REST, MCP, UI), **B** feed tokens, the Atom feed and the widget JSON,
**C** the Kindle edition (needs mdcast EPUB, [xmiksay/mdcast#124](https://github.com/xmiksay/mdcast/issues/124)),
**D** the routine writes digests. One PR per part, in that order.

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

## Not in this phase

Push notifications; per-member Kindle addresses; MOBI / KFX; editing digests in the UI (delete only).
