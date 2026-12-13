//! M6 GA Persistent SQLite WAL Audit & Budget Ledger + Local MCP Server Process Manager.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::control::{AuditChain, AuditEntry};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentBudgetRecord {
    pub team_id: String,
    pub spent_usd: f64,
    pub limit_usd: f64,
    pub tool_calls: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub server_id: String,
    pub command: String,
    pub args: Vec<String>,
    pub status: String,
    pub pid: Option<u32>,
}

/// Persistent SQLite WAL ledger storing SHA-256 audit entries and agent cost budgets.
pub struct MissionLedger {
    pub path: PathBuf,
    conn: Connection,
}

impl MissionLedger {
    pub fn open(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let path_buf = path.as_ref().to_path_buf();
        let conn = Connection::open(&path_buf)
            .with_context(|| format!("failed to open mission ledger {}", path_buf.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS audit_entries (
                seq INTEGER PRIMARY KEY,
                timestamp_ms TEXT NOT NULL,
                caller_id TEXT NOT NULL,
                tool_name TEXT NOT NULL,
                decision TEXT NOT NULL,
                prev_hash TEXT NOT NULL,
                entry_hash TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS budget_ledger (
                team_id TEXT PRIMARY KEY,
                spent_usd REAL NOT NULL,
                limit_usd REAL NOT NULL,
                tool_calls INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );",
        )?;
        let ledger = Self {
            path: path_buf,
            conn,
        };
        ledger.seed_default_budgets()?;
        Ok(ledger)
    }

    fn seed_default_budgets(&self) -> anyhow::Result<()> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM budget_ledger", [], |r| r.get(0))?;
        if count == 0 {
            let now = now_ms();
            for (team, spent, limit, calls) in [
                ("firmware-ops", 1.42, 25.0, 14),
                ("qa-verifier", 0.68, 15.0, 9),
                ("data-analyst", 2.15, 20.0, 21),
            ] {
                self.conn.execute(
                    "INSERT INTO budget_ledger (team_id, spent_usd, limit_usd, tool_calls, updated_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![team, spent, limit, calls as i64, now as i64],
                )?;
            }
        }
        Ok(())
    }

    /// Persists the entire SHA-256 audit chain atomically into SQLite WAL.
    pub fn sync_audit_chain(&mut self, chain: &AuditChain) -> anyhow::Result<usize> {
        let tx = self.conn.transaction()?;
        let mut upserted = 0usize;
        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO audit_entries
                 (seq, timestamp_ms, caller_id, tool_name, decision, prev_hash, entry_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for e in chain.entries() {
                upserted += stmt.execute(params![
                    e.seq as i64,
                    e.timestamp_ms.to_string(),
                    &e.caller_id,
                    &e.tool_name,
                    &e.decision,
                    &e.prev_hash,
                    &e.entry_hash
                ])?;
            }
        }
        tx.commit()?;
        Ok(upserted)
    }

    /// Loads all persisted audit entries ordered by sequence number.
    pub fn load_audit_chain(&self) -> anyhow::Result<AuditChain> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, timestamp_ms, caller_id, tool_name, decision, prev_hash, entry_hash
             FROM audit_entries ORDER BY seq ASC",
        )?;
        let entries = stmt
            .query_map([], |r| {
                let ts_str: String = r.get(1)?;
                Ok(AuditEntry {
                    seq: r.get::<_, i64>(0)? as u64,
                    timestamp_ms: ts_str.parse::<u128>().unwrap_or(0),
                    caller_id: r.get(2)?,
                    tool_name: r.get(3)?,
                    decision: r.get(4)?,
                    prev_hash: r.get(5)?,
                    entry_hash: r.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(AuditChain::from_entries(entries))
    }

    /// Records incremental token/API spend for a team in the persistent budget ledger.
    pub fn record_spend(&self, team_id: &str, delta_usd: f64, limit_usd: f64) -> anyhow::Result<()> {
        let now = now_ms() as i64;
        self.conn.execute(
            "INSERT INTO budget_ledger (team_id, spent_usd, limit_usd, tool_calls, updated_at_ms)
             VALUES (?1, ?2, ?3, 1, ?4)
             ON CONFLICT(team_id) DO UPDATE SET
               spent_usd = spent_usd + excluded.spent_usd,
               tool_calls = tool_calls + 1,
               updated_at_ms = excluded.updated_at_ms",
            params![team_id, delta_usd, limit_usd, now],
        )?;
        Ok(())
    }

    pub fn list_budgets(&self) -> anyhow::Result<Vec<AgentBudgetRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT team_id, spent_usd, limit_usd, tool_calls, updated_at_ms
             FROM budget_ledger ORDER BY team_id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(AgentBudgetRecord {
                    team_id: r.get(0)?,
                    spent_usd: r.get(1)?,
                    limit_usd: r.get(2)?,
                    tool_calls: r.get::<_, i64>(3)? as u64,
                    updated_at_ms: r.get::<_, i64>(4)? as u64,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

/// Manages local stdio/background MCP server child processes cleanly.
#[derive(Default)]
pub struct LocalMcpProcessManager {
    configs: BTreeMap<String, McpServerConfig>,
    children: BTreeMap<String, Child>,
}

impl LocalMcpProcessManager {
    pub fn with_defaults() -> Self {
        let mut mgr = Self::default();
        let self_bin = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "nexa-agent-mission-control".into());
        mgr.register(
            "local-control-plane",
            self_bin,
            vec!["--serve".into(), "127.0.0.1:8787".into()],
        );
        mgr
    }

    pub fn register(&mut self, server_id: &str, command: String, args: Vec<String>) {
        self.configs.insert(
            server_id.to_string(),
            McpServerConfig {
                server_id: server_id.to_string(),
                command,
                args,
                status: "STOPPED".into(),
                pid: None,
            },
        );
    }

    pub fn start(&mut self, server_id: &str) -> anyhow::Result<u32> {
        let cfg = self
            .configs
            .get_mut(server_id)
            .with_context(|| format!("unknown MCP server `{server_id}`"))?;
        if self.children.contains_key(server_id) {
            bail!("MCP server `{server_id}` is already running");
        }
        let child = Command::new(&cfg.command)
            .args(&cfg.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to spawn MCP server `{}`", cfg.command))?;
        let pid = child.id();
        cfg.status = "RUNNING".into();
        cfg.pid = Some(pid);
        self.children.insert(server_id.to_string(), child);
        Ok(pid)
    }

    pub fn stop(&mut self, server_id: &str) -> anyhow::Result<()> {
        if let Some(mut child) = self.children.remove(server_id) {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(cfg) = self.configs.get_mut(server_id) {
            cfg.status = "STOPPED".into();
            cfg.pid = None;
        }
        Ok(())
    }

    pub fn is_running(&mut self, server_id: &str) -> bool {
        if let Some(child) = self.children.get_mut(server_id) {
            match child.try_wait() {
                Ok(None) => return true,
                Ok(Some(_)) | Err(_) => {
                    self.children.remove(server_id);
                    if let Some(cfg) = self.configs.get_mut(server_id) {
                        cfg.status = "EXITED".into();
                        cfg.pid = None;
                    }
                    return false;
                }
            }
        }
        false
    }

    pub fn snapshot(&mut self) -> Vec<McpServerConfig> {
        let ids: Vec<String> = self.configs.keys().cloned().collect();
        for id in ids {
            let _ = self.is_running(&id);
        }
        self.configs.values().cloned().collect()
    }
}

impl Drop for LocalMcpProcessManager {
    fn drop(&mut self) {
        let ids: Vec<String> = self.children.keys().cloned().collect();
        for id in ids {
            let _ = self.stop(&id);
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::AuditChain;

    #[test]
    fn sqlite_wal_ledger_persists_audit_chain_and_budgets() {
        let path = std::env::temp_dir().join("nexa-m6-ledger-test.db");
        let _ = std::fs::remove_file(&path);

        let mut chain = AuditChain::new();
        chain.append("agent-fw", "dlt645/write_calibration", "QUEUED_FOR_CONSENT");
        chain.append("agent-fw", "dlt645/write_calibration", "APPROVED");

        {
            let mut ledger = MissionLedger::open(&path).unwrap();
            let inserted = ledger.sync_audit_chain(&chain).unwrap();
            assert_eq!(inserted, 2);
            ledger.record_spend("firmware-ops", 0.35, 25.0).unwrap();
        }

        // Re-open from disk and verify SHA-256 chain integrity & updated budget
        let ledger2 = MissionLedger::open(&path).unwrap();
        let reloaded = ledger2.load_audit_chain().unwrap();
        assert_eq!(reloaded.len(), 2);
        assert!(reloaded.verify_integrity());

        let budgets = ledger2.list_budgets().unwrap();
        let fw = budgets.iter().find(|b| b.team_id == "firmware-ops").unwrap();
        assert!(fw.spent_usd >= 1.76);

        let _ = std::fs::remove_file(&path);
    }
}
