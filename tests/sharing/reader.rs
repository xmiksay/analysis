//! Reads of a followed space: the views, its texts made readable here, its
//! charts, the merged search — and a space it does not follow invisible
//! everywhere.

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::Ctx;
use crate::common::request::req;

#[tokio::test]
async fn a_followed_space_is_read_only_through_its_views() {
    let c = Ctx::new("rv").await;
    let (r, p) = (&c.r, &c.p);
    let news = c
        .write(
            p,
            "/api/news",
            json!({"url": "https://news.example/x?a=1", "title": "N"}),
        )
        .await;
    let id = news["id"].as_str().expect("id").to_string();
    let attachment = "6f9619ff-8b86-d011-b42d-00c04fc964ff";
    let sha = "a".repeat(64);
    let body = format!(
        "See [the news](/news/{id}), [a file](/attachments/{attachment}), [the topic](/topics/t), \
         [its review](/topics/t/review), [mine](/@rv-r/analyses/own), [elsewhere](/@nope/analyses/z) \
         and ![a figure](/api/attachments/{attachment}/figures/{sha})."
    );
    c.analysis(p, "a", &body).await;
    c.write(p, "/api/analyses/a", json!({"news": [id]})).await;
    c.write(
        p,
        "/api/topics/t/overview/pg",
        json!({"title": "Page", "body": "[a](/analyses/a)"}),
    )
    .await;
    c.analysis(r, "own", "Mine.").await;
    c.trust().await;

    let a = c.json(r, "/api/shared/rv-p/analyses/a").await;
    let b = a["body"].as_str().expect("body");
    assert!(
        b.contains("[the news](<https://news.example/x?a=1>)"),
        "{b}"
    );
    assert!(
        b.contains(", a file, [the topic](</@rv-p/topics/t>), its review,"),
        "{b}"
    );
    assert!(b.contains("[mine](</analyses/own>)"), "{b}");
    assert!(
        b.contains("[elsewhere](/@nope/analyses/z)"),
        "kept for the UI: {b}"
    );
    assert!(
        b.contains(&format!(
            "![a figure](</api/shared/rv-p/figures/{attachment}/{sha}>)"
        )),
        "{b}"
    );
    assert_eq!(a["space"], json!({"slug": "rv-p", "name": "Space rv-p"}));
    assert_eq!(
        a["news"],
        json!([{"title": "N", "url": "https://news.example/x?a=1"}])
    );
    let cross: Vec<(String, bool)> = a["cross_links"]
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
        cross,
        [
            ("/@rv-r/analyses/own".into(), true),
            ("/@nope/analyses/z".into(), false)
        ]
    );
    // Its figure is not shown by any text: never served (nor listed).
    let figure = c
        .read(r, &format!("/api/shared/rv-p/figures/{attachment}/{sha}"))
        .await;
    assert_eq!(figure.status, StatusCode::NOT_FOUND);

    let tree = c.json(r, "/api/shared/rv-p/topics").await;
    assert_eq!(tree["items"][0]["slug"], "t");
    let topic = c.json(r, "/api/shared/rv-p/topics/t").await;
    assert_eq!(topic["pages"][0]["slug"], "pg");
    assert!(topic.get("review").is_none() && topic.get("backlinks").is_none());
    let page = c.json(r, "/api/shared/rv-p/topics/t/overview/pg").await;
    assert_eq!(page["body"], "[a](</@rv-p/analyses/a>)");
    let list = c.json(r, "/api/shared/rv-p/analyses?topic=t").await;
    assert_eq!(list["total"], 1);

    // Retracted: not shared; superseded: shared with its status.
    c.write(p, "/api/analyses/a", json!({"status": "retracted"}))
        .await;
    let gone = c.read(r, "/api/shared/rv-p/analyses/a").await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    assert_eq!(c.json(r, "/api/shared/rv-p/analyses").await["total"], 0);
    c.write(p, "/api/analyses/a", json!({"status": "active"}))
        .await;
    c.analysis(p, "b", "Newer").await;
    c.write(p, "/api/analyses/b", json!({"supersedes": "a"}))
        .await;
    let a = c.json(r, "/api/shared/rv-p/analyses/a").await;
    assert_eq!(
        (&a["status"], &a["superseded_by"]),
        (&json!("superseded"), &json!(["b"]))
    );

    // Writes never cross: the reader's own routes do not see the publisher.
    assert_eq!(
        c.read(r, "/api/analyses/a").await.status,
        StatusCode::NOT_FOUND
    );
    let put = c
        .call(
            r,
            &r.editor,
            Method::PUT,
            "/api/shared/rv-p/analyses/a",
            Some(json!({})),
        )
        .await;
    assert_eq!(put.status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn a_space_not_followed_is_invisible() {
    let c = Ctx::new("ri").await;
    let (r, p) = (&c.r, &c.p);
    c.analysis(p, "a", "Hidden widgets.").await;
    for path in [
        "/api/shared/ri-p/topics",
        "/api/shared/ri-p/topics/t",
        "/api/shared/ri-p/analyses",
        "/api/shared/ri-p/analyses/a",
        "/api/shared/ri-r/analyses",
        "/api/shared/nope/analyses",
        "/api/shared/BAD!/analyses",
    ] {
        assert_eq!(
            c.read(r, path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    let all = c.json(r, "/api/search?q=widgets&spaces=*").await;
    assert_eq!(all["total"], 0, "{all}");
    let named = c.read(r, "/api/search?q=widgets&spaces=ri-p").await;
    assert_eq!(named.json()["fields"]["spaces"], "unknown");
    let render = req(Method::POST, &r.host(), "/api/render?space=ri-p")
        .session(&r.viewer.session)
        .json(json!({"kind": "mermaid", "source": "pie\n\"a\": 1"}))
        .send(&c.app)
        .await;
    assert_eq!(render.status, StatusCode::NOT_FOUND);
    // A link to it is unavailable (a warning on write, `available: false` on read).
    let saved = c.analysis(r, "x", "[it](/@ri-p/analyses/a)").await;
    assert_eq!(saved["warnings"][0]["code"], "link_unknown", "{saved}");
    assert_eq!(saved["warnings"][0]["value"], "/@ri-p/analyses/a");
    let x = c.json(r, "/api/analyses/x").await;
    assert_eq!(x["cross_links"][0]["available"], false);
    c.trust().await;
    let x = c.json(r, "/api/analyses/x").await;
    assert_eq!(x["cross_links"][0]["available"], true, "{x}");
    assert_eq!(
        c.json(r, "/api/search?q=widgets&spaces=*").await["total"],
        1
    );
}

#[tokio::test]
async fn charts_draw_the_publishers_series_for_its_shared_texts() {
    let c = Ctx::new("rc").await;
    let (r, p) = (&c.r, &c.p);
    c.write(p, "/api/series/v", json!({"name": "V", "unit": "%"}))
        .await;
    let res = c
        .call(
            p,
            &p.editor,
            Method::POST,
            "/api/series/v/points",
            Some(json!({"points": [{"ts": "2026-01-01", "value": 1.0}, {"ts": "2026-02-01", "value": 2.0}]})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    c.analysis(
        p,
        "a",
        "Chart:\n\n```chart\nseries: v\nfrom: 2025-12-01\n```\n",
    )
    .await;
    c.trust().await;
    let render = |space: Option<&'static str>, source: &'static str| {
        let path = match space {
            Some(s) => format!("/api/render?space={s}"),
            None => "/api/render".into(),
        };
        req(Method::POST, &r.host(), &path)
            .session(&r.viewer.session)
            .json(json!({"kind": "chart", "source": source}))
            .send(&c.app)
    };
    let shared = render(Some("rc-p"), "series: v\nfrom: 2025-12-01\n").await;
    assert_eq!(shared.header("x-render-status"), "ok", "{}", shared.text());
    assert!(shared.text().contains("<svg"));
    // Not a block of a shared text: the publisher's series stay unlisted.
    let other = render(Some("rc-p"), "series: v\n").await;
    assert_eq!(other.header("x-render-status"), "error");
    // Without `space`: the reader's own series (it has none).
    let own = render(None, "series: v\nfrom: 2025-12-01\n").await;
    assert_eq!(own.header("x-render-status"), "error");
}

#[tokio::test]
async fn a_shared_chart_is_found_among_many_starting_alike() {
    let c = Ctx::new("rk").await;
    let (r, p) = (&c.r, &c.p);
    c.write(p, "/api/series/v", json!({"name": "V", "unit": "%"}))
        .await;
    // More texts than the candidates read, every one starting a chart alike.
    for i in 0..25 {
        let body = format!("```chart\nseries: v\nfrom: 2024-01-{:02}\n```\n", i + 1);
        c.analysis(p, &format!("d{i}"), &body).await;
    }
    c.analysis(p, "real", "```chart\nseries: v\nfrom: 2025-06-30\n```\n")
        .await;
    c.trust().await;
    let res = req(Method::POST, &r.host(), "/api/render?space=rk-p")
        .session(&r.viewer.session)
        .json(json!({"kind": "chart", "source": "series: v\nfrom: 2025-06-30\n"}))
        .send(&c.app)
        .await;
    assert_eq!(res.header("x-render-status"), "ok", "{}", res.text());
}

#[tokio::test]
async fn the_search_merges_followed_spaces() {
    let c = Ctx::new("rs").await;
    let (r, p) = (&c.r, &c.p);
    c.analysis(p, "a", "Shared gadgets.").await;
    c.write(
        p,
        "/api/topics/gadgets",
        json!({"title": "Gadgets", "description": "All gadgets"}),
    )
    .await;
    c.write(
        p,
        "/api/topics/t/overview/g",
        json!({"title": "G", "body": "Gadgets page"}),
    )
    .await;
    c.analysis(p, "gone", "Retracted gadgets.").await;
    c.write(p, "/api/analyses/gone", json!({"status": "retracted"}))
        .await;
    c.write(
        p,
        "/api/news",
        json!({"url": "https://n.example/1", "title": "Gadgets news"}),
    )
    .await;
    c.analysis(r, "mine", "My gadgets.").await;
    c.trust().await;

    let own = c.json(r, "/api/search?q=gadgets").await;
    let hits = |v: &serde_json::Value| -> Vec<(String, String, String)> {
        let mut out: Vec<(String, String, String)> = v["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|h| {
                let s = |k: &str| h[k].as_str().unwrap_or_default().to_string();
                (s("space"), s("kind"), s("key"))
            })
            .collect();
        out.sort();
        out
    };
    assert_eq!(
        hits(&own),
        [("rs-r".into(), "analysis".into(), "mine".into())]
    );
    let all = c.json(r, "/api/search?q=gadgets&spaces=*").await;
    let want: Vec<(String, String, String)> = vec![
        ("rs-p".into(), "analysis".into(), "a".into()),
        ("rs-p".into(), "overview".into(), "t/g".into()),
        ("rs-p".into(), "topic".into(), "gadgets".into()),
        ("rs-r".into(), "analysis".into(), "mine".into()),
    ];
    assert_eq!(
        hits(&all),
        want,
        "no news, no retracted analysis of the publisher"
    );
    let only = c
        .json(r, "/api/search?q=gadgets&spaces=rs-p&kind=topic")
        .await;
    assert_eq!(
        hits(&only),
        [("rs-p".into(), "topic".into(), "gadgets".into())]
    );
    // The own topic filter leaves the followed spaces out.
    let filtered = c.json(r, "/api/search?q=gadgets&spaces=*&topic=t").await;
    assert_eq!(
        hits(&filtered),
        [("rs-r".into(), "analysis".into(), "mine".into())]
    );
}

#[tokio::test]
async fn a_removed_link_never_joins_its_neighbours_into_one() {
    let c = Ctx::new("rj").await;
    let (r, p) = (&c.r, &c.p);
    let id = "6f9619ff-8b86-d011-b42d-00c04fc964ff";
    let body = format!(
        "[alt][](/attachments/{id})(/news/{id}) [x][](/attachments/{id})(/api/spaces) \
         ![a][](/attachments/{id})(/api/media/k.png)"
    );
    c.analysis(p, "a", &body).await;
    c.trust().await;

    let a = c.json(r, "/api/shared/rj-p/analyses/a").await;
    assert_eq!(a["body"], "alt x a");
}
