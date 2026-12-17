//! Generic OpenID Connect relying party: discovery, authorization code flow
//! with PKCE (S256), state and nonce; the ID token is verified against the
//! provider's JWKS (signature, issuer, audience, expiry, nonce).

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use jsonwebtoken::jwk::{Jwk, JwkSet};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use tokio::sync::RwLock;
use url::Url;

use crate::config::OidcConfig;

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
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    nonce: Option<String>,
}

pub struct Oidc {
    cfg: OidcConfig,
    redirect_uri: String,
    http: reqwest::Client,
    discovery: RwLock<Option<Discovery>>,
    jwks: RwLock<Option<JwkSet>>,
}

impl Oidc {
    /// `redirect_uri` is `{PUBLIC_URL}/api/auth/callback`.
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

    /// Fetched once, then cached for the process lifetime.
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
            "discovery issuer {:?} differs from ANALYSIS__OIDC_ISSUER",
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
        let claims = jsonwebtoken::decode::<Claims>(id_token, &key, &v)
            .context("ID token validation")?
            .claims;
        ensure!(
            claims.nonce.as_deref() == Some(nonce),
            "ID token nonce mismatch"
        );
        Ok(claims)
    }
}
