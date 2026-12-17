//! The layering rule, checked over the sources: only repositories touch the
//! database. A repository is a `repo.rs` file or a file under a `repo/`
//! directory (plus `repo_util.rs`, their helpers); entities and migrations are
//! data definitions. Everything else — services, routes, the CLI — goes through
//! a repository, never through SeaORM's query APIs, raw SQL or the entities.

use std::path::{Path, PathBuf};

/// What only a repository may name.
const FORBIDDEN: &[&str] = &[
    "crate::entity",
    "crate::repo_util",
    "EntityTrait",
    "ActiveModelTrait",
    "QueryFilter",
    "QueryOrder",
    "QuerySelect",
    "PaginatorTrait",
    "Statement",
    "execute_unprepared",
    "sea_query",
];

fn is_exempt(rel: &Path) -> bool {
    let s = rel.to_string_lossy().replace('\\', "/");
    s.starts_with("entity/")
        || s.starts_with("migration/")
        || s == "repo_util.rs"
        || s == "layering.rs"
        || s.ends_with("/repo.rs")
        || s.contains("/repo/")
}

/// The forbidden names `text` uses outside its test module, with line numbers.
fn violations(text: &str) -> Vec<(usize, &'static str)> {
    text.lines()
        .take_while(|l| l.trim() != "#[cfg(test)]")
        .enumerate()
        .flat_map(|(i, line)| {
            FORBIDDEN
                .iter()
                .filter(move |name| line.contains(*name))
                .map(move |name| (i + 1, *name))
        })
        .collect()
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {dir:?}: {e}"));
    for entry in entries {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn only_repositories_touch_the_database() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(
        files.len() > 50,
        "the walk found only {} files",
        files.len()
    );
    let mut found = Vec::new();
    for path in files {
        let rel = path.strip_prefix(&root).expect("under src/");
        if is_exempt(rel) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        for (line, name) in violations(&text) {
            found.push(format!("src/{}:{line}: {name}", rel.display()));
        }
    }
    assert!(
        found.is_empty(),
        "data access outside a repository (move it into a repo.rs / repo/):\n{}",
        found.join("\n")
    );
}

#[test]
fn the_check_sees_violations_and_skips_tests() {
    let text = "use sea_orm::{EntityTrait, QueryFilter};\nuse crate::entity::user;\n\
                #[cfg(test)]\nmod tests { use crate::entity::space; }\n";
    assert_eq!(
        violations(text),
        [(1, "EntityTrait"), (1, "QueryFilter"), (2, "crate::entity")]
    );
    assert!(is_exempt(Path::new("space/repo/users.rs")));
    assert!(is_exempt(Path::new("domain/tags/repo.rs")));
    assert!(is_exempt(Path::new("migration/ddl.rs")));
    assert!(!is_exempt(Path::new("domain/tags/service.rs")));
    assert!(!is_exempt(Path::new("repository.rs")));
}
