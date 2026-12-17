//! The converter rule: `src/ingest/convert/` is self-contained (see the
//! parent module).

use std::path::Path;

use super::{find_word, is_ident, sources, without_tests};

/// Where the converter's paths (`use` and inline) may start outside its
/// tests, besides its own module names, types (`Vec::new`) and primitives.
const CONVERTER_ROOTS: &[&str] = &[
    "std",
    "core",
    "alloc",
    "html5ever",
    "markup5ever",
    "pulldown_cmark",
    "url",
    "super",
    "self",
];

/// Primitive types: `u64::MAX`, `char::is_whitespace`.
const PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64",
    "i128", "isize", "f32", "f64",
];

/// Whether `root` may start a path: an allowed crate, one of the converter's
/// own modules (`own`), a primitive or a type (upper case: `Self`, `Vec`).
fn allowed_root(root: &str, own: &[String]) -> bool {
    CONVERTER_ROOTS.contains(&root)
        || PRIMITIVES.contains(&root)
        || own.iter().any(|o| o == root)
        || root.starts_with(|c: char| c.is_ascii_uppercase())
}

/// The roots of inline paths in `code` (`use` statements blanked), as (byte
/// offset, root): an identifier before `::` that is not a later segment,
/// a method (after `.`) or before a turbofish.
fn inline_roots(code: &str) -> Vec<(usize, &str)> {
    let mut roots = Vec::new();
    for (i, _) in code.match_indices("::") {
        let before = code.get(..i).unwrap_or_default();
        let start = before.trim_end_matches(is_ident).len();
        let head = before.get(..start).unwrap_or_default();
        let root = before.get(start..).unwrap_or_default();
        let turbofish = code.get(i + 2..).is_some_and(|r| r.starts_with('<'));
        // `a::root` is a segment, `::root` (or `<T>::x`) a root.
        let segment = head
            .strip_suffix("::")
            .is_some_and(|h| h.ends_with(|c: char| is_ident(c) || c == '>'));
        if root.is_empty() || segment || head.ends_with('.') || turbofish {
            continue;
        }
        roots.push((start, root));
    }
    roots
}

/// `code` with its `use` statements (up to their `;`) blanked, lines kept.
fn without_uses(code: &str) -> String {
    let mut in_use = false;
    let lines = code.lines().map(|l| {
        in_use |= use_tail(l.trim_start()).is_some();
        if !in_use {
            return l;
        }
        in_use = !l.contains(';');
        ""
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// What follows `use` in a `use` statement's first line.
fn use_tail(line: &str) -> Option<&str> {
    line.strip_prefix("use ")
        .or_else(|| line.strip_prefix("pub use "))
        .or_else(|| line.strip_prefix("pub(super) use "))
        .or_else(|| line.strip_prefix("pub(crate) use "))
}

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
/// names only), as (line, what); `own`: its module names.
fn converter_violations(text: &str, test_file: bool, own: &[String]) -> Vec<(usize, String)> {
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
            let extern_crate = line.strip_prefix("extern crate ");
            let Some(rest) = use_tail(line).or(extern_crate) else {
                continue;
            };
            let root: String = rest
                .trim_start_matches("::")
                .chars()
                .take_while(|&c| is_ident(c))
                .collect();
            if !allowed_root(&root, own) || extern_crate.is_some() {
                found.push((n + 1, format!("use {root}")));
            }
        }
        let code = without_uses(&code);
        for (i, root) in inline_roots(&code) {
            if !allowed_root(root, own) {
                found.push((line_of(&code, i), format!("{root}::")));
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
    let dir = root.join("ingest/convert");
    sources(&dir, &mut files);
    assert!(files.len() > 5, "the walk found only {} files", files.len());
    // Its module names: every file stem and directory below it.
    let mut own: Vec<String> = files
        .iter()
        .filter_map(|f| f.strip_prefix(&dir).ok())
        .flat_map(|rel| {
            let rel = rel.with_extension("");
            rel.iter()
                .map(|c| c.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        })
        .collect();
    own.sort();
    own.dedup();
    let mut found = Vec::new();
    for path in files {
        let rel = path.strip_prefix(&root).expect("under src/");
        let test_file = rel.components().any(|c| c.as_os_str() == "tests");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        for (line, what) in converter_violations(&text, test_file, &own) {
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
        let own = ["emit".to_string()];
        let text = "use std::cell::RefCell;\nuse html5ever::tokenizer::Token;\n\
                    use crate::domain::news;\nuse serde::Serialize;\n\
                    fn f() { html5ever::parse_document(x) }\nuse super::emit;\n\
                    // not the tree_builder\n\
                    #[cfg(test)]\nmod tests { use proptest::prelude::*; }\n";
        assert_eq!(
            converter_violations(text, false, &own),
            [
                (3, "crate::".to_string()),
                (3, "use crate".to_string()),
                (4, "use serde".to_string()),
                (5, "parse_document".to_string()),
            ]
        );
        // Inline paths: crates outside the list are seen, the rest is not.
        let text = "use std::{\n    cell::RefCell,\n};\n\
                    fn f() -> String { serde_json::to_string(x) }\n\
                    fn g() { emit::Sep::Blank; Vec::<u8>::new(); u64::MAX; Self::x; \
                    a.collect::<Vec<_>>(); std::iter::once(1); <T as X>::y; }\n\
                    fn h() { ::regex::Regex::new(\"\") }\n";
        assert_eq!(
            converter_violations(text, false, &own),
            [(4, "serde_json::".to_string()), (6, "regex::".to_string())]
        );
        // Test files may use other crates, never the app.
        assert_eq!(
            converter_violations("use proptest::prelude::*;\nuse crate::x;\n", true, &own),
            [(2, "crate::".to_string())]
        );
    }
}
