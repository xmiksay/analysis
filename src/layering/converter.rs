//! The converter rule: `src/ingest/convert/` is self-contained (see the
//! parent module).

use std::path::Path;

use super::{find_word, is_ident, sources, without_tests};

/// Where the converter's `use` paths may start (outside its tests).
const CONVERTER_ROOTS: &[&str] = &[
    "std",
    "core",
    "alloc",
    "html5ever",
    "pulldown_cmark",
    "url",
    "super",
    "self",
];

/// What the converter never names (whole words).
const CONVERTER_FORBIDDEN: &[&str] = &[
    "crate::",
    "tree_builder",
    "parse_document",
    "parse_fragment",
    "ammonia",
    "htmd",
];

/// The converter's violations in `text` (a file of its tests: forbidden
/// names only), as (line, what).
fn converter_violations(text: &str, test_file: bool) -> Vec<(usize, String)> {
    let line_of = |code: &str, i: usize| code[..i].matches('\n').count() + 1;
    // Comments may name what the code must not use.
    let text: String = text
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("//") {
                ""
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let text = text.as_str();
    let mut found = Vec::new();
    for name in CONVERTER_FORBIDDEN {
        found.extend(find_word(text, name).map(|i| (line_of(text, i), name.to_string())));
    }
    if !test_file {
        let code = without_tests(text);
        for (n, line) in code.lines().enumerate() {
            let line = line.trim_start();
            let rest = line
                .strip_prefix("use ")
                .or_else(|| line.strip_prefix("pub use "))
                .or_else(|| line.strip_prefix("pub(super) use "))
                .or_else(|| line.strip_prefix("extern crate "));
            let Some(rest) = rest else { continue };
            let root: String = rest
                .trim_start_matches("::")
                .chars()
                .take_while(|&c| is_ident(c))
                .collect();
            if !CONVERTER_ROOTS.contains(&root.as_str()) || line.starts_with("extern") {
                found.push((n + 1, format!("use {root}")));
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

#[test]
fn the_converter_is_self_contained() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root.join("ingest/convert"), &mut files);
    assert!(files.len() > 5, "the walk found only {} files", files.len());
    let mut found = Vec::new();
    for path in files {
        let rel = path.strip_prefix(&root).expect("under src/");
        let test_file = rel.components().any(|c| c.as_os_str() == "tests");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        for (line, what) in converter_violations(&text, test_file) {
            found.push(format!("src/{}:{line}: {what}", rel.display()));
        }
    }
    assert!(
        found.is_empty(),
        "ingest::convert must stay self-contained (std, html5ever's tokenizer, \
         pulldown-cmark, url):\n{}",
        found.join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_converter_check_sees_violations() {
        let text = "use std::cell::RefCell;\nuse html5ever::tokenizer::Token;\n\
                    use crate::domain::news;\nuse serde::Serialize;\n\
                    fn f() { html5ever::parse_document(x) }\nuse super::emit;\n\
                    // not the tree_builder\n\
                    #[cfg(test)]\nmod tests { use proptest::prelude::*; }\n";
        assert_eq!(
            converter_violations(text, false),
            [
                (3, "crate::".to_string()),
                (3, "use crate".to_string()),
                (4, "use serde".to_string()),
                (5, "parse_document".to_string()),
            ]
        );
        // Test files may use other crates, never the app.
        assert_eq!(
            converter_violations("use proptest::prelude::*;\nuse crate::x;\n", true),
            [(2, "crate::".to_string())]
        );
    }
}
