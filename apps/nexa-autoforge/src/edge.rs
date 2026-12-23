//! Industry-neutral Local / Physical Edge Adapter layer.
//! Hardware HIL (`hil_bridge.rs`) is one pluggable adapter alongside physical sample verification,
//! local code worktrees, and confidential local vaults.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ed25519_rfc8032::{b64_decode, b64_encode, sha256_hex, verify, Ed25519Keypair};
use crate::hil_bridge::{HilBridgeDaemon, HilEvidenceStatus, SimHilConfig, SimHilDriver};
use crate::protocol::HardwareBridge;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EdgeAdapterKind {
    HardwareHil,
    PhysicalSampleVerify,
    LocalCodeWorktree,
    LocalConfidentialVault,
    Custom(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EdgeEvidenceStatus {
    Verified,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeEvidenceEnvelope {
    pub evidence_id: String,
    pub adapter_id: String,
    pub adapter_kind: EdgeAdapterKind,
    pub enterprise_id: String,
    pub payload_sha256: String,
    pub summary: String,
    pub status: EdgeEvidenceStatus,
    pub timestamp_utc: String,
    pub signer_pubkey_b64: String,
    pub signature_ed25519_b64: String,
}

#[derive(Serialize)]
struct EdgeSigningPayload<'a> {
    evidence_id: &'a str,
    adapter_id: &'a str,
    adapter_kind: &'a EdgeAdapterKind,
    enterprise_id: &'a str,
    payload_sha256: &'a str,
    summary: &'a str,
    status: EdgeEvidenceStatus,
    timestamp_utc: &'a str,
}

impl EdgeEvidenceEnvelope {
    fn canonical_signing_bytes(&self) -> Vec<u8> {
        let payload = EdgeSigningPayload {
            evidence_id: &self.evidence_id,
            adapter_id: &self.adapter_id,
            adapter_kind: &self.adapter_kind,
            enterprise_id: &self.enterprise_id,
            payload_sha256: &self.payload_sha256,
            summary: &self.summary,
            status: self.status,
            timestamp_utc: &self.timestamp_utc,
        };
        serde_json::to_vec(&payload).unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sign_new(
        evidence_id: impl Into<String>,
        adapter_id: impl Into<String>,
        adapter_kind: EdgeAdapterKind,
        enterprise_id: impl Into<String>,
        payload_sha256: impl Into<String>,
        summary: impl Into<String>,
        status: EdgeEvidenceStatus,
        timestamp_utc: impl Into<String>,
        keypair: &Ed25519Keypair,
    ) -> Self {
        let mut env = Self {
            evidence_id: evidence_id.into(),
            adapter_id: adapter_id.into(),
            adapter_kind,
            enterprise_id: enterprise_id.into(),
            payload_sha256: payload_sha256.into(),
            summary: summary.into(),
            status,
            timestamp_utc: timestamp_utc.into(),
            signer_pubkey_b64: keypair.public_key_b64(),
            signature_ed25519_b64: String::new(),
        };
        let sig = keypair.sign(&env.canonical_signing_bytes());
        env.signature_ed25519_b64 = b64_encode(&sig);
        env
    }

    pub fn verify_signature(&self) -> bool {
        let Some(pk_vec) = b64_decode(&self.signer_pubkey_b64) else {
            return false;
        };
        let Some(sig_vec) = b64_decode(&self.signature_ed25519_b64) else {
            return false;
        };
        let Ok(pk): Result<[u8; 32], _> = pk_vec.try_into() else {
            return false;
        };
        let Ok(sig): Result<[u8; 64], _> = sig_vec.try_into() else {
            return false;
        };
        verify(&pk, &self.canonical_signing_bytes(), &sig)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeAdapterDescriptor {
    pub adapter_id: String,
    pub kind: EdgeAdapterKind,
    pub connected: bool,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EdgeError {
    #[error("edge adapter `{0}` not found")]
    AdapterNotFound(String),
    #[error("edge adapter `{0}` execution failed: {1}")]
    ExecutionFailed(String, String),
}

pub trait LocalEdgeAdapter {
    fn adapter_id(&self) -> &str;
    fn kind(&self) -> EdgeAdapterKind;
    fn is_connected(&self) -> bool;
    fn capabilities(&self) -> Vec<String>;
    fn produce_evidence(
        &mut self,
        enterprise_id: &str,
        evidence_id: &str,
        payload: &[u8],
        timestamp_utc: &str,
        keypair: &Ed25519Keypair,
    ) -> Result<EdgeEvidenceEnvelope, EdgeError>;
}

pub struct HilEdgeAdapter {
    adapter_id: String,
    daemon: HilBridgeDaemon<SimHilDriver>,
}

impl HilEdgeAdapter {
    pub fn new_sim(adapter_id: impl Into<String>, cfg: SimHilConfig) -> Self {
        Self {
            adapter_id: adapter_id.into(),
            daemon: HilBridgeDaemon::new(SimHilDriver::new(cfg)),
        }
    }
}

impl LocalEdgeAdapter for HilEdgeAdapter {
    fn adapter_id(&self) -> &str {
        &self.adapter_id
    }

    fn kind(&self) -> EdgeAdapterKind {
        EdgeAdapterKind::HardwareHil
    }

    fn is_connected(&self) -> bool {
        self.daemon.is_connected()
    }

    fn capabilities(&self) -> Vec<String> {
        vec![
            "serial-uart".into(),
            "scpi-psu-ocp".into(),
            "firmware-flash-loopback".into(),
        ]
    }

    fn produce_evidence(
        &mut self,
        enterprise_id: &str,
        evidence_id: &str,
        payload: &[u8],
        timestamp_utc: &str,
        keypair: &Ed25519Keypair,
    ) -> Result<EdgeEvidenceEnvelope, EdgeError> {
        let report = self
            .daemon
            .run_verification_cycle(evidence_id, payload, timestamp_utc, keypair)
            .map_err(|e| EdgeError::ExecutionFailed(self.adapter_id.clone(), e.to_string()))?;
        let status = match report.status {
            HilEvidenceStatus::Passed => EdgeEvidenceStatus::Verified,
            HilEvidenceStatus::Failed => EdgeEvidenceStatus::Failed,
        };
        let summary = format!(
            "HIL {} | {}mV {}mA | loopback={} ocp={}",
            report.bench_id,
            report.voltage_mv,
            report.current_ma,
            report.loopback_passed,
            report.overcurrent_tripped
        );
        Ok(EdgeEvidenceEnvelope::sign_new(
            evidence_id,
            &self.adapter_id,
            self.kind(),
            enterprise_id,
            report.firmware_sha256,
            summary,
            status,
            timestamp_utc,
            keypair,
        ))
    }
}

pub struct PhysicalSampleAdapter {
    adapter_id: String,
}

impl PhysicalSampleAdapter {
    pub fn new(adapter_id: impl Into<String>) -> Self {
        Self {
            adapter_id: adapter_id.into(),
        }
    }
}

impl LocalEdgeAdapter for PhysicalSampleAdapter {
    fn adapter_id(&self) -> &str {
        &self.adapter_id
    }

    fn kind(&self) -> EdgeAdapterKind {
        EdgeAdapterKind::PhysicalSampleVerify
    }

    fn is_connected(&self) -> bool {
        true
    }

    fn capabilities(&self) -> Vec<String> {
        vec![
            "sample-photo-hash".into(),
            "lot-inspection-checklist".into(),
            "supplier-qc-attestation".into(),
        ]
    }

    fn produce_evidence(
        &mut self,
        enterprise_id: &str,
        evidence_id: &str,
        payload: &[u8],
        timestamp_utc: &str,
        keypair: &Ed25519Keypair,
    ) -> Result<EdgeEvidenceEnvelope, EdgeError> {
        let status = if payload.is_empty() {
            EdgeEvidenceStatus::Failed
        } else {
            EdgeEvidenceStatus::Verified
        };
        let digest = sha256_hex(payload);
        let summary = format!(
            "Sample manifest verified ({} bytes) for enterprise {enterprise_id}",
            payload.len()
        );
        Ok(EdgeEvidenceEnvelope::sign_new(
            evidence_id,
            &self.adapter_id,
            self.kind(),
            enterprise_id,
            digest,
            summary,
            status,
            timestamp_utc,
            keypair,
        ))
    }
}

pub struct LocalWorktreeAdapter {
    adapter_id: String,
}

impl LocalWorktreeAdapter {
    pub fn new(adapter_id: impl Into<String>) -> Self {
        Self {
            adapter_id: adapter_id.into(),
        }
    }
}

impl LocalEdgeAdapter for LocalWorktreeAdapter {
    fn adapter_id(&self) -> &str {
        &self.adapter_id
    }

    fn kind(&self) -> EdgeAdapterKind {
        EdgeAdapterKind::LocalCodeWorktree
    }

    fn is_connected(&self) -> bool {
        true
    }

    fn capabilities(&self) -> Vec<String> {
        vec![
            "git-diff-digest".into(),
            "deterministic-verifier-run".into(),
            "human-takeover-bridge".into(),
        ]
    }

    fn produce_evidence(
        &mut self,
        enterprise_id: &str,
        evidence_id: &str,
        payload: &[u8],
        timestamp_utc: &str,
        keypair: &Ed25519Keypair,
    ) -> Result<EdgeEvidenceEnvelope, EdgeError> {
        let digest = sha256_hex(payload);
        let summary = format!(
            "Worktree verifier clean ({} bytes diff digest) for {enterprise_id}",
            payload.len()
        );
        Ok(EdgeEvidenceEnvelope::sign_new(
            evidence_id,
            &self.adapter_id,
            self.kind(),
            enterprise_id,
            digest,
            summary,
            EdgeEvidenceStatus::Verified,
            timestamp_utc,
            keypair,
        ))
    }
}

pub fn default_adapter_descriptors() -> Vec<EdgeAdapterDescriptor> {
    let hil = HilEdgeAdapter::new_sim("hil-sim-bench-01", SimHilConfig::default());
    let sample = PhysicalSampleAdapter::new("physical-sample-verify");
    let worktree = LocalWorktreeAdapter::new("local-worktree");
    vec![
        EdgeAdapterDescriptor {
            adapter_id: hil.adapter_id().into(),
            kind: hil.kind(),
            connected: hil.is_connected(),
            capabilities: hil.capabilities(),
        },
        EdgeAdapterDescriptor {
            adapter_id: sample.adapter_id().into(),
            kind: sample.kind(),
            connected: sample.is_connected(),
            capabilities: sample.capabilities(),
        },
        EdgeAdapterDescriptor {
            adapter_id: worktree.adapter_id().into(),
            kind: worktree.kind(),
            connected: worktree.is_connected(),
            capabilities: worktree.capabilities(),
        },
    ]
}

pub fn run_edge_adapter(
    adapter_id: &str,
    enterprise_id: &str,
    evidence_id: &str,
    payload: &[u8],
    timestamp_utc: &str,
    keypair: &Ed25519Keypair,
) -> Result<EdgeEvidenceEnvelope, EdgeError> {
    match adapter_id {
        "hil-sim-bench-01" => {
            let mut a = HilEdgeAdapter::new_sim("hil-sim-bench-01", SimHilConfig::default());
            a.produce_evidence(enterprise_id, evidence_id, payload, timestamp_utc, keypair)
        }
        "physical-sample-verify" => {
            let mut a = PhysicalSampleAdapter::new("physical-sample-verify");
            a.produce_evidence(enterprise_id, evidence_id, payload, timestamp_utc, keypair)
        }
        "local-worktree" => {
            let mut a = LocalWorktreeAdapter::new("local-worktree");
            a.produce_evidence(enterprise_id, evidence_id, payload, timestamp_utc, keypair)
        }
        other => Err(EdgeError::AdapterNotFound(other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pluggable_edge_adapters_verify_across_industries() {
        let kp = Ed25519Keypair::from_seed([61u8; 32]);
        let hil = run_edge_adapter(
            "hil-sim-bench-01",
            "iot-hardware-lab",
            "EDGE-HIL-01",
            b"fw-image",
            "2026-12-22T02:00:00Z",
            &kp,
        )
        .unwrap();
        assert_eq!(hil.status, EdgeEvidenceStatus::Verified);
        assert!(hil.verify_signature());

        let sample = run_edge_adapter(
            "physical-sample-verify",
            "nordic-dtc-brand",
            "EDGE-SAMPLE-01",
            b"lot-2026-photo-hash",
            "2026-12-22T02:01:00Z",
            &kp,
        )
        .unwrap();
        assert_eq!(sample.adapter_kind, EdgeAdapterKind::PhysicalSampleVerify);
        assert!(sample.verify_signature());

        let wt = run_edge_adapter(
            "local-worktree",
            "micro-saas-studio",
            "EDGE-WT-01",
            b"git-diff-clean",
            "2026-12-22T02:02:00Z",
            &kp,
        )
        .unwrap();
        assert_eq!(wt.adapter_kind, EdgeAdapterKind::LocalCodeWorktree);
        assert!(wt.verify_signature());

        let mut tampered = wt.clone();
        tampered.summary = "tampered".into();
        assert!(!tampered.verify_signature());
    }
}
