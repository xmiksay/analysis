//! Generic OpenID Connect relying party: discovery, authorization code flow
//! with PKCE (S256), state and nonce; the ID token is verified against the
//! provider's JWKS (signature, issuer, audience / `azp`, expiry, `nbf`, nonce).
//! One [`Oidc`] per space (its own provider); [`super::clients`] caches them.
//!
//! Every URL fetched is an owner-controlled endpoint: the issuer and the
//! discovery's endpoints pass [`egress::http_url_allowed`] and, unless private
//! endpoints are allowed, names resolve through [`egress::PublicResolver`].

use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use jsonwebtoken::jwk::{Jwk, JwkSet};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use tokio::sync::RwLock;
use url::Url;

pub use super::claims::Claims;
use super::claims::check_azp;
use crate::config::Secret;
use crate::egress;

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
/// Discovery document and JWKS are refetched after this long (provider changes, key rotation).
pub const CACHE_TTL: Duration = Duration::from_secs(3600);
/// A failed discovery is answered from the cache this long: an unauthenticated
/// `/api/auth/login` on a broken space must not make us fetch every time.
pub const FAILURE_TTL: Duration = Duration::from_secs(60);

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

/// An allowed endpoint ([`egress::http_url_allowed`]: https to a public host;
/// with `allow_private` also http on loopback) without query or fragment.
pub fn issuer_is_valid(raw: &str, allow_private: bool) -> bool {
    Url::parse(raw).is_ok_and(|u| {
        egress::http_url_allowed(&u, allow_private) && u.query().is_none() && u.fragment().is_none()
    })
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

impl Discovery {
    /// The endpoints the provider names must pass the same egress rule as the issuer.
    fn check_endpoints(&self, allow_private: bool) -> Result<()> {
        for (name, raw) in [
            ("authorization_endpoint", &self.authorization_endpoint),
            ("token_endpoint", &self.token_endpoint),
            ("jwks_uri", &self.jwks_uri),
        ] {
            let ok = Url::parse(raw).is_ok_and(|u| egress::http_url_allowed(&u, allow_private));
            ensure!(
                ok,
                "discovery {name} is not an allowed endpoint (https to a public host)"
            );
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: String,
}

/// A cached value (or failure) and when it was fetched.
struct Cached<T> {
    at: Instant,
    value: Result<T, String>,
}

impl<T: Clone> Cached<T> {
    /// The value while it is fresh: [`CACHE_TTL`] for a success, [`FAILURE_TTL`] for a failure.
    fn fresh(&self, now: Instant) -> Option<Result<T>> {
        let ttl = if self.value.is_ok() {
            CACHE_TTL
        } else {
            FAILURE_TTL
        };
        (now.duration_since(self.at) < ttl).then(|| self.value.clone().map_err(|e| anyhow!(e)))
    }
}

pub struct Oidc {
    cfg: OidcConfig,
    redirect_uri: String,
    allow_private: bool,
    http: reqwest::Client,
    discovery: RwLock<Option<Cached<Discovery>>>,
    jwks: RwLock<Option<Cached<JwkSet>>>,
}

impl Oidc {
    /// `redirect_uri` is `{space origin}/api/auth/callback`; `allow_private`:
    /// `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`.
    pub fn new(cfg: OidcConfig, redirect_uri: String, allow_private: bool) -> Result<Self> {
        let mut http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none());
        if !allow_private {
            http = http.dns_resolver(egress::PublicResolver);
        }
        Ok(Self {
            cfg,
            redirect_uri,
            allow_private,
            http: http.build().context("build the OIDC HTTP client")?,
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

    /// Cached [`CACHE_TTL`]; a failure is remembered for [`FAILURE_TTL`].
    async fn discovery(&self) -> Result<Discovery> {
        if let Some(hit) = self
            .discovery
            .read()
            .await
            .as_ref()
            .and_then(|c| c.fresh(Instant::now()))
        {
            return hit.context("OIDC discovery failed recently");
        }
        let fetched = self.fetch_discovery().await;
        *self.discovery.write().await = Some(Cached {
            at: Instant::now(),
            value: fetched
                .as_ref()
                .map(Clone::clone)
                .map_err(|e| format!("{e:#}")),
        });
        fetched
    }

    async fn fetch_discovery(&self) -> Result<Discovery> {
        ensure!(
            issuer_is_valid(&self.cfg.issuer, self.allow_private),
            "the issuer is not an allowed endpoint (https to a public host)"
        );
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
        d.check_endpoints(self.allow_private)?;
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

    /// Cached [`CACHE_TTL`]; `refresh` fetches it now (an unknown `kid`: key rotation).
    async fn jwks(&self, refresh: bool) -> Result<JwkSet> {
        if !refresh
            && let Some(Ok(set)) = self
                .jwks
                .read()
                .await
                .as_ref()
                .and_then(|c| c.fresh(Instant::now()))
        {
            return Ok(set);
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
        *self.jwks.write().await = Some(Cached {
            at: Instant::now(),
            value: Ok(set.clone()),
        });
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

    #[test]
    fn issuer_must_be_https_except_on_loopback_in_development() {
        for bad in [
            "http://id.example.com",
            "id.example.com",
            "https://id.example.com/?a=1",
            "https://u:p@id.example.com",
            "https://id.example.com/#x",
        ] {
            assert!(!issuer_is_valid(bad, true), "{bad}");
            assert!(!issuer_is_valid(bad, false), "{bad}");
        }
        for dev_only in [
            "http://localhost:1",
            "http://localhost:8080/realms/x",
            "http://127.0.0.1:9000",
            "https://10.0.0.5/realm",
        ] {
            assert!(issuer_is_valid(dev_only, true), "{dev_only}");
            assert!(!issuer_is_valid(dev_only, false), "{dev_only}");
        }
        assert!(issuer_is_valid("https://id.example.com/tenant/", false));
    }

    fn discovery(jwks_uri: &str) -> Discovery {
        Discovery {
            issuer: "https://id.example.com".into(),
            authorization_endpoint: "https://id.example.com/authorize".into(),
            token_endpoint: "https://id.example.com/token".into(),
            jwks_uri: jwks_uri.into(),
            token_endpoint_auth_methods_supported: Vec::new(),
        }
    }

    #[test]
    fn discovery_endpoints_must_be_public_https() {
        assert!(
            discovery("https://id.example.com/jwks")
                .check_endpoints(false)
                .is_ok()
        );
        for bad in [
            "http://169.254.169.254/latest/meta-data",
            "https://169.254.169.254/latest/meta-data",
            "https://[::ffff:127.0.0.1]/jwks",
            "http://id.example.com/jwks",
            "not a url",
        ] {
            let e = discovery(bad).check_endpoints(false).expect_err(bad);
            assert!(format!("{e:#}").contains("jwks_uri"), "{bad}: {e:#}");
        }
        let mut d = discovery("https://id.example.com/jwks");
        d.token_endpoint = "https://10.0.0.1/token".into();
        assert!(d.check_endpoints(false).is_err());
        assert!(d.check_endpoints(true).is_ok());
    }

    #[test]
    fn cache_entries_expire() {
        let now = Instant::now();
        let ok = Cached {
            at: now,
            value: Ok(1),
        };
        assert!(ok.fresh(now + CACHE_TTL - Duration::from_secs(1)).is_some());
        assert!(ok.fresh(now + CACHE_TTL).is_none());
        let failed: Cached<i32> = Cached {
            at: now,
            value: Err("down".into()),
        };
        let hit = failed.fresh(now + FAILURE_TTL - Duration::from_secs(1));
        assert!(hit.is_some_and(|r| r.is_err()));
        assert!(failed.fresh(now + FAILURE_TTL).is_none());
    }
}
