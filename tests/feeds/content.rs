//! What the feeds say: the Atom document (valid XML, the required elements,
//! entries newest first with the full rendered text, charts as inline SVG,
//! absolute links, the frozen markets table) and the widget JSON; another
//! space's digests never appear.

use axum::Router;
use axum::http::{Method, StatusCode};
use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::{Value, json};

use crate::common::TestDb;
use crate::common::request::req;
use crate::common::seed::Fixture;
use crate::{atom, create, widget};

async fn put(app: &Router, f: &Fixture, path: &str, body: Value) {
    let res = req(Method::PUT, &f.host(), path)
        .session(&f.editor.session)
        .json(body)
        .send(app)
        .await;
    assert!(res.status.is_success(), "PUT {path}: {}", res.text());
}

/// A pinned series `oil` with two daily points, then a digest of `run`.
async fn seed(app: &Router, f: &Fixture) {
    put(
        app,
        f,
        "/api/series/oil",
        json!({"name": "Oil", "unit": "USD", "pinned": true, "polarity": "up_bad"}),
    )
    .await;
    let res = req(Method::POST, &f.host(), "/api/series/oil/points")
        .session(&f.editor.session)
        .json(json!({"points": [
            {"ts": "2026-12-23", "value": 70.0},
            {"ts": "2026-12-24", "value": 77.0},
        ]}))
        .send(app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    put(
        app,
        f,
        "/api/digests/2026-12-24T06:00:00Z",
        json!({"title": "Older run", "body": "Nothing much."}),
    )
    .await;
    put(
        app,
        f,
        "/api/digests/2026-12-25T06:00:00Z",
        json!({
            "title": "Oil & gas",
            "summary": "Oil up 10 %",
            "body": "See [the topic](/topics/energy) and [x](https://x.cz/a).\n\n\
                     <script>alert(1)</script>\n\n```chart\nseries: oil\nfrom: 2026-12-01\n```\n\n\
                     ```\ncode\n  indented\n```\n",
            "series": ["oil"],
        }),
    )
    .await;
}

/// Every element name of `xml`, failing on XML that does not parse.
fn elements(xml: &str) -> Vec<String> {
    let mut r = Reader::from_str(xml);
    let mut out = Vec::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) => {
                out.push(e.name().into_inner().to_string());
            }
            Ok(Event::Eof) => return out,
            Ok(_) => {}
            Err(e) => panic!("not XML: {e}\n{xml}"),
        }
    }
}

#[tokio::test]
async fn the_atom_feed_carries_the_full_digests() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "feed-atom").await;
    let other = Fixture::new(&db.conn, "feed-other").await;
    put(
        &app,
        &other,
        "/api/digests/2026-12-25T07:00:00Z",
        json!({"title": "Secret of another space", "body": "B"}),
    )
    .await;
    let token = create(&app, &f, &f.viewer, "reader").await.secret;
    let empty = atom(&app, &f, &token).await;
    assert_eq!(empty.status, StatusCode::OK);
    assert!(!elements(&empty.text()).contains(&"entry".to_string()));

    seed(&app, &f).await;
    let res = atom(&app, &f, &token).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(
        res.header("content-type"),
        "application/atom+xml; charset=utf-8"
    );
    assert_eq!(res.header("cache-control"), "private, max-age=300");
    assert_eq!(res.header("vary"), "accept-language");
    let xml = res.text();
    let names = elements(&xml);
    for required in ["feed", "id", "title", "updated", "author", "name", "link"] {
        assert!(names.contains(&required.to_string()), "{required}");
    }
    assert_eq!(names.iter().filter(|n| *n == "entry").count(), 2);
    let origin = f.origin();
    for part in [
        "<feed xmlns=\"http://www.w3.org/2005/Atom\">".to_string(),
        format!("<id>{origin}/digests</id>"),
        format!("<link rel=\"alternate\" type=\"text/html\" href=\"{origin}/digests\"/>"),
        format!(
            "<link rel=\"self\" type=\"application/atom+xml\" \
             href=\"{origin}/feeds/feed-atom/digests.atom\"/>"
        ),
        format!("<id>{origin}/digests/2026-12-25T06:00:00Z</id>"),
        "<title>Oil &amp; gas</title>".into(),
        "<published>2026-12-25T06:00:00Z</published>".into(),
        "<summary>Oil up 10 %</summary>".into(),
        // The HTML, escaped once more as XML text.
        format!("&lt;a href=&quot;{origin}/topics/energy&quot;&gt;the topic&lt;/a&gt;"),
        "&lt;a href=&quot;https://x.cz/a&quot; rel=&quot;nofollow noopener noreferrer&quot;&gt;"
            .into(),
        "&amp;lt;script&amp;gt;".into(),
        "&lt;figure&gt;&lt;svg".into(),
        "code\n  indented".into(),
        format!("&lt;a href=&quot;{origin}/series/oil&quot;&gt;oil&lt;/a&gt;"),
        // The frozen markets table.
        "&lt;td&gt;Oil&lt;/td&gt;&lt;td&gt;77 USD".into(),
        "+10.00 %".into(),
    ] {
        assert!(xml.contains(&part), "{part}\n{xml}");
    }
    assert!(!xml.contains("<script"), "{xml}");
    assert!(!xml.contains(&token), "the token is never in the document");
    assert!(!xml.contains("Secret of another space"));
    let newest = xml.find("Oil &amp; gas").expect("newest");
    let older = xml.find("Older run").expect("older");
    assert!(newest < older, "newest first");

    // Czech labels on request.
    let cs = req(
        Method::GET,
        &f.host(),
        &format!("/feeds/feed-atom/digests.atom?token={token}"),
    )
    .header("accept-language", "cs")
    .send(&app)
    .await;
    assert!(cs.text().contains("Souhrny běhů"), "{}", cs.text());
}

#[tokio::test]
async fn the_widget_shows_the_latest_digest_and_the_pinned_series() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "feed-widget").await;
    let token = create(&app, &f, &f.editor, "phone").await.secret;
    let res = widget(&app, &f, &token).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.header("content-type"), "application/json");
    assert_eq!(res.header("cache-control"), "private, max-age=60");
    let empty = res.json();
    assert_eq!(empty["digest"], Value::Null);
    assert_eq!(empty["series"], json!([]));
    assert_eq!(
        empty["space"],
        json!({"slug": "feed-widget", "name": f.space.name})
    );

    seed(&app, &f).await;
    let w = widget(&app, &f, &token).await.json();
    assert_eq!(
        w["digest"],
        json!({
            "run": "2026-12-25T06:00:00Z",
            "title": "Oil & gas",
            "summary": "Oil up 10 %",
            "url": format!("{}/digests/2026-12-25T06:00:00Z", f.origin()),
        })
    );
    assert_eq!(
        w["series"],
        json!([{
            "slug": "oil", "name": "Oil", "unit": "USD", "change_unit": "pct",
            "last": {"ts": "2026-12-24T00:00:00Z", "value": 77.0},
            "change_1d": 10.0, "polarity": "up_bad",
        }])
    );
    assert!(w["as_of"].is_string());
}
