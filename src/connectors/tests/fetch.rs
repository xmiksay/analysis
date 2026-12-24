//! [`fetch`] over a fake [`Http`].

use std::sync::Mutex;

use serde_json::json;

use super::super::*;
use super::{d, pairs};

/// Answers by URL path; records every request (`provider path?query`).
#[derive(Default)]
struct Fake {
    bodies: Vec<(&'static str, &'static str)>,
    seen: Mutex<Vec<String>>,
}

impl Fake {
    fn new(bodies: &[(&'static str, &'static str)]) -> Self {
        Self {
            bodies: bodies.to_vec(),
            seen: Mutex::default(),
        }
    }

    fn answer(&self, provider: Provider, url: &Url) -> Result<&'static str, HttpError> {
        let line = format!(
            "{} {}?{}",
            provider.as_str(),
            url.path(),
            url.query().unwrap_or("")
        );
        if let Ok(mut seen) = self.seen.lock() {
            seen.push(line);
        }
        self.bodies
            .iter()
            .find(|(p, _)| url.path() == *p)
            .map(|(_, b)| *b)
            .ok_or(HttpError::Status(404))
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl Http for Fake {
    async fn get(&self, provider: Provider, url: Url) -> Result<Vec<u8>, HttpError> {
        if url.path() == "/limited" {
            return Err(HttpError::Status(429));
        }
        self.answer(provider, &url).map(|b| b.as_bytes().to_vec())
    }

    async fn get_lines(
        &self,
        provider: Provider,
        url: Url,
        needles: &[String],
    ) -> Result<Vec<String>, HttpError> {
        let body = self.answer(provider, &url)?;
        let mut lines = body.lines();
        let mut out: Vec<String> = lines.next().map(str::to_string).into_iter().collect();
        out.extend(
            lines
                .filter(|l| needles.iter().all(|n| l.contains(n.as_str())))
                .map(str::to_string),
        );
        Ok(out)
    }
}

fn connector(kind: ConnectorKind, params: serde_json::Value, t: ConnectorTransform) -> Connector {
    params::validate(&ConnectorInput {
        kind,
        params: params.as_object().cloned(),
        transform: Some(t),
    })
    .expect("valid")
}

async fn run(
    http: &Fake,
    c: &Connector,
    key: Option<&str>,
    window: Window,
) -> Result<Vec<Obs>, Error> {
    run_after(http, c, key, window, None).await
}

/// [`run`] of a series whose latest stored point is `last`.
async fn run_after(
    http: &Fake,
    c: &Connector,
    key: Option<&str>,
    window: Window,
    last: Option<Last>,
) -> Result<Vec<Obs>, Error> {
    let bases = Bases::all("http://stub.test");
    let src = Source {
        connector: c,
        key,
        bases: &bases,
        last,
    };
    fetch(http, src, window).await
}

fn last(date: &str, value: f64) -> Option<Last> {
    Some(Last {
        date: d(date),
        value,
    })
}

#[tokio::test]
async fn fetch_asks_the_fixed_urls_and_cuts_the_window() {
    let fake = Fake::new(&[(
        "/cs/financni-trhy/devizovy-trh/kurzy-devizoveho-trhu/kurzy-devizoveho-trhu/rok.txt",
        fixture!("cnb_fx_2026.txt"),
    )]);
    let c = connector(
        ConnectorKind::CnbFx,
        json!({"currency": "eur"}),
        ConnectorTransform::None,
    );
    let w = Window {
        from: d("2026-01-05"),
        to: d("2026-01-07"),
        backfill: false,
    };
    let got = run(&fake, &c, None, w).await.expect("fx");
    assert_eq!(pairs(&got).len(), 3);
    assert_eq!(
        fake.seen(),
        [
            "cnb /cs/financni-trhy/devizovy-trh/kurzy-devizoveho-trhu/kurzy-devizoveho-trhu/rok.txt?rok=2026"
        ]
    );
    // A window over the new year reads both years.
    let w = Window {
        from: d("2025-12-20"),
        to: d("2026-01-02"),
        backfill: false,
    };
    run(&fake, &c, None, w).await.expect("fx");
    assert_eq!(fake.seen().len(), 3);
    let unknown = connector(
        ConnectorKind::CnbFx,
        json!({"currency": "XYZ"}),
        ConnectorTransform::None,
    );
    assert!(matches!(
        run(&fake, &unknown, None, w).await,
        Err(Error::Invalid(_))
    ));
}

#[tokio::test]
async fn a_backfilled_step_series_keeps_its_starting_value() {
    let fake = Fake::new(&[(
        "/cs/casto-kladene-dotazy/.galleries/vyvoj_repo_historie.txt",
        fixture!("cnb_repo.txt"),
    )]);
    let c = connector(ConnectorKind::CnbRepo, json!({}), ConnectorTransform::None);
    let w = Window::new(d("2026-12-24"), true);
    let got = run(&fake, &c, None, w).await.expect("repo");
    // The change of 2016-11-... is the rate on 2016-12-24 (from before the window).
    assert!(
        got[0].date < w.from && got[1].date >= w.from,
        "{:?}",
        &got[..2]
    );
    let recent = run(&fake, &c, None, Window::new(d("2026-11-10"), false))
        .await
        .expect("recent");
    assert_eq!(pairs(&recent), [("2026-11-06".into(), 4.0)]);
}

#[tokio::test]
async fn keyed_providers_need_their_key_and_map_429() {
    let fake = Fake::new(&[("/fred/series/observations", fixture!("fred_dgs10.json"))]);
    let c = connector(
        ConnectorKind::Fred,
        json!({"id": "dgs10"}),
        ConnectorTransform::None,
    );
    let w = Window::new(d("2026-12-24"), false);
    assert_eq!(run(&fake, &c, None, w).await, Err(Error::KeyMissing));
    assert!(fake.seen().is_empty());
    let got = run(&fake, &c, Some("k3y"), w).await.expect("fred");
    assert_eq!(got.len(), 4);
    let seen = fake.seen();
    assert!(seen[0].starts_with("fred /fred/series/observations?series_id=DGS10&api_key=k3y&file_type=json&observation_start=2026-12-14"), "{seen:?}");
    let bases = Bases {
        fred: "http://stub.test/limited#".into(),
        ..Bases::all("http://stub.test")
    };
    let src = Source {
        connector: &c,
        key: Some("k"),
        bases: &bases,
        last: None,
    };
    assert_eq!(fetch(&fake, src, w).await, Err(Error::RateLimited));
    assert_eq!(Error::from(HttpError::Status(503)).to_string(), "HTTP 503");
}

#[tokio::test]
async fn a_new_split_refetches_the_whole_history_once() {
    let fake = Fake::new(&[("/tiingo/daily/NVDA/prices", fixture!("tiingo_split.json"))]);
    let sym = json!({"symbol": "nvda"});
    let c = connector(ConnectorKind::Tiingo, sym, ConnectorTransform::None);
    let w = Window::new(d("2026-12-24"), false);
    // The split of 12-18 is after the last stored point: refetched.
    run_after(&fake, &c, Some("t"), w, last("2026-12-17", 1.0))
        .await
        .expect("tiingo");
    let seen = fake.seen();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(seen[0].contains("startDate=2026-12-14"), "{seen:?}");
    assert!(seen[1].contains("startDate=2016-12-24"), "{seen:?}");
    // Known already (stored after it), or nothing stored: no refetch.
    run_after(&fake, &c, Some("t"), w, last("2026-12-18", 1.0))
        .await
        .expect("known");
    run(&fake, &c, Some("t"), w).await.expect("none stored");
    assert_eq!(fake.seen().len(), 4);

    let fake = Fake::new(&[("/time_series", fixture!("twelvedata_nvda.json"))]);
    let sym = json!({"symbol": "NVDA"});
    let c = connector(ConnectorKind::Twelvedata, sym, ConnectorTransform::None);
    // The stored close of 12-17 was 10× the new adjusted one: a split.
    let got = run_after(&fake, &c, Some("t"), w, last("2026-12-17", 1815.0)).await;
    assert_eq!(got.expect("twelvedata").len(), 2);
    let seen = fake.seen();
    assert!(
        seen[0]
            .starts_with("twelvedata /time_series?symbol=NVDA&interval=1day&start_date=2026-12-14"),
        "{seen:?}"
    );
    assert!(seen[1].contains("start_date=2016-12-24"), "{seen:?}");
    // The same close: one request, no split endpoint.
    run_after(&fake, &c, Some("t"), w, last("2026-12-17", 181.5))
        .await
        .expect("same");
    assert_eq!(fake.seen().len(), 3);
}

#[tokio::test]
async fn a_daily_run_reaches_back_to_the_last_monthly_point() {
    let fake = Fake::new(&[("/fred/series/observations", fixture!("fred_dgs10.json"))]);
    let c = connector(
        ConnectorKind::Fred,
        json!({"id": "UNRATE"}),
        ConnectorTransform::None,
    );
    let w = Window::for_run(d("2026-12-24"), false, Some(d("2026-10-01")));
    assert_eq!(w.from, d("2026-10-01"));
    run(&fake, &c, Some("k"), w).await.expect("fred");
    assert!(
        fake.seen()[0].contains("observation_start=2026-10-01"),
        "{:?}",
        fake.seen()
    );
    // Recent points, a backfill, a point older than the backfill: as before.
    let today = d("2026-12-24");
    assert_eq!(
        Window::for_run(today, false, Some(today)),
        Window::new(today, false)
    );
    assert_eq!(
        Window::for_run(today, true, Some(d("2026-10-01"))),
        Window::new(today, true)
    );
    assert_eq!(
        Window::for_run(today, false, Some(d("2001-01-01"))).from,
        d("2016-12-24")
    );

    // ČSÚ: the file is read only once a new month can be out (≥ 60 days).
    let fake = Fake::new(&[(
        "/opendata/sady/CEN0101E/distribuce/csv",
        fixture!("csu_cen0101e.csv"),
    )]);
    let c = connector(ConnectorKind::CsuCpi, json!({}), ConnectorTransform::YoyPct);
    let w = Window::for_run(today, false, Some(d("2026-11-01")));
    let got = run_after(&fake, &c, None, w, last("2026-11-01", 2.4)).await;
    assert_eq!(got.expect("skipped"), Vec::new());
    assert!(fake.seen().is_empty());
    let later = d("2027-01-05");
    let w = Window::for_run(later, false, Some(d("2026-11-01")));
    let got = run_after(&fake, &c, None, w, last("2026-11-01", 2.4))
        .await
        .expect("cpi");
    assert_eq!(
        got.iter().map(|o| o.date).collect::<Vec<_>>(),
        [d("2026-11-01")]
    );
    // A backfill always reads it.
    run_after(
        &fake,
        &c,
        None,
        Window::new(today, true),
        last("2026-11-01", 2.4),
    )
    .await
    .expect("bf");
    assert_eq!(fake.seen().len(), 2);
}

#[tokio::test]
async fn yoy_reaches_back_a_year_for_its_bases() {
    let fake = Fake::new(&[(
        "/opendata/sady/CEN0101E/distribuce/csv",
        fixture!("csu_cen0101e.csv"),
    )]);
    let c = connector(ConnectorKind::CsuCpi, json!({}), ConnectorTransform::YoyPct);
    let w = Window::new(d("2026-12-24"), true);
    let got = run(&fake, &c, None, w).await.expect("cpi");
    let want = [(102.7 / 100.3 - 1.0) * 100.0, (103.0 / 100.6 - 1.0) * 100.0];
    assert_eq!(got.len(), 4, "{got:?}");
    assert!((got[3].value - want[0]).abs() < 1e-9);
    assert!((got[2].value - want[1]).abs() < 1e-9);
    let recent = run(&fake, &c, None, Window::new(d("2026-11-05"), false))
        .await
        .expect("recent");
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].date, d("2026-11-01"));
}

