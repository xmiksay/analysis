//! Generic OpenID Connect relying party: discovery, authorization code flow
//! with PKCE (S256), state and nonce; the ID token is verified against the
//! provider's JWKS (signature, issuer, audience / `azp`, expiry, `nbf`, nonce).
//! One [`Oidc`] per space (its own provider); [`super::clients`] caches them.

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use jsonwebtoken::jwk::{Jwk, JwkSet};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use tokio::sync::RwLock;
use url::Url;

use crate::config::Secret;

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

/// Asymmetric algorithms only: `HS*` would verify with the client secret, `none` with nothing.
const ALLOWED_ALGS: &[Algorithm] = &[
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];

/// A space's OpenID provider.
#[derive(Clone, Debug)]
pub struct OidcConfig {
    /// Issuer URL exactly as the provider names itself (`iss`).
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Secret,
}

/// https, or http on a loopback name (a local test provider); no query,
/// fragment or credentials.
pub fn issuer_is_valid(raw: &str) -> bool {
    let Ok(u) = Url::parse(raw) else {
        return false;
    };
    let loopback = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let scheme_ok = u.scheme() == "https" || (u.scheme() == "http" && loopback);
    scheme_ok
        && u.query().is_none()
        && u.fragment().is_none()
        && u.username().is_empty()
        && u.password().is_none()
}

#[derive(Clone, Debug, Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    #[serde(default)]
    token_endpoint_auth_methods_supported: Vec<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: String,
}

/// The ID token claims the app uses.
#[derive(Clone, Debug, Deserialize)]
pub struct Claims {
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    /// Some providers send it as the string `"true"`.
    #[serde(default, deserialize_with = "lenient_bool")]
    pub email_verified: bool,
    #[serde(default)]
    pub name: Option<String>,
    /// The IdP's app roles (`idp` access mode): an array of strings or one string.
    #[serde(default, deserialize_with = "string_or_list")]
    pub roles: Vec<String>,
    #[serde(default)]
    nonce: Option<String>,
    /// Checked by `jsonwebtoken`; read here only for its length (the `azp` rule).
    #[serde(default)]
    aud: serde_json::Value,
    #[serde(default)]
    azp: Option<String>,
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
fn check_azp(claims: &Claims, client_id: &str) -> Result<()> {
    let audiences = claims.aud.as_array().map_or(1, Vec::len);
    match claims.azp.as_deref() {
        Some(azp) => ensure!(azp == client_id, "ID token azp is another client"),
        None => ensure!(audiences <= 1, "ID token has several audiences but no azp"),
    }
    Ok(())
}

pub struct Oidc {
    cfg: OidcConfig,
    redirect_uri: String,
    http: reqwest::Client,
    discovery: RwLock<Option<Discovery>>,
    jwks: RwLock<Option<JwkSet>>,
}

impl Oidc {
    /// `redirect_uri` is `{space origin}/api/auth/callback`.
    pub fn new(cfg: OidcConfig, redirect_uri: String) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("build the OIDC HTTP client")?;
        Ok(Self {
            cfg,
            redirect_uri,
            http,
            discovery: RwLock::new(None),
            jwks: RwLock::new(None),
        })
    }

    pub fn issuer(&self) -> &str {
        &self.cfg.issuer
    }

    /// Fetches the discovery document now: whether the provider answers as `issuer`.
    pub async fn check(&self) -> Result<()> {
        self.discovery().await.map(drop)
    }

    /// Fetched once, then cached for the life of this client.
    async fn discovery(&self) -> Result<Discovery> {
        if let Some(d) = self.discovery.read().await.as_ref() {
            return Ok(d.clone());
        }
        let url = format!(
            "{}/.well-known/openid-configuration",
            self.cfg.issuer.trim_end_matches('/')
        );
        let d: Discovery = self
            .http
            .get(&url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .context("fetch the OIDC discovery document")?
            .json()
            .await
            .context("parse the OIDC discovery document")?;
        ensure!(
            d.issuer == self.cfg.issuer,
            "discovery issuer {:?} differs from the configured issuer",
            d.issuer
        );
        *self.discovery.write().await = Some(d.clone());
        Ok(d)
    }

    /// The provider's authorization URL for one login attempt.
    pub async fn authorize_url(&self, state: &str, nonce: &str, challenge: &str) -> Result<String> {
        let d = self.discovery().await?;
        let mut url = Url::parse(&d.authorization_endpoint).context("authorization_endpoint")?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.cfg.client_id)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("scope", "openid email profile")
            .append_pair("state", state)
            .append_pair("nonce", nonce)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }

