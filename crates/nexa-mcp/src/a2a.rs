//! Agent2Agent (A2A v1) interoperability contract for Nexa desktop & control-plane agents.
//!
//! Aligns with the AAIF / Linux Foundation A2A v1 specification (2026):
//! - `AgentCard` served at `GET /.well-known/agent-card.json`
//! - JSON-RPC 2.0 task lifecycle (`tasks/send`, `tasks/get`, `tasks/cancel`) at `POST /a2a`
//!   enabling external agent orchestrators to discover and delegate audited hardware/binary/SQL tasks.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const A2A_PROTOCOL_VERSION: &str = "1.0.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSkill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub requires_human_approval: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCapabilities {
    pub streaming: bool,
    pub push_notifications: bool,
    pub mcp_2026_07_28: bool,
    pub mcp_apps_ui: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCard {
    pub protocol_version: String,
    pub name: String,
    pub description: String,
    pub url: String,
    pub version: String,
    pub capabilities: AgentCapabilities,
    pub skills: Vec<AgentSkill>,
}

impl AgentCard {
    /// Builds the default A2A v1 Agent Card advertising Nexa's 4-app native engineering suite.
    pub fn nexa_suite_default(base_url: impl Into<String>) -> Self {
        Self {
            protocol_version: A2A_PROTOCOL_VERSION.into(),
            name: "Nexa Desktop Engineering Suite".into(),
            description: "Native GPUI Smart Meter, Binary Forensics, SQLite Data Studio & Audited Mission Control".into(),
            url: base_url.into(),
            version: "0.3.0".into(),
            capabilities: AgentCapabilities {
                streaming: true,
                push_notifications: false,
                mcp_2026_07_28: true,
                mcp_apps_ui: true,
            },
            skills: vec![
                AgentSkill {
                    id: "meter.fieldbus.decode".into(),
                    name: "Smart Meter Fieldbus Diagnostics".into(),
                    description: "Decode DL/T645-2007, Modbus RTU/TCP, DLMS/COSEM OBIS & record MCAP telemetry".into(),
                    tags: vec!["smart-meter".into(), "dlt645".into(), "modbus".into(), "mcap".into()],
                    requires_human_approval: false,
                },
                AgentSkill {
                    id: "meter.calibration.write".into(),
                    name: "Smart Meter Calibration Write".into(),
                    description: "Audited calibration register write gated by human approval & SHA-256 WAL ledger".into(),
                    tags: vec!["hardware".into(), "destructive".into(), "audited".into()],
                    requires_human_approval: true,
                },
                AgentSkill {
                    id: "binary.forensics.inspect".into(),
                    name: "Zero-Copy Binary & Firmware Forensics".into(),
                    description: "ELF64 symbols, Cortex-M vectors, Flash/SRAM map, Shannon entropy & MCAP container inspection".into(),
                    tags: vec!["elf64".into(), "cortex-m".into(), "entropy".into()],
                    requires_human_approval: false,
                },
                AgentSkill {
                    id: "data.sqlite.query".into(),
                    name: "SQLite & CSV Safe Analytics".into(),
                    description: "Read-only SQL queries, EXPLAIN QUERY PLAN advisor & schema diff with AI SQL Safety Gate".into(),
                    tags: vec!["sqlite".into(), "sql-safety-gate".into()],
                    requires_human_approval: false,
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum A2aTaskState {
    Submitted,
    Working,
    InputRequired,
    Completed,
    Canceled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A2aTaskRecord {
    pub id: String,
    pub skill_id: String,
    pub caller_agent: String,
    pub state: A2aTaskState,
    pub message: String,
    pub artifact: Option<Value>,
}

/// In-memory A2A v1 task registry backing `POST /a2a`.
#[derive(Debug, Default)]
pub struct A2aTaskStore {
    tasks: BTreeMap<String, A2aTaskRecord>,
}

impl A2aTaskStore {
    pub fn upsert(&mut self, record: A2aTaskRecord) {
        self.tasks.insert(record.id.clone(), record);
    }

    pub fn get(&self, id: &str) -> Option<&A2aTaskRecord> {
        self.tasks.get(id)
    }

    pub fn cancel(&mut self, id: &str) -> Option<&A2aTaskRecord> {
        let rec = self.tasks.get_mut(id)?;
        rec.state = A2aTaskState::Canceled;
        Some(rec)
    }

    pub fn len(&self) -> usize {
        self.tasks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    /// Formats a JSON-RPC 2.0 response for `tasks/get` or `tasks/cancel`.
    pub fn to_rpc_result(id: Value, record: &A2aTaskRecord) -> Value {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": record,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_card_and_a2a_task_store_lifecycle() {
        let card = AgentCard::nexa_suite_default("http://127.0.0.1:8787");
        assert_eq!(card.protocol_version, "1.0.0");
        assert!(card.capabilities.mcp_2026_07_28);
        assert!(card.capabilities.mcp_apps_ui);
        assert_eq!(card.skills.len(), 4);

        let mut store = A2aTaskStore::default();
        store.upsert(A2aTaskRecord {
            id: "a2a-001".into(),
            skill_id: "meter.calibration.write".into(),
            caller_agent: "external-planner".into(),
            state: A2aTaskState::InputRequired,
            message: "Awaiting operator approval".into(),
            artifact: None,
        });
        assert_eq!(store.get("a2a-001").unwrap().state, A2aTaskState::InputRequired);
        let canceled = store.cancel("a2a-001").unwrap();
        assert_eq!(canceled.state, A2aTaskState::Canceled);
    }
}
