//! An in-process mock OpenID provider on 127.0.0.1: discovery, a JWKS, and a
//! token endpoint that checks the client credentials, the redirect URI and
//! PKCE, then answers an ID token (ES256, keys generated per run) with the
//! claims a test registered for the code.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use analysis::config::{OidcConfig, Secret};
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

pub const CLIENT_ID: &str = "analysis-test";
pub const CLIENT_SECRET: &str = "test-client-secret";
pub const REDIRECT_URI: &str = "http://analysis.test/api/auth/callback";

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
        jsonwebtoken::encode(&h, claims, &EncodingKey::from_ec_der(&self.der)).expect("sign")
    }
}

struct Grant {
    challenge: String,
    claims: Value,
}

struct Inner {
    grants: HashMap<String, Grant>,
    /// Signs the ID tokens; published in the JWKS unless `rogue`.
    key: SigningKey,
    rogue: SigningKey,
    sign_with_rogue: bool,
}

#[derive(Clone)]
pub struct OidcMock {
    pub issuer: String,
    inner: Arc<Mutex<Inner>>,
}

impl OidcMock {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock OIDC");
        let issuer = format!("http://{}", listener.local_addr().expect("addr"));
        let mock = Self {
            issuer,
            inner: Arc::new(Mutex::new(Inner {
                grants: HashMap::new(),
                key: SigningKey::generate("key-1"),
                rogue: SigningKey::generate("key-1"),
                sign_with_rogue: false,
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
            client_id: CLIENT_ID.into(),
            client_secret: Secret::new(CLIENT_SECRET),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("mock OIDC state")
    }

    /// Answer `code` with an ID token of `claims` when the PKCE verifier matches `challenge`.
    pub fn grant(&self, code: &str, challenge: &str, claims: Value) {
        self.lock().grants.insert(
            code.into(),
            Grant {
                challenge: challenge.into(),
                claims,
            },
        );
    }

    /// Sign ID tokens with a key the JWKS does not publish (same `kid`).
    pub fn sign_with_unpublished_key(&self) {
        self.lock().sign_with_rogue = true;
    }

    /// Valid claims for `sub` with `nonce` (a test then breaks one).
    pub fn claims(&self, sub: &str, nonce: &str) -> Value {
        let now = chrono::Utc::now().timestamp();
        json!({
            "iss": self.issuer, "aud": CLIENT_ID, "sub": sub, "nonce": nonce,
            "iat": now, "exp": now + 300,
            "email": format!("{sub}@example.com"), "name": format!("User {sub}"),
        })
    }
}

async fn discovery(State(m): State<OidcMock>) -> Json<Value> {
    let i = &m.issuer;
    Json(json!({
        "issuer": i,
        "authorization_endpoint": format!("{i}/authorize"),
        "token_endpoint": format!("{i}/token"),
        "jwks_uri": format!("{i}/jwks"),
        "token_endpoint_auth_methods_supported": ["client_secret_basic"],
    }))
}

async fn jwks(State(m): State<OidcMock>) -> Json<Value> {
    Json(json!({ "keys": [m.lock().key.jwk.clone()] }))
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
        STANDARD.encode(format!("{CLIENT_ID}:{CLIENT_SECRET}"))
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
    if field("grant_type") != "authorization_code" || field("redirect_uri") != REDIRECT_URI {
        return error("invalid_request");
    }
    let mut inner = m.lock();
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
    Json(json!({
        "access_token": "unused", "token_type": "Bearer", "expires_in": 300,
        "id_token": key.sign(&grant.claims),
    }))
    .into_response()
}
