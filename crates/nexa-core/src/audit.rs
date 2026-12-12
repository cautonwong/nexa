//! Tamper-evident SHA-256 hash-chained enterprise Audit Log and RBAC enforcement gate.
//!
//! Every security-sensitive desktop or HTTP control-plane action can pass through
//! `authorize_and_audit`, which validates the caller's `SessionToken`, enforces
//! Deny-overrides-Allow RBAC rules, and appends a cryptographically chained
//! `AuditEntry` (linking `prev_hash -> entry_hash` via SHA-256) with JSONL persistence.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::rbac::{RbacError, RbacManager};

pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuditError {
    #[error("audit chain broken at index {index}: expected prev_hash `{expected}`, found `{actual}`")]
    BrokenLink {
        index: usize,
        expected: String,
        actual: String,
    },
    #[error("audit entry tampered at index {index}: expected hash `{expected}`, found `{actual}`")]
    HashMismatch {
        index: usize,
        expected: String,
        actual: String,
    },
    #[error("audit persistence error: {0}")]
    Persistence(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditOutcome {
    Allow,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub actor: String,
    pub action: String,
    pub resource: String,
    pub outcome: AuditOutcome,
    pub detail: String,
    pub prev_hash: String,
    pub entry_hash: String,
}

impl AuditEntry {
    pub fn compute_hash(
        seq: u64,
        timestamp_ms: u64,
        actor: &str,
        action: &str,
        resource: &str,
        outcome: AuditOutcome,
        detail: &str,
        prev_hash: &str,
    ) -> String {
        let outcome_str = match outcome {
            AuditOutcome::Allow => "allow",
            AuditOutcome::Deny => "deny",
        };
        let payload = format!(
            "{seq}|{timestamp_ms}|{actor}|{action}|{resource}|{outcome_str}|{detail}|{prev_hash}"
        );
        let digest = Sha256::digest(payload.as_bytes());
        let mut hex = String::with_capacity(64);
        for b in digest {
            hex.push_str(&format!("{b:02x}"));
        }
        hex
    }
}

/// Filter criteria for querying the enterprise audit log.
#[derive(Debug, Clone, Default)]
pub struct AuditQuery {
    pub actor: Option<String>,
    pub action_prefix: Option<String>,
    pub outcome: Option<AuditOutcome>,
}

/// Append-only, SHA-256 hash-chained audit trail with JSONL export/import.
#[derive(Debug, Clone, Default)]
pub struct AuditLog {
    entries: Vec<AuditEntry>,
}

impl AuditLog {
    pub fn new() -> Self {
        Self { entries: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[AuditEntry] {
        &self.entries
    }

    pub fn entries_mut(&mut self) -> &mut [AuditEntry] {
        &mut self.entries
    }

    pub fn head_hash(&self) -> &str {
        self.entries
            .last()
            .map(|e| e.entry_hash.as_str())
            .unwrap_or(GENESIS_HASH)
    }

    pub fn append(
        &mut self,
        timestamp_ms: u64,
        actor: impl Into<String>,
        action: impl Into<String>,
        resource: impl Into<String>,
        outcome: AuditOutcome,
        detail: impl Into<String>,
    ) -> &AuditEntry {
        let seq = (self.entries.len() as u64) + 1;
        let actor = actor.into();
        let action = action.into();
        let resource = resource.into();
        let detail = detail.into();
        let prev_hash = self.head_hash().to_string();
        let entry_hash = AuditEntry::compute_hash(
            seq,
            timestamp_ms,
            &actor,
            &action,
            &resource,
            outcome,
            &detail,
            &prev_hash,
        );
        self.entries.push(AuditEntry {
            seq,
            timestamp_ms,
            actor,
            action,
            resource,
            outcome,
            detail,
            prev_hash,
            entry_hash,
        });
        self.entries.last().expect("just pushed")
    }

    /// Cryptographically verifies every link and entry hash from genesis to head.
    pub fn verify_chain(&self) -> Result<(), AuditError> {
        let mut expected_prev = GENESIS_HASH.to_string();
        for (idx, entry) in self.entries.iter().enumerate() {
            if entry.prev_hash != expected_prev {
                return Err(AuditError::BrokenLink {
                    index: idx,
                    expected: expected_prev,
                    actual: entry.prev_hash.clone(),
                });
            }
            let recomputed = AuditEntry::compute_hash(
                entry.seq,
                entry.timestamp_ms,
                &entry.actor,
                &entry.action,
                &entry.resource,
                entry.outcome,
                &entry.detail,
                &entry.prev_hash,
            );
            if entry.entry_hash != recomputed {
                return Err(AuditError::HashMismatch {
                    index: idx,
                    expected: recomputed,
                    actual: entry.entry_hash.clone(),
                });
            }
            expected_prev = entry.entry_hash.clone();
        }
        Ok(())
    }

    pub fn query(&self, filter: &AuditQuery) -> Vec<&AuditEntry> {
        self.entries
            .iter()
            .filter(|e| {
                if let Some(ref actor) = filter.actor {
                    if &e.actor != actor {
                        return false;
                    }
                }
                if let Some(ref prefix) = filter.action_prefix {
                    if !e.action.starts_with(prefix) {
                        return false;
                    }
                }
                if let Some(outcome) = filter.outcome {
                    if e.outcome != outcome {
                        return false;
                    }
                }
                true
            })
            .collect()
    }

    /// Persists the entire hash-chained audit trail as newline-delimited JSON atomically.
    pub fn save_jsonl(&self, path: impl AsRef<Path>) -> Result<(), AuditError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut buf = String::new();
        for entry in &self.entries {
            let line = serde_json::to_string(entry)
                .map_err(|e| AuditError::Persistence(e.to_string()))?;
            buf.push_str(&line);
            buf.push('\n');
        }
        let tmp = path.with_extension("jsonl.tmp");
        fs::write(&tmp, buf).map_err(|e| AuditError::Persistence(e.to_string()))?;
        fs::rename(&tmp, path).map_err(|e| AuditError::Persistence(e.to_string()))?;
        Ok(())
    }

    /// Loads an audit trail from JSONL and immediately verifies cryptographic integrity.
    pub fn load_jsonl(path: impl AsRef<Path>) -> Result<Self, AuditError> {
        let raw = fs::read_to_string(path).map_err(|e| AuditError::Persistence(e.to_string()))?;
        let mut entries = Vec::new();
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            let entry: AuditEntry = serde_json::from_str(line)
                .map_err(|e| AuditError::Persistence(e.to_string()))?;
            entries.push(entry);
        }
        let log = Self { entries };
        log.verify_chain()?;
        Ok(log)
    }
}

/// Validates a session token against `RbacManager`, enforces `required_permission`,
/// and records the resulting `Allow` or `Deny` decision into the tamper-evident `AuditLog`.
pub fn authorize_and_audit(
    rbac: &RbacManager,
    audit: &mut AuditLog,
    token: &str,
    required_permission: &str,
    resource: &str,
    now_ms: u64,
) -> Result<String, RbacError> {
    let session = match rbac.validate_session(token, now_ms) {
        Ok(sess) => sess,
        Err(err) => {
            audit.append(
                now_ms,
                "<anonymous>",
                required_permission,
                resource,
                AuditOutcome::Deny,
                err.to_string(),
            );
            return Err(err);
        }
    };
    let username = session.username.clone();
    match rbac.authorize(&username, required_permission) {
        Ok(()) => {
            audit.append(
                now_ms,
                &username,
                required_permission,
                resource,
                AuditOutcome::Allow,
                "authorized via RBAC",
            );
            Ok(username)
        }
        Err(err) => {
            audit.append(
                now_ms,
                &username,
                required_permission,
                resource,
                AuditOutcome::Deny,
                err.to_string(),
            );
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_log_chains_entries_detects_tampering_and_gates_rbac() {
        let mut rbac = RbacManager::with_builtin_roles();
        rbac.create_user("ops", "Operator", "OpsPass!2026", b"salt-ops", ["operator"])
            .unwrap();
        rbac.create_user("view", "Viewer", "ViewPass!2026", b"salt-view", ["viewer"])
            .unwrap();

        let ops_sess = rbac.authenticate("ops", "OpsPass!2026", 1_000, 60_000).unwrap();
        let view_sess = rbac.authenticate("view", "ViewPass!2026", 1_000, 60_000).unwrap();

        let mut audit = AuditLog::new();

        // Operator allowed to invoke MCP
        let actor = authorize_and_audit(
            &rbac,
            &mut audit,
            &ops_sess.token,
            "meter:write",
            "meter/dlt645",
            2_000,
        )
        .unwrap();
        assert_eq!(actor, "ops");

        // Viewer denied MCP invoke
        let err = authorize_and_audit(
            &rbac,
            &mut audit,
            &view_sess.token,
            "meter:write",
            "meter/dlt645",
            3_000,
        )
        .unwrap_err();
        assert!(matches!(err, RbacError::PermissionDenied { .. }));

        // Invalid token denied and recorded under <anonymous>
        let bad = authorize_and_audit(
            &rbac,
            &mut audit,
            "forged-token",
            "audit:read",
            "audit/log",
            4_000,
        )
        .unwrap_err();
        assert_eq!(bad, RbacError::InvalidSession);

        assert_eq!(audit.len(), 3);
        assert!(audit.verify_chain().is_ok());
        assert_eq!(
            audit
                .query(&AuditQuery {
                    outcome: Some(AuditOutcome::Deny),
                    ..Default::default()
                })
                .len(),
            2
        );

        // Save and reload JSONL roundtrip
        let tmp = std::env::temp_dir().join("nexa-core-audit-test.jsonl");
        audit.save_jsonl(&tmp).unwrap();
        let loaded = AuditLog::load_jsonl(&tmp).unwrap();
        assert_eq!(loaded.len(), 3);
        let _ = fs::remove_file(&tmp);

        // Tamper detection: mutate entry detail after signing
        let mut tampered = loaded;
        tampered.entries_mut()[1].outcome = AuditOutcome::Allow;
        assert!(matches!(
            tampered.verify_chain(),
            Err(AuditError::HashMismatch { index: 1, .. })
        ));
    }
}
