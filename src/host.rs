//! Host classification: the base host (`ANALYSIS__PUBLIC_URL`) serves login and
//! "my spaces", `{slug}.{base}` is a space; any other host is unknown.
//!
//! Hosts are compared as `host[:port]` (lowercase, default port dropped), so
//! a dev setup on `analysis.localhost:5173` classifies like production.

use url::Url;

use crate::space::slug;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Site {
    Base,
    /// A syntactically valid space slug; whether the space exists is the DB's answer.
    Space(String),
}

#[derive(Clone, Debug)]
pub struct Hosts {
    scheme: String,
    /// Lowercase base host without port: also the session cookie's `Domain`.
    host: String,
    port: Option<u16>,
}

impl Hosts {
    pub fn new(public_url: &Url) -> Self {
        Self {
            scheme: public_url.scheme().to_string(),
            host: public_url
                .host_str()
                .unwrap_or_default()
                .to_ascii_lowercase(),
            port: public_url.port(),
        }
    }

    pub fn is_https(&self) -> bool {
        self.scheme == "https"
    }

    pub fn cookie_domain(&self) -> &str {
        &self.host
    }

    /// `authority` is a `Host` header value (`host[:port]`).
    pub fn classify(&self, authority: &str) -> Option<Site> {
        let (host, port) = split_authority(authority)?;
        let port = port.filter(|p| Some(*p) != default_port(&self.scheme));
        if port != self.port {
            return None;
        }
        let host = host.to_ascii_lowercase();
        if host == self.host {
            return Some(Site::Base);
        }
        let label = host.strip_suffix(&self.host)?.strip_suffix('.')?;
        slug::validate(label).ok()?;
        Some(Site::Space(label.to_string()))
    }

    /// `scheme://host[:port]` of `site`, no trailing slash.
    pub fn origin(&self, site: &Site) -> String {
        let port = self.port.map(|p| format!(":{p}")).unwrap_or_default();
        match site {
            Site::Base => format!("{}://{}{port}", self.scheme, self.host),
            Site::Space(slug) => format!("{}://{slug}.{}{port}", self.scheme, self.host),
        }
    }

    pub fn base_url(&self) -> String {
        self.origin(&Site::Base)
    }

    pub fn space_url(&self, slug: &str) -> String {
        self.origin(&Site::Space(slug.to_string()))
    }

    /// CSRF: a mutating cookie request must come from the base host's or the
    /// request's own space's pages. Another space's pages are a different site.
    pub fn origin_allowed(&self, origin: Option<&str>, request_site: &Site) -> bool {
        origin.is_some_and(|o| o == self.origin(&Site::Base) || o == self.origin(request_site))
    }

    /// Where a finished login may send the browser: an absolute URL on the base
    /// host or a space host (same scheme and port, no credentials), or a path
    /// on the base host. Anything else is an open redirect and rejected.
    pub fn return_to(&self, raw: &str) -> Option<String> {
        let url = if raw.starts_with('/') {
            // `//evil.example` and `/\evil.example` are scheme-relative to browsers.
            if raw.starts_with("//") || raw.starts_with("/\\") {
                return None;
            }
            Url::parse(&self.base_url()).ok()?.join(raw).ok()?
        } else {
            Url::parse(raw).ok()?
        };
        if url.scheme() != self.scheme || !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        let authority = match url.port() {
            Some(p) => format!("{}:{p}", url.host_str()?),
            None => url.host_str()?.to_string(),
        };
        self.classify(&authority)?;
        Some(url.to_string())
    }
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    }
}

/// `None` for an empty host, a bad port or an IP literal (`[::1]`).
fn split_authority(authority: &str) -> Option<(&str, Option<u16>)> {
    if authority.is_empty() || authority.starts_with('[') {
        return None;
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => Some((host, Some(port.parse().ok()?))).filter(|(h, _)| !h.is_empty()),
        None => Some((authority, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosts(url: &str) -> Hosts {
        Hosts::new(&Url::parse(url).expect("url"))
    }

    fn space(s: &str) -> Option<Site> {
        Some(Site::Space(s.to_string()))
    }

    #[test]
    fn classifies_base_space_and_unknown_hosts() {
        let h = hosts("https://analysis.example.com");
        assert_eq!(h.classify("analysis.example.com"), Some(Site::Base));
        assert_eq!(h.classify("Analysis.Example.com:443"), Some(Site::Base));
        assert_eq!(h.classify("acme.analysis.example.com"), space("acme"));
        for unknown in [
            "",
            "example.com",
            "evil.com",
            "xanalysis.example.com",
            "a.b.analysis.example.com",
            "www.analysis.example.com",
            "ab.analysis.example.com",
            "analysis.example.com:8443",
            "analysis.example.com:x",
            "[::1]:443",
            ".analysis.example.com",
        ] {
            assert_eq!(h.classify(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn dev_port_must_match() {
        let h = hosts("http://analysis.localhost:5173");
        assert_eq!(h.classify("analysis.localhost:5173"), Some(Site::Base));
        assert_eq!(h.classify("acme.analysis.localhost:5173"), space("acme"));
        assert_eq!(h.classify("analysis.localhost"), None);
        assert_eq!(h.classify("analysis.localhost:3000"), None);
        assert_eq!(h.cookie_domain(), "analysis.localhost");
        assert_eq!(h.space_url("acme"), "http://acme.analysis.localhost:5173");
        assert!(!h.is_https());
    }

    #[test]
    fn origin_check_allows_base_and_own_space_only() {
        let h = hosts("https://analysis.example.com");
        let acme = Site::Space("acme".into());
        let base = "https://analysis.example.com";
        assert!(h.origin_allowed(Some(base), &acme));
        assert!(h.origin_allowed(Some("https://acme.analysis.example.com"), &acme));
        assert!(h.origin_allowed(Some(base), &Site::Base));
        for bad in [
            None,
            Some("null"),
            Some("https://other.analysis.example.com"),
            Some("http://acme.analysis.example.com"),
            Some("https://evil.com"),
            Some("https://analysis.example.com.evil.com"),
        ] {
            assert!(!h.origin_allowed(bad, &acme), "{bad:?}");
        }
        assert!(!h.origin_allowed(Some("https://acme.analysis.example.com"), &Site::Base));
    }

    #[test]
    fn return_to_stays_on_our_hosts() {
        let h = hosts("https://analysis.example.com");
        for (raw, want) in [
            ("/", "https://analysis.example.com/"),
            (
                "/invite/abc?x=1",
                "https://analysis.example.com/invite/abc?x=1",
            ),
            (
                "https://analysis.example.com/x",
                "https://analysis.example.com/x",
            ),
            (
                "https://acme.analysis.example.com/members",
                "https://acme.analysis.example.com/members",
            ),
        ] {
            assert_eq!(h.return_to(raw).as_deref(), Some(want), "{raw}");
        }
        for bad in [
            "//evil.com/x",
            "/\\evil.com",
            "https://evil.com/",
            "http://analysis.example.com/",
            "https://analysis.example.com.evil.com/",
            "https://user@analysis.example.com/",
            "https://analysis.example.com:8443/",
            "javascript:alert(1)",
            "evil.com",
            "",
        ] {
            assert_eq!(h.return_to(bad), None, "{bad}");
        }
    }
}
