//! The blob storage settings: `ANALYSIS__STORAGE_KIND` (`fs` | `s3`, unset =
//! no storage), `ANALYSIS__STORAGE_DIR` for `fs`, `ANALYSIS__S3__*` for `s3`
//! (the names of invoiceapp's settings).

use std::path::PathBuf;

use super::{Lookup, Secret, flag, value};

pub const STORAGE_KIND: &str = "ANALYSIS__STORAGE_KIND";
pub const STORAGE_DIR: &str = "ANALYSIS__STORAGE_DIR";
pub const S3_ENDPOINT: &str = "ANALYSIS__S3__ENDPOINT";
pub const S3_BUCKET: &str = "ANALYSIS__S3__BUCKET";
pub const S3_REGION: &str = "ANALYSIS__S3__REGION";
pub const S3_PATH_STYLE: &str = "ANALYSIS__S3__PATH_STYLE";
pub const S3_ACCESS_KEY_ID: &str = "ANALYSIS__S3__ACCESS_KEY_ID";
pub const S3_SECRET_ACCESS_KEY: &str = "ANALYSIS__S3__SECRET_ACCESS_KEY";
/// The region when none is set (AWS' default; Garage wants its own, `garage`).
pub const DEFAULT_S3_REGION: &str = "us-east-1";

/// Where blobs are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageConfig {
    /// A local directory (development, tests).
    Fs {
        dir: PathBuf,
    },
    S3(S3Config),
}

/// An S3-compatible bucket (AWS, Garage, MinIO, …).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct S3Config {
    /// `None`: AWS.
    pub endpoint: Option<String>,
    pub bucket: String,
    pub region: String,
    /// Path-style requests (`{endpoint}/{bucket}/…`, Garage); else virtual-hosted.
    pub path_style: bool,
    pub access_key_id: Secret,
    pub secret_access_key: Secret,
}

/// The storage settings; `None` when `ANALYSIS__STORAGE_KIND` is unset.
/// Every problem is reported (joined), never a value.
pub fn storage(get: Lookup) -> Result<Option<StorageConfig>, String> {
    match value(get, STORAGE_KIND).as_deref() {
        None => Ok(None),
        Some("fs") => value(get, STORAGE_DIR)
            .map(|dir| Some(StorageConfig::Fs { dir: dir.into() }))
            .ok_or_else(|| format!("{STORAGE_DIR} is required for fs storage")),
        Some("s3") => s3(get).map(|s3| Some(StorageConfig::S3(s3))),
        Some(_) => Err(format!("{STORAGE_KIND} must be fs or s3")),
    }
}

