# Analysis — public and shared spaces (phase 11)

Part of the architecture ([`../architecture.md`](../architecture.md)): the `sharing` module and its tests.
The routes, trust rules and rewrite table: [`../api/spaces.md`](../api/spaces.md); decisions:
[`../plan.md`](../plan.md) → Public and shared spaces.

Phase 11 part A: visibility, read grants and follows, reads of followed spaces through a `ReadScope`,
cross-space links, the merged search, MCP `space`, the public pages `/p/{space}/` on the base host; part B:
its UI — the owner's sharing settings, the reader views `/@{space}/…`, followed spaces in the sidebar, the
search's space filter, unavailable cross-space links, the base host's directory of public spaces (the SPA
rows of [`../architecture.md`](../architecture.md#frontend-frontend)).

## Module `src/sharing/`

- `mod`: wire types (`GrantView` names the reader by slug, its name only once it follows),
  `MAX_GRANTS` / `MAX_FOLLOWS` 100, `DESCRIPTION_MAX`.
- `repo/` — `mod`: grants, follows (only valid ones read: a grant or a public publisher), the public
  spaces, both spaces rows locked in id order; `content`: what a publisher shares — its visible records,
  the shared texts containing every one of some needles (a path; every line of a chart block, read in a
  fixed order), news URLs, the sitemap; `news` (phase 15): the shared news items (`triaged` / `analyzed`,
  only while the space's `share_news` is on; topics and the analyses not retracted as slug / title arrays).
- `service`: the trust rules — visibility / indexing / description merge, grant / revoke, follow /
  unfollow, offers, directory, followers; the follow that a revoke or a turn to private ends is deleted in
  its transaction.
- `scope`: `ReadScope` (the own space + the publishers of its valid follows), `Publisher` (with its
  `share_news` switch, read per request) — built only here, `src/layering/sharing.rs` checks it —,
  `public(slug)` for the web.
- `rewrite` (pure, on the walker `domain::links::rewrite` shared with `shares::snapshot`): a text's link /
  image destinations kept, pointed elsewhere or made text, safe inside `<…>`; a `!` that would turn a rewritten link into an image is escaped; the written text settled (read
  again until only the destinations it wrote or kept remain).
- `read/` — `mod`: the shared views of a `Publisher` for a reader (`Style::Reader`) or the web
  (`Style::Web`): tree, topic (with its page summaries), page, analysis (not retracted), list (with its
  summaries), sitemap; `digests` (phase 14): the digest list (summaries rewritten) and a digest (texts
  rewritten, links only to overview pages that exist and analyses not retracted, the frozen markets table); `text`: the rewrite of a publisher's texts (`shared_all`: a page of texts with one
  news lookup and one cross-link resolution, each text with its own `cross_links`) — news → their URLs,
  attachments / reviews → text, records → `/@{space}/…` or `/p/{space}/…` —, and `cross_links`: the
  `/@{space}/…` links of any text resolved with a space's `ReadScope` (also the own views'
  `LinkInfo.cross_links`, the topic view's and the writes' `link_unknown`); `media`: a publisher's
  figures, article images and chart blocks only as a shared text shows them (a digest by its stored `refs`:
  `references` extracts them at the write, `content::digest_shows` looks them up); `news` (phase 15): the
  shared news list and item (404 unless the publisher shares news; summaries rewritten with `shared_all`).
- `views`: the shared DTOs; `SharedAnalysesQuery` and `SharedNewsQuery` refuse unknown fields.
- `routes/` — `mod`: `/api/sharing…` (`UserOwner`, but `GET /api/sharing/follows` viewer + tokens),
  `GET /api/directory` on the base host; `reader`: `/api/shared/{space}/…`.
- `public/` — `mod`: `/p/{space}/…`, base host only, blocks drawn on request, `Vary: Accept-Language`
  on the pages; `digests` (phase 14): `/p/{space}/digests`, `…/digests/{run}` (its links, the markets
  table) and its blocks, the pages' HTML pure (`digests_tests.rs`); `news` (phase 15): `/p/{space}/news`
  (the 50 latest shared items linking to their originals; its HTML pure, unit-tested in the file); `html`: the pages, pure, on the kit of the share page
  (`crate::public_html`: renderer, shell, labels) — its own CSS rules and hash in a strict CSP, robots /
  canonical, the sitemap.

A `/@{own slug}/…` link is stored as an own link (`links.to_space = ''`, `links::service::replace`), so
it counts as a backlink like `/…`.

## Tests

The binary `tests/sharing/` (`Ctx`: a schema, the router, a reader and a publisher `Fixture`):

- `trust`: grant / offer / follow / revoke (a grant names the reader by slug until it follows), a public
  space followed until it turns private, the directories, owners in person only, the caps of 100, space
  deletion.
- `reader`: the shared views with their texts rewritten (news → URLs, attachments / reviews → text,
  records → `/@{space}/…`, cross-space links, figures not shown), retracted / superseded, a space not
  followed invisible everywhere (REST, search, render, links), charts from the publisher's series only
  for its shared blocks (also among more than 20 texts starting a chart alike), the merged search.
- `summaries`: list and page summaries rewritten for the reader and the web, each item's cross links.
- `links`: cross-space links stored with their space, resolved and unavailable after an unfollow, no
  backlinks, text in a share; a topic description's `cross_links`; `/@{own slug}/…` stored as an own link.
- `public`: private / unknown 404, base host only, `Vary`, the pages' links / images / blocks / sources,
  superseded banner, retracted hidden, `noindex` vs canonical + sitemap.
- `digests` (phase 14): a follower's digest list and detail (rewritten texts, only shared links, the markets
  table), not followed → 404, the merged search, a digest's chart drawn with the publisher's series; the
  public digest pages, their blocks and the sitemap.

- `news` (phase 15): the switch off → 404 everywhere (reader routes, public page, index link), on → only
  triaged / analyzed items without article fields, the summary rewritten, only shared analyses, not
  followed → 404, turning off hides at once, the filters (topic with descendants, text, dates, own
  filters refused), only the owner in person sets `share_news`, not in the sitemap.
- `nul`: an impossible path value (a `%00`, a malformed space slug, share token, SHA-256 or media key) on
  `/p/…`, `/s/…`, `/feeds/…` and the image routes behind a login is the uniform 404 before the database,
  with no ERROR line.

Also `tests/mcp/shared.rs` (the read tools with `space` = the reader routes, not followed = `not_found`,
own-space filters with `space` refused — also `list_news` / `get_news` with `space` —, `search` with
`spaces`, no write takes a space), `tests/migration_share_news.rs`,
`tests/migration_sharing.rs` (the migration rolled back and forth, its checks), the role table rows
`roles_sharing.rs` (helpers `tests/common/sharing.rs`). Unit tests: the rewrite (`sharing/rewrite.rs`, the walker `domain/links/rewrite.rs`),
the public pages (`sharing/public/html_tests.rs`), cross-space link paths (`links/extract.rs`), and
`src/layering/sharing.rs` (cross-space reads only through `sharing::scope`).
