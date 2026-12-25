//! Who reads a feed: only a live feed token of the space, on its own host and
//! path — everything else the same 404; feed tokens are no API tokens; the
//! rate limit per token.

use axum::http::{Method, StatusCode};

use crate::common::request::req;
use crate::common::seed::Fixture;
use crate::common::{BASE_HOST, TestDb};
use crate::{atom, create, feed, widget};

#[tokio::test]
async fn anything_but_a_live_token_of_the_space_is_the_same_404() {
    let db = TestDb::new().await;
    let app = db.app();
    let a = Fixture::new(&db.conn, "feed-a").await;
    let b = Fixture::new(&db.conn, "feed-b").await;
    let ta = create(&app, &a, &a.viewer, "a").await.secret;
    let tb = create(&app, &b, &b.viewer, "b").await.secret;
    assert_eq!(widget(&app, &a, &ta).await.status, StatusCode::OK);
    assert_eq!(atom(&app, &a, &ta).await.status, StatusCode::OK);

    let unknown = format!("af_{}_{}", "a".repeat(8), "b".repeat(40));
    let mut cases: Vec<(String, &str, String)> = vec![
        // No, a malformed, an unknown, an API token, another space's token.
        (a.host(), "feed-a", String::new()),
        (a.host(), "feed-a", "nope".into()),
        (a.host(), "feed-a", unknown.clone()),
        (a.host(), "feed-a", a.viewer_token.clone()),
        (a.host(), "feed-a", tb.clone()),
        // Its own token for the other space's path, on either host.
        (a.host(), "feed-b", ta.clone()),
        (b.host(), "feed-a", ta.clone()),
        (b.host(), "feed-b", ta.clone()),
        // The base host.
        (BASE_HOST.into(), "feed-a", ta.clone()),
    ];
    // A token one character off (same prefix): compared in constant time, refused.
    let mut off = ta.clone();
    let last = if off.ends_with('a') { "b" } else { "a" };
    off.replace_range(off.len() - 1.., last);
    cases.push((a.host(), "feed-a", off));
    let mut bodies = Vec::new();
    for (host, slug, token) in &cases {
        for file in ["digests.atom", "widget.json"] {
            let res = feed(&app, host, slug, file, token).await;
            assert_eq!(
                res.status,
                StatusCode::NOT_FOUND,
                "{host} {slug} {file} {token}"
            );
            bodies.push(res.text());
        }
    }
    bodies.dedup();
    assert_eq!(bodies.len(), 1, "nothing told apart: {bodies:?}");
    let res = req(Method::GET, &a.host(), "/feeds/feed-a/widget.json")
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // A feed token is no credential of the API.
    for path in ["/api/context", "/api/digests", "/api/feed-tokens"] {
        let res = req(Method::GET, &a.host(), path)
            .bearer(&ta)
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let res = req(Method::GET, &a.host(), &format!("/api/digests?token={ta}"))
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    assert_eq!(widget(&app, &b, &tb).await.status, StatusCode::OK);
}

#[tokio::test]
async fn each_token_is_rate_limited_on_its_own() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "feed-limit").await;
    let busy = create(&app, &f, &f.viewer, "busy").await.secret;
    let calm = create(&app, &f, &f.viewer, "calm").await.secret;
    for i in 0..analysis::feeds::limit::BURST {
        let res = if i % 2 == 0 {
            widget(&app, &f, &busy).await
        } else {
            atom(&app, &f, &busy).await
        };
        assert_eq!(res.status, StatusCode::OK, "request {i}");
    }
    let res = widget(&app, &f, &busy).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.json()["code"], "too_many_requests");
    let wait: u64 = res.header("retry-after").parse().expect("seconds");
    assert!((1..=60).contains(&wait), "{wait}");
    assert_eq!(
        atom(&app, &f, &busy).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(widget(&app, &f, &calm).await.status, StatusCode::OK);
}
