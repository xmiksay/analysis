# Digest feeds and feed tokens (phase 14 B)

Part of the API reference ([`../api.md`](../api.md)); the digests themselves: [`digests.md`](digests.md).
Decisions: [`../plan/digests.md`](../plan/digests.md) → B. Modules: `src/feeds/` (the two feeds),
`space::{repo,service,routes}::feed_tokens` (the tokens) ([`../architecture.md`](../architecture.md)).

A feed reader or a phone widget cannot log in: it reads a space's run digests with a **feed token** in the URL.

## Feed tokens

`af_{8 chars}_{40 chars}` (`[a-z0-9]`, the API token's shape with another tag). A member's own, named,
read-only credential of **the two feeds below and nothing else**: it is no API token — `/api` answers it `401`
as a Bearer, ignores it in a query string, and the MCP server never sees one. Only its SHA-256 is stored; the
secret and the ready feed URLs are shown once, at creation.

- **Who**: every member (viewer and up) creates their own, at most **20** per member (`422
  too_many_feed_tokens`); lists their own; revokes their own. An admin (or owner) lists and revokes **every**
  member's. People only: an API token gets `403`.
- **A token lives with its membership**: it references its member's user row (`ON DELETE CASCADE`), so
  removing the member or the member leaving deletes it; losing the role at an `idp` login deletes it too (with
  the member's other grants, [`../api.md`](../api.md#role-rules)). Its use is also refused while the member
  has no role, and in `idp` mode when the member has not logged in for 30 days (the API tokens' creator rule).
  It needs no role above viewer, so a demotion keeps it.
- **Lookup**: by its prefix (public, unique), then the digest of the whole token compared in constant time.
  Use updates `last_used_at` at most every 5 minutes.

| Route | Min | Notes |
|---|---|---|
| `GET /api/feed-tokens` | viewer, no token | `[FeedTokenInfo]`: `{id, name, prefix, created_at, last_used_at, member: {id, name, email} \| null, mine}`, newest first — your own; an admin's: all of the space |
| `POST /api/feed-tokens` | viewer, no token | `{name}` (1–100 chars) → `201 {token: FeedTokenInfo, secret, urls: {atom, widget}}`; the secret and the URLs (which carry it) only here |
| `DELETE /api/feed-tokens/{id}` | viewer, no token | `204`; your own, an admin's any; another member's (not an admin) or unknown → `404`. The token stops working at once |

## The feeds

On the **space host** only, outside `/api` (no session, no CSRF, no `Authorization`), never the SPA:

| Route | Answers |
|---|---|
| `GET /feeds/{space}/digests.atom?token=…` | Atom 1.0, `application/atom+xml; charset=utf-8`, `Cache-Control: private, max-age=300`, `Vary: accept-language` (the labels) |
| `GET /feeds/{space}/widget.json?token=…` | JSON, `Cache-Control: private, max-age=60` |

Both also carry `X-Robots-Tag: noindex, nofollow`. The reader is the `FeedReader` extractor (`space::scope`). **Every refusal is the same `404 not_found`**, nothing told
apart: another host (the base host, another space's), a `{space}` that is not the host's, no / a malformed /
an unknown / a revoked token, a token of another space or of a member without a role, an API token.

**Rate limit**: per token, a bucket of **20 requests refilled by one a minute** (both feeds together) → `429
{"code": "too_many_requests"}` with `Retry-After` (seconds). Per process: with several replicas each keeps its
own buckets. The route logs only the path: the token in the query string never reaches the logs.

### Atom

The latest **50** digests, newest run first ([RFC 4287](https://www.rfc-editor.org/rfc/rfc4287)):

- the feed: `id` and `link rel="alternate"` = `{space origin}/digests`, `title` = the space's name + "Run
  digests" (Czech with `Accept-Language: cs`), `updated` = the latest `updated_at` of its digests (the space's
  creation when there is none), `author` = the space's name, `link rel="self"` = the feed URL **without** the
  token (the document never contains it);
- each entry: `id` and `link rel="alternate"` = `{space origin}/digests/{run key}`, `title`, `published` = the
  run, `updated` = its `updated_at`, `summary` (when not empty) and `content type="html"`: the **full
  rendered text** — the summary and body as HTML (raw HTML as text, like the public pages), every ```` ```chart
  ```` / ```` ```mermaid ```` block as **inline SVG** drawn by the renderer when the feed is read (its cache
  applies; every SVG through the sanitizer; a block that cannot be drawn is its error box), then the
  structured links (pages / reviews, analyses, series as links into the app) and the **frozen markets table**.
  Links: `http(s)` / `mailto:` as written, the app's paths (`/analyses/…`, `/@{space}/…`, `/digests/…`) made
  absolute on the space origin (reading them needs a login, as any link into the app); images become their
  alt text (a reader has no session to load `/api/media/…`).

### Widget JSON

```json
{
  "space": {"slug": "acme", "name": "Acme"},
  "digest": {"run": "2026-12-25T06:00:00Z", "title": "…", "summary": "…",
             "url": "https://acme.analysis.example/digests/2026-12-25T06:00:00Z"},
  "as_of": "2026-12-25T07:58:12Z",
  "series": [{"slug": "brent", "name": "Brent", "unit": "USD", "change_unit": "pct",
              "last": {"ts": "2026-12-24T00:00:00Z", "value": 77.0}, "change_1d": 1.25,
              "polarity": "up_bad"}]
}
```

`digest`: the latest one (`null` when there is none). `series`: the space's **pinned** series as the snapshot
reads them (`GET /api/series/snapshot?pinned=true`, [`series.md`](series.md#snapshot)), through the same
snapshot cache (≤ 10 minutes old; every series write drops it); `as_of` is when it was computed.
`change_unit`: `pct` = `change_1d` in percent, `pp` = percentage points (a `%` series).

## UI

`/feed-tokens` (the Space menu, every member): create (a dialog shows the Atom and widget URLs and the secret
once, each with a copy button), the list (prefix, last use; an admin's with each token's member), revoke with a
confirmation.

## MCP

None: feed tokens are a human feature (the API tokens' management is not on MCP either).
