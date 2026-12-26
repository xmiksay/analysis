//! Request extractors whose rejections answer the JSON error format, and the
//! status of an upsert's answer.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{StatusCode, Uri};
use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_path_to_error::Segment;
use uuid::Uuid;

use crate::domain::validate;
use crate::error::AppError;

/// The status of an upsert's answer: `201` when it created the record, else `200`.
pub fn upsert_status(created: bool) -> StatusCode {
    if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    }
}

/// `axum::Json`, but a bad body is `400 {"code":"bad_request"}` instead of plain
/// text and a field the input does not have (`#[serde(deny_unknown_fields)]`)
/// is `422` [`Rejected::Unknown`]; every string (and key) is taken as
/// [`validate::stored_text`].
pub struct Body<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, AppError> {
        let axum::Json(value) = axum::Json::<Value>::from_request(req, state)
            .await
            .map_err(|_: JsonRejection| AppError::BadRequest)?;
        Ok(Body(from_value(stored(value))?))
    }
}

/// Why a JSON value is not the expected input.
#[derive(Debug)]
pub enum Rejected {
    /// A field the input does not have: `422 validation`, `fields.{path} =
    /// unknown` (`nope`; nested: `sources[0].nope`).
    Unknown(String),
    /// Anything else (a wrong type, a missing required key): `400 bad_request`.
    Malformed(serde_json::Error),
}

impl From<Rejected> for AppError {
    fn from(r: Rejected) -> Self {
        match r {
            Rejected::Unknown(name) => AppError::field(&name, "unknown"),
            Rejected::Malformed(_) => AppError::BadRequest,
        }
    }
}

/// `value` as a `T` (the REST bodies and the MCP tool arguments).
pub fn from_value<T: DeserializeOwned>(value: Value) -> Result<T, Rejected> {
    serde_path_to_error::deserialize(value).map_err(|e| match unknown_field(&e) {
        Some(path) => Rejected::Unknown(path),
        None => Rejected::Malformed(e.into_inner()),
    })
}

/// The path of an unknown field. serde fails on the map key itself, so the
/// path ends with that key verbatim (whatever characters it holds); the
/// message prefix is serde's only signal that the key was unknown.
fn unknown_field(e: &serde_path_to_error::Error<serde_json::Error>) -> Option<String> {
    let unknown = e.inner().to_string().starts_with("unknown field `");
    let at_key = matches!(e.path().iter().next_back(), Some(Segment::Map { .. }));
    (unknown && at_key).then(|| e.path().to_string())
}

/// `value` with C0 controls dropped from every string and key: Postgres
/// refuses `\0` in `text`, so a write would fail with a 500. Recursion is
/// bounded: serde_json refuses documents nested over 128 deep.
pub fn stored(value: Value) -> Value {
    match value {
        Value::String(s) => Value::String(validate::stored_text(s)),
        Value::Array(items) => Value::Array(items.into_iter().map(stored).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (validate::stored_text(k), stored(v)))
                .collect(),
        ),
        v @ (Value::Null | Value::Bool(_) | Value::Number(_)) => v,
    }
}

/// `axum::extract::Query`, but an unparsable query string is `400 {"code":"bad_request"}`;
/// parameters are taken as [`validate::stored_line`] (a `%00` would fail a query).
pub struct Params<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Params<T> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, AppError> {
        let query = parts.uri.query().unwrap_or_default();
        let has_controls = url::form_urlencoded::parse(query.as_bytes())
            .any(|(k, v)| k.bytes().chain(v.bytes()).any(|b| b < b' '));
        if !has_controls {
            return axum::extract::Query::<T>::from_request_parts(parts, state)
                .await
                .map(|axum::extract::Query(v)| Params(v))
                .map_err(|_: QueryRejection| AppError::BadRequest);
        }
        let cleaned: String = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(url::form_urlencoded::parse(query.as_bytes()).map(|(k, v)| {
                (
                    validate::stored_line(k.into_owned()),
                    validate::stored_line(v.into_owned()),
                )
            }))
            .finish();
        let uri: Uri = format!("/?{cleaned}")
            .parse()
            .map_err(|_| AppError::BadRequest)?;
        axum::extract::Query::<T>::try_from_uri(&uri)
            .map(|axum::extract::Query(v)| Params(v))
            .map_err(|_: QueryRejection| AppError::BadRequest)
    }
}