    /// Code → verified ID token claims.
    pub async fn finish(&self, code: &str, verifier: &str, nonce: &str) -> Result<Claims> {
        let id_token = self.exchange(code, verifier).await?;
        self.verify(&id_token, nonce).await
    }

    async fn exchange(&self, code: &str, verifier: &str) -> Result<String> {
        let d = self.discovery().await?;
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("code_verifier", verifier),
        ];
        // client_secret_basic is the spec's default; use post only when it is all the provider offers.
        let methods = &d.token_endpoint_auth_methods_supported;
        let post_only = !methods.is_empty() && !methods.iter().any(|m| m == "client_secret_basic");
        let mut req = self.http.post(&d.token_endpoint);
        if post_only {
            form.push(("client_id", &self.cfg.client_id));
            form.push(("client_secret", self.cfg.client_secret.expose()));
        } else {
            req = req.basic_auth(&self.cfg.client_id, Some(self.cfg.client_secret.expose()));
        }
        let res = req
            .form(&form)
            .send()
            .await
            .context("call the token endpoint")?;
        let status = res.status();
        if !status.is_success() {
            bail!("token endpoint answered {status}");
        }
        let body: TokenResponse = res.json().await.context("parse the token response")?;
        Ok(body.id_token)
    }

    async fn jwks(&self, refresh: bool) -> Result<JwkSet> {
        if !refresh && let Some(set) = self.jwks.read().await.as_ref() {
            return Ok(set.clone());
        }
        let d = self.discovery().await?;
        let set: JwkSet = self
            .http
            .get(&d.jwks_uri)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .context("fetch the JWKS")?
            .json()
            .await
            .context("parse the JWKS")?;
        *self.jwks.write().await = Some(set.clone());
        Ok(set)
    }

    /// The key for `kid`; on a miss the JWKS is fetched again once (key rotation).
    async fn key(&self, kid: Option<&str>) -> Result<Jwk> {
        let pick = |set: &JwkSet| match kid {
            Some(kid) => set.find(kid).cloned(),
            None if set.keys.len() == 1 => set.keys.first().cloned(),
            None => None,
        };
        if let Some(k) = pick(&self.jwks(false).await?) {
            return Ok(k);
        }
        pick(&self.jwks(true).await?).ok_or_else(|| anyhow!("no JWKS key for kid {kid:?}"))
    }

    pub async fn verify(&self, id_token: &str, nonce: &str) -> Result<Claims> {
        let header = jsonwebtoken::decode_header(id_token).context("ID token header")?;
        ensure!(
            ALLOWED_ALGS.contains(&header.alg),
            "ID token algorithm {:?} not allowed",
            header.alg
        );
        let jwk = self.key(header.kid.as_deref()).await?;
        let key = DecodingKey::from_jwk(&jwk).context("JWKS key")?;
        let mut v = Validation::new(header.alg);
        v.set_issuer(&[&self.cfg.issuer]);
        v.set_audience(&[&self.cfg.client_id]);
        v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        v.validate_nbf = true;
        let claims = jsonwebtoken::decode::<Claims>(id_token, &key, &v)
            .context("ID token validation")?
            .claims;
        ensure!(
            claims.nonce.as_deref() == Some(nonce),
            "ID token nonce mismatch"
        );
        check_azp(&claims, &self.cfg.client_id)?;
        Ok(claims)
    }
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
    fn email_verified_accepts_bool_and_string_and_defaults_to_false() {
        assert!(!claims(serde_json::json!({})).email_verified);
        assert!(claims(serde_json::json!({"email_verified": true})).email_verified);
        assert!(claims(serde_json::json!({"email_verified": "true"})).email_verified);
        assert!(!claims(serde_json::json!({"email_verified": "false"})).email_verified);
        assert!(!claims(serde_json::json!({"email_verified": null})).email_verified);
    }

    #[test]
    fn issuer_must_be_https_except_on_loopback() {
        for bad in [
            "http://id.example.com",
            "id.example.com",
            "https://id.example.com/?a=1",
            "https://u:p@id.example.com",
            "https://id.example.com/#x",
        ] {
            assert!(!issuer_is_valid(bad), "{bad}");
        }
        for ok in [
            "http://localhost:8080/realms/x",
            "http://127.0.0.1:9000",
            "https://id.example.com/tenant/",
        ] {
            assert!(issuer_is_valid(ok), "{ok}");
        }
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
