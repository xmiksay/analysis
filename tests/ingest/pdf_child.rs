//! The PDF extraction's child process (`analysis extract-pdf`): past its
//! memory cap it is the normal `processing failed`, past its timeout it is
//! killed and reaped before the extraction returns (so the caller's slot
//! frees with it).

use std::io::Write as _;
use std::time::{Duration, Instant};

use analysis::attachments::pdf::process::{Limits, extract_with};
use analysis::attachments::pdf::{FAILED, TIMED_OUT};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use uuid::Uuid;

use crate::common::TestDb;
use crate::common::scratch::Scratch;

/// A one-page PDF drawing one `side` × `side` RGB image (FlateDecode: a few
/// kB on disk, `3 × side²` bytes decoded).
fn image_pdf(side: usize) -> Vec<u8> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::best());
    z.write_all(&vec![0x80; side * side * 3]).expect("zlib");
    let img = z.finish().expect("zlib");
    let content = b"q 500 0 0 500 50 50 cm /Im1 Do Q BT /F1 12 Tf 50 20 Td (Big figure) Tj ET";
    let stream = |dict: String, data: &[u8]| {
        [format!("{dict}\nstream\n").as_bytes(), data, b"\nendstream"].concat()
    };
    let objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 600] /Contents 4 0 R \
          /Resources << /XObject << /Im1 5 0 R >> /Font << /F1 6 0 R >> >> >>"
            .to_vec(),
        stream(format!("<< /Length {} >>", content.len()), content),
        stream(
            format!(
                "<< /Type /XObject /Subtype /Image /Width {side} /Height {side} \
                 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>",
                img.len()
            ),
            &img,
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(o);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").bytes());
    }
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objs.len() + 1
    );
    out.extend(trailer.bytes());
    out
}

/// Processes whose command line names `id` (a child's `--id`).
fn children_of(id: Uuid) -> usize {
    let id = id.to_string();
    std::fs::read_dir("/proc")
        .expect("/proc")
        .filter_map(|e| std::fs::read(e.ok()?.path().join("cmdline")).ok())
        .filter(|cmd| String::from_utf8_lossy(cmd).contains(&id))
        .count()
}

#[tokio::test]
async fn the_memory_cap_is_a_normal_failure() {
    // Sets the child program (the app binary).
    let _db = TestDb::empty().await;
    let dir = Scratch::new("pdf-memory");
    // 48 MB of decoded pixels do not fit in 64 MiB (measured: 128 MiB fails,
    // 256 MiB extracts it).
    let limits = Limits {
        memory_mb: 64,
        ..Limits::default()
    };
    let id = Uuid::new_v4();
    let got = extract_with(&limits, id, image_pdf(4000).into(), &dir.0)
        .await
        .expect("not transient");
    assert_eq!(got, Err(FAILED));
    assert_eq!(children_of(id), 0);
}

#[tokio::test]
async fn a_timed_out_child_is_killed_before_the_extraction_returns() {
    let _db = TestDb::empty().await;
    let dir = Scratch::new("pdf-timeout");
    // The image takes seconds to extract; the child is killed at 500 ms.
    let limits = Limits {
        timeout: Duration::from_millis(500),
        ..Limits::default()
    };
    let id = Uuid::new_v4();
    let started = Instant::now();
    let got = extract_with(&limits, id, image_pdf(4000).into(), &dir.0)
        .await
        .expect("not transient");
    assert_eq!(got, Err(TIMED_OUT));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    // Reaped: nothing runs on (or holds the slot the caller held).
    assert_eq!(children_of(id), 0);
    // Its temporary file is gone with it.
    let left = std::fs::read_dir(&dir.0).expect("dir").count();
    assert_eq!(left, 0);
}
