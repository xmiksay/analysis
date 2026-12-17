//! The ID token claims the app reads, parsed leniently (providers differ),
//! and the `azp` rule of OIDC Core.

use anyhow::{Result, ensure};
use serde::Deserialize;

use crate::domain::validate::stored_line;

/// The ID token claims the app uses.
#[derive(Clone, Debug, Deserialize)]
pub struct Claims {
    #[serde(deserialize_with = "clean")]
    pub sub: String,
    #[serde(default, deserialize_with = "clean_opt")]
    pub email: Option<String>,
    /// Some providers send it as the string `"true"`.
    #[serde(default, deserialize_with = "lenient_bool")]
    pub email_verified: bool,
    #[serde(default, deserialize_with = "clean_opt")]
    pub name: Option<String>,
    /// The IdP's app roles (`idp` access mode): an array of strings or one string.
    #[serde(default, deserialize_with = "string_or_list")]
    pub roles: Vec<String>,
    #[serde(default)]
    pub(super) nonce: Option<String>,
    /// Checked by `jsonwebtoken`; read here only for its length (the `azp` rule).
    #[serde(default)]
    aud: serde_json::Value,
    #[serde(default)]
    azp: Option<String>,
}

// The claims are stored as text: Postgres refuses `\0`, so a provider sending control
// characters would otherwise fail the login with a 500.
fn clean<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(stored_line(String::deserialize(d)?))
}

fn clean_opt<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.map(stored_line))
}

fn lenient_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum B {
        Bool(bool),
        Str(String),
    }
    Ok(match Option::<B>::deserialize(d)? {
        Some(B::Bool(b)) => b,
        Some(B::Str(s)) => s.eq_ignore_ascii_case("true"),
        None => false,
    })
}

/// Strings of `roles`; anything else (numbers, objects, null) is ignored.
fn string_or_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Option::<serde_json::Value>::deserialize(d)? {
        Some(serde_json::Value::String(s)) => vec![s],
        Some(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    })
}

/// OIDC Core 3.1.3.7: with several audiences `azp` must be us; a present `azp` must be us too.
pub(super) fn check_azp(claims: &Claims, client_id: &str) -> Result<()> {
    let audiences = claims.aud.as_array().map_or(1, Vec::len);
    match claims.azp.as_deref() {
        Some(azp) => ensure!(azp == client_id, "ID token azp is another client"),
        None => ensure!(audiences <= 1, "ID token has several audiences but no azp"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims(extra: serde_json::Value) -> Claims {
        let mut v = serde_json::json!({"sub": "s"});
        if let (Some(m), Some(e)) = (v.as_object_mut(), extra.as_object()) {
            m.extend(e.clone());
        }
        serde_json::from_value(v).expect("claims")
    }

    #[test]
    fn text_claims_drop_control_characters() {
        let c = claims(
            serde_json::json!({"sub": "a\u{0}b", "email": "x\u{0}@y.cz", "name": "Jo\u{7}n\nDoe"}),
        );
        assert_eq!(c.sub, "ab");
        assert_eq!(c.email.as_deref(), Some("x@y.cz"));
        assert_eq!(c.name.as_deref(), Some("Jon Doe"));
    }

    #[test]
    fn email_verified_accepts_bool_and_string_and_defaults_to_false() {
        assert!(!claims(serde_json::json!({})).email_verified);
        assert!(claims(serde_json::json!({"email_verified": true})).email_verified);
        assert!(claims(serde_json::json!({"email_verified": "true"})).email_verified);
        assert!(!claims(serde_json::json!({"email_verified": "false"})).email_verified);
        assert!(!claims(serde_json::json!({"email_verified": null})).email_verified);
    }

    #[test]
    fn roles_claim_accepts_a_list_or_one_string() {
        let roles = |v| claims(serde_json::json!({ "roles": v })).roles;
        assert_eq!(roles(serde_json::json!(["admin", 1, "x"])), ["admin", "x"]);
        assert_eq!(roles(serde_json::json!("editor")), ["editor"]);
        assert!(roles(serde_json::json!(null)).is_empty());
        assert!(roles(serde_json::json!({"a": 1})).is_empty());
        assert!(claims(serde_json::json!({})).roles.is_empty());
    }

    #[test]
    fn azp_rule() {
        let ok = |extra| check_azp(&claims(extra), "me").is_ok();
        assert!(ok(serde_json::json!({"aud": "me"})));
        assert!(ok(serde_json::json!({"aud": ["me"]})));
        assert!(ok(serde_json::json!({"aud": ["me", "x"], "azp": "me"})));
        assert!(!ok(serde_json::json!({"aud": ["me", "x"]})));
        assert!(!ok(serde_json::json!({"aud": ["me", "x"], "azp": "x"})));
        assert!(!ok(serde_json::json!({"aud": "me", "azp": "x"})));
    }
}
