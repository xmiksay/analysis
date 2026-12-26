# Analysis — HTTP API reference

Routes under `/api`, JSON only. The OpenAPI document (`GET /api/openapi.json`, `analysis openapi`) is the
machine-readable source; these pages explain what the document cannot express. Module layout and
configuration: [`architecture.md`](architecture.md).

| Page | Covers |
|---|---|
| this page | hosts, authentication, errors, the space / member / invitation / token routes, role rules |
| [`api/domain.md`](api/domain.md) | the content of a space: merge writes, tags, topics, sources (relevance), news, analyses, overview pages, reviews, skills, staleness and the work queue, search |
| [`api/attachments.md`](api/attachments.md) | documents and images of a space (phase 8, #13): upload, download from a URL — PDF / text / HTML kept as markdown (PDF figures), images stored —, the accepted kinds, the extraction and its errors, the stored file |
| [`api/mcp.md`](api/mcp.md) | the MCP server `/api/mcp`: auth, tools per role, the remove switch, results and errors, connecting Claude Code |
| [`api/shares.md`](api/shares.md) | shares and export (phase 9): frozen snapshots, their REST routes, the public page `/s/{token}` on the base host, PDFs through mdcast, the direct export |
| [`api/digests.md`](api/digests.md) | run digests (phase 14 A): one per routine run, keyed by `run`, links to pages (with the version written) / analyses / series, the frozen markets table, search, sharing |
| [`api/feeds.md`](api/feeds.md) | digest feeds (phase 14 B): feed tokens (`/api/feed-tokens…`), the Atom feed and the widget JSON (`/feeds/{space}/…` on the space host), their rate limit |
| [`api/series.md`](api/series.md) | time series (phase 10): series, points, bucketed reads and queries, the time grammar; ```` ```chart ```` / ```` ```mermaid ```` blocks, `POST /api/render`, the SVG sanitizer |
| [`api/spaces.md`](api/spaces.md) | public and shared spaces (phase 11): visibility, indexing, read grants and follows (`/api/sharing…`), reads of followed spaces (`/api/shared/{space}/…`), cross-space links `/@{space}/…`, the merged search, the public pages `/p/{space}/…` and `GET /api/directory` on the base host |
| [`api/ingest.md`](api/ingest.md) | feeds, poll now, the full-article fetcher and refetch, article images, the image proxy `GET /api/media/{key}` and their stored copies (blob storage, GC), sources (relevance + per-site selectors, `.md` variant, headers, images), the agent's triage workflow |

## Hosts

`ANALYSIS__PUBLIC_URL`'s host is the **base host** (a static landing page; its only application routes are
`GET /api/context` → `{"kind":"base", "build"}` and `GET /api/directory` (the public spaces,
[`api/spaces.md`](api/spaces.md)); it ignores any credential; outside `/api` it also serves the public
shares `/s/{token}…`, [`api/shares.md`](api/shares.md), and the public spaces' pages `/p/{space}/…`, which
no other host answers); `{slug}.{base}` is a **space host**, where
everything else lives. Hosts compare as `host[:port]`, lowercase, the scheme's default port dropped; the port
must equal `PUBLIC_URL`'s. Any other host — another domain, a deeper subdomain, an invalid or reserved slug —
gets `404 not_found` on every `/api` route except the probes (`/api/live`, `/api/health`,
`/api/openapi.json`), which answer on any host (k8s calls them by pod IP).

Every space is autonomous: its own OIDC provider, SMTP, users and access policy. Local dev: the base URL is
`http://analysis.localhost:5173` (Vite, proxying `/api` to the backend with the original `Host`) and a space
is `http://{slug}.analysis.localhost:5173`.

## Authentication

| Credential | How | Valid on |
|---|---|---|
| Session | cookie `__Host-analysis_session` on https, `analysis_session` on http (opaque, 256 bits; only its SHA-256 is stored), host-only | its own space host only, for a user of the space's current issuer |
| API token | `Authorization: Bearer an_{8 chars}_{40 chars}` (only its SHA-256 is stored) | its own space host only |
| Feed token | `?token=af_{8 chars}_{40 chars}` (only its SHA-256 is stored) | the two digest feeds `/feeds/{space}/…` of its own space host, nothing under `/api` ([`api/feeds.md`](api/feeds.md)) |

