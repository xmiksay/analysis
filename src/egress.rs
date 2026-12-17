//! Outbound connections to endpoints a space member controls (the space's
//! OIDC provider, its SMTP server, its feeds and the articles they link):
//! SSRF protection.
//!
//! Unless the instance sets `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` (local
//! development, tests), such an endpoint must be https (SMTP: any scheme;
//! feeds and articles: http too) and may not reach loopback, private, link-local, CGNAT, ULA, unspecified or
//! multicast addresses (IPv4-mapped IPv6 included). IP-literal hosts are
//! checked before connecting; DNS names through [`PublicResolver`], which the
//! OIDC HTTP client uses for every connection, so a name cannot resolve to an
//! internal address at fetch time. SMTP resolves and checks the host before
//! building its transport; lettre then resolves again, so a DNS rebinding
//! between the two lookups is an accepted gap (an owner would need to run a
//! rebinding DNS server, and SMTP answers are never returned to the client).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use anyhow::{Result, bail};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::{Host, Url};

/// Whether `ip` is a public unicast address.
pub fn ip_is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4_is_public(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4_is_public(v4),
            None => v6_is_public(v6),
        },
    }
}

fn v4_is_public(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    let cgnat = a == 100 && (64..128).contains(&b);
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || a == 0
        || cgnat)
}

fn v6_is_public(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    let ula = first & 0xfe00 == 0xfc00;
    let link_local = first & 0xffc0 == 0xfe80;
    !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || ula || link_local)
}

fn host_is_loopback(host: Option<Host<&str>>) -> bool {
    match host {
        Some(Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// A host that is an IP literal must be public; a name is checked when it resolves.
fn literal_is_public(host: Option<Host<&str>>) -> bool {
    match host {
        Some(Host::Domain(d)) => !d.is_empty(),
        Some(Host::Ipv4(ip)) => ip_is_public(IpAddr::V4(ip)),
        Some(Host::Ipv6(ip)) => ip_is_public(IpAddr::V6(ip)),
        None => false,
    }
}

/// An HTTP endpoint of a space's OIDC provider: https to a public host; with
/// `allow_private` also any https host and plain http on loopback.
pub fn http_url_allowed(url: &Url, allow_private: bool) -> bool {
    let no_credentials = url.username().is_empty() && url.password().is_none();
    let scheme_ok = match url.scheme() {
        "https" => true,
        "http" => allow_private && host_is_loopback(url.host()),
        _ => false,
    };
    no_credentials && scheme_ok && (allow_private || literal_is_public(url.host()))
}

/// A feed or article URL (also every redirect target): http or https, no
/// credentials, an IP-literal host public unless `allow_private` (a name is
/// checked by [`PublicResolver`] when it resolves).
pub fn fetch_url_allowed(url: &Url, allow_private: bool) -> bool {
    let no_credentials = url.username().is_empty() && url.password().is_none();
    matches!(url.scheme(), "http" | "https")
        && no_credentials
        && (allow_private || literal_is_public(url.host()))
}

/// Resolves `host:port` and fails unless every address is public (or
/// `allow_private`). Used before an SMTP transport is built.
pub async fn check_host(host: &str, port: u16, allow_private: bool) -> Result<()> {
    if allow_private {
        return Ok(());
    }
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await?.collect();
    if addrs.is_empty() {
        bail!("{host} does not resolve");
    }
    if addrs.iter().any(|a| !ip_is_public(a.ip())) {
        bail!(
            "{host} resolves to a private or loopback address (ANALYSIS__ALLOW_PRIVATE_ENDPOINTS)"
        );
    }
    Ok(())
}

/// A DNS resolver that drops every non-public address; fails when none is left.
#[derive(Clone, Copy, Debug, Default)]
pub struct PublicResolver;

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let host = name.as_str().to_string();
            let public: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|a| ip_is_public(a.ip()))
                .collect();
            if public.is_empty() {
                return Err(format!("{host} has no public address").into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().expect("ip")
    }

    #[test]
    fn internal_addresses_are_not_public() {
        for bad in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.255",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:10.0.0.1",
        ] {
            assert!(!ip_is_public(ip(bad)), "{bad}");
        }
        for ok in [
            "1.1.1.1",
            "100.128.0.1",
            "100.63.255.255",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
        ] {
            assert!(ip_is_public(ip(ok)), "{ok}");
        }
    }

    #[test]
    fn http_endpoints() {
        let allowed = |u: &str, private| http_url_allowed(&Url::parse(u).expect("url"), private);
        for bad in [
            "http://localhost:1",
            "http://id.example.com",
            "https://127.0.0.1/x",
            "https://169.254.169.254/latest",
            "https://[::1]/",
            "https://[::ffff:10.0.0.1]/",
            "https://u:p@id.example.com",
            "ftp://id.example.com",
        ] {
            assert!(!allowed(bad, false), "{bad}");
        }
        assert!(allowed("https://id.example.com/jwks", false));
        assert!(allowed("https://1.1.1.1/x", false));
        // Development / tests: loopback over http, private https.
        assert!(allowed("http://localhost:1", true));
        assert!(allowed("http://127.0.0.1:9000/token", true));
        assert!(allowed("https://10.0.0.1/", true));
        assert!(!allowed("http://id.example.com", true));
        assert!(!allowed("http://169.254.169.254/", true));
    }

    #[test]
    fn fetch_urls() {
        let allowed = |u: &str, private| fetch_url_allowed(&Url::parse(u).expect("url"), private);
        for bad in [
            "http://127.0.0.1/feed",
            "http://10.0.0.1/",
            "https://[::1]/",
            "http://169.254.169.254/latest",
            "https://u:p@news.example.com/",
            "file:///etc/passwd",
            "ftp://news.example.com/",
            "data:text/html,x",
        ] {
            assert!(!allowed(bad, false), "{bad}");
        }
        assert!(allowed("http://news.example.com/rss", false));
        assert!(allowed("https://1.1.1.1/rss", false));
        assert!(allowed("http://127.0.0.1:8080/rss", true));
        assert!(!allowed("file:///etc/passwd", true));
    }

    #[tokio::test]
    async fn resolver_drops_loopback_names() {
        let name: Name = "localhost".parse().expect("name");
        assert!(PublicResolver.resolve(name).await.is_err());
    }

    #[tokio::test]
    async fn smtp_hosts_must_be_public() {
        assert!(check_host("127.0.0.1", 25, false).await.is_err());
        assert!(check_host("localhost", 25, false).await.is_err());
        assert!(check_host("::ffff:10.0.0.1", 25, false).await.is_err());
        assert!(check_host("127.0.0.1", 25, true).await.is_ok());
    }
}
