//! What this binary is: the crate version and, injected at compile time by the image build
//! (`Dockerfile` build args → env), the commit and the build date. A local build has neither:
//! they read [`DEV`].

use serde::Serialize;
use utoipa::ToSchema;

/// A value the build did not provide.
pub const DEV: &str = "dev";

/// The deployed build, shown in the SPA's footer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct BuildInfo {
    /// `Cargo.toml`'s version, e.g. `0.7.1`.
    pub version: &'static str,
    /// The full commit SHA the image was built from; `dev` for a local build.
    pub commit: &'static str,
    /// The build's UTC date (`YYYY-MM-DD`); `dev` for a local build.
    pub built_at: &'static str,
}

/// This binary's build.
pub fn current() -> BuildInfo {
    from_env(
        option_env!("ANALYSIS_BUILD_COMMIT"),
        option_env!("ANALYSIS_BUILD_DATE"),
    )
}

/// A missing or blank value (an unset Docker build arg arrives as `""`) reads `dev`.
fn from_env(commit: Option<&'static str>, built_at: Option<&'static str>) -> BuildInfo {
    let or_dev =
        |v: Option<&'static str>| v.map(str::trim).filter(|v| !v.is_empty()).unwrap_or(DEV);
    BuildInfo {
        version: env!("CARGO_PKG_VERSION"),
        commit: or_dev(commit),
        built_at: or_dev(built_at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_blank_values_read_dev() {
        let b = from_env(None, Some("  "));
        assert_eq!((b.commit, b.built_at), (DEV, DEV));
        assert_eq!(b.version, env!("CARGO_PKG_VERSION"));
        assert!(from_env(Some(""), None).commit == DEV);
    }

    #[test]
    fn injected_values_pass_through_trimmed() {
        let b = from_env(Some("11ee8b9abc\n"), Some("2026-12-25"));
        assert_eq!(b.commit, "11ee8b9abc");
        assert_eq!(b.built_at, "2026-12-25");
    }
}
