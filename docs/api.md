# Analysis — HTTP API reference

Routes under `/api`, JSON only. The OpenAPI document (`GET /api/openapi.json`, `analysis openapi`) is the
machine-readable source; this page explains the access model the document cannot express. Module layout
and configuration: [`architecture.md`](architecture.md).

## Hosts

`ANALYSIS__PUBLIC_URL`'s host is the **base host** (a static landing page; its only application route is
`GET /api/context` → `{"kind":"base"}`; it ignores any credential); `{slug}.{base}` is a **space host**, where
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
| Session | cookie `analysis_session` (opaque, 256 bits; only its SHA-256 is stored), host-only | its own space host only |
| API token | `Authorization: Bearer an_{8 chars}_{40 chars}` (only its SHA-256 is stored) | its own space host only |

- A user belongs to one space: identity = `(space_id, issuer, sub)` of that space's provider; the role is on
  the user row (`null`: logged in, no access).
- Session cookie: `Path=/; HttpOnly; SameSite=Lax; Max-Age=…`, no `Domain` (host-only), plus `Secure` when
  `PUBLIC_URL` is https. The lifetime slides: a request more than 5 minutes after the last recorded one moves
  `last_seen_at` and the expiry 30 days ahead and re-sets the cookie. In `idp` mode a session ends 24 h after
  its login, however it is used (also one created before the switch to `idp`). A session cookie sent to
  another space's host is no session there.
- API tokens are for content access (MCP / agents): every member, invitation, token and settings management
  route and space rename / delete answer a token `403 forbidden`, whatever its role. Only people manage.
- With an `Authorization` header the cookie is ignored. A Bearer token that is malformed, unknown, revoked or
  of another space → `401 unauthenticated`. Token use updates `last_used_at` at most every 5 minutes.
- **CSRF**: a mutating request (anything but `GET` / `HEAD` / `OPTIONS`) authenticated by the session cookie
  must carry `Origin` equal to the request's own space origin (scheme + host + port), else `403 forbidden`.
  Bearer requests skip the check (no ambient credential).
- Every response (API and SPA) carries `X-Frame-Options: DENY`, `Content-Security-Policy: frame-ancestors
  'none'`, `X-Content-Type-Options: nosniff` and `Referrer-Policy: same-origin`.

### Login (OIDC authorization code + PKCE, on the space host)

1. `GET /api/auth/login?return_to=<path>` on the space host (unknown space → 404). `return_to` must be a path
   (`/…`, not `//…`), resolved on the same space host, else `422 validation` (`fields.return_to`). The server
   stores state, the space, nonce and the PKCE verifier in `login_states` (10 minutes), sets the cookie
   `analysis_login` = state (host-only, `Path=/api/auth/callback; Max-Age=600; HttpOnly; SameSite=Lax`,
   `Secure` on https) and answers `303` to the space provider's authorization endpoint (from its discovery;
   `503 unavailable` when that fails). The redirect URI is `{space origin}/api/auth/callback`.
