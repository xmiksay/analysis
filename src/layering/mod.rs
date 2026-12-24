//! The layering rule, checked over the sources: only repositories touch the
//! database. A repository is a `repo.rs` file or a file under a `repo/`
//! directory (plus `repo_util.rs`, their helpers); entities and migrations are
//! data definitions. Everything else — services, routes, the CLI — goes through
//! a repository, never through SeaORM's query APIs, raw SQL or the entities.
//!
//! Outside a repository a `sea_orm::` path must be on [`ALLOWED`] (connections,
//! transactions, errors, the derives of the text enums); [`FORBIDDEN`] names
//! are refused wherever they appear. `#[cfg(test)]` items are not checked.
//!
//! Second rule: the converter (`src/ingest/convert/`, a crate candidate) is
//! self-contained: its `use` paths start only from [`CONVERTER_ROOTS`] and it
//! never names [`CONVERTER_FORBIDDEN`] (the app, html5ever's tree builder) —
//! its tests included.
//!
//! Third rule (`sharing.rs`): reads across spaces go through
//! `sharing::scope` (a `ReadScope` or a public space) only.

mod connectors;
mod converter;
mod sharing;

use std::path::{Path, PathBuf};

/// What only a repository may name (whole words).
const FORBIDDEN: &[&str] = &[
    "crate::entity",
    "crate::repo_util",
    "EntityTrait",
    "ActiveModelTrait",
    "ModelTrait",
    "IntoActiveModel",
    "ColumnTrait",
    "ActiveValue",
    "Set(",
    "QueryFilter",
    "QueryOrder",
    "QuerySelect",
    "PaginatorTrait",
    "Statement",
    "execute_unprepared",
    "sea_query",
];

/// The `sea_orm::` items code outside a repository may use (and their members).
const ALLOWED: &[&str] = &[
    "ConnectionTrait",
    "DatabaseConnection",
    "DatabaseTransaction",
    "TransactionTrait",
    "ConnectOptions",
    "Database",
    "DbErr",
    "RuntimeErr",
    "sqlx::Error",
    "DeriveActiveEnum",
    "EnumIter",
    "ActiveEnum",
    "Iterable",
    "FromQueryResult",
];

fn is_exempt(rel: &Path) -> bool {
    let s = rel.to_string_lossy().replace('\\', "/");
    s.starts_with("entity/")
        || s.starts_with("migration/")
        || s == "repo_util.rs"
        || s.starts_with("layering/")
        || s.ends_with("/repo.rs")
        || s.contains("/repo/")
}

/// `text` with each `#[cfg(test)]` item blanked (lines kept, so numbers stay):
/// the attribute and the one item after it — a `mod x;` line or a
/// brace-balanced block. Braces inside strings are not special-cased: test
/// modules do not unbalance them in practice.
fn without_tests(text: &str) -> String {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.trim() != "#[cfg(test)]" {
            out.push(line);
            continue;
        }
        out.push("");
        let mut depth = 0i64;
        let mut opened = false;
        for item in lines.by_ref() {
            out.push("");
            depth += item.matches('{').count() as i64 - item.matches('}').count() as i64;
            opened |= item.contains('{');
            let attribute = item.trim_start().starts_with("#[") && !opened;
            let ended = if opened {
                depth <= 0
            } else {
                item.trim_end().ends_with(';')
            };
            if !attribute && ended {
                break;
            }
        }
    }
    out.join("\n")
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte offsets of `name` in `text` as a whole word.
fn find_word<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(name).filter_map(move |(i, _)| {
        let before = text[..i].chars().next_back().is_none_or(|c| !is_ident(c));
        let after = !name.ends_with(is_ident)
            || text[i + name.len()..]
                .chars()
                .next()
                .is_none_or(|c| !is_ident(c));
        (before && after).then_some(i)
    })
}

/// The paths a `sea_orm::` tail names, groups flattened (`{A, b::{C, D}}` →
/// `A`, `b::C`, `b::D`), and the bytes consumed.
fn paths(tail: &str) -> (Vec<String>, usize) {
    let mut prefix = String::new();
    let mut chars = tail.char_indices().peekable();
    while let Some(&(i, c)) = chars.peek() {
        if c == '{' {
            let mut depth = 0;
            let mut end = tail.len();
            for (j, c) in tail[i..].char_indices() {
                depth += i32::from(c == '{') - i32::from(c == '}');
                if depth == 0 {
                    end = i + j;
                    break;
                }
            }
            let inner = &tail[i + 1..end.max(i + 1)];
            let mut out = Vec::new();
            for part in split_top(inner) {
                let (leaves, _) = paths(part.trim());
                out.extend(leaves.into_iter().map(|l| format!("{prefix}{l}")));
            }
            return (out, (end + 1).min(tail.len()));
        }
        if !(is_ident(c) || c == ':' || c == '*') {
            break;
        }
        prefix.push(c);
        chars.next();
    }
    let consumed = prefix.len();
    let path = prefix.trim_end_matches(':').to_string();
    (if path.is_empty() { vec![] } else { vec![path] }, consumed)
}

