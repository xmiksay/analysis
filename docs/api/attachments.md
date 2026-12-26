# Analysis — attachments API (phase 8)

Documents and images of a space: uploaded, downloaded from a URL, or fetched as a news item's article (a
PDF, [`ingest.md`](ingest.md#pdf-articles)). **The system keeps markdown, not original documents** (#13): a
PDF, a plain text / markdown file or an HTML page is extracted while the request waits and only its
markdown (and a PDF's figures) is kept — the bytes are never stored; a raster image is stored as a file
(texts use images). Nothing else is accepted. Conventions (access, errors, isolation, lists, merge writes,
tags) as in [`domain.md`](domain.md); how the blobs are stored and collected:
[`ingest.md`](ingest.md#blob-storage) and [`../architecture/data.md`](../architecture/data.md#blobs-and-the-gc).

## What is accepted

Accepted by the **bytes** (never the client's or the server's claim); the file name — and, for a
download, the server's `Content-Type: text/html` — only tells HTML from text:

| Kind | Detected | Kept | `content_type` |
|---|---|---|---|
| PDF | the `%PDF-` signature | markdown + figures ([below](#extraction)) | `application/pdf` |
| HTML | UTF-8 text (no control characters but tab / line breaks, judged on the first 64 KiB) that starts — after a BOM, white space, `<!-- … -->` comments and an `<?xml … ?>` declaration — with `<!doctype html`, `<html`, `<head` or `<body` (any case, the tag name ended by white space, `>` or `/`), whose name ends with `.html` / `.htm` / `.xhtml`, or that a download's server sent as `text/html` | markdown | `text/html; charset=utf-8` |
| text / markdown | any other such UTF-8 text | markdown | `text/plain; charset=utf-8` |
| image | the PNG / JPEG / GIF / WebP / AVIF signature | the file | `image/png` … |

Anything else (ZIP, gzip, binary, an empty file) → `422` `file` `unsupported_type`; so is **SVG**,
though it is text: one that starts (after the same prolog) with `<svg` or `<!doctype svg`, or whose name
ends with `.svg` / `.svgz`. Nothing is created. Attachments stored before #13 that are none of these (ZIPs,
plain files never extracted, PDFs whose extraction failed) **stay as legacy**: readable, downloadable,
deletable, but no new ones can be created. A legacy document whose extraction `failed` is extracted again
when its bytes are uploaded, downloaded or fetched as an article again ([below](#the-record)).

## The record

| Field | |
|---|---|
| `id` | uuid; records link it as `/attachments/{id}` ([`domain.md`](domain.md#links)) |
| `title` | 1–200 characters; default: the file name |
| `description` | markdown, ≤ 20 000 characters; its record links count (warnings, backlinks) |
| `filename` | the last path segment of the sent name (`/`, `\`), one line, ≤ 255 characters; a download: the URL's last segment, decoded (`download` when empty) |
| `content_type` | [above](#what-is-accepted); legacy files also `application/zip`, `application/gzip`, `application/octet-stream` |
| `size`, `sha256` | of the bytes sent (≤ 50 MiB), recorded also when they are not kept; **deduplicated by SHA-256 per space** |
| `source`, `origin_url` | `upload` / `url` / `fetch` (the article fetcher) and the URL downloaded |
| `extract_status`, `extract_error`, `markdown` | documents `ok` with `markdown` (≤ 1 MiB); images `none`; legacy: `failed` with a fixed text ([below](#extraction)) or `none` |
| `markdown_total`, `next_offset` | the markdown's length in characters (`null`: none) and where its next window starts (`null`: at its end, always without `limit`) |
| `file_deleted_at` | set when no file is stored: every document (at its creation), a legacy PDF whose file was dropped; `null`: `GET …/file` serves it |
| `tags` | soft tag references ([`domain.md`](domain.md#tags)) |
| `created_by` | `{user_id, token_id, label}` as a page version's author; the article fetcher: label `article fetcher` |
| `backlinks`, `backlinks_total`, `linked_news` | as on the other records ([`domain.md`](domain.md#links)); `linked_news` over the description and the markdown |
| `created_at`, `updated_at` | |

At most **1000 attachments per space** (`422 too_many_attachments`, exact: a new one is created under the
space row's lock). The cap counts every attachment, the article fetcher's too: a fetched PDF becomes one,
and past the cap its news item fails with `too_many_attachments`. A refetch of such an article stores new
bytes as another attachment (equal bytes: the same one) and leaves the old one — delete it to free its
place. Every route that creates or serves a file needs the blob storage (`ANALYSIS__STORAGE_KIND`; an
image and a PDF's figures live there); without it they answer `409 storage_not_configured`. Uploading bytes
the space already has returns **that attachment, unchanged**, before any extraction (`200` instead of
`201`; the title, description and tags sent are ignored — `PUT` changes them). The one exception is a
legacy document whose extraction `failed` (there is no re-extract route): the bytes are extracted, and on
success **that attachment** becomes `ok` in place — its markdown and figures, `extract_error` cleared, its
stored file dropped (`file_deleted_at` set, the blob left to the GC) — answered `200`; a failed extraction
is the `422` of a new upload and leaves the attachment as it was.

## Routes

| Route | Min | Notes |
|---|---|---|
| `POST /api/attachments` | editor | `multipart/form-data`: part `file` (with its file name; ≤ 50 MiB), optional `title`, `description`, `tags` (one part per slug; ≤ 64 KiB each) → `Saved<AttachmentView>` `201` / `200` (deduplicated). `400` not multipart; `422` `file` `required` / `too_large` / `too_many` (two files) / `unsupported_type` / an extraction's fixed text ([below](#extraction)), an unknown part `unknown`, `title` / `description` `too_long`, `tags` `too_many`; `422 too_many_attachments`; `503 busy` |
| `POST /api/attachments/from-url` | editor | `{url, title?, description?, tags?}`: the server downloads it through the egress-guarded fetcher (the feeds' rule: public addresses, ports 80 / 443 / 8080 / 8443, ≤ 5 redirects each re-checked; 60 s; 50 MiB) → as the upload, `source: url`, `origin_url` the URL sent; an HTML page's relative links resolve against the URL that answered (after redirects), and its `Content-Type: text/html` makes text without an HTML start HTML (never accepts anything). `422 url` `invalid` (not http(s)) / `too_long` (> 2048 bytes) / `not_allowed` (the egress rule) / `too_large`, the upload's `file` reasons; `502 download_failed` (status, timeout, connection; the cause only logged) |
| `GET /api/attachments` | viewer | newest first, paged; `q` (full text: title, description, markdown), `tag`, `content_type` (a prefix: `application/pdf`, `image/`, `text/`); items without description and markdown, `tags` as slugs |
| `GET /api/attachments/{id}` | viewer | `AttachmentView`: everything above, the whole markdown; `offset` / `limit` (characters, `limit` 1–100 000) return only that window of it (`next_offset`). `422 limit out_of_range` |
| `PUT /api/attachments/{id}` | editor | `{title?, description?, tags?}`: a **merge** ([`domain.md`](domain.md#merge-writes)), update only (`404` for an unknown id; content comes by `POST`) → `Saved<AttachmentView>` `200` |
| `DELETE /api/attachments/{id}` | editor | `204`: with its figures and links; news items whose article it is keep the article and lose the reference; the blobs go to the GC |
| `GET /api/attachments/{id}/file` | viewer | only an attachment with a stored file (an image, a legacy file): the bytes as a **download**: `Content-Disposition: attachment; filename="<ASCII>"; filename*=UTF-8''<exact>` (the ASCII fallback: letters, digits, space, `-_.()`, anything else `_`; the exact name percent-encoded), the detected `Content-Type`, `X-Content-Type-Options: nosniff`, `Content-Security-Policy: sandbox; default-src 'none'; frame-ancestors 'none'`, `ETag` = the SHA-256 (`If-None-Match` naming it or `*` → `304`), `Cache-Control: private, max-age=604800`; streamed from the storage. `410 file_deleted` for a document (no file kept). The SPA shows an image attachment with an `<img>` of it; texts cannot embed it ([below](#images)) |
| `GET /api/attachments/{id}/figures/{sha256}` | viewer | a figure of a PDF's extracted markdown: the raster image typed by its bytes, `inline`, `nosniff`, the same sandbox CSP, `ETag` / `304`, 7 days `private`; `404` for anything not a figure of this attachment |

Removed with #13: `POST /api/attachments/{id}/extract` (extract again) and `DELETE
/api/attachments/{id}/file` ("keep only the markdown" — now always the case). Uploads and downloads are
buffered whole: at most **3 per process** at once and **2 of them for one space** (one space cannot take
every slot; a request beyond either waits up to 30 s, then `503 busy`); the upload route's body limit is 51
MiB, and holding a slot its body must arrive within **5 minutes**, with no pause between its chunks longer
than **30 s** (else `408 request_timeout`: a slow client cannot keep a slot). Two uploads of equal bytes at once converge on one
attachment (one `201`, the other `200`).

### Images

An image attachment is stored and downloadable; the SPA's attachment page shows it. Texts (analyses,
pages, news, descriptions) **cannot embed** it: their renderers show only `/api/media/{key}` images and a
PDF attachment's figures (in its own markdown and its PDF article); a link to `/attachments/{id}` stays a
link. Shares and the public `/p/` pages freeze or show only those same images.

## Extraction

A document is extracted **while the request (or the article fetcher's job) waits**, holding one of **2
extraction slots per process** (shared with the article fetcher's PDFs); when none frees within **10 s** the
answer is `503 busy` (retry later; the fetcher retries the article after its lease) and nothing is created.
On failure the answer is `422` with `fields.file` = the fixed text below, and nothing is created — no
record, no blob.

- **Text / markdown** goes through the converter's markdown side, **HTML** through its HTML side (scripts,
  styles, event handlers and raw HTML dropped; http(s) / mailto links only, relative links resolved against
  the download's final URL (after redirects) or dropped for an upload): the first 4 MiB read, ≤ 1 MiB written (`*[Article
  truncated]*`), images turned into links; 60 s.
- **A PDF** goes through pdf2md (pdfium) on a temporary copy (`ANALYSIS__TEMP_DIR`), in a child process of the
  server (`analysis extract-pdf`, at most 1 GiB of address space, killed at 60 s): at most 300 pages, none
  larger than 2.1 million pt² (width × height: A2 fits), both read from the page tree first; 60 s in all.
  Its text becomes markdown through the converter's markdown side (the same allow-list as fetched articles),
  capped at 1 MiB (`*[Article truncated]*`). Its figures — embedded images and rasterized vector regions, at
  most 100 of at most 5 MiB each, raster by their bytes — are kept as blobs and shown as
  `![](/api/attachments/{id}/figures/{sha256})`; other images in the text become links. Clients render the
  markdown like any stored markdown, and may show those figure images (the only images it holds).

The fixed texts (`fields.file` of the `422`; `extract_error` of a legacy `failed` PDF):

| Text | When |
|---|---|
| `not a readable PDF` | pdfium cannot open it (corrupt, encrypted) or read its page tree |
| `more than 300 pages` | the page count, before any extraction |
| `page too large` | a page over 2.1 million pt², before any extraction |
| `no readable content` | no text (and no figure) came out — e.g. a scan without a text layer, an empty text |
| `processing timed out` | the extraction took more than 60 s (wall clock or CPU): its child process is killed, its slot and temporary file freed at once (logged as a WARN) |
| `processing failed` | the child ended abnormally: past its 1 GiB memory cap (a huge embedded image, many rendered regions), a crash or panic in it, an I/O error inside pdf2md, an answer over the caps |
| `PDF support unavailable` | `libpdfium.so` could not be loaded by the child (logged at ERROR) |
| `processing interrupted` | legacy only: an extraction of the former background worker that never recorded a result, or that was still `pending` at the upgrade (the migration failed it, with the news items awaiting it). Also a news item's `article_error` when the article fetcher claimed it 3 times without recording a result ([`ingest.md`](ingest.md#pdf-articles)) |
| `file missing in the storage` | legacy only (the former worker) |

A temporary copy that cannot be written (the temp directory) is a transient `503 unavailable`.

**Containment.** pdf2md has no limits or cancellation of its own
([xmiksay/pdfparser#1](https://github.com/xmiksay/pdfparser/issues/1)), so the server never runs it: each
extraction is a child process of the same binary (`analysis extract-pdf`, hidden) that binds pdfium, then
sets `RLIMIT_AS` (1 GiB), `RLIMIT_CPU` (60 s) and no core dumps before it opens the PDF, and answers the
markdown and figures on stdout (length-prefixed; the server re-derives each figure's SHA-256 and type and
re-checks the caps). The server kills it at 60 s or past the largest possible answer; the slot frees when it
is reaped, and a request dropped meanwhile kills it too. A hostile PDF (a huge embedded image — pdf2md
decodes every image XObject at full resolution —, many rendered regions, a pdfium crash) costs its own
child: `processing failed` or `processing timed out`, never the server. What stays: two such PDFs at once
hold both slots for up to 60 s each (`503 busy` meanwhile), and the children's memory counts against the
pod's limit — size it as in [`../deploy.md`](../deploy.md#blob-storage-phase-8). The child is a resource
sandbox, not a privilege one: it runs as the server's user with an empty environment, so a pdfium
memory-safety bug turned into code execution could still read what that user can (the server's
`/proc/{pid}/environ`, its secrets) or answer markdown with other links or images than `finish` writes —
only the caps, the figures' hashes and types and the control characters are re-checked.