#[test]
fn finish_dedups_sorts_and_widens_ohlc() {
    let w = Window {
        from: d("2026-01-02"),
        to: d("2026-01-03"),
        backfill: false,
    };
    let bar = Obs {
        ohlc: Some(Ohlc {
            open: 10.0,
            high: 10.5,
            low: 9.9,
        }),
        ..Obs::new(d("2026-01-03"), 10.6)
    };
    let got = finish(
        vec![
            bar,
            Obs::new(d("2026-01-02"), 1.0),
            Obs::new(d("2026-01-02"), 2.0),
            Obs::new(d("2026-01-01"), 0.0),
        ],
        ConnectorTransform::None,
        w,
        false,
    );
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].value, 2.0);
    assert_eq!(
        got[1].ohlc,
        Some(Ohlc {
            open: 10.0,
            high: 10.6,
            low: 9.9
        })
    );
}

#[test]
fn attribution_per_kind() {
    let c = connector(
        ConnectorKind::Fred,
        json!({"id": "MORTGAGE30US"}),
        ConnectorTransform::None,
    );
    assert!(c.attribution().text.ends_with("Freddie Mac"));
    let c = connector(
        ConnectorKind::Arad,
        json!({"indicator": "X"}),
        ConnectorTransform::None,
    );
    assert_eq!(
        c.attribution().url.as_deref(),
        Some("https://www.cnb.cz/arad/")
    );
    let c = connector(
        ConnectorKind::CnbPribor,
        json!({"tenor": "3m"}),
        ConnectorTransform::None,
    );
    assert_eq!(c.attribution().text, "Zdroj: ČNB");
    for k in ConnectorKind::ALL {
        assert_eq!(ConnectorKind::parse(k.as_str()), Some(k));
        assert!(k.provider().kinds().contains(&k));
    }
    assert_eq!(Window::new(d("2026-12-24"), false).from, d("2026-12-14"));
    assert_eq!(Window::new(d("2026-12-24"), true).from, d("2016-12-24"));
}
