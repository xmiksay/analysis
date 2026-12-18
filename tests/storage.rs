//! The `fs` backend of the blob storage (no database): writes, reads,
//! deletes, listings with modification times, keys that cannot escape.

use std::time::{Duration, SystemTime};

use analysis::config::StorageConfig;
use analysis::storage::{self, Storage};
use bytes::Bytes;
use futures_util::TryStreamExt as _;
use uuid::Uuid;

/// A directory under Cargo's `target/tmp`, removed on drop.
struct Dir(std::path::PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("{name}-{}", Uuid::new_v4().simple()));
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn fs_storage_round_trip() {
    let dir = Dir::new("storage");
    let s = Storage::new(&StorageConfig::Fs { dir: dir.0.clone() }).expect("fs storage");
    assert_eq!(s.kind(), "fs");
    let space = Uuid::new_v4();
    let sha = storage::sha256_hex(b"one");
    let key = storage::blob_key(space, &sha);

    assert!(matches!(s.get(&key).await, Err(storage::Error::NotFound)));
    s.put(&key, Bytes::from_static(b"one")).await.expect("put");
    assert_eq!(s.get(&key).await.expect("get").as_ref(), b"one");
    assert!(
        dir.0.join(&key).is_file(),
        "stored under the directory by key"
    );

    let then = SystemTime::now() - Duration::from_secs(48 * 3600);
    std::fs::File::options()
        .write(true)
        .open(dir.0.join(&key))
        .expect("file")
        .set_modified(then)
        .expect("mtime");
    let listed: Vec<storage::Object> = s.list(None).try_collect().await.expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].key.as_str(), listed[0].size), (key.as_str(), 3));
    let age = chrono::Utc::now() - listed[0].last_modified;
    assert!(age > chrono::Duration::hours(47), "{age}");

    // Writing again replaces the object and renews its age.
    s.put(&key, Bytes::from_static(b"one"))
        .await
        .expect("put again");
    let listed: Vec<storage::Object> = s
        .list(Some(&space.to_string()))
        .try_collect()
        .await
        .expect("list the space");
    assert!(chrono::Utc::now() - listed[0].last_modified < chrono::Duration::hours(1));
    let other: Vec<storage::Object> = s
        .list(Some(&Uuid::new_v4().to_string()))
        .try_collect()
        .await
        .expect("an empty prefix");
    assert!(other.is_empty());

    s.delete(&key).await.expect("delete");
    s.delete(&key).await.expect("deleting again is no error");
    assert!(matches!(s.get(&key).await, Err(storage::Error::NotFound)));

    for bad in ["../x", "a//b", ""] {
        let res = s.put(bad, Bytes::from_static(b"x")).await;
        assert!(matches!(res, Err(storage::Error::InvalidKey)), "{bad:?}");
    }
}
