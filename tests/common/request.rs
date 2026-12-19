//! One request through the router with a `Host`, and optionally a session
//! cookie (or any raw `Cookie` header), a Bearer token, an `Origin`, other headers
//! and a JSON or raw body.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, header};

use super::{TestResponse, respond};

pub struct Req {
    method: Method,
    uri: String,
    host: String,
    cookie: Option<String>,
    raw_cookie: Option<String>,
    bearer: Option<String>,
    origin: Option<String>,
    body: Option<serde_json::Value>,
    raw: Option<(String, Vec<u8>)>,
    headers: Vec<(String, String)>,
}

/// A request to `uri` on `host` (e.g. [`super::BASE_HOST`] or [`super::space_host`]).
pub fn req(method: Method, host: &str, uri: &str) -> Req {
    Req {
        method,
        uri: uri.to_string(),
        host: host.to_string(),
        cookie: None,
        raw_cookie: None,
        bearer: None,
        origin: None,
        body: None,
        raw: None,
        headers: Vec::new(),
    }
}

impl Req {
    /// Sends the session cookie; for mutations also `Origin: http://{host}`
    /// (what a browser on that page sends), unless `origin` overrides it.
    pub fn session(mut self, token: &str) -> Self {
        self.cookie = Some(token.to_string());
        self
    }

    /// A raw `Cookie` header (e.g. `analysis_login=…`), without implying an `Origin`.
    pub fn cookie(mut self, raw: &str) -> Self {
        self.raw_cookie = Some(raw.to_string());
        self
    }

    pub fn bearer(mut self, token: &str) -> Self {
        self.bearer = Some(token.to_string());
        self
    }

    /// `""` sends no `Origin` at all.
    pub fn origin(mut self, origin: &str) -> Self {
        self.origin = Some(origin.to_string());
        self
    }

    /// Any other header (e.g. `Accept`).
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn json(mut self, body: serde_json::Value) -> Self {
        self.body = Some(body);
        self
    }

    /// A body of `content_type` (e.g. multipart).
    pub fn raw(mut self, content_type: &str, bytes: Vec<u8>) -> Self {
        self.raw = Some((content_type.to_string(), bytes));
        self
    }

    pub async fn send(self, app: &Router) -> TestResponse {
        let mut b = Request::builder()
            .method(self.method.clone())
            .uri(&self.uri)
            .header(header::HOST, &self.host);
        if let Some(c) = &self.cookie {
            b = b.header(header::COOKIE, format!("analysis_session={c}"));
            let origin = self
                .origin
                .clone()
                .unwrap_or_else(|| format!("http://{}", self.host));
            if !origin.is_empty() {
                b = b.header(header::ORIGIN, origin);
            }
        } else if let Some(o) = self.origin.as_deref().filter(|o| !o.is_empty()) {
            b = b.header(header::ORIGIN, o);
        }
        if let Some(c) = &self.raw_cookie {
            b = b.header(header::COOKIE, c);
        }
        if let Some(t) = &self.bearer {
            b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        for (name, value) in &self.headers {
            b = b.header(name.as_str(), value.as_str());
        }
        let body = match (&self.body, self.raw) {
            (Some(v), _) => {
                b = b.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            (None, Some((content_type, bytes))) => {
                b = b.header(header::CONTENT_TYPE, content_type);
                Body::from(bytes)
            }
            (None, None) => Body::empty(),
        };
        respond(app.clone(), b.body(body).expect("request")).await
    }
}

/// A `multipart/form-data` body of `parts` (`name`, file name, bytes): its
/// content type and bytes, for [`Req::raw`].
pub fn multipart(parts: &[(&str, Option<&str>, &[u8])]) -> (String, Vec<u8>) {
    const BOUNDARY: &str = "analysis-test-boundary";
    let mut body = Vec::new();
    for (name, file, bytes) in parts {
        body.extend(
            format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"").bytes(),
        );
        if let Some(f) = file {
            body.extend(
                format!("; filename=\"{f}\"\r\nContent-Type: application/octet-stream").bytes(),
            );
        }
        body.extend(b"\r\n\r\n");
        body.extend_from_slice(bytes);
        body.extend(b"\r\n");
    }
    body.extend(format!("--{BOUNDARY}--\r\n").bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}
