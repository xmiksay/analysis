//! A record's text made public ([`snapshot`]): its images read — a media
//! image from its stored blob or fetched through the image proxy's path
//! (egress rule, slots, raster only), a figure from its blob — and pointed
//! to share-local destinations; whatever cannot be read is left out with a
//! warning, as is every image past [`MAX_IMAGES`] or [`MAX_IMAGE_BYTES`].

use std::collections::{HashMap, HashSet};

use bytes::Bytes;
use futures_util::StreamExt as _;
use futures_util::stream;
use sea_orm::DatabaseConnection;
use uuid::Uuid;

use crate::attachments;
use crate::error::AppError;
use crate::ingest::Fetcher;
use crate::media::{self, service::Served, slots::Slots};
use crate::render::{ChartLayout, RenderKind, Renderer, fences};
use crate::shares::snapshot::{self, ImageRef};
use crate::shares::{MAX_IMAGE_BYTES, MAX_IMAGES, ShareWarning, ShareWarningCode};
use crate::storage::{self, Storage};

/// The code of a snapshot refused for a block that failed for a moment (503).
pub const RENDER_BUSY: &str = "render_busy";

/// Images read at once for one snapshot.
const PARALLEL: usize = 4;

/// What reading images needs.
#[derive(Clone, Copy)]
pub struct Sources<'a> {
    pub db: &'a DatabaseConnection,
    pub fetcher: &'a Fetcher,
    pub slots: &'a Slots,
    pub storage: Option<&'a Storage>,
    /// Draws the text's chart / mermaid blocks.
    pub render: &'a Renderer,
}

/// An image of a snapshot, in memory.
#[derive(Clone, Debug)]
pub struct Frozen {
    pub sha256: String,
    pub content_type: &'static str,
    pub bytes: Bytes,
}

impl Frozen {
    /// Its share-local destination (`img/{sha256}.{ext}`).
    pub fn dest(&self) -> String {
        snapshot::local_dest(&self.sha256, snapshot::extension(self.content_type))
    }
}

/// A record's text made public and its images.
#[derive(Debug, Default)]
pub struct Public {
    pub markdown: String,
    /// Distinct, in text order.
    pub images: Vec<Frozen>,
    pub warnings: Vec<ShareWarning>,
}

/// `md` (a record text of the space) made public; `images: false` leaves
/// every image out (no blob storage to keep them: `storage_not_configured`).
/// A block that failed for a moment (renderer busy, timed out, the database
/// down) is not frozen as its message: `503 render_busy`, try again.
pub async fn public(
    src: Sources<'_>,
    space_id: Uuid,
    md: &str,
    images: bool,
) -> Result<Public, AppError> {
    let (md, rendered, mut warnings) = blocks(src, space_id, md).await?;
    let plan = snapshot::plan(&md, snapshot::record_image);
    warnings.extend(
        plan.dropped
            .iter()
            .map(|raw| ShareWarning::new(ShareWarningCode::ImageExternal, raw)),
    );
    let mut wanted: Vec<ImageRef> = Vec::new();
    for r in plan.images() {
        if !wanted.contains(r) {
            wanted.push(r.clone());
        }
    }
    if !images {
        warnings.extend(
            wanted
                .iter()
                .map(|r| ShareWarning::new(ShareWarningCode::StorageNotConfigured, &path(r))),
        );
        wanted.clear();
    }
    if wanted.len() > MAX_IMAGES {
        for r in wanted.split_off(MAX_IMAGES) {
            warnings.push(ShareWarning::new(
                ShareWarningCode::TooManyImages,
                &path(&r),
            ));
        }
    }
    let mut reads = stream::iter(wanted.clone())
        .map(|r| async {
            let got = read(src, space_id, &r, &rendered).await;
            (r, got)
        })
        .buffered(PARALLEL);
    let mut found: HashMap<ImageRef, String> = HashMap::new();
    let mut frozen: Vec<Frozen> = Vec::new();
    let mut total = 0usize;
    let mut done = 0usize;
    while let Some((r, got)) = reads.next().await {
        let Some(f) = got else {
            warnings.push(ShareWarning::new(
                ShareWarningCode::ImageUnavailable,
                &path(&r),
            ));
            done += 1;
            continue;
        };
        if let Some(same) = frozen.iter().find(|x| x.sha256 == f.sha256) {
            found.insert(r, same.dest());
            done += 1;
            continue;
        }
        if total + f.bytes.len() > MAX_IMAGE_BYTES {
            // This one and every later one: the in-flight reads are dropped.
            break;
        }
        total += f.bytes.len();
        found.insert(r, f.dest());
        frozen.push(f);
        done += 1;
    }
    drop(reads);
    for r in wanted.get(done..).unwrap_or_default() {
        warnings.push(ShareWarning::new(ShareWarningCode::TooManyImages, &path(r)));
    }
    let markdown = plan.apply(|r| found.get(r).cloned());
    // Only the images frozen here may stay images (`snapshot::settle`).
    let dests: HashSet<String> = frozen.iter().map(Frozen::dest).collect();
    Ok(Public {
        markdown: snapshot::settle(markdown, |d| dests.contains(d)),
        images: frozen,
        warnings,
    })
}

