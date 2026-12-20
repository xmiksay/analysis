//! Grants, follows, visibility: their lifecycle, the caps, the cascades.

use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, Statement};
use serde_json::json;

use super::Ctx;
use crate::common::seed::Fixture;
use crate::common::sharing;
use crate::common::{BASE_HOST, request::req};

fn slugs(v: &serde_json::Value, side: &str) -> Vec<String> {
    v["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| i[side]["slug"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[tokio::test]
async fn a_grant_is_offered_followed_and_revoked() {
    let c = Ctx::new("tg").await;
    let (r, p) = (&c.r, &c.p);
    let grant = |reader: &str| Some(json!({ "reader": reader }));
    let res = c
        .owner(p, Method::POST, "/api/sharing/grants", grant("tg-r"))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let view = res.json();
    assert_eq!(view["followed"], false);
    // The reader's name stays undisclosed until it follows.
    assert_eq!(view["reader"], "tg-r");
    assert_eq!(view["name"], serde_json::Value::Null);
    let listed = c
        .owner(p, Method::GET, "/api/sharing/grants", None)
        .await
        .json();
    assert_eq!(listed["items"][0]["reader"], "tg-r");
    assert_eq!(listed["items"][0]["name"], serde_json::Value::Null);
    let again = c
        .owner(p, Method::POST, "/api/sharing/grants", grant("tg-r"))
        .await;
    assert_eq!(again.status, StatusCode::OK);
    for (bad, reason) in [("nope", "unknown"), ("tg-p", "self")] {
        let res = c
            .owner(p, Method::POST, "/api/sharing/grants", grant(bad))
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(res.json()["fields"]["reader"], reason);
    }
    let offers = c
        .owner(r, Method::GET, "/api/sharing/offers", None)
        .await
        .json();
    assert_eq!(slugs(&offers, "publisher"), ["tg-p"]);

    let follow = c
        .owner(r, Method::PUT, "/api/sharing/follows/tg-p", None)
        .await;
    assert_eq!(follow.status, StatusCode::CREATED, "{}", follow.text());
    assert_eq!(follow.json()["via"], "grant");
    let again = c
        .owner(r, Method::PUT, "/api/sharing/follows/tg-p", None)
        .await;
    assert_eq!(again.status, StatusCode::OK);
    let offers = c
        .owner(r, Method::GET, "/api/sharing/offers", None)
        .await
        .json();
    assert_eq!(offers["total"], 0);
    // Any member sees what the space follows; the publisher who follows it.
    let follows = c.json(r, "/api/sharing/follows").await;
    assert_eq!(slugs(&follows, "publisher"), ["tg-p"]);
    let followers = c
        .owner(p, Method::GET, "/api/sharing/followers", None)
        .await
        .json();
    assert_eq!(slugs(&followers, "reader"), ["tg-r"]);
    assert_eq!(followers["items"][0]["via"], "grant");
    let grants = c
        .owner(p, Method::GET, "/api/sharing/grants", None)
        .await
        .json();
    assert_eq!(grants["items"][0]["followed"], true);
    assert!(grants["items"][0]["name"].is_string(), "{grants}");
    assert_eq!(
        c.read(r, "/api/shared/tg-p/topics").await.status,
        StatusCode::OK
    );

    // Revoking the grant ends the follow in the same write.
    let res = c
        .owner(p, Method::DELETE, "/api/sharing/grants/tg-r", None)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let again = c
        .owner(p, Method::DELETE, "/api/sharing/grants/tg-r", None)
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    assert_eq!(c.json(r, "/api/sharing/follows").await["total"], 0);
    let followers = c
        .owner(p, Method::GET, "/api/sharing/followers", None)
        .await
        .json();
    assert_eq!(followers["total"], 0);
    assert_eq!(
        c.read(r, "/api/shared/tg-p/topics").await.status,
        StatusCode::NOT_FOUND
    );
    // Without a grant a private space cannot be followed (and looks unknown).
    for path in ["/api/sharing/follows/tg-p", "/api/sharing/follows/nope"] {
        let res = c.owner(r, Method::PUT, path, None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_public_space_is_followed_until_it_turns_private() {
    let c = Ctx::new("tp").await;
    let (r, p) = (&c.r, &c.p);
    let s = Fixture::new(&c.db.conn, "tp-s").await;
    let body = json!({"visibility": "public", "indexable": true, "description": " Line\none "});
    let res = c.owner(p, Method::PUT, "/api/sharing", Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let info = res.json();
    assert_eq!(
        (
            &info["visibility"],
            &info["indexable"],
            &info["description"]
        ),
        (&json!("public"), &json!(true), &json!("Line one"))
    );
    let long = json!({"description": "x".repeat(501)});
    let res = c.owner(p, Method::PUT, "/api/sharing", Some(long)).await;
    assert_eq!(res.json()["fields"]["description"], "too_long");

    let dir = c
        .owner(r, Method::GET, "/api/sharing/directory", None)
        .await
        .json();
    assert_eq!(slugs(&dir, "space"), ["tp-p"]);
    assert_eq!(dir["items"][0]["followed"], false);
    let landing = req(Method::GET, BASE_HOST, "/api/directory")
        .send(&c.app)
        .await;
    assert_eq!(landing.json()["items"][0]["slug"], "tp-p");
    assert_eq!(
        landing.json()["items"][0]["url"],
        "http://analysis.test/p/tp-p/"
    );
    assert_eq!(landing.json()["items"][0]["description"], "Line one");
    let on_space = req(Method::GET, &r.host(), "/api/directory")
        .send(&c.app)
        .await;
    assert_eq!(on_space.status, StatusCode::NOT_FOUND);

    // `r` follows by grant, `s` without one.
    let grant = Some(json!({"reader": "tp-r"}));
    c.owner(p, Method::POST, "/api/sharing/grants", grant).await;
    for f in [r, &s] {
        let res = c
            .owner(f, Method::PUT, "/api/sharing/follows/tp-p", None)
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    }
    let followers = c
        .owner(p, Method::GET, "/api/sharing/followers", None)
        .await
        .json();
    assert_eq!(slugs(&followers, "reader"), ["tp-r", "tp-s"]);
    assert_eq!(followers["items"][1]["via"], "public");
    let dir = c
        .owner(r, Method::GET, "/api/sharing/directory", None)
        .await
        .json();
    assert_eq!(dir["items"][0]["followed"], true);

    // Private again: the follow without a grant ends, the granted one stays.
    let res = c
        .owner(
            p,
            Method::PUT,
            "/api/sharing",
            Some(json!({"visibility": null})),
        )
        .await;
    assert_eq!(res.json()["visibility"], "private");
    let followers = c
        .owner(p, Method::GET, "/api/sharing/followers", None)
        .await
        .json();
    assert_eq!(slugs(&followers, "reader"), ["tp-r"]);
    assert_eq!(
        c.read(&s, "/api/shared/tp-p/topics").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.read(r, "/api/shared/tp-p/topics").await.status,
        StatusCode::OK
    );
    let landing = req(Method::GET, BASE_HOST, "/api/directory")
        .send(&c.app)
        .await;
    assert_eq!(landing.json()["total"], 0);

    // Unfollow, once.
    let res = c
        .owner(r, Method::DELETE, "/api/sharing/follows/tp-p", None)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let again = c
        .owner(r, Method::DELETE, "/api/sharing/follows/tp-p", None)
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn trust_is_for_owners_in_person() {
    let c = Ctx::new("to").await;
    let (r, p) = (&c.r, &c.p);
    let grant = Some(json!({"reader": "to-r"}));
    let admin = c
        .call(
            p,
            &p.admin,
            Method::POST,
            "/api/sharing/grants",
            grant.clone(),
        )
        .await;
    assert_eq!(admin.status, StatusCode::FORBIDDEN);
    let token = req(Method::POST, &p.host(), "/api/sharing/grants")
        .bearer(&p.admin_token)
        .json(json!({"reader": "to-r"}))
        .send(&c.app)
        .await;
    assert_eq!(token.status, StatusCode::FORBIDDEN);
    let token = req(Method::PUT, &r.host(), "/api/sharing/follows/to-p")
        .bearer(&r.admin_token)
        .send(&c.app)
        .await;
    assert_eq!(token.status, StatusCode::FORBIDDEN);
    // Tokens read what the space follows (the agent's list).
    let token = req(Method::GET, &r.host(), "/api/sharing/follows")
        .bearer(&r.viewer_token)
        .send(&c.app)
        .await;
    assert_eq!(token.status, StatusCode::OK);
}

/// Count the rows of `sql` (a `SELECT count(*)`).
async fn count(c: &Ctx, sql: &str) -> i64 {
    let row =
        c.db.conn
            .query_one(Statement::from_string(
                c.db.conn.get_database_backend(),
                sql,
            ))
            .await
            .expect("count")
            .expect("row");
    row.try_get_by_index::<i64>(0).expect("count")
}

#[tokio::test]
async fn grants_and_follows_are_capped_at_100() {
    let c = Ctx::new("tc").await;
    let (r, p) = (&c.r, &c.p);
    for i in 0..100 {
        sharing::shared_space(&c.db.conn, &format!("tc-x{i:03}"), true).await;
    }
    let ids = "SELECT id FROM spaces WHERE slug LIKE 'tc-x%'";
    c.db.conn
        .execute_unprepared(&format!(
            "INSERT INTO space_grants (publisher_space_id, reader_space_id) \
               SELECT '{}', id FROM ({ids}) s; \
             INSERT INTO space_follows (reader_space_id, publisher_space_id) \
               SELECT '{}', id FROM ({ids}) s",
            p.space.id, r.space.id
        ))
        .await
        .expect("100 each");
    let res = c
        .owner(
            p,
            Method::POST,
            "/api/sharing/grants",
            Some(json!({"reader": "tc-r"})),
        )
        .await;
    assert_eq!(res.json()["code"], "too_many_grants", "{}", res.text());
    // An existing one is still answered.
    let res = c
        .owner(
            p,
            Method::POST,
            "/api/sharing/grants",
            Some(json!({"reader": "tc-x000"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    c.publish(p, false).await;
    let res = c
        .owner(r, Method::PUT, "/api/sharing/follows/tc-p", None)
        .await;
    assert_eq!(res.json()["code"], "too_many_follows", "{}", res.text());
    let res = c
        .owner(r, Method::PUT, "/api/sharing/follows/tc-x001", None)
        .await;
    assert_eq!(res.status, StatusCode::OK);
}

#[tokio::test]
async fn deleting_a_space_ends_its_grants_and_follows() {
    let c = Ctx::new("td").await;
    c.trust().await;
    let res = c
        .owner(
            &c.p,
            Method::DELETE,
            "/api/space",
            Some(json!({"slug": "td-p"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.text());
    assert_eq!(count(&c, "SELECT count(*) FROM space_grants").await, 0);
    assert_eq!(count(&c, "SELECT count(*) FROM space_follows").await, 0);
    assert_eq!(c.json(&c.r, "/api/sharing/follows").await["total"], 0);
}
