//! Runtime configuration from `ANALYSIS__*` environment variables, validated
//! at start so a misconfigured deployment fails with every problem listed.

use std::fmt;
use std::net::SocketAddr;

use anyhow::{Result, bail};
use url::{Host, Url};

pub const DEFAULT_LISTEN: &str = "0.0.0.0:3000";

const DATABASE_URL: &str = "ANALYSIS__DATABASE_URL";
const LISTEN: &str = "ANALYSIS__LISTEN";
const PUBLIC_URL: &str = "ANALYSIS__PUBLIC_URL";

/// Configuration of `analysis serve`.
#[derive(Clone)]
pub struct Config {
    /// `ANALYSIS__DATABASE_URL` (required): `postgres://…`.
    pub database_url: String,
    /// `ANALYSIS__LISTEN` (default [`DEFAULT_LISTEN`]).
    pub listen: SocketAddr,
    /// `ANALYSIS__PUBLIC_URL` (required): scheme + base host (+ port), no path.
    pub public_url: Url,
}

// Hand-written: the database URL carries the password.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &"<redacted>")
            .field("listen", &self.listen)
            .field("public_url", &self.public_url.as_str())
            .finish()
    }
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(env)
    }

    /// `get` returns the value of one variable (tests pass a map instead of the process env).
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let mut errors = Vec::new();
        let database_url = collect(database_url(&get), &mut errors);
        let listen = collect(listen(&get), &mut errors);
        let public_url = collect(public_url(&get), &mut errors);
        match (database_url, listen, public_url) {
            (Some(database_url), Some(listen), Some(public_url)) => Ok(Self {
                database_url,
                listen,
                public_url,
            }),
            _ => bail!("invalid configuration:\n  - {}", errors.join("\n  - ")),
        }
    }
}

