//! Host classification: the base host (`ANALYSIS__PUBLIC_URL`) serves only a
//! landing page, `{slug}.{base}` is a space (login, sessions, everything else);
//! any other host is unknown.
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
    /// Lowercase base host without port.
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

    /// CSRF: a mutating cookie request must come from the pages of the
    /// request's own space. Every other host is a different site.
    pub fn origin_allowed(&self, origin: Option<&str>, request_site: &Site) -> bool {
        origin.is_some_and(|o| o == self.origin(request_site))
    }

    /// Where a finished login on the space `slug` may send the browser: a path
    /// on that space host, returned as an absolute URL there. Anything else
    /// (another host, a scheme-relative `//…`) is an open redirect and rejected.
    pub fn return_to(&self, slug: &str, raw: &str) -> Option<String> {
        // `//evil.example` and `/\evil.example` are scheme-relative to browsers.
        if !raw.starts_with('/') || raw.starts_with("//") || raw.starts_with("/\\") {
            return None;
        }
        let origin = self.space_url(slug);
        let url = Url::parse(&origin).ok()?.join(raw).ok()?;
        (url.origin().ascii_serialization() == origin).then(|| url.to_string())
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
        assert_eq!(h.space_url("acme"), "http://acme.analysis.localhost:5173");
        assert!(!h.is_https());
    }

    #[test]
    fn origin_check_allows_the_own_space_only() {
        let h = hosts("https://analysis.example.com");
        let acme = Site::Space("acme".into());
        assert!(h.origin_allowed(Some("https://acme.analysis.example.com"), &acme));
        for bad in [
            None,
            Some("null"),
            Some("https://analysis.example.com"),
            Some("https://other.analysis.example.com"),
            Some("http://acme.analysis.example.com"),
            Some("https://evil.com"),
            Some("https://acme.analysis.example.com.evil.com"),
        ] {
            assert!(!h.origin_allowed(bad, &acme), "{bad:?}");
        }
    }

    #[test]
    fn return_to_is_a_path_on_the_same_space_host() {
        let h = hosts("https://analysis.example.com");
        for (raw, want) in [
            ("/", "https://acme.analysis.example.com/"),
            (
                "/invite/abc?x=1",
                "https://acme.analysis.example.com/invite/abc?x=1",
            ),
            ("/a/../b", "https://acme.analysis.example.com/b"),
        ] {
            assert_eq!(h.return_to("acme", raw).as_deref(), Some(want), "{raw}");
        }
        for bad in [
            "//evil.com/x",
            "/\\evil.com",
            "https://evil.com/",
            "https://acme.analysis.example.com/x",
            "https://other.analysis.example.com/",
            "javascript:alert(1)",
            "evil.com",
            "",
        ] {
            assert_eq!(h.return_to("acme", bad), None, "{bad}");
        }
    }
}
