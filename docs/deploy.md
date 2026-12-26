# Analysis — deployment runbook

Two instances on the Sourcelab k8s cluster, namespace `sites`, Argo CD project `sourcelab`, both from the
public image `ghcr.io/xmiksay/analysis` (no pull Secret):

| | prod | test |
|---|---|---|
| Base host | `https://analysis.sourcelab.cz` | `https://analysis.sc-l.eu` |
| Spaces | `https://{slug}.analysis.sourcelab.cz` | `https://{slug}.analysis.sc-l.eu` |
| Image tags (Image Updater) | semver `X.Y.Z`, from a git tag `vX.Y.Z` | newest `master-<YYYYMMDDHHmmss>` (`allowTags: regexp:^master-\d{14}$`), every green push to master |
| Argo CD Application / Helm release | `analysis` | `analysis-test` |
| Database (role = database) | `analysis`, NAS backup | `analysis_test`, no backup (disposable) |
| Secret / ConfigMap | `analysis-env` / `analysis` | `analysis-test-env` / `analysis-test` |
| Blob storage (Garage bucket, phase 8) | `analysis` | `analysis-test` |
| Certificate (base host + every space) | `wildcard-analysis.sourcelab.cz` (acme_dns, DNS-01) | `wildcard-analysis.sc-l.eu` (acme_dns, DNS-01) |
| DNS zone | sourcelab.cz (web4u) | sc-l.eu (web4u) |

