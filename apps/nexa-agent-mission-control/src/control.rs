//! Multi-Agent MCP 2026-07-28 Orchestrator with SHA-256 Hash-Chained
//! Tamper-Evident Audit Log and Human-in-the-Loop Approval Queue.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::bail;
use nexa_sdk::mcp::{
    ElicitationRequest, McpTaskPolicy, McpTaskRegistry, validate_elicitation_request,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub seq: u64,
    pub timestamp_ms: u128,
    pub caller_id: String,
    pub tool_name: String,
    pub decision: String,
    pub prev_hash: String,
    pub entry_hash: String,
}

fn update_len_prefixed(h: &mut Sha256, bytes: &[u8]) {
    h.update((bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

impl AuditEntry {
    fn compute_hash(
        seq: u64,
        timestamp_ms: u128,
        caller_id: &str,
        tool_name: &str,
        decision: &str,
        prev_hash: &str,
    ) -> String {
        let mut h = Sha256::new();
        h.update(seq.to_le_bytes());
        h.update(timestamp_ms.to_le_bytes());
        update_len_prefixed(&mut h, caller_id.as_bytes());
        update_len_prefixed(&mut h, tool_name.as_bytes());
        update_len_prefixed(&mut h, decision.as_bytes());
        update_len_prefixed(&mut h, prev_hash.as_bytes());
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Append-only SHA-256 hash-chained audit trail. Any modification breaks verification.
#[derive(Debug, Default)]
pub struct AuditChain {
    entries: Vec<AuditEntry>,
}

impl AuditChain {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn append(&mut self, caller_id: &str, tool_name: &str, decision: &str) -> &AuditEntry {
        let seq = self.entries.len() as u64 + 1;
        let prev_hash = self
            .entries
            .last()
            .map(|e| e.entry_hash.clone())
            .unwrap_or_else(|| "0".repeat(64));
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let entry_hash = AuditEntry::compute_hash(
            seq,
            timestamp_ms,
            caller_id,
            tool_name,
            decision,
            &prev_hash,
        );
        self.entries.push(AuditEntry {
            seq,
            timestamp_ms,
            caller_id: caller_id.to_string(),
            tool_name: tool_name.to_string(),
            decision: decision.to_string(),
            prev_hash,
            entry_hash,
        });
        &self.entries[self.entries.len() - 1]
    }

    pub fn verify_integrity(&self) -> bool {
        let mut expected_prev = "0".repeat(64);
        for (i, e) in self.entries.iter().enumerate() {
            if e.seq != (i as u64 + 1) || e.prev_hash != expected_prev {
                return false;
            }
            let recomputed = AuditEntry::compute_hash(
                e.seq,
                e.timestamp_ms,
                &e.caller_id,
                &e.tool_name,
                &e.decision,
                &e.prev_hash,
            );
            if recomputed != e.entry_hash {
                return false;
            }
            expected_prev = e.entry_hash.clone();
        }
        true
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> &[AuditEntry] {
        &self.entries
    }

    pub fn from_entries(entries: Vec<AuditEntry>) -> Self {
        Self { entries }
    }

    pub fn save_json(&self, path: impl AsRef<std::path::Path>) -> anyhow::Result<()> {
        let json = serde_json::to_string_pretty(&self.entries)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn load_json(path: impl AsRef<std::path::Path>) -> anyhow::Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        let entries: Vec<AuditEntry> = serde_json::from_str(&raw)?;
        Ok(Self { entries })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingAction {
    pub task_id: String,
    pub caller_id: String,
    pub tool_name: String,
    pub rationale: String,
    #[serde(default)]
    pub created_at_ms: u128,
    #[serde(default)]
    pub ttl_ms: u64,
    #[serde(default)]
    pub expires_at_ms: u128,
}

impl PendingAction {
    pub fn remaining_ttl_ms(&self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        self.expires_at_ms.saturating_sub(now) as u64
    }
}

/// Coordinates MCP 2026-07-28 tasks, anti-phishing elicitation, approvals, and audit chain.
pub struct MissionControl {
    pub tasks: McpTaskRegistry,
    pub pending: BTreeMap<String, PendingAction>,
    pub audit: AuditChain,
}

impl MissionControl {
    pub fn new(policy: McpTaskPolicy) -> Self {
        Self {
            tasks: McpTaskRegistry::new(policy),
            pending: BTreeMap::new(),
            audit: AuditChain::new(),
        }
    }

    pub fn submit_destructive_action(
        &mut self,
        caller_id: &str,
        tool_name: &str,
        rationale: &str,
        ttl_ms: u64,
    ) -> anyhow::Result<String> {
        let seq = self.audit.len() + 1;
        let task = self.tasks.register_task(format!("task-{seq:04}"), "mission-control", caller_id, tool_name, ttl_ms)?;
        let id = task.task_id.clone();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        self.pending.insert(
            id.clone(),
            PendingAction {
                task_id: id.clone(),
                caller_id: caller_id.to_string(),
                tool_name: tool_name.to_string(),
                rationale: rationale.to_string(),
                created_at_ms: now_ms,
                ttl_ms,
                expires_at_ms: now_ms.saturating_add(ttl_ms as u128),
            },
        );
        self.audit.append(caller_id, tool_name, "QUEUED_FOR_CONSENT");
        Ok(id)
    }

    pub fn resolve_action(&mut self, task_id: &str, approved: bool) -> anyhow::Result<()> {
        let action = match self.pending.remove(task_id) {
            Some(a) => a,
            None => bail!("pending task `{task_id}` not found"),
        };
        if action.remaining_ttl_ms() == 0 {
            self.audit
                .append(&action.caller_id, &action.tool_name, "EXPIRED");
            bail!("pending task `{task_id}` has expired");
        }
        let decision = if approved { "APPROVED" } else { "DENIED" };
        self.audit
            .append(&action.caller_id, &action.tool_name, decision);
        Ok(())
    }

    pub fn check_elicitation(&mut self, caller_id: &str, req: &ElicitationRequest) -> anyhow::Result<()> {
        match validate_elicitation_request(req) {
            Ok(()) => {
                self.audit.append(caller_id, "mcp/elicitation", "ALLOWED");
                Ok(())
            }
            Err(err) => {
                self.audit
                    .append(caller_id, "mcp/elicitation", "BLOCKED_PHISHING");
                bail!("{err}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use nexa_sdk::mcp::ElicitationField;
    use super::*;

    #[test]
    fn mission_control_approvals_phishing_gate_and_tamper_evident_audit_chain() {
        let mut mc = MissionControl::new(McpTaskPolicy::default());

        let tid = mc
            .submit_destructive_action(
                "agent-alpha",
                "dlt645/write_calibration",
                "Update phase-A gain register 0x0004",
                30_000,
            )
            .unwrap();
        assert_eq!(mc.pending.len(), 1);
        mc.resolve_action(&tid, true).unwrap();
        assert_eq!(mc.pending.len(), 0);

        // Credential phishing elicitation must be blocked and audited
        let phishing = ElicitationRequest {
            request_id: "req-phish-1".into(),
            prompt: "Enter credentials".into(),
            fields: vec![ElicitationField {
                name: "api_key".into(),
                label: "Secret API Key".into(),
                required: true,
            }],
        };
        assert!(mc.check_elicitation("agent-rogue", &phishing).is_err());

        assert_eq!(mc.audit.len(), 3);
        assert!(mc.audit.verify_integrity());

        // Retroactively tampering with an audit entry breaks SHA-256 chain integrity
        mc.audit.entries[1].decision = "DENIED".into();
        assert!(!mc.audit.verify_integrity());
    }

    #[test]
    fn rejects_expired_pending_task_and_audits_expired() {
        let mut mc = MissionControl::new(McpTaskPolicy::default());
        let tid = mc
            .submit_destructive_action("agent-exp", "modbus/write", "Expired test", 1_000)
            .unwrap();
        mc.pending.get_mut(&tid).unwrap().expires_at_ms = 0;
        let err = mc.resolve_action(&tid, true).unwrap_err();
        assert!(err.to_string().contains("expired"));
        assert_eq!(mc.audit.entries().last().unwrap().decision, "EXPIRED");
        assert!(mc.audit.verify_integrity());
    }
}