2. The provider redirects to `GET {space origin}/api/auth/callback?code&state`. The `analysis_login` cookie
   must equal `state` (constant-time), checked before anything else, so a callback from another browser
   (login CSRF) fails without consuming the pending login. Then the state row of **this** space is consumed
   (single use; a state started on another space is not found and stays pending there); the code is
   exchanged (client_secret_basic, or client_secret_post when the provider offers only that) with the
   verifier; the ID token is verified against the provider's JWKS (asymmetric algorithms only; an unknown
   `kid` refetches the JWKS once; issuer, audience = client id, `azp` = client id when present and required
   with several audiences, `exp`, `nbf`, nonce). The user `(space, issuer, sub)` is created or its e-mail,
   `email_verified` (false when absent) and name updated; then, in the same transaction:
   - a pending **owner grant** of the space for the token's e-mail, if the e-mail is verified, is consumed and
     makes the user owner;
   - else the **access policy** applies: `invite_only` — nothing (no role → the SPA's no-access page);
     `open` — a user without a role gets `default_role`, when `allowed_email_domains` is empty or the e-mail
     is verified and its domain (exact, case-insensitive) is listed; `idp` — the role becomes the claim
     `roles` (array or string): `viewer` / `editor` / `admin` / `owner` exact, others ignored, highest wins.
     In `idp` mode a lower role drops the user's grants above it (as a demotion below) and no role also
     deletes all their sessions and API tokens; the last-owner rule does not apply.

   A session is created and the browser sent (`303`) to `return_to` with the session cookie.
3. Any failure (missing / different login cookie, unknown / expired / reused state, provider error, PKCE,
   signature, claims) → `303` to `{space origin}/?login=failed`, no session cookie; the cause is logged at
   WARN (a provider's `error` text escaped and cut to 100 chars). Success and failure both clear
   `analysis_login`.

Rate limiting of `/api/auth/*` is a deployment concern (Traefik middleware, phase 7).

`POST /api/auth/logout` (space host) deletes the session and clears the cookie (`204`).

## Errors

| Status | `code` | When |
|---|---|---|
| 400 | `bad_request` | body is not the expected JSON |
| 401 | `unauthenticated` | no valid session / token where one is needed |
| 403 | `forbidden` | role too low, a role rule, or a failed CSRF check |
| 404 | `not_found` | unknown host or route; also **a space the caller is not a member of** — identical to a space that does not exist |
| 409 | `last_owner` | the change would leave the space without an owner |
| 409 | `managed_by_idp` | member / invitation change in a space whose roles come from the IdP (`idp` mode) |
| 422 | `validation` | `fields: {field: reason}` (`required`, `too_long`, `invalid`, `mismatch`, `owner_not_allowed`) |
| 422 | `oidc_discovery_failed` | the new issuer did not answer OIDC discovery as itself (cause logged) |
| 422 | `smtp_not_configured`, `smtp_failed`, `no_email` | test mail: no SMTP; delivery or settings failed (cause logged); the caller has no e-mail |

## Routes

Minimum role: `—` none, `user` a logged-in session of this space (member or not). Space routes resolve the
space from the host and answer, in this order: base host → 404, no caller → 401, no such space or no role in
it → 404, role below the minimum → 403. API tokens act with their own role on the routes marked `token ok`;
on the others they get 403 (after the 401 / 404 checks).

| Route | Host | Minimum | Notes |
|---|---|---|---|
| `GET /api/context` | any | — | base: `{kind}`; space: `{kind, user?, space?, role?}`, `space` (`{slug, name, managed_by_idp}`) / `role` only for members |
| `GET /api/me` | space | user | `{id, email, name}` |
| `GET /api/auth/login`, `GET /api/auth/callback` | space | — | see Login |
| `POST /api/auth/logout` | space | — | `204` |
| `POST /api/invitations/{token}/accept` | space | user | `{space, role, url}`; unknown / used / expired / of another space, or its creator no longer holds its role → 404; `idp` mode → 409 `managed_by_idp` (stays pending) |
| `PUT /api/space` | space | admin, no token | `{name}` (1–100 chars) → `{slug, name, managed_by_idp}` |
| `DELETE /api/space` | space | owner, no token | `{slug}` must repeat the slug (`422 mismatch`); deletes everything in it |
| `GET /api/space/settings` | space | owner, no token | `{oidc: {issuer, client_id, client_secret_set, redirect_uri}, smtp: {smtp_set, from}, access: {mode, default_role, allowed_email_domains}}` — never a secret |
| `PUT /api/space/settings/oidc` | space | owner, no token | `{issuer, client_id, client_secret?}` (omitted / empty secret = keep); issuer https (http only on loopback); saved only after discovery succeeds (`422 oidc_discovery_failed`) → settings |
| `PUT /api/space/settings/smtp` | space | owner, no token | `{url?, from}`: `smtp://` / `smtps://` URL (omitted = keep; `required` when none is stored), sender mailbox → settings |
| `DELETE /api/space/settings/smtp` | space | owner, no token | `204`; links are only shown from then on |
| `POST /api/space/settings/smtp/test` | space | owner, no token | `204`: a test mail to the caller's e-mail, sent synchronously |
| `PUT /api/space/settings/access` | space | owner, no token | `{mode: invite_only\|open\|idp, default_role: viewer\|editor, allowed_email_domains: [..]}` (≤ 50 DNS names, lowercased, deduplicated) → settings; applies from each user's next login |
| `GET /api/members` | space | viewer, token ok | `[{user_id, email, email_verified, name, role, joined_at}]` (users with a role) |
| `PUT /api/members/{user_id}` | space | admin, no token | `{role}`; see rules; `idp` mode → 409 `managed_by_idp` |
| `DELETE /api/members/{user_id}` | space | viewer, no token | own id = leave; others need admin; deletes the user (and their sessions); `idp` mode → 409 |
| `GET /api/invitations` | space | admin, no token | pending (unexpired) only, never the link |
| `POST /api/invitations` | space | admin, no token | `{email, role}` → `201 {invitation, url}`; `idp` mode → 409 `managed_by_idp` |
| `DELETE /api/invitations/{id}` | space | admin, no token | `204` |
| `GET /api/tokens` | space | admin, no token | `[{id, name, role, prefix, created_at, last_used_at}]` |
| `POST /api/tokens` | space | admin, no token | `{name, role}` → `201 {token, secret}`; the secret is shown only here |
| `DELETE /api/tokens/{id}` | space | admin, no token | `204`; the token stops working at once |

An id of another space (member, invitation, token) is `404`, exactly like a nonexistent one.

## Role rules

`viewer < editor < admin < owner`; a space has one or more owners.

- **Role change**: admin+; the new role is never above the actor's own; only owners change an owner or
  make one. Plus the last-owner rule.
- **Remove**: anyone may remove themself (leave); removing others needs admin+, removing an owner needs
  owner. Plus the last-owner rule.
- **Last owner**: demoting or removing the only owner (also the owner leaving) → `409 last_owner`. Member
  changes run in a transaction holding the space row's lock (`SELECT … FOR UPDATE`) and re-read the actor's
  role under it, so concurrent changes cannot remove the last owner.
- **Invitation**: role ≤ the inviter's role (owners may invite owners). Accepting binds whoever accepts it;
  an existing member keeps the higher of their role and the invitation's. At accept the inviter must still
  be a member with at least the invitation's role, else `404` (the invitation is consumed). A new space
  gets its first owner through the CLI's pending owner grant (see Login), not an invitation.
- **`idp` mode**: the IdP owns the roles. Role changes, removals (also leaving), invitation create and
  accept answer `409 managed_by_idp`; listing and revoking invitations still work. The last-owner rule does
  not apply to roles set at login.
- **API token**: role ≤ the creator's role and never `owner` (`422 owner_not_allowed`); created by people
  only.
- **No privilege outlives its grantor's role**: in the role change's / removal's locked transaction, a
  demotion deletes the member's pending invitations and revokes their API tokens above the new role; a
  removal or leave deletes all of their pending invitations and API tokens.

## Invitations and e-mail

A single-use token (256 bits, only the digest stored), valid 7 days; accepting deletes it. The accept page
is the SPA route `/invite/{token}` on the **space host**: the invitee logs in through that space's provider
(`return_to=/invite/{token}`), then accepts. With the space's SMTP configured the link is e-mailed (one
bilingual cs + en message) from a spawned task; a failure is logged and the link is still returned to the
inviter. The SMTP URL is decrypted and a transport built per send, so a settings change applies at once.
