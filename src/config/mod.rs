//! Runtime configuration from `ANALYSIS__*` environment variables, validated
//! at start so a misconfigured deployment fails with every problem listed.
//! Values are never echoed in errors: they may carry credentials.

use std::fmt;
use std::net::SocketAddr;

use anyhow::{Result, bail};
use url::{Host, Url};

#[cfg(test)]
mod tests;

pub const DEFAULT_LISTEN: &str = "0.0.0.0:3000";

const DATABASE_URL: &str = "ANALYSIS__DATABASE_URL";
const LISTEN: &str = "ANALYSIS__LISTEN";
const PUBLIC_URL: &str = "ANALYSIS__PUBLIC_URL";
const OIDC_ISSUER: &str = "ANALYSIS__OIDC_ISSUER";
const OIDC_CLIENT_ID: &str = "ANALYSIS__OIDC_CLIENT_ID";
const OIDC_CLIENT_SECRET: &str = "ANALYSIS__OIDC_CLIENT_SECRET";
const SMTP_URL: &str = "ANALYSIS__SMTP_URL";
const SMTP_FROM: &str = "ANALYSIS__SMTP_FROM";

/// A credential: `Debug` never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// The OpenID provider users log in with.
#[derive(Clone, Debug)]
pub struct OidcConfig {
    /// Issuer URL exactly as the provider names itself (`iss`).
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Secret,
}

/// Outgoing mail (invitations). Optional: without it links are only shown.
#[derive(Clone, Debug)]
pub struct SmtpConfig {
    /// `smtp://` or `smtps://user:pass@host:port` (lettre's URL format).
    pub url: Secret,
    /// `Analysis <noreply@example.com>` or a bare address.
    pub from: String,
}

/// Configuration of `analysis serve`.
#[derive(Clone, Debug)]
pub struct Config {
    /// `ANALYSIS__DATABASE_URL` (required): `postgres://…`.
    pub database_url: Secret,
    /// `ANALYSIS__LISTEN` (default [`DEFAULT_LISTEN`]).
    pub listen: SocketAddr,
    /// `ANALYSIS__PUBLIC_URL` (required): scheme + base host (+ port), no path.
    pub public_url: Url,
    pub oidc: OidcConfig,
    pub smtp: Option<SmtpConfig>,
}

/// Configuration of `analysis space …`: no listener, no OIDC.
#[derive(Clone, Debug)]
pub struct CliConfig {
    pub database_url: Secret,
    pub public_url: Url,
    pub smtp: Option<SmtpConfig>,
}

type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(&env)
    }

    /// `get` returns the value of one variable (tests pass a map instead of the process env).
    pub fn from_lookup(get: Lookup) -> Result<Self> {
        let mut errors = Vec::new();
        let database_url = collect(database_url(get), &mut errors);
        let listen = collect(listen(get), &mut errors);
        let public_url = collect(public_url(get), &mut errors);
        let oidc = collect(oidc(get), &mut errors);
        let smtp = collect(smtp(get), &mut errors);
        match (database_url, listen, public_url, oidc, smtp) {
            (Some(database_url), Some(listen), Some(public_url), Some(oidc), Some(smtp)) => {
                Ok(Self {
                    database_url,
                    listen,
                    public_url,
                    oidc,
                    smtp,
                })
            }
            _ => bail!("invalid configuration:\n  - {}", errors.join("\n  - ")),
        }
    }
}

impl CliConfig {
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(&env)
    }

    pub fn from_lookup(get: Lookup) -> Result<Self> {
        let mut errors = Vec::new();
        let database_url = collect(database_url(get), &mut errors);
        let public_url = collect(public_url(get), &mut errors);
        let smtp = collect(smtp(get), &mut errors);
        match (database_url, public_url, smtp) {
            (Some(database_url), Some(public_url), Some(smtp)) => Ok(Self {
                database_url,
                public_url,
                smtp,
            }),
            _ => bail!("invalid configuration:\n  - {}", errors.join("\n  - ")),
        }
    }
}

