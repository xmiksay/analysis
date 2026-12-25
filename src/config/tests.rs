use super::*;
use std::collections::HashMap;

const DB: &str = "postgres://analysis:secret@localhost:5432/analysis";
/// 32 bytes of 0x2a.
const KEY: &str = "KioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKio=";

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
        (SECRET_KEY, KEY),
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
    for key in [DATABASE_URL, PUBLIC_URL, SECRET_KEY] {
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
        (SECRET_KEY, "hunter2"),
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
fn secret_key_must_be_32_bytes_of_base64() {
    for bad in [
        "KioqKg==",
        "not base64",
        "KioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKioqKg==",
    ] {
        assert!(
            err(&with(&[(SECRET_KEY, bad)])).contains(SECRET_KEY),
            "{bad}"
        );
    }
}

#[test]
fn cli_config_needs_the_secret_key_but_no_listener() {
    let cfg = CliConfig::from_lookup(&lookup(&[
        (DATABASE_URL, DB),
        (PUBLIC_URL, "https://analysis.example.com"),
        (SECRET_KEY, KEY),
        (LISTEN, "garbage"),
    ]))
    .expect("valid");
    assert_eq!(cfg.public_url.host_str(), Some("analysis.example.com"));
    let e = CliConfig::from_lookup(&lookup(&[
        (DATABASE_URL, DB),
        (PUBLIC_URL, "https://analysis.example.com"),
    ]))
    .expect_err("no key");
    assert!(format!("{e:#}").contains(SECRET_KEY));
}

#[test]
fn debug_redacts_secrets() {
    let cfg = load(&valid()).expect("valid config");
    let dbg = format!("{cfg:?}");
    for secret in ["secret@localhost", "42, 42", "KioqKio"] {
        assert!(!dbg.contains(secret), "{secret} in {dbg}");
    }
    assert!(dbg.contains("<redacted>"));
}

#[test]
fn private_endpoints_are_off_unless_enabled() {
    assert!(!load(&valid()).expect("valid").allow_private_endpoints);
    for (raw, want) in [
        ("true", true),
        ("TRUE", true),
        ("1", true),
        ("false", false),
        ("0", false),
    ] {
        let cfg = load(&with(&[(ALLOW_PRIVATE_ENDPOINTS, raw)])).expect("valid");
        assert_eq!(cfg.allow_private_endpoints, want, "{raw}");
    }
    assert!(err(&with(&[(ALLOW_PRIVATE_ENDPOINTS, "yes")])).contains(ALLOW_PRIVATE_ENDPOINTS));
    let cli = CliConfig::from_lookup(&lookup(&with(&[(ALLOW_PRIVATE_ENDPOINTS, "true")])))
        .expect("valid");
    assert!(cli.allow_private_endpoints);
}

#[test]
fn storage_is_optional_and_checked_with_the_rest() {
    assert_eq!(load(&valid()).expect("valid").storage, None);
    let cfg = load(&with(&[
        ("ANALYSIS__STORAGE_KIND", "fs"),
        ("ANALYSIS__STORAGE_DIR", "./data"),
    ]))
    .expect("fs storage");
    assert_eq!(
        cfg.storage,
        Some(StorageConfig::Fs {
            dir: "./data".into()
        })
    );
    let e = err(&with(&[
        ("ANALYSIS__STORAGE_KIND", "s3"),
        (LISTEN, "nonsense"),
    ]));
    assert!(
        e.contains(LISTEN) && e.contains("ANALYSIS__S3__BUCKET"),
        "{e}"
    );
}

#[test]
fn temp_dir_defaults_to_the_system_one() {
    let cfg = load(&valid()).expect("valid");
    assert_eq!(cfg.temp_dir, std::env::temp_dir());
    let cfg = load(&with(&[(TEMP_DIR, " /scratch ")])).expect("valid");
    assert_eq!(cfg.temp_dir, std::path::PathBuf::from("/scratch"));
}

#[test]
fn mdcast_is_optional_with_a_default_concurrency() {
    assert_eq!(load(&valid()).expect("valid").mdcast, None);
    let cfg = load(&with(&[
        ("ANALYSIS__MDCAST_URL", "https://mdcast.example.com"),
        ("ANALYSIS__MDCAST_TOKEN", "s3cret"),
    ]))
    .expect("mdcast");
    let m = cfg.mdcast.expect("configured");
    assert_eq!(m.url.as_str(), "https://mdcast.example.com/");
    assert_eq!(m.token.as_ref().map(Secret::expose), Some("s3cret"));
    assert_eq!(m.concurrency, DEFAULT_MDCAST_CONCURRENCY);
    assert!(!format!("{m:?}").contains("s3cret"));
    let cfg = load(&with(&[
        ("ANALYSIS__MDCAST_URL", "http://mdcast:8080"),
        ("ANALYSIS__MDCAST_CONCURRENCY", "2"),
    ]))
    .expect("mdcast");
    assert_eq!(cfg.mdcast.expect("configured").concurrency, 2);
}

#[test]
fn mdcast_problems_are_listed_without_values() {
    for (url, concurrency) in [
        ("ftp://mdcast", "4"),
        ("https://user:pw@mdcast", "4"),
        ("not a url", "4"),
        ("https://mdcast", "0"),
        ("https://mdcast", "65"),
        ("https://mdcast", "x"),
    ] {
        let e = err(&with(&[
            ("ANALYSIS__MDCAST_URL", url),
            ("ANALYSIS__MDCAST_CONCURRENCY", concurrency),
        ]));
        assert!(e.contains("ANALYSIS__MDCAST_"), "{url} {concurrency}: {e}");
        assert!(!e.contains("pw@"), "{e}");
    }
}

#[test]
fn mermaid_memory_defaults_and_is_bounded() {
    assert_eq!(load(&valid()).expect("valid").mermaid_memory_mb, 512);
    let cfg = load(&with(&[(MERMAID_MEMORY_MB, "1024")])).expect("valid");
    assert_eq!(cfg.mermaid_memory_mb, 1024);
    for bad in ["64", "9000", "lots"] {
        assert!(
            err(&with(&[(MERMAID_MEMORY_MB, bad)])).contains(MERMAID_MEMORY_MB),
            "{bad}"
        );
    }
}

#[test]
fn extract_slot_wait_defaults_and_is_bounded() {
    assert_eq!(load(&valid()).expect("valid").extract_slot_wait_secs, 10);
    let cfg = load(&with(&[(EXTRACT_SLOT_WAIT_SECS, "60")])).expect("valid");
    assert_eq!(cfg.extract_slot_wait_secs, 60);
    for bad in ["0", "601", "-1", "soon"] {
        assert!(
            err(&with(&[(EXTRACT_SLOT_WAIT_SECS, bad)])).contains(EXTRACT_SLOT_WAIT_SECS),
            "{bad}"
        );
    }
}
