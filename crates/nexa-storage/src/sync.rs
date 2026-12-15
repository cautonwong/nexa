//! Local-First offline sync engine built on SQLite WAL with Hybrid Logical Clocks (HLC),
//! append-only change logs, tombstone deletes, and deterministic conflict resolution.

use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Totally-ordered Hybrid Logical Clock timestamp.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HlcTimestamp {
    pub physical_ms: u64,
    pub logical: u32,
    pub node_id: String,
}

impl HlcTimestamp {
    pub fn encode(&self) -> String {
        format!("{:016}-{:08}-{}", self.physical_ms, self.logical, self.node_id)
    }

    pub fn decode(raw: &str) -> anyhow::Result<Self> {
        let mut parts = raw.splitn(3, '-');
        let physical_ms = parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing physical_ms in HLC"))?
            .parse::<u64>()?;
        let logical = parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing logical counter in HLC"))?
            .parse::<u32>()?;
        let node_id = parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing node_id in HLC"))?
            .to_string();
        Ok(Self {
            physical_ms,
            logical,
            node_id,
        })
    }
}

/// Monotonic Hybrid Logical Clock generator for a single local-first node.
pub struct HlcClock {
    node_id: String,
    last_physical_ms: u64,
    logical: u32,
}

impl HlcClock {
    pub fn new(node_id: impl Into<String>) -> Self {
        Self {
            node_id: node_id.into(),
            last_physical_ms: 0,
            logical: 0,
        }
    }

    pub fn tick(&mut self) -> HlcTimestamp {
        let now_ms = current_unix_ms();
        if now_ms > self.last_physical_ms {
            self.last_physical_ms = now_ms;
            self.logical = 0;
        } else {
            self.logical = self.logical.saturating_add(1);
        }
        HlcTimestamp {
            physical_ms: self.last_physical_ms,
            logical: self.logical,
            node_id: self.node_id.clone(),
        }
    }

