//! Cross-space links (`/@{space}/…`): recorded with their target space,
//! resolved with the reader's permission at read time, plain text in a share.

use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, Statement};
use serde_json::json;

use super::Ctx;

#[tokio::test]
async fn cross_space_links_are_recorded_and_resolved_when_read() {
    let c = Ctx::new("lx").await;
    let (r, p) = (&c.r, &c.p);
    c.analysis(p, "a", "Theirs.").await;
    c.write(
        p,
        "/api/topics/t/overview/pg",
        json!({"title": "Page", "body": "B"}),
    )
    .await;
    c.trust().await;
    let body = "[a](/@lx-p/analyses/a) [t](/@LX-P/topics/t/) [pg](/@lx-p/topics/t/overview/pg#x) \
                [missing](/@lx-p/analyses/none) [bad](/@lx-p/topics/t/review)";
    let saved = c.analysis(r, "x", body).await;
    let warned: Vec<&str> = saved["warnings"]
        .as_array()
        .expect("warnings")
        .iter()
        .map(|w| w["value"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(warned, ["/@lx-p/analyses/none", "/@lx-p/topics/t/review"]);
    let x = c.json(r, "/api/analyses/x").await;
    let links: Vec<(String, bool)> = x["cross_links"]
        .as_array()
        .expect("cross")
        .iter()
        .map(|l| {
            (
                l["path"].as_str().unwrap_or_default().into(),
                l["available"] == true,
            )
        })
        .collect();
    assert_eq!(
        links,
        [
            ("/@lx-p/analyses/a".into(), true),
            ("/@lx-p/topics/t".into(), true),
            ("/@lx-p/topics/t/overview/pg".into(), true),
            ("/@lx-p/analyses/none".into(), false),
        ]
    );
    // Stored with the target space; no backlink in the own space.
    let row =
        c.db.conn
            .query_one(Statement::from_string(
                c.db.conn.get_database_backend(),
                "SELECT count(*) FILTER (WHERE to_space = 'lx-p') AS cross, \
               count(*) FILTER (WHERE to_space = '') AS own FROM links",
            ))
            .await
            .expect("query")
            .expect("row");
    assert_eq!(row.try_get::<i64>("", "cross").expect("cross"), 4);
    assert_eq!(row.try_get::<i64>("", "own").expect("own"), 0);
    // `/@lx-p/topics/t` is not a link to the own topic `t`.
    let topic = c.json(r, "/api/topics/t").await;
    assert_eq!(topic["backlinks_total"], 0, "{topic}");

    // The follow ends: the links stay, unavailable.
    let res = c
        .owner(r, Method::DELETE, "/api/sharing/follows/lx-p", None)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let x = c.json(r, "/api/analyses/x").await;
    assert!(
        x["cross_links"]
            .as_array()
            .expect("cross")
            .iter()
            .all(|l| l["available"] == false),
        "{x}"
    );
    assert_eq!(x["body"], body, "nothing is rewritten in the own text");
}

#[tokio::test]
async fn a_share_writes_cross_space_links_as_text() {
    let c = Ctx::new("ls").await;
    let (r, p) = (&c.r, &c.p);
    c.analysis(p, "a", "Theirs.").await;
    c.trust().await;
    c.analysis(r, "x", "See [their view](/@ls-p/analyses/a).")
        .await;
    let res = c
        .call(
            r,
            &r.editor,
            Method::POST,
            "/api/shares",
            Some(json!({"kind": "analysis", "key": "x"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let md = res.json()["share"]["markdown"]
        .as_str()
        .expect("md")
        .to_string();
    assert!(md.contains("See their view."), "{md}");
    assert!(!md.contains("/@ls-p"), "{md}");
}

#[tokio::test]
async fn a_topic_description_reports_its_cross_links() {
    let c = Ctx::new("lt").await;
    let (r, p) = (&c.r, &c.p);
    c.analysis(p, "a", "Theirs.").await;
    c.trust().await;
    c.write(
        r,
        "/api/topics/mine",
        json!({"title": "Mine", "description": "[a](/@lt-p/analyses/a) [x](/@lt-p/analyses/x)"}),
    )
    .await;
    let topic = c.json(r, "/api/topics/mine").await;
    assert_eq!(
        topic["cross_links"],
        json!([
            {"path": "/@lt-p/analyses/a", "space": "lt-p", "kind": "analysis", "key": "a",
             "available": true},
            {"path": "/@lt-p/analyses/x", "space": "lt-p", "kind": "analysis", "key": "x",
             "available": false},
        ])
    );
}

#[tokio::test]
async fn a_link_to_the_own_space_by_slug_is_an_own_link() {
    let c = Ctx::new("lo").await;
    let r = &c.r;
    c.analysis(r, "a", "Target.").await;
    c.analysis(
        r,
        "x",
        "See [mine](/@LO-R/analyses/a) and [t](/analyses/a).",
    )
    .await;
    let row =
        c.db.conn
            .query_one(Statement::from_string(
                c.db.conn.get_database_backend(),
                "SELECT count(*) FILTER (WHERE to_space = '') AS own, \
                 count(*) FILTER (WHERE to_space <> '') AS cross FROM links",
            ))
            .await
            .expect("query")
            .expect("row");
    assert_eq!(row.try_get::<i64>("", "own").expect("own"), 1);
    assert_eq!(row.try_get::<i64>("", "cross").expect("cross"), 0);
    let a = c.json(r, "/api/analyses/a").await;
    assert_eq!(a["backlinks_total"], 1, "{a}");
    assert_eq!(a["backlinks"][0]["key"], "x", "{a}");
}