/// `ANALYSIS__DATABASE_URL` alone (all `analysis migrate` needs).
pub fn database_url_from_env() -> Result<Secret> {
    database_url(&env).map_err(anyhow::Error::msg)
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn collect<T>(r: Result<T, String>, errors: &mut Vec<String>) -> Option<T> {
    r.map_err(|e| errors.push(e)).ok()
}

/// An empty value counts as unset (`.env` files and k8s manifests often carry `KEY=`).
fn value(get: Lookup, key: &str) -> Option<String> {
    get(key)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn required(get: Lookup, key: &str, example: &str) -> Result<String, String> {
    value(get, key).ok_or_else(|| format!("{key} is required ({example})"))
}

fn database_url(get: Lookup) -> Result<Secret, String> {
    let raw = required(
        get,
        DATABASE_URL,
        "postgres://user:password@host:5432/analysis",
    )?;
    match Url::parse(&raw) {
        Ok(u) if matches!(u.scheme(), "postgres" | "postgresql") && u.has_host() => Ok(Secret(raw)),
        _ => Err(format!(
            "{DATABASE_URL} must be a postgres:// or postgresql:// URL with a host"
        )),
    }
}

fn listen(get: Lookup) -> Result<SocketAddr, String> {
    let raw = value(get, LISTEN).unwrap_or_else(|| DEFAULT_LISTEN.to_string());
    raw.parse()
        .map_err(|_| format!("{LISTEN} must be an IP:port socket address, got {raw:?}"))
}

fn public_url(get: Lookup) -> Result<Url, String> {
    let raw = required(get, PUBLIC_URL, "e.g. https://analysis.example.com")?;
    let url = Url::parse(&raw).ok().filter(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.path() == "/"
            && u.query().is_none()
            && u.fragment().is_none()
            && u.username().is_empty()
            && u.password().is_none()
    });
    let Some(url) = url else {
        return Err(format!(
            "{PUBLIC_URL} must be an http(s) URL of the base host without path, query or \
             credentials (e.g. https://analysis.example.com)"
        ));
    };
    // Spaces live on `{slug}.{host}`, which an IP address cannot have.
    match url.host() {
        Some(Host::Domain(d)) if !d.is_empty() => Ok(url),
        _ => Err(format!(
            "{PUBLIC_URL} must name a DNS host, not an IP address (spaces are served on \
             {{slug}}.{{host}}; use analysis.localhost for local development)"
        )),
    }
}

fn oidc(get: Lookup) -> Result<OidcConfig, String> {
    let mut errors = Vec::new();
    let issuer = collect(
        required(get, OIDC_ISSUER, "e.g. https://id.example.com").and_then(|raw| {
            if issuer_is_valid(&raw) {
                Ok(raw)
            } else {
                Err(format!(
                    "{OIDC_ISSUER} must be an https URL without query (http only for localhost)"
                ))
            }
        }),
        &mut errors,
    );
    let client_id = collect(
        required(get, OIDC_CLIENT_ID, "the client registered at the provider"),
        &mut errors,
    );
    let secret = collect(
        required(get, OIDC_CLIENT_SECRET, "the client's secret"),
        &mut errors,
    );
    match (issuer, client_id, secret) {
        (Some(issuer), Some(client_id), Some(secret)) => Ok(OidcConfig {
            issuer,
            client_id,
            client_secret: Secret(secret),
        }),
        _ => Err(errors.join("\n  - ")),
    }
}

/// https, or http on a loopback name (a local test provider).
fn issuer_is_valid(raw: &str) -> bool {
    let Ok(u) = Url::parse(raw) else {
        return false;
    };
    let loopback = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let scheme_ok = u.scheme() == "https" || (u.scheme() == "http" && loopback);
    scheme_ok && u.query().is_none() && u.fragment().is_none() && u.username().is_empty()
}

/// `Ok(None)`: SMTP not configured (both variables unset).
fn smtp(get: Lookup) -> Result<Option<SmtpConfig>, String> {
    let (url, from) = (value(get, SMTP_URL), value(get, SMTP_FROM));
    let Some(url) = url else {
        return match from {
            None => Ok(None),
            Some(_) => Err(format!("{SMTP_FROM} is set but {SMTP_URL} is not")),
        };
    };
    if !Url::parse(&url).is_ok_and(|u| matches!(u.scheme(), "smtp" | "smtps") && u.has_host()) {
        return Err(format!(
            "{SMTP_URL} must be an smtp:// or smtps:// URL (e.g. smtps://user:pass@host:465)"
        ));
    }
    let from = from.ok_or_else(|| format!("{SMTP_FROM} is required when {SMTP_URL} is set"))?;
    if from.parse::<lettre::message::Mailbox>().is_err() {
        return Err(format!(
            "{SMTP_FROM} must be an address (Analysis <noreply@example.com>)"
        ));
    }
    Ok(Some(SmtpConfig {
        url: Secret(url),
        from,
    }))
}