- A user belongs to one space: identity = `(space_id, issuer, sub)` of that space's provider; the role is on
  the user row (`null`: logged in, no access).
- Session cookie: `Path=/; HttpOnly; SameSite=Lax; Max-Age=…`, no `Domain` (host-only), plus `Secure` when
  `PUBLIC_URL` is https. On https the name carries the `__Host-` prefix, which browsers accept only from the
  host itself with `Secure`, `Path=/` and no `Domain`: another space (a sibling subdomain) cannot plant a
  session cookie for this one (cookie tossing); the unprefixed name is not read there. The lifetime slides: a request more than 5 minutes after the last recorded one moves
  `last_seen_at` and the expiry 30 days ahead and re-sets the cookie. In `idp` mode a session ends 24 h after
  its login, however it is used (also one created before the switch to `idp`). A session cookie sent to
  another space's host is no session there; neither is one of a user whose issuer is no longer the space's
  (changing the issuer also deletes those sessions).
- API tokens are for content access (MCP / agents): every member, invitation, token and settings management
  route and space rename / delete answer a token `403 forbidden`, whatever its role. Only people manage.
- With an `Authorization` header the cookie is ignored. A Bearer token that is malformed, unknown, revoked or
  of another space → `401 unauthenticated`. Token use updates `last_used_at` at most every 5 minutes.
- **`idp` mode tokens**: the app learns roles only at login, so a token is accepted only while its creator
  (`created_by`) still exists, holds a role ≥ the token's and logged in (`users.last_login_at`, set by every
  successful login) within the last 30 days; otherwise — also a token without a creator — `401
  unauthenticated` (the reason is logged at DEBUG). A role the IdP revokes reaches the token at the
  creator's next login, or at the latest 30 days after their last one.
- **CSRF**: a mutating request (anything but `GET` / `HEAD` / `OPTIONS`) authenticated by the session cookie
  must carry `Origin` equal to the request's own space origin (scheme + host + port), else `403 forbidden`.
  Bearer requests skip the check (no ambient credential).
- Every response (API and SPA) carries `X-Frame-Options: DENY`, `Content-Security-Policy: frame-ancestors
  'none'; img-src 'self' data:; script-src 'self'; object-src 'none'; base-uri 'self'` (images only from the
  app itself — the article image proxy —: a third-party image in a text is never loaded; scripts only the
  SPA's own files — no inline script, no `eval` —, behind the server-sanitized inline SVG of charts and
  diagrams; styles are not restricted: Vue and inline SVG set them; `/api/media`, `/api/render` and the
  share page set stricter policies of their own), `X-Content-Type-Options: nosniff` and
  `Referrer-Policy: same-origin`.

### Login (OIDC authorization code + PKCE, on the space host)

1. `GET /api/auth/login?return_to=<path>` on the space host (unknown space → 404). `return_to` must be a path
   (`/…`, not `//…`), resolved on the same space host, else `422 validation` (`fields.return_to`). The server
   stores state, the space, nonce and the PKCE verifier in `login_states` (10 minutes), sets the cookie
   `analysis_login` = state (host-only, `Path=/api/auth/callback; Max-Age=600; HttpOnly; SameSite=Lax`,
   `Secure` on https) and answers `303` to the space provider's authorization endpoint (from its discovery;
   `503 unavailable` when that fails or the stored client secret cannot be decrypted). The redirect URI is
   `{space origin}/api/auth/callback`. Discovery and JWKS are cached 1 h per space; a failed discovery is
   cached 60 s, so repeated logins on a broken space do not refetch.
