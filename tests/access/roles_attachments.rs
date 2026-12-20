//! The attachment rows of the role table: `viewer` to read, `editor` to
//! write, API tokens allowed. Every cell gets an image attachment (its file
//! stored) with one figure.

use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde_json::json;

use super::Route;
use crate::common::seed::Fixture;
use analysis::attachments::service::save::{self, NewFile};
use analysis::blobs;
use analysis::domain::kinds::AttachmentSource;
use analysis::space::role::Role;
use analysis::storage::Storage;

pub struct Targets {
    pub id: String,
    pub figure: String,
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n image";
const FIGURE: &[u8] = b"\x89PNG\r\n\x1a\n figure";

pub async fn targets(db: &DatabaseConnection, storage: &Storage, f: &Fixture) -> Targets {
    let space = f.space.id;
    let new = NewFile {
        bytes: PNG.into(),
        filename: "image.png".into(),
        source: AttachmentSource::Upload,
        origin_url: None,
        base: None,
        served_html: false,
        title: None,
        description: None,
        tags: Vec::new(),
        creator: save::fetcher(),
    };
    let target = save::Target {
        db,
        storage,
        temp_dir: &crate::common::temp_dir(),
        space_id: space,
    };
    let (a, _, _) = save::save(target, new).await.expect("attachment");
    let sha = blobs::service::put(db, storage, space, FIGURE.into(), "image/png")
        .await
        .expect("figure blob");
    let sql = format!(
        "INSERT INTO attachment_figures (space_id, attachment_id, sha256) \
         VALUES ('{space}', '{}', '{sha}')",
        a.id
    );
    db.execute_unprepared(&sql).await.expect("seed");
    Targets {
        id: a.id.to_string(),
        figure: sha,
    }
}

pub fn routes() -> Vec<Route> {
    use Method as M;
    use StatusCode as S;
    let r = |method, template, path: fn(&super::Targets) -> String, min, allowed| Route {
        method,
        template,
        path,
        body: None,
        min,
        tokens: true,
        allowed,
    };
    let read = |template, path| r(M::GET, template, path, Role::Viewer, S::OK);
    let write = |method, template, path, allowed| r(method, template, path, Role::Editor, allowed);
    vec![
        read("/api/attachments", |_| "/api/attachments".into()),
        // A JSON body: the role is checked before the multipart body is read.
        Route {
            body: Some(json!({})),
            ..write(
                M::POST,
                "/api/attachments",
                |_| "/api/attachments".into(),
                S::BAD_REQUEST,
            )
        },
        // Nothing listens on port 1: the download fails at once.
        Route {
            body: Some(json!({"url": "http://127.0.0.1:1/f.pdf"})),
            ..write(
                M::POST,
                "/api/attachments/from-url",
                |_| "/api/attachments/from-url".into(),
                S::BAD_GATEWAY,
            )
        },
        read("/api/attachments/{id}", |t| {
            format!("/api/attachments/{}", t.attachments.id)
        }),
        Route {
            body: Some(json!({"title": "New"})),
            ..write(
                M::PUT,
                "/api/attachments/{id}",
                |t| format!("/api/attachments/{}", t.attachments.id),
                S::OK,
            )
        },
        write(
            M::DELETE,
            "/api/attachments/{id}",
            |t| format!("/api/attachments/{}", t.attachments.id),
            S::NO_CONTENT,
        ),
        read("/api/attachments/{id}/file", |t| {
            format!("/api/attachments/{}/file", t.attachments.id)
        }),
        read("/api/attachments/{id}/figures/{sha256}", |t| {
            let a = &t.attachments;
            format!("/api/attachments/{}/figures/{}", a.id, a.figure)
        }),
    ]
}
