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
| Base host certificate | `analysis.sourcelab.cz` (cert-manager, HTTP-01) | `wildcard-sc-l.eu` (acme_dns, existing) |
| Space certificate | `{slug}.analysis.sourcelab.cz` (cert-manager, HTTP-01) | `{slug}.analysis.sc-l.eu` (cert-manager, HTTP-01) |
| DNS zone | sourcelab.cz | sc-l.eu (web4u) |

Certificates are issued per host over HTTP-01 for now: DNS-01 needs a `_acme-challenge` CNAME in the zones
at web4u, which cannot be edited at the moment. DNS needs no change: the zone wildcards already point
`analysis.<zone>` and `{slug}.analysis.<zone>` at the ingress. A space host gets its certificate only once
its slug is listed in the deploy repo ([A space](#a-space)); the switch to one DNS-01 wildcard later:
[DNS-01 wildcard](#dns-01-wildcard-later).

Where each piece lives:

- **Sourcelab/deploy**: chart `analysis` (Deployment `Recreate`, one replica — `serve` migrates at start;
  Service; an Ingress for the base host and, per slug in the Application's `spaces`, one for `/` and one
  for `/api/auth` of `{slug}.<host>`; the Traefik `RateLimit` middleware on `/api/auth/*`: average 10 per
  minute, burst 20, per client IP; phase 9: another on the base host's `/s/` — the public shares, their
  images included —: average 60 per minute, burst 30, per client IP) and the two Applications (`apps/sites/analysis.yaml`) with their Image
  Updater annotations.
- **Sourcelab/ansible**: the Postgres roles + databases in `inventory/group_vars/pg` (`make dbhosts`; NAS
  dump only for prod); role `analysis` (`make services SERVICE=analysis`): per release the Secret
  `<release>-env` and ConfigMap `<release>`; role `acme_dns`: `wildcard-sc-l.eu` in `sites` (test's base
  host).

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
timed-out one keeps its file until it ends, but also its slot, so never more than 2), the rest for copies a
killed process left behind — the start removes ours (`analysis-{uuid}.pdf`) older than 1 h. The start also
probe-writes the directory and logs an ERROR if it cannot (the server still starts); each extraction then
fails transiently and, after its second attempt, ends `failed` (`processing interrupted`).

**Memory.** Everything large is buffered whole, and a buffer of a 50 MiB body may grow to 64 MiB. The worst
case of one replica, all at once:

| What | At once | Each | Sum |
|---|---|---|---|
| uploads and `from-url` downloads (one slot pool) | 3 | ≤ 64 MiB | 192 MiB |
| article fetches of PDFs (the article slots) | 4 | ≤ 64 MiB | 256 MiB |
| PDF extractions: the file (≤ 50 MiB), pdfium's document, one page rendered at 2.5× (RGBA + its copy, ≤ ~105 MB at the 2.1 M pt² page cap), pdf2md's figures and text before our caps | 2 | ~200 MiB | 400 MiB |
| the rest: runtime, DB pool, HTML article conversions (4 × ≤ 5 MiB input), the image store / proxy | | | ~100 MiB |
| **total** | | | **≈ 950 MiB** |

So the pod's memory limit should be **1Gi** (request 256Mi): the chart's current 512Mi limit is too low
for the worst case — raise it in Sourcelab/deploy. A hostile PDF can still exceed the extraction's share
(huge embedded images, many rendered regions: pdf2md has no limits of its own,
[xmiksay/pdfparser#1](https://github.com/xmiksay/pdfparser/issues/1)). An OOM kill restarts the pod; the
PDF that caused it is claimed once more, then fails as `processing interrupted` instead of crash-looping.
A timed-out extraction cannot be cancelled either: it keeps its slot (WARN `a PDF extraction outlived its
timeout`, every minute, with the stuck and busy slot counts) until pdfium returns; a restart frees it.

## First deploy

The steps 1–7 are those of the [Sourcelab/ansible README](https://git.sc-l.eu/Sourcelab/ansible) (section
`analysis`, First install), in the same order and with the same targets; steps 1–5 run in Sourcelab/ansible.
No DNS step (see above).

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
   tag, cert-manager issues the prod base host's certificate (about a minute). The pod migrates the empty database at start (`kubectl -n sites logs deploy/analysis` shows
   `Applying migration …`).
8. **Verify** (per instance; `analysis.sc-l.eu` for test):
   ```sh
   curl -fsS https://analysis.sourcelab.cz/api/live     # 200, process up
   curl -fsS https://analysis.sourcelab.cz/api/health   # 200, database reachable
   ```
   then create the first space (below), open it and log in; check that the certificate of the space host is
   its own Let's Encrypt one (`curl -vI https://<slug>.analysis.sourcelab.cz 2>&1 | grep subject` names
   `<slug>.analysis.sourcelab.cz`) and that about the 21st request in quick succession to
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

Then make the host reachable: add the slug to `spaces` of its Application (`analysis` or `analysis-test`) in
Sourcelab/deploy `apps/sites/analysis.yaml` and merge. Argo CD renders the space's Ingresses and cert-manager
issues `{slug}.<host>` over HTTP-01; the space is reachable once that certificate is issued, about a minute
after the sync (`kubectl -n sites get certificate <slug>.<host>` shows `Ready`). The chart refuses a slug the
app would not accept. Until then the host answers with Traefik's default certificate and 404.

`<issuer>` exactly as the provider's `/.well-known/openid-configuration` names it; the command checks that
document first. It prints the space URL. The first login whose ID token carries the owner e-mail
**verified** becomes the owner; SMTP and the access policy are then set on the space's settings page.

## Upgrade

- **prod**: bump `version` in `Cargo.toml` on master (through a PR), tag `vX.Y.Z` on master and push it. After
  the gate the image `X.Y.Z` is published, Image Updater picks it, the Deployment is recreated and migrates.
- **test**: merge to master; the green build publishes `master-<timestamp>`, Image Updater follows.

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

`analysis migrate` (`$K analysis migrate`) applies pending migrations and exits; concurrent runs wait on the
schema's advisory lock, at most 5 minutes (`lock_timeout`), then fail with "another migration run of this schema
holds it".

## DNS-01 wildcard (later)

Once the zones at web4u can be edited again, one wildcard certificate per instance replaces the per-host ones,
and a new space then needs only the CLI:

1. DNS, per zone (sourcelab.cz, sc-l.eu): A + AAAA `analysis` and `*.analysis` → the ingress node as records
   of their own, and CNAME `_acme-challenge.analysis` → the shared acme-dns account's `<uuid>.acme.mmik.cz.`
   (the target of `_acme-challenge.invoiceapp.cz`). The own A/AAAA records come first: once a name below
   `analysis` exists, the zone wildcard no longer covers `analysis` and `*.analysis`.
2. Sourcelab/ansible: the two entries back into `roles/acme_dns/defaults/main.yml` (the comment there),
   `make services SERVICE=acme-dns` — Certificates `sites/wildcard-analysis.sourcelab.cz` and
   `sites/wildcard-analysis.sc-l.eu` (apex + `*.`).
3. Sourcelab/deploy, per Application in `apps/sites/analysis.yaml`: `wildcardSecret: wildcard-<host>`,
   `spaces: []` and no `baseSecret` (`charts/analysis/values.yaml`); merge. The per-slug Ingresses (and their
   Certificates) are pruned; delete the leftover `<slug>.<host>` Secrets by hand.