2. The provider redirects to `GET {space origin}/api/auth/callback?code&state`. The `analysis_login` cookie
   must equal `state` (constant-time), checked before anything else, so a callback from another browser
   (login CSRF) fails without consuming the pending login. Then the state row of **this** space is consumed
   (single use; a state started on another space is not found and stays pending there); the code is
   exchanged (client_secret_basic, or client_secret_post when the provider offers only that) with the
   verifier; the ID token is verified against the provider's JWKS (asymmetric algorithms only; an unknown
   `kid` refetches the JWKS once; issuer, audience = client id, `azp` = client id when present and required
   with several audiences, `exp`, `nbf`, nonce). The user `(space, issuer, sub)` is created or its e-mail,
   `email_verified` (false when absent), name and `last_login_at` updated; then, in the same transaction:
   - a pending **owner grant** of the space for the token's e-mail, if the e-mail is verified and the grant is
     younger than 7 days, is consumed and makes the user owner;
   - else the **access policy** applies: `invite_only` — nothing (no role → the SPA's no-access page);
     `open` — a user without a role gets `default_role`, when `allowed_email_domains` is empty or the e-mail
     is verified and its domain (exact, case-insensitive) is listed; `idp` — the role becomes the claim
     `roles` (array or string): `viewer` / `editor` / `admin` / `owner` exact, others ignored, highest wins.
     In `idp` mode a lower role drops the user's grants above it (as a demotion below) and no role also
     deletes all their sessions, API and feed tokens; the last-owner rule does not apply.

   A session is created and the browser sent (`303`) to `return_to` with the session cookie.
3. Any failure (missing / different login cookie, unknown / expired / reused state, provider error, PKCE,
   signature, claims) → `303` to `{space origin}/?login=failed`, no session cookie; the cause is logged at
   WARN (a provider's `error` text escaped and cut to 100 chars). Success and failure both clear
   `analysis_login`.

Rate limiting of `/api/auth/*` is a deployment concern: a Traefik middleware, 10 per minute per client IP,
burst 20 ([`deploy.md`](deploy.md)).

### Owner-controlled endpoints (SSRF)

(Feeds and the articles they link follow the same rule, with plain http allowed: [`api/ingest.md`](api/ingest.md).)

A space owner chooses the OIDC issuer and the SMTP server, which the server then connects to. Unless the
instance sets `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS=true` (local development, tests): the issuer must be https,
and so must the discovery's `authorization_endpoint`, `token_endpoint` and `jwks_uri` (checked right after
discovery: settings → `422 oidc_discovery_failed`, login → `503` / failed login); no host may be or resolve
to a loopback, private (RFC 1918), link-local (169.254/16, fe80::/10), CGNAT (100.64/10), ULA (fc00::/7),
unspecified or multicast address, IPv4-mapped IPv6 included. IP literals are refused before connecting; the
OIDC client resolves names through a filtering resolver, so every connection is checked. The SMTP host is
resolved and checked before the transport is built (`422 smtp_failed` on the test mail, a skipped
invitation mail); lettre resolves it again, so a DNS rebinding between the two lookups is an accepted gap.
With the flag, plain-http issuers are allowed on loopback only.

`POST /api/auth/logout` (space host) deletes the session and clears the cookie (`204`).

## Errors

| Status | `code` | When |
|---|---|---|
| 400 | `bad_request` | body is not the expected JSON (a wrong type, a missing key); a query string value does not parse |
| 401 | `unauthenticated` | no valid session / token where one is needed (with `WWW-Authenticate: Bearer`) |
| 403 | `forbidden` | role too low, a role rule, or a failed CSRF check |
| 404 | `not_found` | unknown host or route; also **a space the caller is not a member of** — identical to a space that does not exist; a path value that cannot name a record (a slug, token, SHA-256 or media key of another shape, a NUL byte) is this 404 before any database query |
| 408 | `request_timeout` | `POST /api/attachments`: the body did not arrive within 5 minutes of taking an upload slot, or paused for more than 30 s |
| 409 | `last_owner` | the change would leave the space without an owner |
| 409 | `managed_by_idp` | member / invitation change in a space whose roles come from the IdP (`idp` mode) |
| 409 | `topic_cycle`, `topic_has_children`, `supersede_cycle`, `news_analyzed`, `news_not_ignored`, `news_ignored` | content rules, see [`api/domain.md`](api/domain.md) |
| 409 | `storage_not_configured` | attachment rules, see [`api/attachments.md`](api/attachments.md) |
| 409 | `origin_gone` | `POST /api/shares/{id}/refresh`: the shared record was deleted |
| 409 | `exists` | `POST /api/series`: a series of that slug exists (create only, nothing changed; [`api/series.md`](api/series.md)) |
| 409 | `conflict` | a concurrent write changed a row the request depends on (a constraint it would now break); retry after re-reading |
| 422 | `validation` | `fields: {field: reason}` (`required`, `too_long`, `invalid`, `mismatch`, `owner_not_allowed`; `unknown`: a body field the input does not have, on the content writes and `PUT /api/space`; content routes add more, see [`api/domain.md`](api/domain.md)) |
| 410 | `file_deleted` | `GET /api/attachments/{id}/file` of an attachment that keeps no file (a document: markdown only) |
| 422 | `too_many_feeds`, `too_many_sources`, `too_many_skills`, `too_many_attachments`, `too_many_shares`, `too_many_series`, `too_many_topics`, `too_many_tags` | a new record beyond the space's cap (200 feeds, 500 sources, 200 skills, 1000 attachments, 1000 shares, 1000 series, 1000 topics, 500 tags) |
| 422 | `too_many_overview_pages` | a new overview page beyond 100 per topic (the review aside) ([`api/domain.md`](api/domain.md)) |
| 422 | `too_many_grants`, `too_many_follows` | a read grant / follow beyond 100 per space ([`api/spaces.md`](api/spaces.md)) |
| 422 | `too_many_feed_tokens` | a feed token beyond 20 per member ([`api/feeds.md`](api/feeds.md)) |
| 422 | `too_many_points` | a points write would take a series past 1 000 000 points ([`api/series.md`](api/series.md)) |
| 422 | `oidc_discovery_failed` | the new issuer did not answer OIDC discovery as itself (cause logged) |
| 422 | `smtp_not_configured`, `smtp_failed`, `no_email` | test mail: no SMTP; delivery or settings failed, or the SMTP host was refused (cause logged); the caller has no e-mail verified by the provider |
| 429 | `too_many_requests` | a digest feed past its token's rate limit, with `Retry-After` ([`api/feeds.md`](api/feeds.md)) |
| 502 | `download_failed` | `POST /api/attachments/from-url`: the server failed, timed out or the connection broke (cause logged) |
| 502 | `media_unavailable` | `GET /api/media/{key}`: the image's server failed, timed out, was refused by the egress rule, answered over 5 MiB or not a raster image (cause logged, never sent) |
| 503 | `unavailable` | the database is down; a database statement ran past 30 s (`statement_timeout`); the request took longer than 2 minutes (every route but the attachment uploads, which have their own limits); a provider's discovery failed at login; a space's stored secret cannot be decrypted (`ANALYSIS__SECRET_KEY` lost or changed: ERROR log naming the space and field, never the value — re-enter the secret, see Recovery in `architecture.md`) |
| 503 | `pdf_unavailable` | a share PDF or export: no PDF service configured (`ANALYSIS__MDCAST_URL`), no render slot within 10 s, or mdcast failed (cause logged, never sent) |
| 503 | `render_busy` | a share create / refresh or export: a chart / mermaid block failed for a moment (renderer busy or timed out, the database down) and is not frozen as an error; retry ([`api/series.md`](api/series.md#shares-and-pdfs)) |
| 503 | `busy` | a transient database conflict (deadlock, serialization failure) between concurrent writes; no attachment upload slot free within 30 s (3 per process, 2 per space), or no extraction slot within 10 s; retry |

C0 control characters other than `\t` / `\n` (Postgres cannot store `\0`) are dropped from every JSON body
string and key (`\r` → `\n`) and every query parameter before validation: such a write succeeds without them.

## Routes

Minimum role: `—` none, `user` a logged-in session of this space (member or not). Space routes resolve the
space from the host and answer, in this order: base host → 404, no caller → 401, no such space or no role in
it → 404, role below the minimum → 403. API tokens act with their own role on the routes marked `token ok`;
on the others they get 403 (after the 401 / 404 checks).

| Route | Host | Minimum | Notes |
|---|---|---|---|
| `GET /api/context` | any | — | base: `{kind, build}`; space: `{kind, build, user?, space?, role?}`; `build` = `{version, commit, built_at}` (the deployed build: crate version, full commit SHA, UTC build date `YYYY-MM-DD`; the last two `dev` in a build without the image's build args); `space` (`{slug, name, managed_by_idp, mcp_remove_tools, mcp_output_schemas, visibility, indexable, description, share_news}`) / `role` only for members |
| `GET /api/directory` | base | — | the public spaces (phase 11, [`api/spaces.md`](api/spaces.md)) |
| `GET /api/me` | space | user | `{id, email, name}` |
| `GET /api/auth/login`, `GET /api/auth/callback` | space | — | see Login |
| `POST /api/auth/logout` | space | — | `204` |
| `POST /api/invitations/{token}/accept` | space | user | `{space, role, url}`; unknown / used / expired / of another space, or its creator no longer holds its role → 404; `idp` mode → 409 `managed_by_idp` (stays pending) |
| `PUT /api/space` | space | admin, no token | `{name?, mcp_remove_tools?, mcp_output_schemas?}`, a merge ([`api/domain.md`](api/domain.md#merge-writes)): `name` 1–100 chars (`null` → `422 required`), `mcp_remove_tools` (default `false`, `null` resets it): whether the MCP server lists and allows its `remove_*` tools — REST deletes do not depend on it; `mcp_output_schemas` (default `false`, `null` resets it): whether the MCP `tools/list` carries each tool's `outputSchema` → `{slug, name, managed_by_idp, mcp_remove_tools, mcp_output_schemas}`. People only: an agent's token cannot switch on its own remove tools |
| `DELETE /api/space` | space | owner, no token | `{slug}` must repeat the slug (`422 mismatch`); deletes everything in it |
| `GET /api/space/manifest` | space | viewer, token ok | the web app manifest of the installable SPA (`application/manifest+json`, `Cache-Control: private, no-cache`): `{id: "/", name, short_name, start_url: "/today", scope: "/", display: "standalone", background_color, theme_color, icons}`, `name` = `short_name` = the space's name ([`plan/digests.md` → E](plan/digests.md#e--installable-app-pwa)) |
| `GET /api/space/settings` | space | owner, no token | `{oidc: {issuer, client_id, client_secret_set, redirect_uri}, smtp: {smtp_set, from}, access: {mode, default_role, allowed_email_domains}}` — never a secret |
| `PUT /api/space/settings/oidc` | space | owner, no token | `{issuer, client_id, client_secret?}` (omitted / empty secret = keep); issuer and discovery endpoints per the SSRF rule above; saved only after discovery succeeds (`422 oidc_discovery_failed`) → settings. A changed issuer deletes the sessions of the old issuer's users, the caller's own too |
| `PUT /api/space/settings/smtp` | space | owner, no token | `{url?, from}`: `smtp://` / `smtps://` URL (omitted = keep; `required` when none is stored), sender mailbox → settings |
| `DELETE /api/space/settings/smtp` | space | owner, no token | `204`; links are only shown from then on |
| `POST /api/space/settings/smtp/test` | space | owner, no token | `204`: a test mail to the caller's e-mail (only a verified one, else `422 no_email`), sent synchronously |
| `PUT /api/space/settings/access` | space | owner, no token | `{mode: invite_only\|open\|idp, default_role: viewer\|editor, allowed_email_domains: [..]}` (≤ 50 DNS names, lowercased, deduplicated) → settings; applies from each user's next login |
| `GET /api/space/connector-keys` | space | editor, token ok | which keyed series providers have a key; admins also `last4`, `set_at`, `set_by` — never the key ([`api/series.md`](api/series.md#connectors)) |
| `PUT /api/space/connector-keys/{provider}` | space | admin, no token | `{key}` → stored encrypted; the series failed for the key are due at once |
| `DELETE /api/space/connector-keys/{provider}` | space | admin, no token | `204`; none stored → 404 |
| `GET /api/members` | space | viewer, token ok | `[{user_id, email, email_verified, name, role, joined_at}]` (users with a role) |
| `PUT /api/members/{user_id}` | space | admin, no token | `{role}`; see rules; `idp` mode → 409 `managed_by_idp` |
| `DELETE /api/members/{user_id}` | space | viewer, no token | own id = leave; others need admin; deletes the user (and their sessions); `idp` mode → 409 |
| `GET /api/invitations` | space | admin, no token | pending (unexpired) only, never the link |
| `POST /api/invitations` | space | admin, no token | `{email, role}` → `201 {invitation, url}`; `idp` mode → 409 `managed_by_idp` |
| `DELETE /api/invitations/{id}` | space | admin, no token | `204` |
| `GET /api/tokens` | space | admin, no token | `[{id, name, role, prefix, created_at, last_used_at, created_by: {id, name, email, last_login_at} \| null}]` (`null`: the creator's user was deleted) |
| `POST /api/tokens` | space | admin, no token | `{name, role}` → `201 {token, secret}`; the secret is shown only here |
| `DELETE /api/tokens/{id}` | space | admin, no token | `204`; the token stops working at once |
| `GET /api/feed-tokens` | space | viewer, no token | your feed tokens, an admin's: all ([`api/feeds.md`](api/feeds.md)) |
| `POST /api/feed-tokens` | space | viewer, no token | `{name}` → `201 {token, secret, urls}`; the secret and the feed URLs are shown only here |
| `DELETE /api/feed-tokens/{id}` | space | viewer, no token | `204`: your own, an admin's any; else `404` |

An id of another space (member, invitation, token) is `404`, exactly like a nonexistent one.

The content routes (`/api/tags…`, `/api/topics…`, `/api/sources…`,
`/api/news…`, `/api/analyses…`, `/api/feeds…`, `/api/skills…`, `/api/series…`, `/api/work-queue`, `/api/search`) need `viewer` to read and
`editor` to write (`POST /api/feeds/{id}/poll`, `POST /api/news/{id}/refetch` and `POST
/api/sources/{domain}/refetch` included), API tokens allowed: see
[`api/domain.md`](api/domain.md), [`api/ingest.md`](api/ingest.md) and [`api/series.md`](api/series.md). `POST /api/render`
(charts and diagrams as SVG) needs `viewer`. Phase 11 ([`api/spaces.md`](api/spaces.md)): the trust routes
`/api/sharing…` need an owner's session (API tokens `403`), but `GET /api/sharing/follows` (viewer, tokens
ok); the reader routes `/api/shared/{space}/…` need `viewer` (tokens ok) and answer `404` for a space the
caller's space does not follow.

## Role rules

`viewer < editor < admin < owner`; a space has one or more owners.

- **Role change**: admin+; the new role is never above the actor's own; only owners change an owner or
  make one. Plus the last-owner rule.
- **Remove**: anyone may remove themself (leave); removing others needs admin+, removing an owner needs
  owner. Plus the last-owner rule.
- **Last owner**: demoting or removing the only owner (also the owner leaving) → `409 last_owner`. Member
  changes run in a transaction holding the space row's lock (`SELECT … FOR NO KEY UPDATE`) and re-read the actor's
  role under it, so concurrent changes cannot remove the last owner.
- **Invitation**: role ≤ the inviter's role (owners may invite owners). Accepting binds whoever accepts it;
  an existing member keeps the higher of their role and the invitation's. At accept the inviter must still
  be a member with at least the invitation's role, else `404` (the invitation is consumed). A new space
  gets its first owner through the CLI's pending owner grant (see Login; valid 7 days), not an invitation.
- **`idp` mode**: the IdP owns the roles. Role changes, removals (also leaving), invitation create and
  accept answer `409 managed_by_idp`; listing and revoking invitations still work. The last-owner rule does
  not apply to roles set at login.
- **API token**: role ≤ the creator's role and never `owner` (`422 owner_not_allowed`); created by people
  only.
- **No privilege outlives its grantor's role** (as far as the app knows it: in `idp` mode a role revoked at
  the IdP reaches a token only through its creator's next login or the 30-day rule above): in the role
  change's / removal's locked transaction, a demotion deletes the member's pending invitations and revokes
  their API tokens above the new role; a removal or leave deletes all of their pending invitations and API
  tokens, and their feed tokens (an `idp` login without a role too; [`api/feeds.md`](api/feeds.md)).

## Invitations and e-mail

A single-use token (256 bits, only the digest stored), valid 7 days; accepting deletes it. The accept page
is the SPA route `/invite/{token}` on the **space host**: the invitee logs in through that space's provider
(`return_to=/invite/{token}`), then accepts. With the space's SMTP configured the link is e-mailed (one
bilingual cs + en message) from a spawned task; a failure is logged and the link is still returned to the
inviter. The SMTP URL is decrypted and a transport built per send, so a settings change applies at once.
