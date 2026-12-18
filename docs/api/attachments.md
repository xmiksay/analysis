# Analysis — attachments API (phase 8)

Files of a space: uploaded, downloaded from a URL, or fetched as a news item's article (a PDF,
[`ingest.md`](ingest.md#pdf-articles)). Conventions (access, errors, isolation, lists, merge writes, tags) as
in [`domain.md`](domain.md); how the blobs are stored and collected: [`ingest.md`](ingest.md#blob-storage)
and [`../architecture/data.md`](../architecture/data.md#blobs-and-the-gc).

## The record

| Field | |
|---|---|
| `id` | uuid; records link it as `/attachments/{id}` ([`domain.md`](domain.md#links)) |
| `title` | 1–200 characters; default: the file name |
| `description` | markdown, ≤ 20 000 characters; its record links count (warnings, backlinks) |
| `filename` | the last path segment of the sent name (`/`, `\`), one line, ≤ 255 characters; a download: the URL's last segment, decoded (`download` when empty) |
| `content_type` | detected from the **bytes**, never taken from the client or the server: `application/pdf` (`%PDF-`), `image/png` / `jpeg` / `gif` / `webp` / `avif`, `application/zip`, `application/gzip`, `text/plain; charset=utf-8` (UTF-8 without control characters, judged on the first 64 KiB), else `application/octet-stream` |
| `size`, `sha256` | of the bytes (≤ 50 MiB); **deduplicated by SHA-256 per space** |
| `source`, `origin_url` | `upload` / `url` / `fetch` (the article fetcher) and the URL downloaded |
| `extract_status`, `extract_error`, `markdown` | PDFs: `pending` → `ok` (`markdown` ≤ 1 MiB) or `failed` (a fixed text: `not a readable PDF`, `more than 300 pages`, `processing timed out`, `no readable content`, `PDF support unavailable`, `file missing in the storage`); other files `none` |
| `file_deleted_at` | set when the file was dropped ("keep only the markdown") |
| `tags` | soft tag references ([`domain.md`](domain.md#tags)) |
| `created_by` | `{user_id, token_id, label}` as a page version's author; the article fetcher: label `article fetcher` |
| `backlinks`, `backlinks_total`, `linked_news` | as on the other records ([`domain.md`](domain.md#links)); `linked_news` over the description and the markdown |
| `created_at`, `updated_at` | |

At most **1000 attachments per space** (`422 too_many_attachments`, exact: a new one is created under the
space row's lock). Every file route needs the blob storage (`ANALYSIS__STORAGE_KIND`); without it they answer
`409 storage_not_configured`. Uploading bytes the space already has returns **that attachment, unchanged**
(`200` instead of `201`; the title, description and tags sent are ignored — `PUT` changes them); if its file
was dropped, the file is stored again.

## Routes

| Route | Min | Notes |
|---|---|---|
| `POST /api/attachments` | editor | `multipart/form-data`: part `file` (with its file name; ≤ 50 MiB), optional `title`, `description`, `tags` (one part per slug; ≤ 64 KiB each) → `Saved<AttachmentView>` `201` / `200` (deduplicated). `400` not multipart; `422` `file` `required` / `too_large` / `too_many` (two files), an unknown part `unknown`, `title` / `description` `too_long`, `tags` `too_many`; `422 too_many_attachments` |
| `POST /api/attachments/from-url` | editor | `{url, title?, description?, tags?}`: the server downloads it through the egress-guarded fetcher (the feeds' rule: public addresses, ports 80 / 443 / 8080 / 8443, ≤ 5 redirects each re-checked; 60 s; 50 MiB) → as the upload, `source: url`. `422 url` `invalid` (not http(s)) / `too_long` (> 2048 bytes) / `not_allowed` (the egress rule) / `too_large`; `502 download_failed` (status, timeout, connection; the cause only logged) |
| `GET /api/attachments` | viewer | newest first, paged; `q` (full text: title, description, markdown), `tag`, `content_type` (a prefix: `application/pdf`, `image/`); items without description and markdown, `tags` as slugs |
| `GET /api/attachments/{id}` | viewer | `AttachmentView`: everything above |
| `PUT /api/attachments/{id}` | editor | `{title?, description?, tags?}`: a **merge** ([`domain.md`](domain.md#merge-writes)), update only (`404` for an unknown id; files come by `POST`) → `Saved<AttachmentView>` `200` |
| `DELETE /api/attachments/{id}` | editor | `204`: with its figures and links; news items awaiting its extraction become `failed` (`attachment deleted`), the others keep their article and lose the reference; the blobs go to the GC |
| `GET /api/attachments/{id}/file` | viewer | the bytes as a **download**: `Content-Disposition: attachment; filename="<ASCII>"; filename*=UTF-8''<exact>`, the detected `Content-Type`, `X-Content-Type-Options: nosniff`, `Content-Security-Policy: sandbox; default-src 'none'; frame-ancestors 'none'`, `ETag` = the SHA-256 (`If-None-Match` naming it or `*` → `304`), `Cache-Control: private, max-age=604800`; streamed from the storage. `410 file_deleted` once dropped |
| `DELETE /api/attachments/{id}/file` | editor | **keep only the markdown**: drops the file (its blob row is released → GC) of an attachment whose extraction is `ok` → `AttachmentView`; `409 extraction_not_ok`, `409 file_deleted` |
| `POST /api/attachments/{id}/extract` | editor | the extraction `pending` again (the markdown stays until it ends) → `AttachmentView`; `409 not_a_pdf`, `file_deleted`, `storage_not_configured` |
| `GET /api/attachments/{id}/figures/{sha256}` | viewer | a figure of the extracted markdown: the raster image typed by its bytes, `inline`, `nosniff`, the same sandbox CSP, `ETag` / `304`, 7 days `private`; `404` for anything not a figure of this attachment |

Uploads and downloads are buffered whole: at most **3 per process** at once (a fourth waits up to 30 s,
then `503 busy`); the upload route's body limit is 51 MiB.

## PDF extraction

A PDF (by its signature) is extracted asynchronously by the extraction worker
([`../architecture/ingest.md`](../architecture/ingest.md#workers)) with pdf2md (pdfium): at most 300 pages
(counted first), 60 s in all. Its text becomes markdown through the converter's markdown side (the same
allow-list as fetched articles: no raw HTML, http(s) / mailto links only, relative links dropped), capped at
1 MiB (`*[Article truncated]*`). Its figures — embedded images and rasterized vector regions, at most 100 of
at most 5 MiB each, raster by their bytes — are kept as blobs and shown as
`![](/api/attachments/{id}/figures/{sha256})`; other images in the text become links. Clients render the
markdown like any stored markdown, and may show those figure images (the only images it holds). A failed
extraction keeps the previous markdown and figures.