fn s3(get: Lookup) -> Result<S3Config, String> {
    let mut errors = Vec::new();
    let endpoint = value(get, S3_ENDPOINT);
    if let Some(e) = &endpoint
        && url::Url::parse(e)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
            // Credentials belong in their own settings, never in a URL
            // that may be logged.
            .filter(|u| u.username().is_empty() && u.password().is_none())
            .is_none()
    {
        errors.push(format!(
            "{S3_ENDPOINT} must be an http(s) URL without user info"
        ));
    }
    let mut required = |key: &str| {
        let v = value(get, key);
        if v.is_none() {
            errors.push(format!("{key} is required for s3 storage"));
        }
        v.unwrap_or_default()
    };
    let bucket = required(S3_BUCKET);
    let access_key_id = Secret::new(required(S3_ACCESS_KEY_ID));
    let secret_access_key = Secret::new(required(S3_SECRET_ACCESS_KEY));
    let path_style = flag(get, S3_PATH_STYLE).unwrap_or_else(|e| {
        errors.push(e);
        false
    });
    if !errors.is_empty() {
        return Err(errors.join("\n  - "));
    }
    Ok(S3Config {
        endpoint,
        bucket,
        region: value(get, S3_REGION).unwrap_or_else(|| DEFAULT_S3_REGION.to_string()),
        path_style,
        access_key_id,
        secret_access_key,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn load(vars: &[(&str, &str)]) -> Result<Option<StorageConfig>, String> {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        storage(&move |k: &str| map.get(k).cloned())
    }

    const S3: [(&str, &str); 6] = [
        (STORAGE_KIND, "s3"),
        (S3_ENDPOINT, "http://garage.services.svc.cluster.local:3900"),
        (S3_BUCKET, "analysis"),
        (S3_REGION, "garage"),
        (S3_ACCESS_KEY_ID, "GKkey"),
        (S3_SECRET_ACCESS_KEY, "s3cret"),
    ];

    #[test]
    fn unset_or_empty_kind_means_no_storage() {
        assert_eq!(load(&[]), Ok(None));
        assert_eq!(load(&[(STORAGE_KIND, " "), (STORAGE_DIR, "x")]), Ok(None));
    }

    #[test]
    fn fs_needs_its_directory() {
        let fs = load(&[(STORAGE_KIND, "fs"), (STORAGE_DIR, "./data")]);
        assert_eq!(
            fs,
            Ok(Some(StorageConfig::Fs {
                dir: PathBuf::from("./data")
            }))
        );
        let err = load(&[(STORAGE_KIND, "fs")]).expect_err("no dir");
        assert!(err.contains(STORAGE_DIR), "{err}");
    }

    #[test]
    fn s3_settings_are_read() {
        let mut vars = S3.to_vec();
        vars.push((S3_PATH_STYLE, "true"));
        let Ok(Some(StorageConfig::S3(s3))) = load(&vars) else {
            panic!("s3 expected");
        };
        assert_eq!(
            s3.endpoint.as_deref(),
            Some("http://garage.services.svc.cluster.local:3900")
        );
        assert_eq!(
            (s3.bucket.as_str(), s3.region.as_str()),
            ("analysis", "garage")
        );
        assert!(s3.path_style);
        assert_eq!(s3.access_key_id.expose(), "GKkey");
        let debug = format!("{s3:?}");
        assert!(
            !debug.contains("s3cret") && !debug.contains("GKkey"),
            "{debug}"
        );
    }

    #[test]
    fn s3_defaults() {
        let vars: Vec<_> = S3
            .iter()
            .copied()
            .filter(|(k, _)| *k != S3_ENDPOINT && *k != S3_REGION)
            .collect();
        let Ok(Some(StorageConfig::S3(s3))) = load(&vars) else {
            panic!("s3 expected");
        };
        assert_eq!(s3.endpoint, None);
        assert_eq!(s3.region, DEFAULT_S3_REGION);
        assert!(!s3.path_style);
    }

    #[test]
    fn s3_endpoint_with_user_info_is_refused() {
        for endpoint in ["http://user:pw@garage:3900", "https://user@garage"] {
            let mut vars = S3.to_vec();
            vars.retain(|(k, _)| *k != S3_ENDPOINT);
            vars.push((S3_ENDPOINT, endpoint));
            let err = load(&vars).expect_err("user info");
            assert!(err.contains(S3_ENDPOINT) && !err.contains("pw"), "{err}");
        }
    }

    #[test]
    fn every_problem_is_reported_without_values() {
        let err = load(&[(STORAGE_KIND, "ftp")]).expect_err("kind");
        assert!(err.contains(STORAGE_KIND), "{err}");
        let err = load(&[
            (STORAGE_KIND, "s3"),
            (S3_ENDPOINT, "garage:3900"),
            (S3_PATH_STYLE, "maybe"),
            (S3_SECRET_ACCESS_KEY, "s3cret"),
        ])
        .expect_err("s3");
        for key in [S3_ENDPOINT, S3_PATH_STYLE, S3_BUCKET, S3_ACCESS_KEY_ID] {
            assert!(err.contains(key), "{key}: {err}");
        }
        assert!(
            !err.contains("s3cret") && !err.contains("garage:3900"),
            "{err}"
        );
    }
}
