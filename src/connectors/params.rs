//! Validation of a connector's `params` per kind: known names only, each
//! value a string of its form, normalized (upper-case codes) — the fixed URL
//! of the kind is the only place they go.

use serde_json::{Map, Value};

use super::{Connector, ConnectorInput, ConnectorKind};

/// PRIBOR tenors as the ČNB file labels them.
pub const TENORS: [(&str, &str); 9] = [
    ("1d", "1 den"),
    ("1w", "7 dní"),
    ("2w", "14 dní"),
    ("1m", "1 měsíc"),
    ("2m", "2 měsíce"),
    ("3m", "3 měsíce"),
    ("6m", "6 měsíců"),
    ("9m", "9 měsíců"),
    ("1y", "1 rok"),
];

/// A refused field: its path under `connector` and the reason
/// (`required`, `invalid`, `unknown`).
pub type Refusal = (String, &'static str);

type Check = fn(&str) -> Option<String>;

/// A kind's parameters: name, required, the check that normalizes it, the
/// default of an optional one.
fn spec(kind: ConnectorKind) -> &'static [(&'static str, bool, Check, Option<&'static str>)] {
    match kind {
        ConnectorKind::CnbFx => &[("currency", true, currency, None)],
        ConnectorKind::CnbRepo => &[],
        ConnectorKind::CnbPribor => &[("tenor", true, tenor, None)],
        ConnectorKind::CsuCpi => &[("index", false, coicop, Some("0"))],
        ConnectorKind::Ecb => &[("key", true, ecb_key, None)],
        ConnectorKind::Fred => &[("id", true, code::<50>, None)],
        ConnectorKind::Arad => &[("indicator", true, code::<60>, None)],
        ConnectorKind::Tiingo | ConnectorKind::Twelvedata => &[("symbol", true, symbol, None)],
    }
}

/// The input validated and normalized.
pub fn validate(input: &ConnectorInput) -> Result<Connector, Refusal> {
    let path = |name: &str| format!("connector.params.{name}");
    let given = input.params.clone().unwrap_or_default();
    let spec = spec(input.kind);
    if let Some(unknown) = given.keys().find(|k| !spec.iter().any(|(n, ..)| n == k)) {
        return Err((path(unknown), "unknown"));
    }
    let mut params = Map::new();
    for (name, required, check, default) in spec {
        let value = match given.get(*name) {
            None | Some(Value::Null) => match default {
                Some(d) => d.to_string(),
                None if *required => return Err((path(name), "required")),
                None => continue,
            },
            Some(Value::String(s)) => check(s.trim()).ok_or_else(|| (path(name), "invalid"))?,
            Some(_) => return Err((path(name), "invalid")),
        };
        params.insert((*name).to_string(), Value::String(value));
    }
    Ok(Connector {
        kind: input.kind,
        params,
        transform: input.transform.unwrap_or_default(),
    })
}

fn all(s: &str, ok: impl Fn(char) -> bool) -> bool {
    !s.is_empty() && s.chars().all(ok)
}

/// ISO 4217 letters, not the crown itself (rates are CZK per unit).
fn currency(s: &str) -> Option<String> {
    let s = s.to_ascii_uppercase();
    (s.len() == 3 && all(&s, |c| c.is_ascii_uppercase()) && s != "CZK").then_some(s)
}

fn tenor(s: &str) -> Option<String> {
    let s = s.to_ascii_lowercase();
    TENORS.iter().any(|(t, _)| *t == s).then_some(s)
}

/// `0` (the total) or a COICOP division (2 digits) / group or class (3–4).
fn coicop(s: &str) -> Option<String> {
    (s == "0" || ((2..=4).contains(&s.len()) && all(s, |c| c.is_ascii_digit())))
        .then(|| s.to_string())
}

/// `FLOW.DIMENSIONS`, e.g. `EST.B.EU000A2X2A25.WT` (`+` joins values).
fn ecb_key(s: &str) -> Option<String> {
    let s = s.to_ascii_uppercase();
    let (flow, rest) = s.split_once('.')?;
    let ok = s.len() <= 200
        && all(flow, |c| c.is_ascii_alphanumeric() || c == '_')
        && all(rest, |c| c.is_ascii_alphanumeric() || "_.+-".contains(c))
        && !rest.starts_with('.')
        && !rest.ends_with('.');
    ok.then_some(s)
}

/// A provider's series code: letters, digits, `_`; at most `N`.
fn code<const N: usize>(s: &str) -> Option<String> {
    let s = s.to_ascii_uppercase();
    (s.len() <= N && all(&s, |c| c.is_ascii_alphanumeric() || c == '_')).then_some(s)
}

