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
| Wildcard certificate (acme_dns, DNS-01) | `wildcard-analysis.sourcelab.cz` | `wildcard-analysis.sc-l.eu` |
| DNS zone | sourcelab.cz | sc-l.eu (web4u) |

Where each piece lives:

- **Sourcelab/deploy**: chart `analysis` (Deployment `Recreate`, one replica — `serve` migrates at start;
  Service; Ingresses for the base host and the space wildcard; the Traefik `RateLimit` middleware on
  `/api/auth/*`: average 10 per minute, burst 20, per client IP) and the two Applications with their
  Image Updater annotations.
- **Sourcelab/ansible**: the Postgres roles + databases in `inventory/group_vars/pg` (`make dbhosts`; NAS
  dump only for prod); role `analysis` (`make services SERVICE=analysis`): per release the Secret
  `<release>-env` and ConfigMap `<release>`; role `acme_dns`: the two wildcard certificates.

The Secret / ConfigMap keys ([`architecture.md`](architecture.md) → Configuration has every variable):

| Key | Where | Value |
|---|---|---|
| `ANALYSIS__DATABASE_URL` | Secret | `postgres://<role>:<password>@postgres.services.svc.cluster.local:5432/<database>?sslmode=require` — through PgBouncer (transaction pooling, snakeoil cert: `require` encrypts without verifying) |
| `ANALYSIS__SECRET_KEY` | Secret | 32 random bytes, base64; **permanent** — it encrypts the spaces' OIDC client secrets and SMTP URLs, a new one makes them unreadable |
| `ANALYSIS__PUBLIC_URL` | ConfigMap | `https://analysis.sourcelab.cz` / `https://analysis.sc-l.eu` |
| `RUST_LOG` | ConfigMap | e.g. `analysis=info,tower_http=info,sea_orm_migration=info` |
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

## First deploy

The steps 1–9 are those of the [Sourcelab/ansible README](https://git.sc-l.eu/Sourcelab/ansible) (section
`analysis`, First install), in the same order and with the same targets; steps 1–7 run in Sourcelab/ansible.

1. `make pg-password-new ROLE=analysis` and `make pg-password-new ROLE=analysis_test`.
2. `make analysis-secret-key ENV=prod` and `make analysis-secret-key ENV=test` (refuses to replace an
   existing key).
3. `make dbhosts` — the roles and databases of `inventory/group_vars/pg` on the db server.
4. **DNS** — records of their own (once `_acme-challenge.analysis` exists, a zone wildcard `*.sourcelab.cz` /
   `*.sc-l.eu` no longer covers the names below it):
   - sourcelab.cz: A + AAAA `analysis` and `*.analysis` → the ingress node; CNAME `_acme-challenge.analysis` →
     the acme-dns account's fulldomain `<uuid>.acme.mmik.cz.`
   - sc-l.eu (web4u): the same three records for `analysis.sc-l.eu`.

   The CNAME target is the shared acme-dns account's (the one `_acme-challenge.invoiceapp.cz` points to);
   `make acme-dns-register` prints it for a new account — see the ansible `docs/public-buckets.md` (acme-dns).
5. `make services SERVICE=acme-dns` — Certificates `sites/wildcard-analysis.sourcelab.cz` and
   `sites/wildcard-analysis.sc-l.eu` (DNS-01; needs the CNAMEs from step 4).
6. `make services SERVICE=analysis` — Secrets and ConfigMaps; no Deployment yet, nothing to roll. The first
   run after Argo has created the Deployments (step 9) adds the `checksum/settings` annotation: one rolling
   restart per instance.
7. `make argocd-github-hooks` — GHCR package pushes of xmiksay/analysis → Image Updater.
8. **Release** (prod only): with `Cargo.toml`'s version `0.1.0` on master, tag and push `v0.1.0` here. The
   `Docker` workflow runs the CI gate, checks that the tag equals the crate version, is on master and `:0.1.0` is not in GHCR yet, then
   publishes `ghcr.io/xmiksay/analysis:0.1.0` and `:latest`. The test instance needs no tag: any green push
   to master publishes `:master` and `:master-<YYYYMMDDHHmmss>`.
9. **Deploy**: merge Sourcelab/deploy `feat/analysis` (chart `analysis`, the Applications `analysis` and
   `analysis-test`, their ImageUpdaters, the project); Argo CD syncs, Image Updater pins the newest allowed
   tag. The pod migrates the empty database at start (`kubectl -n sites logs deploy/analysis` shows
   `Applying migration …`).
10. **Verify** (per instance; `analysis.sc-l.eu` for test):
    ```sh
    curl -fsS https://analysis.sourcelab.cz/api/live     # 200, process up
    curl -fsS https://analysis.sourcelab.cz/api/health   # 200, database reachable
    ```
    then create the first space (below), open it and log in; check that the certificate of a space host is the
    wildcard (`curl -vI https://<slug>.analysis.sourcelab.cz 2>&1 | grep subject`) and that about the 21st
    request in quick succession to `https://<slug>.analysis.sourcelab.cz/api/auth/login` answers `429`.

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

`analysis migrate` (`$K analysis migrate`) applies pending migrations and exits; concurrent runs wait on the
schema's advisory lock, at most 5 minutes (`lock_timeout`), then fail with "another migration run of this schema
holds it".