One DNS-01 wildcard certificate per instance covers the base host and every space (apex + `*.<host>`, the
chart's `wildcardSecret`): a new space needs no deploy change and no DNS change ([A space](#a-space)).
The details: [Certificates and DNS](#certificates-and-dns).

Where each piece lives:

- **Sourcelab/deploy**: chart `analysis` (Deployment `Recreate`, one replica — `serve` migrates at start;
  Service; an Ingress for the base host and one pair for every space, `/` and `/api/auth` of `*.<host>`,
  all on the instance's wildcard Secret; the Traefik `RateLimit` middleware on `/api/auth/*`: average 10 per
  minute, burst 20, per client IP; phase 9: another on the base host's `/s/` — the public shares, their
  images included —: average 60 per minute, burst 30, per client IP; phase 11: the base host's `/p/` —
  the public spaces' pages, their sitemap, drawings and images ([`api/spaces.md`](api/spaces.md)) — needs
  the same Ingress path with the same middleware (60 per minute, burst 30, per client IP; the deploy repo
  change is made separately)) and the two Applications (`apps/sites/analysis.yaml`) with their Image
  Updater annotations.
- **Sourcelab/ansible**: the Postgres roles + databases in `inventory/group_vars/pg` (`make dbhosts`; NAS
  dump only for prod); role `analysis` (`make services SERVICE=analysis`): per release the Secret
  `<release>-env` and ConfigMap `<release>`; role `acme_dns`: the Certificates `wildcard-analysis.sourcelab.cz`
  and `wildcard-analysis.sc-l.eu` in `sites` (`apex: true`, the shared acme-dns account).

The Secret / ConfigMap keys ([`architecture.md`](architecture.md) → Configuration has every variable):

| Key | Where | Value |
|---|---|---|
| `ANALYSIS__DATABASE_URL` | Secret | `postgres://<role>:<password>@postgres.services.svc.cluster.local:5432/<database>?sslmode=require` — through PgBouncer (transaction pooling, snakeoil cert: `require` encrypts without verifying) |
| `ANALYSIS__SECRET_KEY` | Secret | 32 random bytes, base64; **permanent** — it encrypts the spaces' OIDC client secrets and SMTP URLs, a new one makes them unreadable |
| `ANALYSIS__PUBLIC_URL` | ConfigMap | `https://analysis.sourcelab.cz` / `https://analysis.sc-l.eu` |
| `RUST_LOG` | ConfigMap | e.g. `analysis=info,tower_http=info,sea_orm_migration=info` |
| `ANALYSIS__STORAGE_KIND` | ConfigMap | `s3` (phase 8: the blob storage; unset = none, `images: store` then proxies) |
| `ANALYSIS__S3__ENDPOINT` | ConfigMap | `http://garage.services.svc.cluster.local:3900` (Garage, in-cluster) |
| `ANALYSIS__S3__BUCKET` | ConfigMap | `analysis` / `analysis-test` |
| `ANALYSIS__S3__REGION` | ConfigMap | `garage` |
| `ANALYSIS__S3__PATH_STYLE` | ConfigMap | `true` |
| `ANALYSIS__S3__ACCESS_KEY_ID` | Secret | the Garage key of the instance's bucket (as invoiceapp: one key per bucket, read + write) |
| `ANALYSIS__S3__SECRET_ACCESS_KEY` | Secret | its secret |
| `ANALYSIS__TEMP_DIR` | — | unset (= `/tmp`, the `emptyDir` below); set it only if the volume is mounted elsewhere |
| `ANALYSIS__MDCAST_URL` | ConfigMap | `http://mdcast.services` (phase 9: share PDFs and exports; in-cluster — the egress rule does not apply to it; unset = PDFs answer `503 pdf_unavailable`) |
| `ANALYSIS__MDCAST_TOKEN` | Secret | mdcast-server's Bearer token (as invoiceapp's) |
| `ANALYSIS__MDCAST_CONCURRENCY` | — | unset (= 4 member renders at once per pod, + 2 for anonymous share downloads) |
| `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` | — | **unset**: it would let space members point OIDC, SMTP or feeds at in-cluster addresses |

PgBouncer works because the app keeps no session state: migrations run in one transaction under a
transaction advisory lock ([`architecture/data.md`](architecture/data.md) → Database), every other write is
a transaction of its own, no session `SET` (only the migration run's `SET LOCAL lock_timeout`), `LISTEN`, temp
tables or cursors. The cluster's PgBouncer config (`roles/pgbouncer/templates/pgbouncer.ini.j2` in the ansible
repo) carries the two settings sqlx needs:

- `max_prepared_statements` (PgBouncer ≥ 1.21): tracks sqlx's named prepared statements across server
  connections;
- `ignore_startup_parameters = extra_float_digits`: sqlx sends `extra_float_digits` in its startup packet,
  which PgBouncer otherwise rejects (`unsupported startup parameter`) — no connection would open.
- `track_extra_parameters = statement_timeout` (PgBouncer ≥ 1.20): the server's pool sends
  `options=-c statement_timeout=30s` in its startup packet (`db::STATEMENT_TIMEOUT`,
  [`architecture/data.md`](architecture/data.md#database)); PgBouncer rejects a parameter it does not track
  inside `options` — **set this before deploying a release with the statement timeout**, or no connection
  opens. Tracked, it is set on whichever server connection serves the client (transaction pooling).

Limits of the server itself (`src/server.rs`): a request's headers within 30 s (also the idle keep-alive
limit; Traefik's backend connections reconnect), a request within 2 minutes (attachment uploads excepted:
their slot, body and extraction timeouts bound them), a statement within 30 s. The anonymous routes (`/s/`,
`/p/`, `/feeds/`, `/api/auth/login`) share the pool of 10 with everything else, bounded by these timeouts
and the ingress rate limits above (no separate pool share).

It keeps at most 5 server connections per database (`max_db_connections`); the app's pool (10) and the
migration connection queue there.

## Blob storage (phase 8)

Per instance, like invoiceapp's: a Garage bucket (`analysis` / `analysis-test`) and a key allowed to read
and write it (`garage bucket create …`, `garage key create …`, `garage bucket allow --read --write …`); the
key id and secret go into the Secret `<release>-env`, the endpoint, bucket, region and path style into the
ConfigMap `<release>` (ansible role `analysis`, table above), then `make services SERVICE=analysis` and
restart the Deployment. Without the keys the instance runs without storage (`store` sources proxy; their
queued images are stored once the storage is configured; attachments answer `409 storage_not_configured`,
PDF articles fail). Bucket contents are only `{space_id}/blobs/…` (article images, attachments and their
figures): the GC deletes what no row holds; a space delete leaves its objects to the next daily run.

The image carries `libpdfium.so` (bblanchon/pdfium-binaries `chromium/8125`, checksum pinned in the
Dockerfile) in `/usr/local/lib` for the PDF extraction: nothing to configure.

**Temp directory.** The extraction writes a temporary copy of each PDF (≤ 50 MiB) to
`ANALYSIS__TEMP_DIR` (default: the system temp directory, `TMPDIR` or `/tmp`). The root filesystem is
read-only, so the chart must mount an `emptyDir` at **`/tmp`** with **`sizeLimit: 256Mi`** (disk-backed:
no `medium: Memory`, which would count against the memory limit): 2 extractions × 50 MiB in use (a
timed-out one's child is killed and its file removed at once), the rest for copies a
killed process left behind — the start removes ours (`analysis-{uuid}.pdf`) older than 1 h. The start also
probe-writes the directory and logs an ERROR if it cannot (the server still starts); each PDF upload then
answers `503 unavailable` (nothing stored) and a fetched PDF article is retried after its lease.

**Memory.** Everything large is buffered whole, and a buffer of a 50 MiB body may grow to 64 MiB. The worst
case of one replica, all at once:

| What | At once | Each | Sum |
|---|---|---|---|
| uploads and `from-url` downloads (one slot pool) | 3 | ≤ 64 MiB | 192 MiB |
| article fetches of PDFs (the article slots) | 4 | ≤ 64 MiB | 256 MiB |
| PDF extractions: child processes in the pod's cgroup (`analysis extract-pdf`), each capped by `RLIMIT_AS` at 1 GiB (the binary and libpdfium, the file and pdfium's document, one page rendered at 2.5× — ≤ ~105 MB at the 2.1 M pt² page cap —, pdf2md's figures — all it emits, before our caps — and text; normal documents far less, a hostile one aborts at the cap); the server keeps the answer (normally a few MiB, at the figure caps ~500 MiB, held once: the figures are views of the read buffer) | 2 | ≤ 1 GiB | 2 GiB |
| mermaid diagrams: child processes in the pod's cgroup, each capped by `RLIMIT_AS` (`ANALYSIS__MERMAID_MEMORY_MB`, default 512; normal diagrams ~20 MB, a hostile one is killed at the cap) | 2 | ≤ 512 MiB | 1 GiB |
| the rest: runtime, DB pool, HTML article conversions (4 × ≤ 5 MiB input), the image store / proxy | | | ~100 MiB |
| **total** | | | **≈ 3.5 GiB** |

So the pod's memory limit should be **3.5Gi** (request 256Mi), or **3Gi** with
`ANALYSIS__MERMAID_MEMORY_MB=256` (the mermaid share halves; still ample for real diagrams): the chart's
current 512Mi limit is too low for the worst case — raise it in Sourcelab/deploy. Both child kinds are hard
caps, not estimates: a hostile PDF or diagram ends as a failed extraction / render, not an OOM kill of the
server. A timed-out extraction's child is killed at 60 s (WARN `PDF extraction timed out: child killed`) and
its slot frees at once. If the pod is OOM-killed anyway (a limit below this table), a fetched PDF article in
flight is claimed again after its 10-minute lease, at most 3 times in all; then it fails with `processing
interrupted` until someone refetches it (or its domain).

## First deploy

The steps 1–7 are those of the [Sourcelab/ansible README](https://git.sc-l.eu/Sourcelab/ansible) (section
`analysis`, First install), in the same order and with the same targets; steps 1–5 run in Sourcelab/ansible.
The DNS records and the acme-dns Certificates ([Certificates and DNS](#certificates-and-dns)) come before
step 7.

1. `make pg-password-new ROLE=analysis` and `make pg-password-new ROLE=analysis_test`.
2. `make analysis-secret-key ENV=prod` and `make analysis-secret-key ENV=test` (refuses to replace an
   existing key).
3. `make dbhosts` — the roles and databases of `inventory/group_vars/pg` on the db server.
4. `make services SERVICE=analysis` — Secrets and ConfigMaps; no Deployment yet, nothing to roll. The first
   run after Argo has created the Deployments (step 7) adds the `checksum/settings` annotation: one rolling
   restart per instance.
5. `make argocd-github-hooks` — GHCR package pushes of xmiksay/analysis → Image Updater.
6. **Release** (prod only): with `Cargo.toml`'s version `0.1.0` on master, tag and push `v0.1.0` here. The
   `Docker` workflow runs the CI gate, checks that the tag equals the crate version, is on master and `:0.1.0` is not in GHCR yet, then
   publishes `ghcr.io/xmiksay/analysis:0.1.0` and `:latest`. The test instance needs no tag: any green push
   to master publishes `:master` and `:master-<YYYYMMDDHHmmss>`.
7. **Deploy**: merge Sourcelab/deploy `feat/analysis` (chart `analysis`, the Applications `analysis` and
   `analysis-test`, their ImageUpdaters, the project); Argo CD syncs, Image Updater pins the newest allowed
   tag. The pod migrates the empty database at start (`kubectl -n sites logs deploy/analysis` shows
   `Applying migration …`).
8. **Verify** (per instance; `analysis.sc-l.eu` for test):
   ```sh
   curl -fsS https://analysis.sourcelab.cz/api/live     # 200, process up
   curl -fsS https://analysis.sourcelab.cz/api/health   # 200, database reachable
   ```
   then create the first space (below), open it and log in; check that the space host is served by the
   wildcard (`curl -vI https://<slug>.analysis.sourcelab.cz 2>&1 | grep -E 'subject|subjectAltName'` names
   `*.analysis.sourcelab.cz`) and that about the 21st request in quick succession to
   `https://<slug>.analysis.sourcelab.cz/api/auth/login` answers `429`.

## A space

Every space logs in through its own OIDC provider. In oauth.cz (prod spaces; test.oauth.cz suits the test
instance) create a client for it:

- redirect URI `https://{slug}.analysis.sourcelab.cz/api/auth/callback` (test:
  `https://{slug}.analysis.sc-l.eu/api/auth/callback`);
- scopes `openid email profile`;
- for the `idp` access mode: app roles `viewer` / `editor` / `admin` / `owner` and `id_token_roles=assigned`.

Then create the space in the running pod; the client secret goes over stdin, never as an argument (it would
land in the shell history and the process list):

```sh
read -rs SECRET    # paste the client secret, Enter
printf '%s\n' "$SECRET" | kubectl -n sites exec -i deploy/analysis -- analysis space create <slug> \
  --name "<name>" --owner-email <you@example.com> --oidc-issuer <issuer> \
  --oidc-client-id <client id> --oidc-client-secret-stdin
unset SECRET
```

(`deploy/analysis-test` for the test instance.)

The space is reachable at once: the wildcard Ingress pair and certificate already cover `{slug}.<host>`, no
deploy or DNS change.

`<issuer>` exactly as the provider's `/.well-known/openid-configuration` names it; the command checks that
document first. It prints the space URL. The first login whose ID token carries the owner e-mail
**verified** becomes the owner; SMTP and the access policy are then set on the space's settings page.

## Upgrade

- **prod**: bump `version` in `Cargo.toml` on master (through a PR), tag `vX.Y.Z` on master and push it. After
  the gate the image `X.Y.Z` is published, Image Updater picks it, the Deployment is recreated and migrates.
- **test**: merge to master; the green build publishes `master-<timestamp>`, Image Updater follows.

Which build runs is in every page's footer (`v{version} · {commit} · {date}`, also `GET /api/context` → `build`): `docker.yml` passes the Docker build args `ANALYSIS_BUILD_COMMIT` (the commit SHA) and `ANALYSIS_BUILD_DATE` (UTC date of the run), compiled into the binary; an image built without them shows `dev` (`make docker-build` sets both).

Migrations of a new version run inside one transaction before the server listens: if one fails, all of that
run's migrations roll back and the new pod crash-loops (readiness never passes) on the untouched old schema;
rolling the image back to the previous version restores service.

## Rollback

- **Failed migration**: nothing was applied (one transaction). Roll the image back (below), fix, release a new
  version.
- **Bad release without new migrations**: pin the previous image tag in the Application (Image Updater
  override / Helm value in Sourcelab/deploy) until a fixed version is tagged.
- **Bad release whose migrations ran**: migrations are forward-only once released (append-only, no `down` in
  production). An older binary against a newer schema is not supported; fix forward with a new release, or
  restore the database from the NAS dump taken before the upgrade and pin the old tag.

## Recovery (CLI via kubectl exec)

A space locked out (broken provider settings, no owner, wrong access policy) is recovered only from the CLI
([`architecture.md`](architecture.md#recovery-no-local-passwords-sso--cli-only) has the semantics); every
command runs pending migrations first, as `serve` does:

```sh
K='kubectl -n sites exec -i deploy/analysis --'       # deploy/analysis-test for the test instance
$K analysis space list
read -rs SECRET                                       # the client secret, not echoed nor kept in history
printf '%s\n' "$SECRET" | $K analysis space oidc set <slug> --issuer <issuer> --client-id <id> --client-secret-stdin
unset SECRET
$K analysis space owner add <slug> --email <email>    # next verified login with it (7 days) becomes owner
$K analysis space owner list <slug>
$K analysis space owner revoke <slug> --email <email>
$K analysis space mode set <slug> --mode invite-only|open|idp [--default-role viewer|editor] [--allowed-domain <d>]…
$K analysis space delete <slug> --yes                 # irreversible: the space and all its data
```

The blob GC runs once a day by itself (one replica: the `jobs` lease); by hand, e.g. after deleting a space
whose objects should go now — objects are deleted once they are 24 h old:

```sh
$K analysis gc --dry-run                              # counts only
$K analysis gc
```

An object the storage fails to delete is logged (`blob gc: delete an object`, with its key) and skipped; the
run deletes the rest, prints the failed count and `analysis gc` then exits non-zero.

`analysis migrate` (`$K analysis migrate`) applies pending migrations and exits; concurrent runs wait on the
schema's advisory lock, at most 5 minutes (`lock_timeout`), then fail with "another migration run of this schema
holds it".

## Certificates and DNS

DNS-01 through acme-dns (Sourcelab/ansible role `acme_dns`, the shared account, as invoiceapp.cz and
sc-l.eu): web4u has no DNS API, so each zone delegates its challenge name to acme-dns once by CNAME.

1. DNS at web4u, records of their own (a CNAME below `analysis` makes the name exist, and the zone wildcard
   then no longer covers `analysis` and `*.analysis`):

   | Zone | Name | Type | Target |
   |---|---|---|---|
   | sourcelab.cz | `_acme-challenge.analysis` | CNAME | `7ad37c41-dd43-4e7a-825b-d039b707dbf6.acme.mmik.cz.` (shared account) |
   | sourcelab.cz | `analysis`, `*.analysis` | CNAME | `sourcelab.cz.` |
   | sc-l.eu | `_acme-challenge.analysis` | CNAME | `7ad37c41-dd43-4e7a-825b-d039b707dbf6.acme.mmik.cz.` (shared account) |
   | sc-l.eu | `analysis`, `*.analysis` | CNAME | `k8s.sc-l.eu.` |

2. Sourcelab/ansible: the two `acme_dns_wildcards` entries (`analysis.<zone>`, namespace `sites`,
   `apex: true`), `make services SERVICE=acme-dns` — Certificates `sites/wildcard-analysis.sourcelab.cz` and
   `sites/wildcard-analysis.sc-l.eu` (apex + `*.`); wait until `kubectl -n sites get certificate` shows both
   `Ready`.
3. Sourcelab/deploy, per Application in `apps/sites/analysis.yaml`: `wildcardSecret: wildcard-<host>`, no
   `spaces`, no `baseSecret`. Merged before step 2 is `Ready`, every host loses TLS.

Check:

```sh
dig +short CNAME _acme-challenge.analysis.sourcelab.cz         # the acme.mmik.cz target
dig +short analysis.sc-l.eu; dig +short x.analysis.sc-l.eu     # the ingress
kubectl -n sites get certificate wildcard-analysis-sourcelab-cz wildcard-analysis-sc-l-eu
curl -vI https://analysis.sourcelab.cz 2>&1 | grep -E 'subject|subjectAltName'
```

Before the switch, certificates were HTTP-01 per host, each space slug listed in its
Application; the switch pruned those Ingresses and Certificates, their Secrets (`analysis.sourcelab.cz`,
`<slug>.<host>`) stay until deleted by hand.
