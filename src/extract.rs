//! Request extractors whose rejections answer the JSON error format.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::error::AppError;

/// `axum::Json`, but a bad body is `400 {"code":"bad_request"}` instead of plain text.
pub struct Body<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, AppError> {
        axum::Json::<T>::from_request(req, state)
            .await
            .map(|axum::Json(v)| Body(v))
            .map_err(|_: JsonRejection| AppError::BadRequest)
    }
}

/// `axum::extract::Query`, but an unparsable query string is `400 {"code":"bad_request"}`.
pub struct Params<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Params<T> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, AppError> {
        axum::extract::Query::<T>::from_request_parts(parts, state)
            .await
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
    fn ids_are_uuids() {
        assert!(id("not-a-uuid").is_err());
        assert!(id(&Uuid::new_v4().to_string()).is_ok());
    }
}
