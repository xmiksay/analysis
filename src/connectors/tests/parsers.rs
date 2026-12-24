//! Each parser against its recorded response.

use super::super::*;
use super::{d, pairs};

#[test]
fn cnb_fx_per_unit() {
    let body = fixture!("cnb_fx_2026.txt");
    let (eur, found) = cnb::parse_fx(body, "EUR");
    assert!(found);
    assert_eq!(eur.len(), 14);
    assert_eq!(
        pairs(&eur[..2]),
        [("2026-01-02".into(), 24.17), ("2026-01-05".into(), 24.195)]
    );
    let (jpy, _) = cnb::parse_fx(body, "JPY");
    assert_eq!(pairs(&jpy[..1]), [("2026-01-02".into(), 0.13141)]);
    assert_eq!(cnb::parse_fx(body, "XYZ"), (Vec::new(), false));
    // A header repeated mid-year with another list of currencies.
    let changed =
        "Datum|1 EUR|1 USD\n02.01.2026|24,1|20,0\nDatum|1 USD|1 EUR\n05.01.2026|21,0|25,0\n";
    assert_eq!(
        pairs(&cnb::parse_fx(changed, "EUR").0),
        [("2026-01-02".into(), 24.1), ("2026-01-05".into(), 25.0)]
    );
}

#[test]
fn cnb_repo_rate_changes() {
    let obs = cnb::parse_repo(fixture!("cnb_repo.txt"));
    assert_eq!(obs.len(), 118);
    assert_eq!(pairs(&obs[..1]), [("1995-12-08".into(), 11.3)]);
    assert_eq!(pairs(&obs[117..]), [("2026-11-06".into(), 4.0)]);
}

#[test]
fn cnb_pribor_by_tenor() {
    let body = fixture!("cnb_pribor_2026.txt");
    let m3 = cnb::parse_pribor(body, "3m").expect("3m");
    assert_eq!(m3.len(), 11);
    assert_eq!(pairs(&m3[..1]), [("2026-01-02".into(), 3.52)]);
    assert_eq!(pairs(&m3[10..]), [("2026-12-16".into(), 4.1)]);
    assert_eq!(
        pairs(&cnb::parse_pribor(body, "1d").expect("1d")[..1]),
        [("2026-01-02".into(), 3.5)]
    );
    // 2026 has no 2-month fixings: published empty.
    assert!(cnb::parse_pribor(body, "2m").expect("2m").is_empty());
    assert!(
        cnb::parse_pribor("No data for requested parameters", "3m")
            .expect("none")
            .is_empty()
    );
    assert!(matches!(
        cnb::parse_pribor("|x|\nDatum|A|B\n", "3m"),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn csu_cpi_latest_base_monthly() {
    let body = fixture!("csu_cen0101e.csv");
    let total = csu::parse(body, "0").expect("total");
    assert_eq!(
        pairs(&total),
        [
            ("2024-10-01".into(), 98.1),
            ("2024-11-01".into(), 98.2),
            ("2025-10-01".into(), 100.6),
            ("2025-11-01".into(), 100.3),
            ("2026-10-01".into(), 103.0),
            ("2026-11-01".into(), 102.7),
        ]
    );
    let food = csu::parse(body, "01").expect("food");
    assert_eq!(food.len(), 2);
    assert!(csu::parse(body, "099").expect("none").is_empty());
    // The streaming prefilter keeps every wanted row.
    let needles = csu::needles("0");
    let kept = body
        .lines()
        .filter(|l| needles.iter().all(|n| l.contains(n.as_str())))
        .count();
    assert_eq!(kept, 24);
    assert!(matches!(
        csu::parse("a,b\n1,2\n", "0"),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn ecb_daily_series() {
    let estr = ecb::parse(fixture!("ecb_estr.csv")).expect("estr");
    assert_eq!(estr.len(), 10);
    assert_eq!(pairs(&estr[9..]), [("2026-12-23".into(), 2.697)]);
    let dfr = ecb::parse(fixture!("ecb_dfr.csv")).expect("dfr");
    assert_eq!(pairs(&dfr[22..]), [("2026-12-23".into(), 2.75)]);
    assert!(ecb::parse("").expect("empty").is_empty());
    let monthly = "KEY,FREQ,TIME_PERIOD,OBS_VALUE\nICP.M.X,M,2026-10,2.1\nICP.M.X,M,2026-11,\n";
    assert_eq!(
        pairs(&ecb::parse(monthly).expect("monthly")),
        [("2026-10-01".into(), 2.1)]
    );
}

#[test]
fn fred_and_arad() {
    let dgs10 = fred::parse(fixture!("fred_dgs10.json").as_bytes()).expect("fred");
    assert_eq!(dgs10.len(), 4, "the `.` is left out");
    assert_eq!(pairs(&dgs10[3..]), [("2026-12-18".into(), 4.3)]);
    assert!(fred::parse(fixture!("fred_error.json").as_bytes()).is_err());
    let arad = arad::parse(fixture!("arad_data.csv"), "MIRFMDF12ERATPECD").expect("arad");
    assert_eq!(
        pairs(&arad),
        [("2026-09-30".into(), 4.62), ("2026-10-31".into(), 4.58)]
    );
    assert!(
        arad::parse(fixture!("arad_data.csv"), "OTHER")
            .expect("other")
            .is_empty()
    );
}

#[test]
fn stocks_adjusted_ohlcv() {
    let (t, split) = tiingo::parse(fixture!("tiingo_nvda.json").as_bytes()).expect("tiingo");
    assert!(split.is_empty());
    assert_eq!(t.len(), 2);
    assert_eq!(t[1].value, 183.99);
    assert_eq!(
        t[1].ohlc,
        Some(Ohlc {
            open: 180.99,
            high: 184.99,
            low: 180.49
        })
    );
    assert_eq!(t[1].volume, Some(160_000_000.0));
    let (_, split) = tiingo::parse(fixture!("tiingo_split.json").as_bytes()).expect("split");
    assert_eq!(split, [d("2026-12-18")]);

    let td = twelvedata::parse(fixture!("twelvedata_nvda.json").as_bytes()).expect("td");
    assert_eq!(td.len(), 2);
    assert_eq!(
        td[0].ohlc,
        Some(Ohlc {
            open: 180.1,
            high: 183.2,
            low: 179.9
        })
    );
    assert_eq!(td[0].value, 181.5);
    assert_eq!(
        twelvedata::parse(fixture!("twelvedata_error.json").as_bytes()),
        Err(Error::RateLimited)
    );
    let no_data = br#"{"code":400,"message":"No data is available on the specified dates.","status":"error"}"#;
    assert_eq!(twelvedata::parse(no_data), Ok(Vec::new()));
    let bad = br#"{"code":401,"message":"apikey","status":"error"}"#;
    assert_eq!(
        twelvedata::parse(bad),
        Err(Error::Fetch("Twelve Data error 401".into()))
    );
    // A stored close moved by the new adjustment: a split (a dividend's ~1 % is not).
    let last = |date: &str, value: f64| Last {
        date: d(date),
        value,
    };
    assert!(twelvedata::adjusted(&td, last("2026-12-17", 1815.0)));
    assert!(twelvedata::adjusted(&td, last("2026-12-17", 121.0)));
    assert!(!twelvedata::adjusted(&td, last("2026-12-17", 183.3)));
    assert!(!twelvedata::adjusted(&td, last("2026-12-01", 1815.0)));
}
