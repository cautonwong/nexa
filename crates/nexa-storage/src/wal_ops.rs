use std::path::Path;

use rusqlite::Connection;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum WalCheckpointMode {
    Passive,
    Full,
    Restart,
    Truncate,
}

impl WalCheckpointMode {
    fn as_sql(self) -> &'static str {
        match self {
            Self::Passive => "PASSIVE",
            Self::Full => "FULL",
            Self::Restart => "RESTART",
            Self::Truncate => "TRUNCATE",
        }
    }
}

/// Real SQLite `PRAGMA wal_checkpoint(...)` frame counts.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct WalCheckpointResult {
    pub mode: WalCheckpointMode,
    pub busy: i64,
    pub log_frames: i64,
    pub checkpointed_frames: i64,
}

/// Live SQLite storage engine page and fragmentation metrics.
#[derive(Debug, Clone, Serialize)]
pub struct SqlitePageStats {
    pub journal_mode: String,
    pub page_size: i64,
    pub page_count: i64,
    pub freelist_count: i64,
    pub total_bytes: i64,
    pub fragmentation_pct: f64,
}

/// Executes `PRAGMA wal_checkpoint(<mode>)` on a SQLite database file and returns exact frame counters.
pub fn checkpoint_sqlite_wal(
    db_path: impl AsRef<Path>,
    mode: WalCheckpointMode,
) -> anyhow::Result<WalCheckpointResult> {
    let conn = Connection::open(db_path.as_ref())?;
    let sql = format!("PRAGMA wal_checkpoint({});", mode.as_sql());
    let (busy, log_frames, checkpointed_frames): (i64, i64, i64) =
        conn.query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(WalCheckpointResult {
        mode,
        busy,
        log_frames,
        checkpointed_frames,
    })
}

/// Reads real SQLite `page_size`, `page_count`, `freelist_count`, and `journal_mode` to compute storage fragmentation.
pub fn inspect_sqlite_page_stats(db_path: impl AsRef<Path>) -> anyhow::Result<SqlitePageStats> {
    let conn = Connection::open(db_path.as_ref())?;
    let journal_mode: String = conn.query_row("PRAGMA journal_mode;", [], |r| r.get(0))?;
    let page_size: i64 = conn.query_row("PRAGMA page_size;", [], |r| r.get(0))?;
    let page_count: i64 = conn.query_row("PRAGMA page_count;", [], |r| r.get(0))?;
    let freelist_count: i64 = conn.query_row("PRAGMA freelist_count;", [], |r| r.get(0))?;
    let total_bytes = page_size.saturating_mul(page_count);
    let fragmentation_pct = if page_count > 0 {
        ((freelist_count as f64) * 100.0 / (page_count as f64) * 100.0).round() / 100.0
    } else {
        0.0
    };
    Ok(SqlitePageStats {
        journal_mode,
        page_size,
        page_count,
        freelist_count,
        total_bytes,
        fragmentation_pct,
    })
}

/// Compacts a SQLite database file using `VACUUM` and returns the post-vacuum page statistics.
pub fn vacuum_sqlite_compact(db_path: impl AsRef<Path>) -> anyhow::Result<SqlitePageStats> {
    let conn = Connection::open(db_path.as_ref())?;
    conn.execute_batch("VACUUM;")?;
    drop(conn);
    inspect_sqlite_page_stats(db_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wal_checkpoint_and_vacuum_reclaim_freelist_pages() {
        let db = std::env::temp_dir().join("nexa-storage-wal-ops-test.db");
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(db.with_extension("db-wal"));
        let _ = std::fs::remove_file(db.with_extension("db-shm"));

        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode=WAL;
                 CREATE TABLE blobs(id INTEGER PRIMARY KEY, payload TEXT);",
            )
            .unwrap();
            let big = "X".repeat(4096);
            for i in 0..40 {
                conn.execute("INSERT INTO blobs(id, payload) VALUES(?1, ?2)", (i, &big))
                    .unwrap();
            }
            conn.execute("DELETE FROM blobs WHERE id >= 2", []).unwrap();
        }

        let ckpt = checkpoint_sqlite_wal(&db, WalCheckpointMode::Truncate).unwrap();
        assert_eq!(ckpt.busy, 0);

        let before = inspect_sqlite_page_stats(&db).unwrap();
        assert_eq!(before.journal_mode.to_ascii_lowercase(), "wal");
        assert!(before.freelist_count > 0);
        assert!(before.fragmentation_pct > 0.0);

        let after = vacuum_sqlite_compact(&db).unwrap();
        assert_eq!(after.freelist_count, 0);
        assert!(after.page_count < before.page_count);

        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(db.with_extension("db-wal"));
        let _ = std::fs::remove_file(db.with_extension("db-shm"));
    }
}