/// `ANALYSIS__DATABASE_URL` alone (all `analysis migrate` needs).
pub fn database_url_from_env() -> Result<String> {
    database_url(&env).map_err(anyhow::Error::msg)
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn collect<T>(r: Result<T, String>, errors: &mut Vec<String>) -> Option<T> {
    r.map_err(|e| errors.push(e)).ok()
}

/// An empty value counts as unset (`.env` files and k8s manifests often carry `KEY=`).
fn value(get: &impl Fn(&str) -> Option<String>, key: &str) -> Option<String> {
    get(key)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn database_url(get: &impl Fn(&str) -> Option<String>) -> Result<String, String> {
    let raw = value(get, DATABASE_URL).ok_or_else(|| {
        format!("{DATABASE_URL} is required (postgres://user:password@host:5432/analysis)")
    })?;
    match Url::parse(&raw) {
        Ok(u) if matches!(u.scheme(), "postgres" | "postgresql") && u.has_host() => Ok(raw),
        _ => Err(format!(
            "{DATABASE_URL} must be a postgres:// or postgresql:// URL with a host"
        )),
    }
}

fn listen(get: &impl Fn(&str) -> Option<String>) -> Result<SocketAddr, String> {
    let raw = value(get, LISTEN).unwrap_or_else(|| DEFAULT_LISTEN.to_string());
    raw.parse()
        .map_err(|_| format!("{LISTEN} must be an IP:port socket address, got {raw:?}"))
}

// The value is never echoed: it may carry credentials.
fn public_url(get: &impl Fn(&str) -> Option<String>) -> Result<Url, String> {
    let raw = value(get, PUBLIC_URL)
        .ok_or_else(|| format!("{PUBLIC_URL} is required (e.g. https://analysis.example.com)"))?;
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
             {{slug}}.{{host}}; use localhost for local development)"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const DB: &str = "postgres://analysis:secret@localhost:5432/analysis";

    fn load(vars: &[(&str, &str)]) -> Result<Config> {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|k| map.get(k).cloned())
    }

    fn valid() -> Vec<(&'static str, &'static str)> {
        vec![
            (DATABASE_URL, DB),
            (PUBLIC_URL, "https://analysis.example.com"),
        ]
    }

    fn err(vars: &[(&str, &str)]) -> String {
        format!("{:#}", load(vars).expect_err("config must be rejected"))
    }

    #[test]
    fn minimal_config_uses_default_listen() {
        let cfg = load(&valid()).expect("valid config");
        assert_eq!(cfg.database_url, DB);
        assert_eq!(cfg.listen, DEFAULT_LISTEN.parse().expect("default addr"));
        assert_eq!(cfg.public_url.as_str(), "https://analysis.example.com/");
    }

    #[test]
    fn listen_and_port_in_public_url() {
        let mut vars = valid();
        vars.push((LISTEN, "127.0.0.1:8080"));
        vars.push((PUBLIC_URL, "http://localhost:3000"));
        let cfg = load(&vars).expect("valid config");
        assert_eq!(cfg.listen.port(), 8080);
        assert_eq!(cfg.public_url.port(), Some(3000));
    }

    #[test]
    fn empty_value_counts_as_unset() {
        let mut vars = valid();
        vars.push((LISTEN, "  "));
        assert_eq!(load(&vars).expect("valid").listen.port(), 3000);
    }

    #[test]
    fn reports_every_missing_variable() {
        let e = err(&[]);
        assert!(e.contains(DATABASE_URL), "{e}");
        assert!(e.contains(PUBLIC_URL), "{e}");
    }

    #[test]
    fn rejects_non_postgres_database_url() {
        for bad in ["mysql://x@localhost/db", "not a url", "postgres:analysis"] {
            let e = err(&[(DATABASE_URL, bad), (PUBLIC_URL, "https://a.example.com")]);
            assert!(e.contains(DATABASE_URL), "{bad}: {e}");
        }
        let ok = load(&[
            (DATABASE_URL, "postgresql://u@db/x"),
            (PUBLIC_URL, "https://a.example.com"),
        ]);
        assert!(ok.is_ok());
    }

    #[test]
    fn rejects_bad_listen() {
        let mut vars = valid();
        vars.push((LISTEN, "localhost:3000"));
        assert!(err(&vars).contains(LISTEN));
    }

    #[test]
    fn rejects_public_url_with_path_query_or_credentials() {
        for bad in [
            "analysis.example.com",
            "ftp://analysis.example.com",
            "https://analysis.example.com/app",
            "https://analysis.example.com/?x=1",
            "https://user:pw@analysis.example.com",
        ] {
            let e = err(&[(DATABASE_URL, DB), (PUBLIC_URL, bad)]);
            assert!(e.contains(PUBLIC_URL), "{bad}: {e}");
        }
    }

    #[test]
    fn public_url_error_does_not_echo_credentials() {
        for bad in [
            "https://user:hunter2@analysis.example.com",
            "https://user:hunter2@analysis.example.com/path",
            "ftp://user:hunter2@analysis.example.com",
        ] {
            let e = err(&[(DATABASE_URL, DB), (PUBLIC_URL, bad)]);
            assert!(e.contains(PUBLIC_URL), "{e}");
            assert!(!e.contains("hunter2"), "{e}");
        }
    }

    #[test]
    fn rejects_ip_address_public_url_but_allows_localhost() {
        for bad in [
            "http://127.0.0.1:3000",
            "https://10.0.0.1",
            "http://[::1]:3000",
        ] {
            let e = err(&[(DATABASE_URL, DB), (PUBLIC_URL, bad)]);
            assert!(e.contains("IP address"), "{bad}: {e}");
        }
        let cfg = load(&[(DATABASE_URL, DB), (PUBLIC_URL, "http://localhost:3000")]);
        assert!(cfg.is_ok());
    }

    #[test]
    fn debug_redacts_database_url() {
        let cfg = load(&valid()).expect("valid config");
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("secret"), "{dbg}");
        assert!(dbg.contains("<redacted>"));
    }
}
