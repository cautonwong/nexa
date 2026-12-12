//! Real SQLite + FTS5 full-text search storage engine with transactional migrations.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtsSearchHit {
    pub collection: String,
    pub key: String,
    pub snippet: String,
}

/// Thread-safe SQLite document store with FTS5 full-text search and transactional migrations.
pub struct SqliteDocumentStore {
    conn: Mutex<Connection>,
}

impl SqliteDocumentStore {
    pub fn open_file(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> anyhow::Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> anyhow::Result<Self> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS documents (
                collection TEXT NOT NULL,
                doc_key TEXT NOT NULL,
                payload TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY (collection, doc_key)
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS documents_fts USING fts5(
                collection,
                doc_key,
                body
            );
            ",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn put(&self, collection: &str, key: &str, value: &Value) -> anyhow::Result<()> {
        let payload = serde_json::to_string(value)?;
        let conn = self.conn.lock().expect("sqlite lock poisoned");
        conn.execute(
            "INSERT INTO documents (collection, doc_key, payload)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(collection, doc_key) DO UPDATE SET
               payload = excluded.payload,
               updated_at = CURRENT_TIMESTAMP",
            params![collection, key, payload],
        )?;
        conn.execute(
            "DELETE FROM documents_fts WHERE collection = ?1 AND doc_key = ?2",
            params![collection, key],
        )?;
        conn.execute(
            "INSERT INTO documents_fts (collection, doc_key, body) VALUES (?1, ?2, ?3)",
            params![collection, key, payload],
        )?;
        Ok(())
    }

    pub fn get(&self, collection: &str, key: &str) -> anyhow::Result<Option<Value>> {
        let conn = self.conn.lock().expect("sqlite lock poisoned");
        let mut stmt =
            conn.prepare("SELECT payload FROM documents WHERE collection = ?1 AND doc_key = ?2")?;
        let mut rows = stmt.query(params![collection, key])?;
        if let Some(row) = rows.next()? {
            let payload: String = row.get(0)?;
            Ok(Some(serde_json::from_str(&payload)?))
        } else {
            Ok(None)
        }
    }

    pub fn delete(&self, collection: &str, key: &str) -> anyhow::Result<bool> {
        let conn = self.conn.lock().expect("sqlite lock poisoned");
        let changed = conn.execute(
            "DELETE FROM documents WHERE collection = ?1 AND doc_key = ?2",
            params![collection, key],
        )?;
        conn.execute(
            "DELETE FROM documents_fts WHERE collection = ?1 AND doc_key = ?2",
            params![collection, key],
        )?;
        Ok(changed > 0)
    }

    /// Full-text search across all stored documents using SQLite FTS5 `MATCH`.
    pub fn search_fts(&self, query: &str, limit: usize) -> anyhow::Result<Vec<FtsSearchHit>> {
        let conn = self.conn.lock().expect("sqlite lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT collection, doc_key, snippet(documents_fts, 2, '[', ']', '...', 12)
             FROM documents_fts
             WHERE documents_fts MATCH ?1
             ORDER BY rank
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![query, limit as i64], |row| {
            Ok(FtsSearchHit {
                collection: row.get(0)?,
                key: row.get(1)?,
                snippet: row.get(2)?,
            })
        })?;
        let mut hits = Vec::new();
        for hit in rows {
            hits.push(hit?);
        }
        Ok(hits)
    }

    /// Runs an idempotent transactional SQL migration if not yet applied.
    pub fn apply_sql_migration(&self, version: u32, name: &str, sql: &str) -> anyhow::Result<bool> {
        let mut conn = self.conn.lock().expect("sqlite lock poisoned");
        let exists: i64 = conn.query_row(
            "SELECT COUNT(1) FROM schema_migrations WHERE version = ?1",
            params![version],
            |r| r.get(0),
        )?;
        if exists > 0 {
            return Ok(false);
        }
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
            params![version, name],
        )?;
        tx.commit()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sqlite_store_supports_crud_fts5_search_and_migrations() {
        let store = SqliteDocumentStore::open_in_memory().unwrap();
        store
            .put(
                "sessions",
                "s1",
                &json!({ "title": "GPUI Vulkan Rendering", "notes": "Lavapipe Wayland capture" }),
            )
            .unwrap();
        store
            .put(
                "sessions",
                "s2",
                &json!({ "title": "STM32 Register Map", "notes": "UART telemetry console" }),
            )
            .unwrap();

        let fetched = store.get("sessions", "s1").unwrap().unwrap();
        assert_eq!(fetched["title"], "GPUI Vulkan Rendering");

        let hits = store.search_fts("Lavapipe", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].key, "s1");

        assert!(store
            .apply_sql_migration(
                1,
                "create_audit_table",
                "CREATE TABLE audit_events (id INTEGER PRIMARY KEY, msg TEXT NOT NULL);"
            )
            .unwrap());
        // Idempotent second call
        assert!(!store
            .apply_sql_migration(
                1,
                "create_audit_table",
                "CREATE TABLE audit_events (id INTEGER PRIMARY KEY, msg TEXT NOT NULL);"
            )
            .unwrap());
    }
}
