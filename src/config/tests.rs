use super::*;
use std::collections::HashMap;

const DB: &str = "postgres://analysis:secret@localhost:5432/analysis";

fn lookup(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    // Later entries win, so a test can override one of `valid()`.
    let map: HashMap<String, String> = vars
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |k| map.get(k).cloned()
}

fn load(vars: &[(&str, &str)]) -> Result<Config> {
    Config::from_lookup(&lookup(vars))
}

fn valid() -> Vec<(&'static str, &'static str)> {
    vec![
        (DATABASE_URL, DB),
        (PUBLIC_URL, "https://analysis.example.com"),
        (OIDC_ISSUER, "https://id.example.com"),
        (OIDC_CLIENT_ID, "analysis"),
        (OIDC_CLIENT_SECRET, "oidc-s3cret"),
    ]
}

fn with(extra: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut v = valid();
    v.extend_from_slice(extra);
    v
}

fn err(vars: &[(&str, &str)]) -> String {
    format!("{:#}", load(vars).expect_err("config must be rejected"))
}

#[test]
fn minimal_config_uses_default_listen() {
    let cfg = load(&valid()).expect("valid config");
    assert_eq!(cfg.database_url.expose(), DB);
    assert_eq!(cfg.listen, DEFAULT_LISTEN.parse().expect("default addr"));
    assert_eq!(cfg.public_url.as_str(), "https://analysis.example.com/");
    assert_eq!(cfg.oidc.issuer, "https://id.example.com");
    assert!(cfg.smtp.is_none());
}

#[test]
fn listen_and_port_in_public_url() {
    let cfg = load(&with(&[
        (LISTEN, "127.0.0.1:8080"),
        (PUBLIC_URL, "http://analysis.localhost:5173"),
    ]))
    .expect("valid config");
    assert_eq!(cfg.listen.port(), 8080);
    assert_eq!(cfg.public_url.port(), Some(5173));
}

#[test]
fn empty_value_counts_as_unset() {
    assert_eq!(
        load(&with(&[(LISTEN, "  ")])).expect("valid").listen.port(),
        3000
    );
}

#[test]
fn reports_every_missing_variable() {
    let e = err(&[]);
    for key in [
        DATABASE_URL,
        PUBLIC_URL,
        OIDC_ISSUER,
        OIDC_CLIENT_ID,
        OIDC_CLIENT_SECRET,
    ] {
        assert!(e.contains(key), "{key}: {e}");
    }
}

#[test]
fn rejects_non_postgres_database_url() {
    for bad in ["mysql://x@localhost/db", "not a url", "postgres:analysis"] {
        assert!(
            err(&with(&[(DATABASE_URL, bad)])).contains(DATABASE_URL),
            "{bad}"
        );
    }
    assert!(load(&with(&[(DATABASE_URL, "postgresql://u@db/x")])).is_ok());
}

#[test]
fn rejects_bad_listen() {
    assert!(err(&with(&[(LISTEN, "localhost:3000")])).contains(LISTEN));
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
        assert!(
            err(&with(&[(PUBLIC_URL, bad)])).contains(PUBLIC_URL),
            "{bad}"
        );
    }
}

#[test]
fn errors_do_not_echo_credentials() {
    for (key, bad) in [
        (PUBLIC_URL, "https://user:hunter2@analysis.example.com/path"),
        (PUBLIC_URL, "ftp://user:hunter2@analysis.example.com"),
        (SMTP_URL, "imap://user:hunter2@mail.example.com"),
        (OIDC_ISSUER, "http://user:hunter2@id.example.com"),
    ] {
        let e = err(&with(&[(key, bad)]));
        assert!(e.contains(key), "{e}");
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
        assert!(
            err(&with(&[(PUBLIC_URL, bad)])).contains("IP address"),
            "{bad}"
        );
    }
    assert!(load(&with(&[(PUBLIC_URL, "http://localhost:3000")])).is_ok());
}

#[test]
fn issuer_must_be_https_except_on_loopback() {
    for bad in [
        "http://id.example.com",
        "id.example.com",
        "https://id.example.com/?a=1",
    ] {
        assert!(
            err(&with(&[(OIDC_ISSUER, bad)])).contains(OIDC_ISSUER),
            "{bad}"
        );
    }
    for ok in [
        "http://localhost:8080/realms/x",
        "http://127.0.0.1:9000",
        "https://id.example.com/tenant/",
    ] {
        assert!(load(&with(&[(OIDC_ISSUER, ok)])).is_ok(), "{ok}");
    }
}

#[test]
fn smtp_needs_url_and_from_together() {
    let cfg = load(&with(&[
        (SMTP_URL, "smtps://u:p@mail.example.com:465"),
        (SMTP_FROM, "Analysis <noreply@example.com>"),
    ]))
    .expect("valid");
    let smtp = cfg.smtp.expect("smtp configured");
    assert_eq!(smtp.from, "Analysis <noreply@example.com>");

    assert!(err(&with(&[(SMTP_URL, "smtps://mail.example.com")])).contains(SMTP_FROM));
    assert!(err(&with(&[(SMTP_FROM, "noreply@example.com")])).contains(SMTP_URL));
    let e = err(&with(&[
        (SMTP_URL, "smtp://mail.example.com"),
        (SMTP_FROM, "not an address"),
    ]));
    assert!(e.contains(SMTP_FROM), "{e}");
}

#[test]
fn cli_config_does_not_need_oidc() {
    let cfg = CliConfig::from_lookup(&lookup(&[
        (DATABASE_URL, DB),
        (PUBLIC_URL, "https://analysis.example.com"),
    ]))
    .expect("valid");
    assert_eq!(cfg.public_url.host_str(), Some("analysis.example.com"));
}

#[test]
fn debug_redacts_secrets() {
    let cfg = load(&with(&[
        (SMTP_URL, "smtps://u:smtp-pass@mail.example.com"),
        (SMTP_FROM, "noreply@example.com"),
    ]))
    .expect("valid config");
    let dbg = format!("{cfg:?}");
    for secret in ["secret@localhost", "oidc-s3cret", "smtp-pass"] {
        assert!(!dbg.contains(secret), "{secret} in {dbg}");
    }
    assert!(dbg.contains("<redacted>"));
}
