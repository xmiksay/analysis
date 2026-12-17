//! An in-process mock OpenID provider on 127.0.0.1: discovery, a JWKS, and a
//! token endpoint that checks the client credentials, the redirect URI and
//! PKCE, then answers an ID token (ES256, keys generated per run) with the
//! claims a test registered for the code (or a raw token a test crafted).
//! The JWKS can carry extra keys, the signing key can rotate, discovery can go
//! down, and discovery and JWKS fetches are counted. One mock per space: its
//! client id, secret and redirect URI belong to that space (a test may let it
//! serve another space's redirect URI too: one issuer for two spaces).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use analysis::auth::oidc::OidcConfig;
use analysis::config::Secret;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub struct SigningKey {
    pub kid: &'static str,
    der: Vec<u8>,
    jwk: Value,
}

impl SigningKey {
    pub fn generate(kid: &'static str) -> Self {
        let kp = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).expect("EC key");
        let der = kp.to_pkcs8v1().expect("pkcs8").as_ref().to_vec();
        // Uncompressed point: 0x04 || x (32) || y (32).
        let point = kp.public_key().as_ref();
        let jwk = json!({
            "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": kid,
            "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
            "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
        });
        Self { kid, der, jwk }
    }

    pub fn sign(&self, claims: &Value) -> String {
        let mut h = Header::new(Algorithm::ES256);
        h.kid = Some(self.kid.into());
        self.sign_with(&h, claims)
    }

    pub fn sign_with(&self, header: &Header, claims: &Value) -> String {
        jsonwebtoken::encode(header, claims, &EncodingKey::from_ec_der(&self.der)).expect("sign")
    }
}

enum IdToken {
    /// Signed with the current key at exchange time.
    Claims(Value),
    Raw(String),
}

struct Grant {
    challenge: String,
    id_token: IdToken,
}

struct Inner {
    grants: HashMap<String, Grant>,
    /// Signs the ID tokens; published in the JWKS unless `rogue`.
    key: SigningKey,
    rogue: SigningKey,
    sign_with_rogue: bool,
    /// Published besides `key`.
    extra_jwks: Vec<Value>,
    jwks_fetches: usize,
    discovery_fetches: usize,
    discovery_down: bool,
    /// Accepted besides `redirect_uri`.
    extra_redirects: Vec<String>,
}

#[derive(Clone)]
pub struct OidcMock {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// The callback of the space this provider serves.
    pub redirect_uri: String,
    inner: Arc<Mutex<Inner>>,
}

impl OidcMock {
    /// A provider for the space `slug` (its client and redirect URI).
    pub async fn start(slug: &str) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock OIDC");
        let issuer = format!("http://{}", listener.local_addr().expect("addr"));
        let mock = Self {
            issuer,
            client_id: format!("client-{slug}"),
            client_secret: format!("secret-{slug}"),
            redirect_uri: format!("{}/api/auth/callback", super::space_origin(slug)),
            inner: Arc::new(Mutex::new(Inner {
                grants: HashMap::new(),
                key: SigningKey::generate("key-1"),
                rogue: SigningKey::generate("key-1"),
                sign_with_rogue: false,
                extra_jwks: Vec::new(),
                jwks_fetches: 0,
                discovery_fetches: 0,
                discovery_down: false,
                extra_redirects: Vec::new(),
            })),
        };
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/jwks", get(jwks))
            .route("/token", post(token))
            .with_state(mock.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        mock
    }

