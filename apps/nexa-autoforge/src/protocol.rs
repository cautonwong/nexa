use serde::{Deserialize, Serialize};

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

/// Strictly mirrors ADR-025 5-role RBAC matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RbacRole {
    ChairmanCeo,
    DomainEngineer,
    FieldOps,
    ExternalVendor,
    AuditorReadonly,
}

/// Stub trait reserved for M3 local serial / HIL bench bridging inside cautonwong/nexa.
pub trait HardwareBridge {
    fn is_connected(&self) -> bool {
        false
    }
}

/// Default disconnected stub for M0 (no physical HIL in M0).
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
}
