# Analysis — HTTP API reference

Routes under `/api`, JSON only. The OpenAPI document (`GET /api/openapi.json`, `analysis openapi`) is the
machine-readable source; this page explains the access model the document cannot express. Module layout
and configuration: [`architecture.md`](architecture.md).

## Hosts

`ANALYSIS__PUBLIC_URL`'s host is the **base host** (login, "my spaces", invitation accept); `{slug}.{base}`
is a **space host**. Hosts compare as `host[:port]`, lowercase, the scheme's default port dropped; the port
must equal `PUBLIC_URL`'s. Any other host — another domain, a deeper subdomain, an invalid or reserved
slug — gets `404 not_found` on every `/api` route except the probes (`/api/live`, `/api/health`,
`/api/openapi.json`), which answer on any host (k8s calls them by pod IP).

Local dev: browsers reject a cookie `Domain=localhost`, so the base URL is `http://analysis.localhost:5173`
(Vite, proxying `/api` to the backend with the original `Host`) and a space is
`http://{slug}.analysis.localhost:5173`.

## Authentication

| Credential | How | Valid on |
|---|---|---|
| Session | cookie `analysis_session` (opaque, 256 bits; only its SHA-256 is stored) | base host and every space host |
| API token | `Authorization: Bearer an_{8 chars}_{40 chars}` (only its SHA-256 is stored) | its own space host only |

- Session cookie: `Domain={base host}; Path=/; HttpOnly; SameSite=Lax; Max-Age=30 days`, plus `Secure`
  when `PUBLIC_URL` is https. The lifetime slides: a request more than 5 minutes after the last recorded
  one moves `last_seen_at` and the expiry 30 days ahead and re-sets the cookie.
- API tokens are for content access (MCP / agents): every member, invitation and token management route
  and space rename / delete answer a token `403 forbidden`, whatever its role. Only people manage.
- With an `Authorization` header the cookie is ignored. A Bearer token that is malformed, unknown,
  revoked, of another space or sent to the base host → `401 unauthenticated`. Token use updates
  `last_used_at` at most every 5 minutes.
- **CSRF**: a mutating request (anything but `GET` / `HEAD` / `OPTIONS`) authenticated by the session
  cookie must carry `Origin` equal to the base host's origin or the request's own space host's origin
  (scheme + host + port), else `403 forbidden`. Bearer requests skip the check (no ambient credential).
- Every response (API and SPA) carries `X-Frame-Options: DENY`, `Content-Security-Policy: frame-ancestors
  'none'`, `X-Content-Type-Options: nosniff` and `Referrer-Policy: same-origin`.

### Login (OIDC authorization code + PKCE)

1. `GET /api/auth/login?return_to=<url>` (base host). `return_to` must be a path on the base host or an
   absolute URL on the base host or a space host (same scheme and port, no credentials), else
   `422 validation` (`fields.return_to`). The server stores state, nonce and the PKCE verifier in
   `login_states` (10 minutes), sets the cookie `analysis_login` = state (host-only,
   `Path=/api/auth/callback; Max-Age=600; HttpOnly; SameSite=Lax`, `Secure` on https) and answers `303` to
   the provider's authorization endpoint (from discovery).
2. The provider redirects to `GET {PUBLIC_URL}/api/auth/callback?code&state`. The `analysis_login` cookie
   must equal `state` (constant-time), checked before anything else, so a callback from another browser
   (login CSRF) fails without consuming the pending login. Then the state row is consumed (single use);
   the code is exchanged (client_secret_basic, or client_secret_post when the provider offers only that)
   with the verifier; the ID token is verified against the provider's JWKS (asymmetric algorithms only;
   an unknown `kid` refetches the JWKS once; issuer, audience = client id, `azp` = client id when present
   and required with several audiences, `exp`, `nbf`, nonce). The user `(issuer, sub)` is created or its
   e-mail, `email_verified` (false when absent) and name updated, a session is created, `303` to
   `return_to` with the session cookie.
3. Any failure (missing / different login cookie, unknown / expired / reused state, provider error, PKCE,
   signature, claims) → `303` to `{base}/?login=failed`, no session cookie; the cause is logged at WARN (a
   provider's `error` text escaped and cut to 100 chars). Success and failure both clear `analysis_login`.

Rate limiting of `/api/auth/*` is a deployment concern (Traefik middleware, phase 7).

`POST /api/auth/logout` deletes the session and clears the cookie (`204`).

## Errors

| Status | `code` | When |
|---|---|---|
| 400 | `bad_request` | body is not the expected JSON |
| 401 | `unauthenticated` | no valid session / token where one is needed |
| 403 | `forbidden` | role too low, a role rule, or a failed CSRF check |
| 404 | `not_found` | unknown host or route; also **a space the caller is not a member of** — identical to a space that does not exist |
| 409 | `last_owner` | the change would leave the space without an owner |
| 422 | `validation` | `fields: {field: reason}` (`required`, `too_long`, `invalid`, `mismatch`, `owner_not_allowed`) |

## Routes

Minimum role: `—` none, `user` a logged-in session. Space routes resolve the space from the host and
answer, in this order: base host → 404, no caller → 401, no such space or not a member → 404, role below
the minimum → 403. API tokens act with their own role on the routes marked `token ok`; on the others they
get 403 (after the 401 / 404 checks).

| Route | Host | Minimum | Notes |
|---|---|---|---|
| `GET /api/context` | any | — | `{kind, base_url, user?, space?, role?}`; `space` / `role` only for members |
| `GET /api/me` | any | user | `{id, email, name}` |
| `GET /api/auth/login`, `GET /api/auth/callback` | base | — | see Login |
| `POST /api/auth/logout` | any | — | `204` |
| `GET /api/spaces` | base | user | `[{slug, name, role, url}]` |
| `POST /api/invitations/{token}/accept` | base | user | `{space, role, url}`; unknown / used / expired, or its creator no longer holds its role → 404 |
| `PUT /api/space` | space | admin, no token | `{name}` (1–100 chars) → `{slug, name}` |
| `DELETE /api/space` | space | owner, no token | `{slug}` must repeat the slug (`422 mismatch`); deletes everything in it |
| `GET /api/members` | space | viewer, token ok | `[{user_id, email, email_verified, name, role, joined_at}]` |
| `PUT /api/members/{user_id}` | space | admin, no token | `{role}`; see rules |
| `DELETE /api/members/{user_id}` | space | viewer, no token | own id = leave; others need admin; see rules |
| `GET /api/invitations` | space | admin, no token | pending (unexpired) only, never the link |
| `POST /api/invitations` | space | admin, no token | `{email, role}` → `201 {invitation, url}` |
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
  be a member with at least the invitation's role, else `404` (the invitation is consumed); the CLI's
  invitations (no inviter) stay valid. The CLI's owner invitation is how a new space gets its first owner.
- **API token**: role ≤ the creator's role and never `owner` (`422 owner_not_allowed`); created by people
  only.
- **No privilege outlives its grantor's role**: in the role change's / removal's locked transaction, a
  demotion deletes the member's pending invitations and revokes their API tokens above the new role; a
  removal or leave deletes all of their pending invitations and API tokens.

## Invitations and e-mail

A single-use token (256 bits, only the digest stored), valid 7 days; accepting deletes it. The accept page
is the SPA route `/invite/{token}` on the **base host**, so a not-yet member never needs the space host.
With SMTP configured the link is e-mailed (one bilingual cs + en message) from a spawned task; a failure is
logged and the link is still returned to the inviter.
