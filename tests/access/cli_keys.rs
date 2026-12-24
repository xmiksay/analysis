//! `analysis space connector-key …`, called as library functions: the series
//! connectors' API keys stored encrypted, replaced, listed by name, unset.

use analysis::connectors::Provider;
use analysis::space::cli;
use analysis::space::service::connector_keys;
use sea_orm::EntityTrait;

use crate::common::{TestDb, key, seed};

#[tokio::test]
async fn connector_keys_are_stored_encrypted_and_listed_by_name() {
    let db = TestDb::new().await;
    let s = seed::space(&db.conn, "keys").await;
    assert_eq!(
        cli::list_connector_keys(&db.conn, "keys")
            .await
            .expect("list"),
        "no connector keys\n"
    );
    cli::set_connector_key(&db.conn, &key(), "keys", "fred", " s3cret-fred\n")
        .await
        .expect("set");
    cli::set_connector_key(&db.conn, &key(), "keys", "tiingo", "t1")
        .await
        .expect("set");
    // Set again: replaced.
    cli::set_connector_key(&db.conn, &key(), "keys", "tiingo", "t2")
        .await
        .expect("replace");
    let listed = cli::list_connector_keys(&db.conn, "keys")
        .await
        .expect("list");
    assert_eq!(listed, "fred\ntiingo\n");
    assert!(!listed.contains("s3cret"));
    let got = connector_keys::get(&db.conn, &key(), s.id, Provider::Fred)
        .await
        .expect("get");
    assert_eq!(got.as_deref(), Some("s3cret-fred"));
    let t = connector_keys::get(&db.conn, &key(), s.id, Provider::Tiingo).await;
    assert_eq!(t.expect("get").as_deref(), Some("t2"));
    // At rest: not the plain key.
    let row = analysis::entity::connector_key::Entity::find()
        .one(&db.conn)
        .await
        .expect("query")
        .expect("row");
    assert!(!row.secret.windows(6).any(|w| w == b"s3cret"));

    for (provider, secret) in [
        ("cnb", "x"),
        ("yahoo", "x"),
        ("fred", ""),
        ("fred", "a\u{7}b"),
    ] {
        let res = cli::set_connector_key(&db.conn, &key(), "keys", provider, secret).await;
        assert!(res.is_err(), "{provider} {secret:?}");
    }
    assert!(
        cli::set_connector_key(&db.conn, &key(), "nope", "fred", "x")
            .await
            .is_err()
    );

    cli::unset_connector_key(&db.conn, "keys", "fred")
        .await
        .expect("unset");
    assert!(
        cli::unset_connector_key(&db.conn, "keys", "fred")
            .await
            .is_err()
    );
    assert_eq!(
        cli::list_connector_keys(&db.conn, "keys")
            .await
            .expect("list"),
        "tiingo\n"
    );
    let gone = connector_keys::get(&db.conn, &key(), s.id, Provider::Fred).await;
    assert_eq!(gone.expect("get"), None);
}