    pub fn config(&self) -> OidcConfig {
        OidcConfig {
            issuer: self.issuer.clone(),
            client_id: self.client_id.clone(),
            client_secret: Secret::new(&self.client_secret),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("mock OIDC state")
    }

    /// Answer `code` with an ID token of `claims` when the PKCE verifier matches `challenge`.
    pub fn grant(&self, code: &str, challenge: &str, claims: Value) {
        self.insert_grant(code, challenge, IdToken::Claims(claims));
    }

    /// Answer `code` with exactly `id_token`.
    pub fn grant_raw(&self, code: &str, challenge: &str, id_token: String) {
        self.insert_grant(code, challenge, IdToken::Raw(id_token));
    }

    fn insert_grant(&self, code: &str, challenge: &str, id_token: IdToken) {
        self.lock().grants.insert(
            code.into(),
            Grant {
                challenge: challenge.into(),
                id_token,
            },
        );
    }

    /// `claims` signed by the published key with `header` (its `alg` must be ES256).
    pub fn sign_with(&self, header: &Header, claims: &Value) -> String {
        self.lock().key.sign_with(header, claims)
    }

    /// Publish one more key (never used for signing) in the JWKS.
    pub fn publish_extra_key(&self, kid: &'static str) {
        let jwk = SigningKey::generate(kid).jwk;
        self.lock().extra_jwks.push(jwk);
    }

    /// Replace the signing key, in the JWKS too (key rotation).
    pub fn rotate_key(&self, kid: &'static str) {
        self.lock().key = SigningKey::generate(kid);
    }

    pub fn jwks_fetches(&self) -> usize {
        self.lock().jwks_fetches
    }

    pub fn discovery_fetches(&self) -> usize {
        self.lock().discovery_fetches
    }

    /// Discovery answers 500 from now on.
    pub fn take_discovery_down(&self) {
        self.lock().discovery_down = true;
    }

    /// Accept the redirect URI of the space `slug` too (the same client in two spaces).
    pub fn also_serve(&self, slug: &str) {
        let uri = format!("{}/api/auth/callback", super::space_origin(slug));
        self.lock().extra_redirects.push(uri);
    }

    /// Sign ID tokens with a key the JWKS does not publish (same `kid`).
    pub fn sign_with_unpublished_key(&self) {
        self.lock().sign_with_rogue = true;
    }

    /// Valid claims for `sub` with `nonce` (a test then breaks one).
    pub fn claims(&self, sub: &str, nonce: &str) -> Value {
        let now = chrono::Utc::now().timestamp();
        json!({
            "iss": self.issuer, "aud": self.client_id, "sub": sub, "nonce": nonce,
            "iat": now, "exp": now + 300,
            "email": format!("{sub}@example.com"), "email_verified": true,
            "name": format!("User {sub}"),
        })
    }
}

async fn discovery(State(m): State<OidcMock>) -> Response {
    {
        let mut inner = m.lock();
        inner.discovery_fetches += 1;
        if inner.discovery_down {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    }
    let i = &m.issuer;
    Json(json!({
        "issuer": i,
        "authorization_endpoint": format!("{i}/authorize"),
        "token_endpoint": format!("{i}/token"),
        "jwks_uri": format!("{i}/jwks"),
        "token_endpoint_auth_methods_supported": ["client_secret_basic"],
    }))
    .into_response()
}

async fn jwks(State(m): State<OidcMock>) -> Json<Value> {
    let mut inner = m.lock();
    inner.jwks_fetches += 1;
    let mut keys = vec![inner.key.jwk.clone()];
    keys.extend(inner.extra_jwks.iter().cloned());
    Json(json!({ "keys": keys }))
}

fn error(code: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": code }))).into_response()
}

async fn token(
    State(m): State<OidcMock>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let expected = format!(
        "Basic {}",
        STANDARD.encode(format!("{}:{}", m.client_id, m.client_secret))
    );
    if headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        != Some(&expected)
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "invalid_client"})),
        )
            .into_response();
    }
    let field = |k: &str| form.get(k).cloned().unwrap_or_default();
    let mut inner = m.lock();
    let redirect = field("redirect_uri");
    if field("grant_type") != "authorization_code"
        || (redirect != m.redirect_uri && !inner.extra_redirects.contains(&redirect))
    {
        return error("invalid_request");
    }
    let Some(grant) = inner.grants.remove(&field("code")) else {
        return error("invalid_grant");
    };
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(field("code_verifier").as_bytes()));
    if challenge != grant.challenge {
        return error("invalid_grant");
    }
    let key = if inner.sign_with_rogue {
        &inner.rogue
    } else {
        &inner.key
    };
    let id_token = match grant.id_token {
        IdToken::Claims(claims) => key.sign(&claims),
        IdToken::Raw(token) => token,
    };
    Json(json!({
        "access_token": "unused", "token_type": "Bearer", "expires_in": 300,
        "id_token": id_token,
    }))
    .into_response()
}