/// A ticker: letters, digits, `.`, `-` (≤ 20), starting with a letter or digit.
fn symbol(s: &str) -> Option<String> {
    let s = s.to_ascii_uppercase();
    let first = s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric());
    (first && s.len() <= 20 && all(&s, |c| c.is_ascii_alphanumeric() || ".-".contains(c)))
        .then_some(s)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::ConnectorTransform;
    use super::*;

    fn input(kind: ConnectorKind, params: serde_json::Value) -> ConnectorInput {
        ConnectorInput {
            kind,
            params: params.as_object().cloned(),
            transform: None,
        }
    }

    fn ok(kind: ConnectorKind, params: serde_json::Value) -> serde_json::Value {
        serde_json::Value::Object(validate(&input(kind, params)).expect("valid").params)
    }

    fn refused(kind: ConnectorKind, params: serde_json::Value) -> (String, &'static str) {
        validate(&input(kind, params)).expect_err("refused")
    }

    #[test]
    fn params_are_normalized() {
        use ConnectorKind::*;
        assert_eq!(
            ok(CnbFx, json!({"currency": " eur "})),
            json!({"currency": "EUR"})
        );
        assert_eq!(ok(CnbRepo, json!({})), json!({}));
        assert_eq!(
            ok(CnbPribor, json!({"tenor": "3M"})),
            json!({"tenor": "3m"})
        );
        assert_eq!(ok(CsuCpi, json!({})), json!({"index": "0"}));
        assert_eq!(ok(CsuCpi, json!({"index": null})), json!({"index": "0"}));
        assert_eq!(ok(CsuCpi, json!({"index": "011"})), json!({"index": "011"}));
        assert_eq!(
            ok(Ecb, json!({"key": "est.b.EU000A2X2A25.wt"})),
            json!({"key": "EST.B.EU000A2X2A25.WT"})
        );
        assert_eq!(ok(Fred, json!({"id": "dgs10"})), json!({"id": "DGS10"}));
        assert_eq!(
            ok(Arad, json!({"indicator": "MIRFMDF12ERATPECD"})),
            json!({"indicator": "MIRFMDF12ERATPECD"})
        );
        assert_eq!(
            ok(Tiingo, json!({"symbol": "brk-b"})),
            json!({"symbol": "BRK-B"})
        );
        let c = validate(&ConnectorInput {
            transform: Some(ConnectorTransform::YoyPct),
            ..input(Fred, json!({"id": "CPIAUCSL"}))
        })
        .expect("valid");
        assert_eq!(c.transform, ConnectorTransform::YoyPct);
        assert_eq!(
            validate(&input(CnbRepo, json!(null)))
                .expect("no params")
                .params
                .len(),
            0
        );
    }

    #[test]
    fn bad_params_name_their_path() {
        use ConnectorKind::*;
        let p = |n: &str| format!("connector.params.{n}");
        assert_eq!(refused(CnbFx, json!({})), (p("currency"), "required"));
        assert_eq!(
            refused(CnbFx, json!({"currency": "CZK"})),
            (p("currency"), "invalid")
        );
        assert_eq!(
            refused(CnbFx, json!({"currency": "EURO"})),
            (p("currency"), "invalid")
        );
        assert_eq!(
            refused(CnbFx, json!({"currency": 1})),
            (p("currency"), "invalid")
        );
        assert_eq!(
            refused(CnbFx, json!({"currency": "EUR", "x": 1})),
            (p("x"), "unknown")
        );
        assert_eq!(
            refused(CnbRepo, json!({"tenor": "1d"})),
            (p("tenor"), "unknown")
        );
        assert_eq!(
            refused(CnbPribor, json!({"tenor": "5y"})),
            (p("tenor"), "invalid")
        );
        assert_eq!(
            refused(CsuCpi, json!({"index": "1"})),
            (p("index"), "invalid")
        );
        assert_eq!(
            refused(CsuCpi, json!({"index": "01a"})),
            (p("index"), "invalid")
        );
        for bad in ["EST", "EST.", ".B", "EST.B/../x", "EST.B?x=1", "EST..B."] {
            assert_eq!(
                refused(Ecb, json!({"key": bad})),
                (p("key"), "invalid"),
                "{bad}"
            );
        }
        assert_eq!(
            refused(Fred, json!({"id": "DGS10&x=1"})),
            (p("id"), "invalid")
        );
        assert_eq!(refused(Fred, json!({"id": ""})), (p("id"), "invalid"));
        assert_eq!(refused(Arad, json!({})), (p("indicator"), "required"));
        for bad in ["../x", "A/B", "-X", "", "ABCDEFGHIJKLMNOPQRSTU"] {
            assert_eq!(
                refused(Twelvedata, json!({"symbol": bad})),
                (p("symbol"), "invalid")
            );
        }
    }
}
