//! Source domains and canonical URLs (pure).

use url::{Host, Url};

/// Query parameters that only track the click, dropped from canonical URLs
/// (plus every `utm_*`).
const TRACKING: &[&str] = &["fbclid", "gclid"];

/// The source domain of a host name: lowercase, IDN → punycode, without a
/// trailing dot and a leading `www.`. `None` for an IP address, an empty or
/// malformed name.
pub fn normalize_domain(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = raw.strip_suffix('.').unwrap_or(raw);
    if raw.is_empty() || raw.contains(['/', ':', '@', ' ']) {
        return None;
    }
    let Ok(Host::Domain(d)) = Host::parse(raw) else {
        return None;
    };
    let d = d.strip_prefix("www.").unwrap_or(&d);
    let labels_ok = d.len() <= 253
        && d.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        });
    labels_ok.then(|| d.to_string())
}

/// The domain and each of its parent domains, longest first
/// (`a.b.cz` → `a.b.cz`, `b.cz`, `cz`).
pub fn suffixes(domain: &str) -> Vec<&str> {
    let mut out = vec![domain];
    let mut rest = domain;
    while let Some((_, tail)) = rest.split_once('.') {
        out.push(tail);
        rest = tail;
    }
    out
}

/// `domain` equals `suffix` or is a subdomain of it.
pub fn matches_suffix(domain: &str, suffix: &str) -> bool {
    domain == suffix
        || domain
            .strip_suffix(suffix)
            .is_some_and(|head| head.ends_with('.'))
}

/// An http(s) URL in canonical form and its source domain: scheme and host
/// lowercase (the URL parser's normalization), host without a leading `www.`
/// (`www.x.cz/a` and `x.cz/a` are one item), no fragment, no tracking
/// parameters (`utm_*`, `fbclid`, `gclid`; the others keep their order and
/// encoding). `None` when it is not an absolute http(s) URL of a domain name.
pub fn canonical_url(raw: &str) -> Option<(String, String)> {
    let mut url = Url::parse(raw.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let domain = normalize_domain(url.host_str()?)?;
    if let Some(bare) = url.host_str()?.strip_prefix("www.").map(str::to_string) {
        url.set_host(Some(&bare)).ok()?;
    }
    url.set_fragment(None);
    let kept: Vec<String> = url
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|pair| {
            let key = pair
                .split('=')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            !key.is_empty() && !key.starts_with("utm_") && !TRACKING.contains(&key.as_str())
        })
        .map(str::to_string)
        .collect();
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.set_query(Some(&kept.join("&")));
    }
    Some((url.to_string(), domain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_normalized() {
        for (raw, want) in [
            ("Example.COM", "example.com"),
            ("www.hn.cz", "hn.cz"),
            ("zpravy.hn.cz.", "zpravy.hn.cz"),
            (" www.Seznam.cz. ", "seznam.cz"),
            ("čt24.cz", "xn--t24-eqa.cz"),
            ("cz", "cz"),
        ] {
            assert_eq!(normalize_domain(raw).as_deref(), Some(want), "{raw}");
        }
    }

    #[test]
    fn ips_and_garbage_are_refused() {
        for raw in [
            "",
            " ",
            ".",
            "1.2.3.4",
            "[::1]",
            "::1",
            "a..b",
            "a b.cz",
            "a/b",
            "user@x.cz",
            "x.cz:80",
        ] {
            assert_eq!(normalize_domain(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn suffixes_longest_first() {
        assert_eq!(suffixes("a.b.cz"), ["a.b.cz", "b.cz", "cz"]);
        assert_eq!(suffixes("cz"), ["cz"]);
        assert!(matches_suffix("zpravy.hn.cz", "hn.cz"));
        assert!(matches_suffix("hn.cz", "hn.cz"));
        assert!(!matches_suffix("ihn.cz", "hn.cz"));
    }

    #[test]
    fn canonical_urls() {
        for (raw, url, domain) in [
            (
                "HTTPS://WWW.Example.com/A/b?utm_source=x&id=5&fbclid=1#top",
                "https://example.com/A/b?id=5",
                "example.com",
            ),
            (
                "http://hn.cz/clanek?gclid=1&UTM_medium=y",
                "http://hn.cz/clanek",
                "hn.cz",
            ),
            (
                "https://x.cz/?q=a%20b&p=2",
                "https://x.cz/?q=a%20b&p=2",
                "x.cz",
            ),
            (
                "https://čt24.cz:443/a",
                "https://xn--t24-eqa.cz/a",
                "xn--t24-eqa.cz",
            ),
        ] {
            let got = canonical_url(raw).unwrap_or_else(|| panic!("{raw}"));
            assert_eq!(got, (url.to_string(), domain.to_string()), "{raw}");
        }
        assert_eq!(
            canonical_url("https://www.x.cz/a"),
            canonical_url("https://x.cz/a")
        );
        // Only a leading `www.` label goes; `www2.` and inner ones stay.
        assert_eq!(
            canonical_url("http://www2.x.cz/").map(|c| c.0).as_deref(),
            Some("http://www2.x.cz/")
        );
        assert_eq!(
            canonical_url("http://a.www.x.cz/").map(|c| c.0).as_deref(),
            Some("http://a.www.x.cz/")
        );
        for bad in [
            "ftp://x.cz/a",
            "x.cz/a",
            "http://1.2.3.4/a",
            "https://[::1]/",
            "",
        ] {
            assert_eq!(canonical_url(bad), None, "{bad}");
        }
    }
}