    pub fn receive(&mut self, remote: &HlcTimestamp) -> HlcTimestamp {
        let now_ms = current_unix_ms();
        let max_phys = now_ms.max(self.last_physical_ms).max(remote.physical_ms);
        if max_phys == self.last_physical_ms && max_phys == remote.physical_ms {
            self.logical = self.logical.max(remote.logical).saturating_add(1);
        } else if max_phys == self.last_physical_ms {
            self.logical = self.logical.saturating_add(1);
        } else if max_phys == remote.physical_ms {
            self.logical = remote.logical.saturating_add(1);
        } else {
            self.logical = 0;
        }
        self.last_physical_ms = max_phys;
        HlcTimestamp {
            physical_ms: self.last_physical_ms,
            logical: self.logical,
            node_id: self.node_id.clone(),
        }
    }
}

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncOpKind {
    Upsert,
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChangeEntry {
    pub seq: i64,
    pub op_id: String,
    pub collection: String,
    pub doc_id: String,
    pub kind: SyncOpKind,
    pub payload: Option<Value>,
    pub hlc: HlcTimestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SyncBatch {
    pub source_node: String,
    pub from_seq: i64,
    pub to_seq: i64,
    pub entries: Vec<ChangeEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeStrategy {
    /// Higher HLC wins the entire document.
    LastWriteWins,
    /// For JSON object documents, merges non-overlapping keys and uses HLC for overlapping keys.
    JsonObjectFieldMerge,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub applied: usize,
    pub skipped_duplicate: usize,
    pub conflicts_resolved: usize,
}

struct SyncInner {
    node_id: String,
    clock: HlcClock,
    conn: Connection,
}

/// Offline-first SQLite WAL store with automatic HLC change capture and incremental sync.
pub struct LocalFirstStore {
    inner: Mutex<SyncInner>,
}

impl LocalFirstStore {
    pub fn open(path: impl AsRef<Path>, node_id: impl Into<String>) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        Self::init(conn, node_id.into())
    }

    pub fn open_in_memory(node_id: impl Into<String>) -> anyhow::Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn, node_id.into())
    }

    fn init(conn: Connection, node_id: String) -> anyhow::Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS _nexa_lf_docs (
                collection TEXT NOT NULL,
                doc_id TEXT NOT NULL,
                payload TEXT,
                deleted INTEGER NOT NULL DEFAULT 0,
                hlc TEXT NOT NULL,
                PRIMARY KEY (collection, doc_id)
            );
            CREATE TABLE IF NOT EXISTS _nexa_lf_changelog (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                op_id TEXT NOT NULL UNIQUE,
                collection TEXT NOT NULL,
                doc_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                payload TEXT,
                hlc TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS _nexa_lf_applied_ops (
                op_id TEXT PRIMARY KEY
            );
            CREATE TABLE IF NOT EXISTS _nexa_sync_peers (
                peer_id TEXT PRIMARY KEY,
                last_pushed_seq INTEGER NOT NULL DEFAULT 0,
                last_pulled_seq INTEGER NOT NULL DEFAULT 0
            );",
        )?;
        Ok(Self {
            inner: Mutex::new(SyncInner {
                clock: HlcClock::new(node_id.clone()),
                node_id,
                conn,
            }),
        })
    }

    pub fn put(&self, collection: &str, doc_id: &str, value: Value) -> anyhow::Result<HlcTimestamp> {
        let mut guard = self.inner.lock().expect("sync lock poisoned");
        let hlc = guard.clock.tick();
        let hlc_str = hlc.encode();
        let op_id = format!("{hlc_str}:{collection}:{doc_id}");
        let payload_str = serde_json::to_string(&value)?;

        let tx = guard.conn.transaction()?;
        tx.execute(
            "INSERT INTO _nexa_lf_docs (collection, doc_id, payload, deleted, hlc)
             VALUES (?1, ?2, ?3, 0, ?4)
             ON CONFLICT(collection, doc_id) DO UPDATE SET
                payload = excluded.payload,
                deleted = 0,
                hlc = excluded.hlc",
            params![collection, doc_id, payload_str, hlc_str],
        )?;
        tx.execute(
            "INSERT INTO _nexa_lf_changelog (op_id, collection, doc_id, kind, payload, hlc)
             VALUES (?1, ?2, ?3, 'upsert', ?4, ?5)",
            params![op_id, collection, doc_id, payload_str, hlc_str],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO _nexa_lf_applied_ops (op_id) VALUES (?1)",
            params![op_id],
        )?;
        tx.commit()?;
        Ok(hlc)
    }

    pub fn delete(&self, collection: &str, doc_id: &str) -> anyhow::Result<HlcTimestamp> {
        let mut guard = self.inner.lock().expect("sync lock poisoned");
        let hlc = guard.clock.tick();
        let hlc_str = hlc.encode();
        let op_id = format!("{hlc_str}:{collection}:{doc_id}:del");

        let tx = guard.conn.transaction()?;
        tx.execute(
            "INSERT INTO _nexa_lf_docs (collection, doc_id, payload, deleted, hlc)
             VALUES (?1, ?2, NULL, 1, ?3)
             ON CONFLICT(collection, doc_id) DO UPDATE SET
                payload = NULL,
                deleted = 1,
                hlc = excluded.hlc",
            params![collection, doc_id, hlc_str],
        )?;
        tx.execute(
            "INSERT INTO _nexa_lf_changelog (op_id, collection, doc_id, kind, payload, hlc)
             VALUES (?1, ?2, ?3, 'delete', NULL, ?4)",
            params![op_id, collection, doc_id, hlc_str],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO _nexa_lf_applied_ops (op_id) VALUES (?1)",
            params![op_id],
        )?;
        tx.commit()?;
        Ok(hlc)
    }

    pub fn get(&self, collection: &str, doc_id: &str) -> anyhow::Result<Option<Value>> {
        let guard = self.inner.lock().expect("sync lock poisoned");
        let row: Option<(Option<String>, i64)> = guard
            .conn
            .query_row(
                "SELECT payload, deleted FROM _nexa_lf_docs WHERE collection = ?1 AND doc_id = ?2",
                params![collection, doc_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match row {
            Some((Some(raw), 0)) => Ok(Some(serde_json::from_str(&raw)?)),
            _ => Ok(None),
        }
    }


    pub fn get_peer_cursors(&self, peer_id: &str) -> anyhow::Result<(i64, i64)> {
        let guard = self.inner.lock().expect("sync lock poisoned");
        let row: Option<(i64, i64)> = guard
            .conn
            .query_row(
                "SELECT last_pushed_seq, last_pulled_seq FROM _nexa_sync_peers WHERE peer_id = ?1",
                params![peer_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.unwrap_or((0, 0)))
    }

    pub fn set_peer_cursors(
        &self,
        peer_id: &str,
        last_pushed_seq: i64,
        last_pulled_seq: i64,
    ) -> anyhow::Result<()> {
        let guard = self.inner.lock().expect("sync lock poisoned");
        guard.conn.execute(
            "INSERT INTO _nexa_sync_peers (peer_id, last_pushed_seq, last_pulled_seq)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(peer_id) DO UPDATE SET
                last_pushed_seq = excluded.last_pushed_seq,
                last_pulled_seq = excluded.last_pulled_seq",
            params![peer_id, last_pushed_seq, last_pulled_seq],
        )?;
        Ok(())
    }

    /// Re-records an applied remote entry into this hub's changelog so other peers can pull it.
    pub fn record_replicated_entry(
        &self,
        entry: &ChangeEntry,
        resolved_payload: Option<Value>,
    ) -> anyhow::Result<()> {
        let guard = self.inner.lock().expect("sync lock poisoned");
        let kind_str = match entry.kind {
            SyncOpKind::Upsert => "upsert",
            SyncOpKind::Delete => "delete",
        };
        let payload_str = resolved_payload
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let hlc_str = entry.hlc.encode();
        guard.conn.execute(
            "INSERT OR IGNORE INTO _nexa_lf_changelog (op_id, collection, doc_id, kind, payload, hlc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                entry.op_id,
                entry.collection,
                entry.doc_id,
                kind_str,
                payload_str,
                hlc_str
            ],
        )?;
        Ok(())
    }

    /// Re-records a pushed remote entry into this hub's changelog using the hub's authoritative
    /// current document state (`kind`, `payload`, `hlc`), skipping losing LWW entries.
    pub fn record_authoritative_replicated_entry(
        &self,
        entry: &ChangeEntry,
        strategy: MergeStrategy,
    ) -> anyhow::Result<bool> {
        let guard = self.inner.lock().expect("sync lock poisoned");
        let row: Option<(Option<String>, i64, String)> = guard
            .conn
            .query_row(
                "SELECT payload, deleted, hlc FROM _nexa_lf_docs WHERE collection = ?1 AND doc_id = ?2",
                params![entry.collection, entry.doc_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((payload_raw, deleted, current_hlc_str)) = row else {
            return Ok(false);
        };
        let entry_hlc_str = entry.hlc.encode();
        if matches!(strategy, MergeStrategy::LastWriteWins) && entry_hlc_str != current_hlc_str {
            return Ok(false);
        }
        let kind_str = if deleted == 1 { "delete" } else { "upsert" };
        guard.conn.execute(
            "INSERT OR IGNORE INTO _nexa_lf_changelog (op_id, collection, doc_id, kind, payload, hlc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                entry.op_id,
                entry.collection,
                entry.doc_id,
                kind_str,
                payload_raw,
                current_hlc_str
            ],
        )?;
        Ok(true)
    }

    /// Exports all local changes strictly after `since_seq`.
    pub fn pull_changes_since(&self, since_seq: i64) -> anyhow::Result<SyncBatch> {
        let guard = self.inner.lock().expect("sync lock poisoned");
        let mut stmt = guard.conn.prepare(
            "SELECT seq, op_id, collection, doc_id, kind, payload, hlc
             FROM _nexa_lf_changelog
             WHERE seq > ?1
             ORDER BY seq ASC",
        )?;
        let mut entries = Vec::new();
        let rows = stmt.query_map(params![since_seq], |r| {
            let seq: i64 = r.get(0)?;
            let op_id: String = r.get(1)?;
            let collection: String = r.get(2)?;
            let doc_id: String = r.get(3)?;
            let kind_str: String = r.get(4)?;
            let payload_raw: Option<String> = r.get(5)?;
            let hlc_raw: String = r.get(6)?;
            Ok((seq, op_id, collection, doc_id, kind_str, payload_raw, hlc_raw))
        })?;

        let mut to_seq = since_seq;
        for row in rows {
            let (seq, op_id, collection, doc_id, kind_str, payload_raw, hlc_raw) = row?;
            to_seq = to_seq.max(seq);
            let kind = if kind_str == "delete" {
                SyncOpKind::Delete
            } else {
                SyncOpKind::Upsert
            };
            let payload = match payload_raw {
                Some(raw) => Some(serde_json::from_str(&raw)?),
                None => None,
            };
            let hlc = HlcTimestamp::decode(&hlc_raw)?;
            entries.push(ChangeEntry {
                seq,
                op_id,
                collection,
                doc_id,
                kind,
                payload,
                hlc,
            });
        }

        Ok(SyncBatch {
            source_node: guard.node_id.clone(),
            from_seq: since_seq,
            to_seq,
            entries,
        })
    }

    /// Applies a remote `SyncBatch` idempotently using the chosen `MergeStrategy`.
    pub fn apply_remote_batch(
        &self,
        batch: &SyncBatch,
        strategy: MergeStrategy,
    ) -> anyhow::Result<ApplyReport> {
        let mut guard = self.inner.lock().expect("sync lock poisoned");
        let mut report = ApplyReport::default();

        for entry in &batch.entries {
            let seen: Option<String> = guard
                .conn
                .query_row(
                    "SELECT op_id FROM _nexa_lf_applied_ops WHERE op_id = ?1",
                    params![entry.op_id],
                    |r| r.get(0),
                )
                .optional()?;
            if seen.is_some() {
                report.skipped_duplicate += 1;
                continue;
            }

            guard.clock.receive(&entry.hlc);

            let local_row: Option<(Option<String>, i64, String)> = guard
                .conn
                .query_row(
                    "SELECT payload, deleted, hlc FROM _nexa_lf_docs WHERE collection = ?1 AND doc_id = ?2",
                    params![entry.collection, entry.doc_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;

            let remote_hlc_str = entry.hlc.encode();
            let (final_payload, final_deleted, final_hlc_str) = match local_row {
                None => (
                    entry.payload.clone(),
                    matches!(entry.kind, SyncOpKind::Delete),
                    remote_hlc_str.clone(),
                ),
                Some((local_raw, local_del, local_hlc_str)) => {
                    report.conflicts_resolved += 1;
                    let local_hlc = HlcTimestamp::decode(&local_hlc_str)?;
                    let remote_wins = entry.hlc > local_hlc;

                    match (strategy, entry.kind, local_del == 1) {
                        (MergeStrategy::JsonObjectFieldMerge, SyncOpKind::Upsert, false) => {
                            let local_val = local_raw
                                .as_deref()
                                .and_then(|s| serde_json::from_str::<Value>(s).ok());
                            let merged = merge_json_objects(
                                local_val,
                                entry.payload.clone(),
                                remote_wins,
                            );
                            let winner_hlc = if remote_wins {
                                remote_hlc_str.clone()
                            } else {
                                local_hlc_str
                            };
                            (merged, false, winner_hlc)
                        }
                        _ => {
                            if remote_wins {
                                (
                                    entry.payload.clone(),
                                    matches!(entry.kind, SyncOpKind::Delete),
                                    remote_hlc_str.clone(),
                                )
                            } else {
                                let local_val = local_raw
                                    .as_deref()
                                    .and_then(|s| serde_json::from_str::<Value>(s).ok());
                                (local_val, local_del == 1, local_hlc_str)
                            }
                        }
                    }
                }
            };

            let payload_str = final_payload
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?;
            let tx = guard.conn.transaction()?;
            tx.execute(
                "INSERT INTO _nexa_lf_docs (collection, doc_id, payload, deleted, hlc)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(collection, doc_id) DO UPDATE SET
                    payload = excluded.payload,
                    deleted = excluded.deleted,
                    hlc = excluded.hlc",
                params![
                    entry.collection,
                    entry.doc_id,
                    payload_str,
                    if final_deleted { 1 } else { 0 },
                    final_hlc_str
                ],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO _nexa_lf_applied_ops (op_id) VALUES (?1)",
                params![entry.op_id],
            )?;
            tx.commit()?;
            report.applied += 1;
        }

        Ok(report)
    }
}

fn merge_json_objects(
    local: Option<Value>,
    remote: Option<Value>,
    remote_wins_overlap: bool,
) -> Option<Value> {
    match (local, remote) {
        (Some(Value::Object(l_map)), Some(Value::Object(r_map))) => {
            let mut merged = Map::new();
            if remote_wins_overlap {
                for (k, v) in l_map {
                    merged.insert(k, v);
                }
                for (k, v) in r_map {
                    merged.insert(k, v);
                }
            } else {
                for (k, v) in r_map {
                    merged.insert(k, v);
                }
                for (k, v) in l_map {
                    merged.insert(k, v);
                }
            }
            Some(Value::Object(merged))
        }
        (l, r) => {
            if remote_wins_overlap {
                r
            } else {
                l
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn offline_nodes_converge_with_field_merge_tombstones_and_idempotency() {
        let node_a = LocalFirstStore::open_in_memory("node-a").unwrap();
        let node_b = LocalFirstStore::open_in_memory("node-b").unwrap();

        // Both nodes edit different fields of the same calibration record offline.
        node_a
            .put("calibration", "meter-01", json!({"gain_a": 1.002, "operator": "alice"}))
            .unwrap();
        node_b
            .put("calibration", "meter-01", json!({"phase_offset": -0.04, "operator": "bob"}))
            .unwrap();

        // Node A also writes a temporary record and deletes it.
        node_a.put("frames", "tmp-1", json!({"hex": "68AA"})).unwrap();
        node_a.delete("frames", "tmp-1").unwrap();

        let batch_a = node_a.pull_changes_since(0).unwrap();
        let batch_b = node_b.pull_changes_since(0).unwrap();

        let rep_b = node_b
            .apply_remote_batch(&batch_a, MergeStrategy::JsonObjectFieldMerge)
            .unwrap();
        let rep_a = node_a
            .apply_remote_batch(&batch_b, MergeStrategy::JsonObjectFieldMerge)
            .unwrap();

        assert_eq!(rep_b.applied, 3);
        assert_eq!(rep_a.applied, 1);

        // Both nodes preserved non-overlapping fields AND converged identically on `operator`.
        let doc_a = node_a.get("calibration", "meter-01").unwrap().unwrap();
        let doc_b = node_b.get("calibration", "meter-01").unwrap().unwrap();
        assert_eq!(doc_a, doc_b);
        assert_eq!(doc_a["gain_a"], json!(1.002));
        assert_eq!(doc_a["phase_offset"], json!(-0.04));

        // Tombstone propagated cleanly.
        assert_eq!(node_b.get("frames", "tmp-1").unwrap(), None);

        // Replaying the same batch is 100% idempotent.
        let replay = node_b
            .apply_remote_batch(&batch_a, MergeStrategy::JsonObjectFieldMerge)
            .unwrap();
        assert_eq!(replay.applied, 0);
        assert_eq!(replay.skipped_duplicate, 3);
    }
}
