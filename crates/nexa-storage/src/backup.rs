//! Crash-safe SQLite WAL snapshot backup, SHA-256 verification, and PRAGMA integrity check.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::bail;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub source_db: String,
    pub snapshot_file: String,
    pub bytes: usize,
    pub sha256: String,
    pub integrity_ok: bool,
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Runs SQLite `PRAGMA integrity_check` and returns `Ok(true)` only when result is `"ok"`.
pub fn check_sqlite_integrity(db_path: impl AsRef<Path>) -> anyhow::Result<bool> {
    let conn = Connection::open(db_path.as_ref())?;
    let res: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    Ok(res.eq_ignore_ascii_case("ok"))
}

/// Creates a consistent online SQLite snapshot using `VACUUM INTO`, verifies its
/// `PRAGMA integrity_check`, and writes a sibling `.manifest.json` with SHA-256 digest.
pub fn backup_sqlite_snapshot(
    source_db: impl AsRef<Path>,
    dest_snapshot: impl AsRef<Path>,
) -> anyhow::Result<BackupManifest> {
    let src = source_db.as_ref();
    let dst = dest_snapshot.as_ref();
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }

    let tmp_dst = append_suffix(dst, ".tmp");
    if tmp_dst.exists() {
        fs::remove_file(&tmp_dst)?;
    }

    let conn = Connection::open(src)?;
    let escaped = tmp_dst.display().to_string().replace('\'', "''");
    conn.execute(&format!("VACUUM INTO '{escaped}'"), [])?;
    drop(conn);

    let integrity_ok = check_sqlite_integrity(&tmp_dst)?;
    if !integrity_ok {
        let _ = fs::remove_file(&tmp_dst);
        bail!("SQLite snapshot failed PRAGMA integrity_check");
    }

    let bytes = fs::read(&tmp_dst)?;
    fs::rename(&tmp_dst, dst)?;

    let manifest = BackupManifest {
        source_db: src.display().to_string(),
        snapshot_file: dst.display().to_string(),
        bytes: bytes.len(),
        sha256: sha256_hex(&bytes),
        integrity_ok,
    };

    let manifest_path = dst.with_extension("manifest.json");
    fs::write(manifest_path, serde_json::to_string_pretty(&manifest)?)?;
    Ok(manifest)
}

/// Verifies a snapshot's SHA-256 against its manifest and atomically restores it to `target_db`.
pub fn restore_sqlite_snapshot(
    snapshot_path: impl AsRef<Path>,
    target_db: impl AsRef<Path>,
) -> anyhow::Result<BackupManifest> {
    let snap = snapshot_path.as_ref();
    let manifest_path = snap.with_extension("manifest.json");
    let raw_manifest = fs::read_to_string(&manifest_path)?;
    let manifest: BackupManifest = serde_json::from_str(&raw_manifest)?;

    let bytes = fs::read(snap)?;
    let actual_sha = sha256_hex(&bytes);
    if actual_sha != manifest.sha256 {
        bail!(
            "backup snapshot SHA-256 mismatch: expected {}, got {}",
            manifest.sha256,
            actual_sha
        );
    }
    if !check_sqlite_integrity(snap)? {
        bail!("backup snapshot failed PRAGMA integrity_check before restore");
    }

    let target = target_db.as_ref();
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = append_suffix(target, ".restore.tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    let wal_path = append_suffix(target, "-wal");
    let shm_path = append_suffix(target, "-shm");
    if wal_path.exists() {
        let _ = fs::remove_file(&wal_path);
    }
    if shm_path.exists() {
        let _ = fs::remove_file(&shm_path);
    }
    fs::rename(&tmp, target)?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LocalFirstStore;
    use serde_json::json;

    #[test]
    fn sqlite_online_backup_verifies_sha256_integrity_and_restores_cleanly() {
        let dir = std::env::temp_dir().join("nexa-storage-backup-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let src_db = dir.join("live.db");
        let store = LocalFirstStore::open(&src_db, "node-a").unwrap();
        store
            .put("meters", "M-001", json!({ "voltage": 220.4 }))
            .unwrap();
        drop(store);

        let snap = dir.join("backups/live-snap.db");
        let manifest = backup_sqlite_snapshot(&src_db, &snap).unwrap();
        assert!(manifest.integrity_ok);
        assert!(manifest.bytes > 0);

        let restored = dir.join("restored/live.db");
        restore_sqlite_snapshot(&snap, &restored).unwrap();
        let reopened = LocalFirstStore::open(&restored, "node-b").unwrap();
        let doc = reopened.get("meters", "M-001").unwrap().unwrap();
        assert_eq!(doc["voltage"], json!(220.4));

        // Tampering with snapshot must fail SHA-256 check
        fs::write(&snap, b"corrupted-db-bytes").unwrap();
        assert!(restore_sqlite_snapshot(&snap, &restored).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