/// The image's path as a record text writes it.
fn path(r: &ImageRef) -> String {
    match r {
        ImageRef::Media(key) => format!("{}{key}", media::PATH),
        ImageRef::Figure { attachment, sha256 } => attachments::figure_path(*attachment, sha256),
        ImageRef::Rendered(sha256) => snapshot::rendered_path(sha256),
    }
}

/// The text's chart / mermaid blocks drawn (sanitized SVG, keyed by its
/// SHA-256) and replaced by placeholder images ([`snapshot::rendered_path`]);
/// a block that cannot be drawn becomes its error as text, with a warning;
/// one that failed for a moment fails the snapshot.
async fn blocks(
    src: Sources<'_>,
    space_id: Uuid,
    md: &str,
) -> Result<(String, HashMap<String, Bytes>, Vec<ShareWarning>), AppError> {
    let found = fences::find(md, snapshot::options());
    let mut drawn = Vec::with_capacity(found.len());
    for f in &found {
        // A frozen image is the wide drawing: PDFs and shares are not phone-sized.
        let r = src
            .render
            .render(src.db, space_id, f.kind, &f.body, ChartLayout::Wide)
            .await;
        if r.temporary {
            let why = r.error.as_deref().unwrap_or_default().to_string();
            return Err(AppError::ServiceDown(
                RENDER_BUSY,
                anyhow::anyhow!("{:?} block: {why}", f.kind),
            ));
        }
        drawn.push(r);
    }
    let mut rendered = HashMap::new();
    let mut warnings = Vec::new();
    let text = fences::replace(md, &found, |i, f| {
        let what = match f.kind {
            RenderKind::Chart => "Chart",
            RenderKind::Mermaid => "Diagram",
        };
        let Some(r) = drawn.get(i) else {
            return String::new();
        };
        if let Some(why) = &r.error {
            warnings.push(ShareWarning::new(
                ShareWarningCode::RenderFailed,
                &format!("{what}: {why}"),
            ));
            return snapshot::escape(&format!("[{what} unavailable: {why}]"));
        }
        let bytes = Bytes::from(r.svg.as_bytes().to_vec());
        let sha = storage::sha256_hex(&bytes);
        let path = snapshot::rendered_path(&sha);
        rendered.insert(sha, bytes);
        format!("![{what}]({path})")
    });
    Ok((text, rendered, warnings))
}

/// The bytes of image `r` (`None`: logged); a rendered block from `rendered`.
async fn read(
    src: Sources<'_>,
    space_id: Uuid,
    r: &ImageRef,
    rendered: &HashMap<String, Bytes>,
) -> Option<Frozen> {
    let got = match r {
        ImageRef::Rendered(sha) => rendered
            .get(sha)
            .map(|b| (b.clone(), "image/svg+xml"))
            .ok_or(crate::error::AppError::NotFound),
        ImageRef::Media(key) => media::service::image(
            src.db,
            src.fetcher,
            src.slots,
            src.storage,
            space_id,
            key,
            &[],
        )
        .await
        .and_then(|served| match served {
            Served::Image(img) => Ok((img.bytes, img.content_type)),
            Served::NotModified { .. } => Err(crate::error::AppError::NotFound),
        }),
        ImageRef::Figure { attachment, sha256 } => {
            attachments::service::figure(src.db, src.storage, space_id, *attachment, sha256).await
        }
    };
    match got {
        Ok((bytes, content_type)) => Some(Frozen {
            sha256: storage::sha256_hex(&bytes),
            content_type,
            bytes,
        }),
        Err(e) => {
            tracing::info!(code = e.code(), "share: image left out");
            None
        }
    }
}
