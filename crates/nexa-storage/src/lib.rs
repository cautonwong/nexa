#![forbid(unsafe_code)]
//! Lightweight, atomic local KV / JSON document store with ordered schema migrations.

pub mod mcap;
pub use mcap::{MCAP_MAGIC, McapCapture, McapChannel, McapError, McapHeader, McapMessage, McapSchema, McapSummary, McapWriter, crc32_ieee};

pub mod backup;
pub mod snapshot_io;
pub use snapshot_io::{EncryptedSnapshotEnvelope, SnapshotDiff, SnapshotIoError, diff_snapshots};
pub mod wal_ops;
pub mod hybrid_search;
pub mod ltx_vault;
pub use ltx_vault::{LtxPageManifest, VaultRestoreReport, VaultSnapshotReport, create_encrypted_sqlite_snapshot, decrypt_vault_aead, encrypt_vault_aead, pack_ltx_container, pin_sqlite_wal_cursor, restore_encrypted_sqlite_snapshot, unpack_and_apply_ltx};
pub mod sqlite;
pub use hybrid_search::{
    DEFAULT_EMBEDDING_DIM, HybridSearchHit, HybridSearchIndex, RRF_K, cosine_similarity,
    embed_text_128d,
};
pub use wal_ops::{SqlitePageStats, WalCheckpointMode, WalCheckpointResult, checkpoint_sqlite_wal, inspect_sqlite_page_stats, vacuum_sqlite_compact};
pub use backup::{BackupManifest, backup_sqlite_snapshot, check_sqlite_integrity, restore_sqlite_snapshot};
pub mod sync;
pub mod sync_http;
pub use sqlite::{FtsSearchHit, SqliteDocumentStore};
pub use sync_http::{SyncHttpClient, SyncHttpServer};
pub use sync::{ApplyReport, ChangeEntry, HlcClock, HlcTimestamp, LocalFirstStore, MergeStrategy, SyncBatch, SyncOpKind};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("migration version {0} is out of order (current: {1})")]
    InvalidMigrationOrder(u32, u32),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StoreSnapshot {
    schema_version: u32,
    collections: BTreeMap<String, BTreeMap<String, Value>>,
}

/// Thread-safe namespaced document store with crash-safe atomic JSON persistence.
#[derive(Default)]
pub struct DocumentStore {
    inner: RwLock<StoreSnapshot>,
}

impl DocumentStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn schema_version(&self) -> u32 {
        self.inner
            .read()
            .expect("storage lock poisoned")
            .schema_version
    }

    pub fn put(&self, collection: &str, key: impl Into<String>, value: Value) {
        let mut guard = self.inner.write().expect("storage lock poisoned");
        guard
            .collections
            .entry(collection.to_string())
            .or_default()
            .insert(key.into(), value);
    }

    pub fn get(&self, collection: &str, key: &str) -> Option<Value> {
        self.inner
            .read()
            .expect("storage lock poisoned")
            .collections
            .get(collection)
            .and_then(|c| c.get(key))
            .cloned()
    }

    pub fn delete(&self, collection: &str, key: &str) -> bool {
        self.inner
            .write()
            .expect("storage lock poisoned")
            .collections
            .get_mut(collection)
            .and_then(|c| c.remove(key))
            .is_some()
    }

    pub fn list_keys(&self, collection: &str, prefix: &str) -> Vec<String> {
        self.inner
            .read()
            .expect("storage lock poisoned")
            .collections
            .get(collection)
            .map(|c| {
                c.keys()
                    .filter(|k| k.starts_with(prefix))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Crash-safe atomic persistence using temp file + rename.
    pub fn save_to_file(&self, path: &Path) -> anyhow::Result<()> {
        let snapshot = self.inner.read().expect("storage lock poisoned").clone();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = path.with_extension("tmp");
        fs::write(&tmp_path, serde_json::to_string_pretty(&snapshot)?)?;
        fs::rename(&tmp_path, path)?;
        Ok(())
    }

    pub fn load_from_file(&self, path: &Path) -> anyhow::Result<()> {
        if !path.exists() {
            return Ok(());
        }
        let raw = fs::read_to_string(path)?;
        let snapshot: StoreSnapshot = serde_json::from_str(&raw)?;
        *self.inner.write().expect("storage lock poisoned") = snapshot;
        Ok(())
    }

    fn set_schema_version(&self, version: u32) {
        self.inner
            .write()
            .expect("storage lock poisoned")
            .schema_version = version;
    }
}

pub type MigrationFn = Box<dyn Fn(&DocumentStore) -> anyhow::Result<()> + Send + Sync>;

pub struct Migration {
    pub version: u32,
    pub description: String,
    pub up: MigrationFn,
}

/// Runs ordered, idempotent schema migrations against a `DocumentStore`.
#[derive(Default)]
pub struct MigrationRunner {
    migrations: Vec<Migration>,
}

impl MigrationRunner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add<F>(mut self, version: u32, description: impl Into<String>, up: F) -> Self
    where
        F: Fn(&DocumentStore) -> anyhow::Result<()> + Send + Sync + 'static,
    {
        self.migrations.push(Migration {
            version,
            description: description.into(),
            up: Box::new(up),
        });
        self
    }

    pub fn run(&mut self, store: &DocumentStore) -> anyhow::Result<Vec<u32>> {
        self.migrations.sort_by_key(|m| m.version);
        let mut applied = Vec::new();
        for migration in &self.migrations {
            let current = store.schema_version();
            if migration.version <= current {
                continue;
            }
            if migration.version == 0 {
                return Err(StorageError::InvalidMigrationOrder(0, current).into());
            }
            (migration.up)(store)?;
            store.set_schema_version(migration.version);
            applied.push(migration.version);
        }
        Ok(applied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn document_store_crud_and_atomic_persistence() {
        let store = DocumentStore::new();
        store.put("sessions", "s-01", json!({"title": "AI Chat"}));
        store.put("sessions", "s-02", json!({"title": "Code Review"}));
        assert_eq!(store.list_keys("sessions", "s-"), vec!["s-01", "s-02"]);

        let path = std::env::temp_dir().join("nexa-storage-test.json");
        store.save_to_file(&path).unwrap();

        let restored = DocumentStore::new();
        restored.load_from_file(&path).unwrap();
        assert_eq!(
            restored.get("sessions", "s-01"),
            Some(json!({"title": "AI Chat"}))
        );
        assert!(restored.delete("sessions", "s-01"));
        assert!(restored.get("sessions", "s-01").is_none());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn migration_runner_is_ordered_and_idempotent() {
        let store = DocumentStore::new();
        let mut runner = MigrationRunner::new()
            .add(2, "seed default workspace meta", |s| {
                s.put("meta", "migrated_v2", json!(true));
                Ok(())
            })
            .add(1, "initialize meta collection", |s| {
                s.put("meta", "initialized", json!(true));
                Ok(())
            });

        let applied_first = runner.run(&store).unwrap();
        assert_eq!(applied_first, vec![1, 2]);
        assert_eq!(store.schema_version(), 2);
        assert_eq!(store.get("meta", "initialized"), Some(json!(true)));
        assert_eq!(store.get("meta", "migrated_v2"), Some(json!(true)));

        // Re-running must be a no-op.
        let applied_second = runner.run(&store).unwrap();
        assert!(applied_second.is_empty());
    }
}
