#![cfg_attr(not(test), allow(dead_code))]

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Strictly mirrors CORE-SCHEMAS-V1 envelope-v2.schema.json (9 frozen states).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EnvelopeStatus {
    Pending,
    Running,
    Verifying,
    Passed,
    RequestChanges,
    Blocked,
    NeedsArbitration,
    WaitingPhysicalInput,
    RolledBack,
}

/// Strictly mirrors ADR-025 5-role RBAC matrix (frozen).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RbacRole {
    ChairmanCeo,
    DomainEngineer,
    FieldOps,
    ExternalVendor,
    AuditorReadonly,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("RBAC denied: role {0:?} is not permitted to submit quick approvals")]
    ForbiddenQuickApprovalRole(RbacRole),
    #[error("alert event not found: {0}")]
    AlertNotFound(String),
}

/// Only CHAIRMAN_CEO and DOMAIN_ENGINEER may sign/submit quick approvals from tray.
pub fn authorize_quick_approval(role: RbacRole) -> Result<(), ProtocolError> {
    match role {
        RbacRole::ChairmanCeo | RbacRole::DomainEngineer => Ok(()),
        RbacRole::FieldOps | RbacRole::ExternalVendor | RbacRole::AuditorReadonly => {
            Err(ProtocolError::ForbiddenQuickApprovalRole(role))
        }
    }
}

/// Control-plane WebSocket event stream payload (`/api/v1/ws/events`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ControlPlaneEventKind {
    P0SecurityAlert,
    NeedsArbitration,
    Blocked,
    PendingLegalSignoff,
    PendingGateSignoff,
    EnvelopeUpdated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlPlaneEvent {
    pub event_id: String,
    pub envelope_id: String,
    pub gate_id: String,
    pub kind: ControlPlaneEventKind,
    pub title: String,
    pub timestamp_utc: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum QuickApprovalDecision {
    Approve,
    RequestChanges,
    Reject,
}

/// Signed quick-approval payload compatible with control-plane gate approval endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickApprovalRequest {
    pub event_id: String,
    pub envelope_id: String,
    pub gate_id: String,
    pub actor_device_id: String,
    pub actor_role: RbacRole,
    pub decision: QuickApprovalDecision,
    pub disclaimer_ack: bool,
    pub snapshot_hash: String,
    pub signer_pubkey_b64: String,
    pub signature_ed25519_b64: String,
}

/// Stub trait reserved for M3 local serial / HIL bench bridging inside cautonwong/nexa.
pub trait HardwareBridge {
    fn is_connected(&self) -> bool {
        false
    }
}

/// Default disconnected stub preserved for legacy call sites.
pub struct StubHardwareBridge;

impl HardwareBridge for StubHardwareBridge {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvelopeSummary {
    pub envelope_id: String,
    pub gate_id: String,
    pub from_role: String,
    pub status: EnvelopeStatus,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_bridge_stub_disconnected() {
        let bridge = StubHardwareBridge;
        assert!(!bridge.is_connected());
    }

    #[test]
    fn envelope_status_serde_roundtrip() {
        let raw = serde_json::to_string(&EnvelopeStatus::WaitingPhysicalInput).unwrap();
        assert_eq!(raw, "\"WAITING_PHYSICAL_INPUT\"");
    }

    #[test]
    fn rbac_role_serde_roundtrip() {
        let raw = serde_json::to_string(&RbacRole::FieldOps).unwrap();
        assert_eq!(raw, "\"FIELD_OPS\"");
        let parsed: RbacRole = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed, RbacRole::FieldOps);
    }

    #[test]
    fn rbac_quick_approval_allows_only_privileged_roles() {
        assert!(authorize_quick_approval(RbacRole::ChairmanCeo).is_ok());
        assert!(authorize_quick_approval(RbacRole::DomainEngineer).is_ok());
        assert_eq!(
            authorize_quick_approval(RbacRole::FieldOps),
            Err(ProtocolError::ForbiddenQuickApprovalRole(RbacRole::FieldOps))
        );
        assert_eq!(
            authorize_quick_approval(RbacRole::ExternalVendor),
            Err(ProtocolError::ForbiddenQuickApprovalRole(RbacRole::ExternalVendor))
        );
        assert_eq!(
            authorize_quick_approval(RbacRole::AuditorReadonly),
            Err(ProtocolError::ForbiddenQuickApprovalRole(RbacRole::AuditorReadonly))
        );
    }
}
