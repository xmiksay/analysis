//! The connectors rule: `src/connectors/` (a crate candidate) never names
//! the app — no `crate::` path, its tests included; the app implements its
//! `Http` and stores what it returns.

use std::path::Path;

use super::{find_word, sources};

/// The `crate::` paths of `text` outside comments, as line numbers.
fn app_paths(text: &str) -> Vec<usize> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim_start().starts_with("//"))
        .filter(|(_, l)| find_word(l, "crate::").next().is_some())
        .map(|(n, _)| n + 1)
        .collect()
}

#[test]
fn the_connectors_are_self_contained() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root.join("connectors"), &mut files);
    assert!(
        files.len() > 10,
        "the walk found only {} files",
        files.len()
    );
    let mut found = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        for line in app_paths(&text) {
            found.push(format!("{}:{line}", path.display()));
        }
    }
    assert!(
        found.is_empty(),
        "connectors must not name the app (crate::):\n{}",
        found.join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::app_paths;

    #[test]
    fn the_connectors_check_sees_app_paths() {
        let text = "use super::Obs;\n// not crate::x\nuse crate::error::AppError;\n\
                    pub(crate) fn url() {}\nfn f() { crate::egress::x(); }\n";
        assert_eq!(app_paths(text), [3, 5]);
    }
}
