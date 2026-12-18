//! Merge semantics of the upserts (REST `PUT` and the MCP tools): a field
//! omitted keeps the stored value, `null` clears it (or resets it to its
//! default), a value replaces it. Every input field of this kind is a
//! [`Patch`] with `#[serde(default)]` (else an omitted field would not
//! deserialize) and `#[schema(value_type = Option<T>)]` (optional and
//! nullable in the OpenAPI document).

use serde::{Deserialize, Deserializer};

use crate::error::AppError;

/// One field of a partial write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Patch<T> {
    /// Not sent: keep the stored value (on create: the default).
    #[default]
    Missing,
    /// `null`: clear the value (or reset it to the default).
    Null,
    Value(T),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Only called for a field that is present (`#[serde(default)]` covers
        // the omitted one), so `None` here is an explicit `null`.
        Ok(Option::<T>::deserialize(d)?.map_or(Self::Null, Self::Value))
    }
}

impl<T> Patch<T> {
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }

    pub fn as_ref(&self) -> Patch<&T> {
        match self {
            Self::Missing => Patch::Missing,
            Self::Null => Patch::Null,
            Self::Value(v) => Patch::Value(v),
        }
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Patch<U> {
        match self {
            Self::Missing => Patch::Missing,
            Self::Null => Patch::Null,
            Self::Value(v) => Patch::Value(f(v)),
        }
    }

    /// The value sent, `None` when omitted or `null`.
    pub fn value(self) -> Option<T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Missing | Self::Null => None,
        }
    }

    /// A field with a default: omitted keeps `current` (the default when
    /// there is none: a new record), `null` resets it to the default.
    pub fn or_default(self, current: Option<T>, default: impl FnOnce() -> T) -> T {
        match self {
            Self::Value(v) => v,
            Self::Missing => current.unwrap_or_else(default),
            Self::Null => default(),
        }
    }

    /// A nullable field: omitted keeps `current`, `null` clears it.
    pub fn or_keep(self, current: Option<T>) -> Option<T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Missing => current,
            Self::Null => None,
        }
    }

    /// A field without a default: omitted keeps `current`; omitted on create
    /// (no `current`) or `null` → 422 `required` on `field`.
    pub fn required(self, field: &str, current: Option<T>) -> Result<T, AppError> {
        match self {
            Self::Value(v) => Ok(v),
            Self::Missing => current.ok_or_else(|| AppError::field(field, "required")),
            Self::Null => Err(AppError::field(field, "required")),
        }
    }
}

impl<T: Default> Patch<T> {
    /// [`Self::or_default`] with `T::default()` (empty text / list, `0`, `false`).
    pub fn or_empty(self, current: Option<T>) -> T {
        self.or_default(current, T::default)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Input {
        #[serde(default)]
        a: Patch<String>,
        #[serde(default)]
        list: Patch<Vec<u8>>,
    }

    fn parse(json: &str) -> Input {
        serde_json::from_str(json).expect(json)
    }

    #[test]
    fn omitted_null_and_value_differ() {
        let i = parse("{}");
        assert_eq!((i.a, i.list), (Patch::Missing, Patch::Missing));
        let i = parse(r#"{"a": null, "list": []}"#);
        assert_eq!((i.a, i.list), (Patch::Null, Patch::Value(vec![])));
        let i = parse(r#"{"a": "x", "list": [1]}"#);
        assert_eq!(
            (i.a, i.list),
            (Patch::Value("x".into()), Patch::Value(vec![1]))
        );
        assert!(serde_json::from_str::<Input>(r#"{"a": 1}"#).is_err());
    }

    #[test]
    fn merging() {
        let p = |v: Option<Option<i32>>| match v {
            None => Patch::Missing,
            Some(None) => Patch::Null,
            Some(Some(v)) => Patch::Value(v),
        };
        assert_eq!(p(None).or_default(Some(5), || 1), 5);
        assert_eq!(p(None).or_default(None, || 1), 1);
        assert_eq!(p(Some(None)).or_default(Some(5), || 1), 1);
        assert_eq!(p(Some(Some(7))).or_default(Some(5), || 1), 7);
        assert_eq!(p(None).or_keep(Some(5)), Some(5));
        assert_eq!(p(Some(None)).or_keep(Some(5)), None);
        assert_eq!(p(Some(Some(7))).or_keep(None), Some(7));
        assert_eq!(p(None).or_empty(None), 0);
        assert_eq!(p(None).required("f", Some(5)).ok(), Some(5));
        assert_eq!(p(Some(Some(7))).required("f", None).ok(), Some(7));
        for missing in [
            p(None).required("f", None),
            p(Some(None)).required("f", Some(5)),
        ] {
            match missing {
                Err(AppError::Validation(f)) => {
                    assert_eq!(f.get("f").map(String::as_str), Some("required"));
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(p(Some(Some(7))).map(|v| v * 2).value(), Some(14));
        assert!(p(None).is_missing() && !p(Some(None)).is_missing());
        assert_eq!(p(Some(None)).as_ref(), Patch::Null);
    }
}