/// `s` split at the commas outside braces.
fn split_top(s: &str) -> Vec<&str> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0, 0);
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts.into_iter().filter(|p| !p.trim().is_empty()).collect()
}

fn allowed(path: &str) -> bool {
    !path.contains('*')
        && ALLOWED
            .iter()
            .any(|a| path == *a || path.starts_with(&format!("{a}::")))
}

/// The violations of `text` outside its test items, as (line, what).
fn violations(text: &str) -> Vec<(usize, String)> {
    let code = without_tests(text);
    let line_of = |i: usize| code[..i].matches('\n').count() + 1;
    let mut found = Vec::new();
    for name in FORBIDDEN {
        found.extend(find_word(&code, name).map(|i| (line_of(i), name.to_string())));
    }
    for i in find_word(&code, "sea_orm") {
        let rest = &code[i + "sea_orm".len()..];
        if rest.trim_start().starts_with("as ") {
            found.push((line_of(i), "sea_orm alias".into()));
        }
        let Some(tail) = rest.strip_prefix("::") else {
            continue;
        };
        for path in paths(tail).0 {
            if !allowed(&path) {
                found.push((line_of(i), format!("sea_orm::{path}")));
            }
        }
    }
    found.sort();
    found.dedup();
    found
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
        for (line, what) in violations(&text) {
            found.push(format!("src/{}:{line}: {what}", rel.display()));
        }
    }
    assert!(
        found.is_empty(),
        "data access outside a repository (move it into a repo.rs / repo/):\n{}",
        found.join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<(usize, String)> {
        violations(text)
    }

    fn at(line: usize, what: &str) -> (usize, String) {
        (line, what.to_string())
    }

    #[test]
    fn the_check_sees_violations_and_skips_tests() {
        let text = "use sea_orm::{EntityTrait, QueryFilter};\nuse crate::entity::user;\n\
                    #[cfg(test)]\nmod tests { use crate::entity::space; }\n";
        assert_eq!(
            names(text),
            [
                at(1, "EntityTrait"),
                at(1, "QueryFilter"),
                at(1, "sea_orm::EntityTrait"),
                at(1, "sea_orm::QueryFilter"),
                at(2, "crate::entity"),
            ]
        );
        assert!(is_exempt(Path::new("space/repo/users.rs")));
        assert!(is_exempt(Path::new("domain/tags/repo.rs")));
        assert!(is_exempt(Path::new("migration/ddl.rs")));
        assert!(!is_exempt(Path::new("domain/tags/service.rs")));
        assert!(!is_exempt(Path::new("repository.rs")));
    }

    #[test]
    fn an_early_test_item_hides_only_itself() {
        let text = "#[cfg(test)]\nmod tests;\nuse crate::entity::user;\n\
                    #[cfg(test)]\n#[allow(dead_code)]\nmod more {\n    fn f() { let _ = ModelTrait; }\n}\n\
                    fn g() { Set(1) }\n";
        assert_eq!(names(text), [at(3, "crate::entity"), at(9, "Set(")]);
    }

    #[test]
    fn sea_orm_paths_must_be_allowed() {
        let text = "use sea_orm::*;\nuse sea_orm::prelude::*;\nuse sea_orm::{\n    ConnectionTrait,\n    \
                    EntityTrait,\n};\nfn f(e: sea_orm::DbErr, x: sea_orm::Value) {}\n\
                    use sea_orm::{prelude::{DateTimeUtc, Json}, DbErr::RecordNotUpdated};\n\
                    use sea_orm::sqlx::Error::Database;\nuse sea_orm::sqlx::query;\nuse sea_orm as so;\n";
        assert_eq!(
            names(text),
            [
                at(1, "sea_orm::*"),
                at(2, "sea_orm::prelude::*"),
                at(3, "sea_orm::EntityTrait"),
                at(5, "EntityTrait"),
                at(7, "sea_orm::Value"),
                at(8, "sea_orm::prelude::DateTimeUtc"),
                at(8, "sea_orm::prelude::Json"),
                at(10, "sea_orm::sqlx::query"),
                at(11, "sea_orm alias"),
            ]
        );
    }

    #[test]
    fn words_match_whole() {
        let text = "let s = HashSet::new(); BTreeSet(); ActiveModelTrait; MyStatement;\n";
        assert_eq!(names(text), [at(1, "ActiveModelTrait")]);
    }
}