/// A path id: anything that is not a UUID cannot exist (404).
pub fn id(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

/// Trimmed `value` of 1..=max chars, else a validation error of `field`.
pub fn text(field: &str, value: &str, max: usize) -> Result<String, AppError> {
    let v = value.trim();
    match v.chars().count() {
        0 => Err(AppError::field(field, "required")),
        n if n > max => Err(AppError::field(field, "too_long")),
        _ => Ok(v.to_string()),
    }
}

/// A plausible e-mail address (the link goes there; nothing is verified).
pub fn email(value: &str) -> Result<String, AppError> {
    let v = value.trim();
    let ok = v.len() <= 254
        && !v.chars().any(char::is_whitespace)
        && v.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !domain.contains('@')
        });
    if ok {
        Ok(v.to_string())
    } else {
        Err(AppError::field("email", "invalid"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upsert_answers_201_only_when_it_created() {
        assert_eq!(upsert_status(true), StatusCode::CREATED);
        assert_eq!(upsert_status(false), StatusCode::OK);
    }

    #[test]
    fn text_is_trimmed_and_bounded() {
        assert_eq!(text("name", "  Acme ", 10).expect("ok"), "Acme");
        assert!(matches!(
            text("name", "   ", 10),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            text("name", "ěščřžýáíéú!", 10),
            Err(AppError::Validation(_))
        ));
        assert!(text("name", "ěščřžýáíéú", 10).is_ok());
    }

    #[test]
    fn email_shape() {
        assert_eq!(email(" a@b.cz ").expect("ok"), "a@b.cz");
        for bad in ["", "a", "@b.cz", "a@b", "a b@c.cz", "a@b@c.cz"] {
            assert!(email(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn body_strings_and_keys_are_stored_clean() {
        use serde_json::json;
        let raw = json!({"t\0": "a\0b\r\nc", "n": 1, "tags": ["x\x01", {"k": "y\0"}], "z": null});
        let want = json!({"t": "ab\nc", "n": 1, "tags": ["x", {"k": "y"}], "z": null});
        assert_eq!(stored(raw), want);
        // An escaped backslash before `u0000` is text, not a NUL.
        let text: Value = serde_json::from_str(r#"{"t": "\\u0000"}"#).expect("json");
        assert_eq!(stored(text.clone()), text);
    }

    #[test]
    fn unknown_fields_are_named() {
        use serde_json::json;
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Input {
            #[serde(default)]
            #[allow(dead_code)]
            a: Option<u8>,
        }
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Outer {
            #[allow(dead_code)]
            items: Vec<Input>,
        }
        assert!(from_value::<Input>(json!({"a": 1})).is_ok());
        fn unknown<T: std::fmt::Debug>(r: Result<T, Rejected>) -> String {
            match r {
                Err(Rejected::Unknown(name)) => name,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(
            unknown(from_value::<Input>(json!({"a": 1, "nope": 2}))),
            "nope"
        );
        // Any character, a backtick too, and the path of a nested one.
        assert_eq!(unknown(from_value::<Input>(json!({"x`y, z": 1}))), "x`y, z");
        let nested = json!({"items": [{"a": 1}, {"a": 2, "b`": 3}]});
        assert_eq!(unknown(from_value::<Outer>(nested)), "items[1].b`");
        assert!(matches!(
            from_value::<Outer>(json!({"items": [{"a": "x"}]})),
            Err(Rejected::Malformed(_))
        ));
        assert!(matches!(
            from_value::<Input>(json!({"a": "x"})),
            Err(Rejected::Malformed(_))
        ));
        match AppError::from(Rejected::Unknown("nope".into())) {
            AppError::Validation(f) => assert_eq!(f["nope"], "unknown"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn ids_are_uuids() {
        assert!(id("not-a-uuid").is_err());
        assert!(id(&Uuid::new_v4().to_string()).is_ok());
    }
}
