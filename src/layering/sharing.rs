//! Third rule: reads across spaces go through `sharing::scope` only. A
//! `Publisher` (a space the caller may read) and a `ReadScope` are built in
//! `src/sharing/scope.rs` alone; the publisher-wide repository
//! (`sharing::repo::content`) is called only by the shared views
//! (`src/sharing/read/`); and the views, the reader routes and the public
//! pages never turn a slug into a space themselves.

use std::path::Path;

use super::{sources, without_tests};

const SCOPE: &str = "sharing/scope.rs";

/// Names only `scope.rs` may use (whole words): building a scope or a
/// publisher.
const BUILDERS: &[&str] = &[
    "Publisher {",
    "Publisher::from",
    "for Publisher",
    "ReadScope {",
];

/// Where the publisher-wide repository may be named.
fn may_read_content(rel: &str) -> bool {
    rel.starts_with("sharing/read/") || rel.starts_with("sharing/repo/")
}

/// Code that serves another space's records: it gets the space from a scope.
fn serves_shared(rel: &str) -> bool {
    ["sharing/read/", "sharing/routes/", "sharing/public/"]
        .iter()
        .any(|p| rel.starts_with(p))
}

/// Ways from a slug to a space other than `sharing::scope`.
const SPACE_LOOKUPS: &[&str] = &[
    "space::service::by_slug",
    "space::repo::by_slug",
    "by_slug_with_user",
];

fn violations(rel: &str, text: &str) -> Vec<String> {
    let code = without_tests(text);
    let mut found = Vec::new();
    if rel != SCOPE {
        for name in BUILDERS {
            if code.contains(name) {
                found.push(format!("{name} (only {SCOPE} builds one)"));
            }
        }
    }
    if !may_read_content(rel) && code.contains("repo::content") {
        found.push("sharing::repo::content outside sharing/read/".into());
    }
    if serves_shared(rel) {
        for name in SPACE_LOOKUPS {
            if code.contains(name) {
                found.push(format!("{name} (get the space from a ReadScope)"));
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

#[test]
fn cross_space_reads_go_through_the_read_scope() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    let mut found = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&root)
            .expect("under src/")
            .to_string_lossy()
            .replace('\\', "/");
        if rel.starts_with("layering/") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        for what in violations(&rel, &text) {
            found.push(format!("src/{rel}: {what}"));
        }
    }
    assert!(
        found.is_empty(),
        "a read across spaces outside sharing::scope:\n{}",
        found.join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_sees_violations() {
        let built = "fn f() -> Publisher { Publisher { id } }";
        assert_eq!(violations("sharing/read/mod.rs", built).len(), 1);
        assert!(violations(SCOPE, built).is_empty());
        let content = "use crate::sharing::repo::content;";
        assert!(!violations("domain/topics/service.rs", content).is_empty());
        assert!(violations("sharing/read/text.rs", content).is_empty());
        let lookup = "let s = space::service::by_slug(db, slug).await?;";
        assert!(!violations("sharing/public/mod.rs", lookup).is_empty());
        assert!(violations("sharing/service.rs", lookup).is_empty());
        let tested = "#[cfg(test)]\nmod tests { fn f() { ReadScope { own } } }\n";
        assert!(violations("sharing/read/mod.rs", tested).is_empty());
    }
}
