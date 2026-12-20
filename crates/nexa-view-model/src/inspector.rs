//! Figma / Xcode-Style Context-Aware Property Inspector with Progressive Disclosure.
//!
//! Adapts the right-hand inspector panel dynamically to the user's active selection
//! (Meter Register, ELF Symbol, SQL Table, or MCP Tool) and pairs clean UI fields
//! with a deep-power **"UI on top, CLI underneath"** escape hatch (`cli_equivalent`
//! and `json_payload`) for one-click copy or script automation.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Active domain object selected in any flagship Nexa workspace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SelectionTarget {
    MeterRegister {
        endpoint: String,
        address: u16,
        di_code: String,
        value_display: String,
        unit: String,
        alarm_state: String,
    },
    ElfSymbol {
        binary_path: String,
        name: String,
        vaddr: u64,
        size: u64,
        section: String,
    },
    SqlTable {
        db_path: String,
        table_name: String,
        row_count: u64,
        indexed_columns: Vec<String>,
    },
    McpTool {
        server_id: String,
        tool_name: String,
        policy: String,
        cost_microusd: u64,
    },
}

/// Visual control kind rendered by the inspector row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InspectorFieldKind {
    Text,
    NumericTabular,
    Badge,
    ReadOnlyCode,
}

/// Single key-value property row inside an inspector section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectorField {
    pub label: String,
    pub value: String,
    pub kind: InspectorFieldKind,
}

/// Grouped section inside the right-hand contextual inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectorSection {
    pub title: String,
    pub fields: Vec<InspectorField>,
}

/// Complete contextual inspector model with progressive-disclosure CLI/JSON power layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextualInspectorModel {
    pub title: String,
    pub subtitle: String,
    pub sections: Vec<InspectorSection>,
    /// One-click copyable CLI command implementing the "UI on top, CLI underneath" pattern.
    pub cli_equivalent: String,
    /// Structured JSON payload for automation / MCP tool replay.
    pub json_payload: Value,
}

/// Builds a context-aware inspector model tailored to the active selection.
pub fn build_contextual_inspector(target: &SelectionTarget) -> ContextualInspectorModel {
    match target {
        SelectionTarget::MeterRegister {
            endpoint,
            address,
            di_code,
            value_display,
            unit,
            alarm_state,
        } => ContextualInspectorModel {
            title: format!("Register 0x{address:04X}"),
            subtitle: if di_code.starts_with("DI ") {
                format!("DL/T645 {di_code}")
            } else {
                format!("DL/T645 DI {di_code}")
            },
            sections: vec![
                InspectorSection {
                    title: "Live Telemetry".into(),
                    fields: vec![
                        InspectorField {
                            label: "Reading".into(),
                            value: format!("{value_display} {unit}"),
                            kind: InspectorFieldKind::NumericTabular,
                        },
                        InspectorField {
                            label: "Alarm".into(),
                            value: alarm_state.clone(),
                            kind: InspectorFieldKind::Badge,
                        },
                    ],
                },
                InspectorSection {
                    title: "Protocol Metadata".into(),
                    fields: vec![
                        InspectorField {
                            label: "Endpoint".into(),
                            value: endpoint.clone(),
                            kind: InspectorFieldKind::ReadOnlyCode,
                        },
                        InspectorField {
                            label: "Data Identifier".into(),
                            value: di_code.clone(),
                            kind: InspectorFieldKind::ReadOnlyCode,
                        },
                    ],
                },
            ],
            cli_equivalent: format!(
                "nexa-meter-studio --probe-tcp {endpoint} --decode-di {di_code}"
            ),
            json_payload: json!({
                "endpoint": endpoint,
                "address": address,
                "di_code": di_code,
                "value": value_display,
                "unit": unit,
                "alarm_state": alarm_state,
            }),
        },

        SelectionTarget::ElfSymbol {
            binary_path,
            name,
            vaddr,
            size,
            section,
        } => ContextualInspectorModel {
            title: name.clone(),
            subtitle: format!("ELF64 Symbol · {section}"),
            sections: vec![InspectorSection {
                title: "Symbol Layout".into(),
                fields: vec![
                    InspectorField {
                        label: "Virtual Address".into(),
                        value: format!("0x{vaddr:016X}"),
                        kind: InspectorFieldKind::NumericTabular,
                    },
                    InspectorField {
                        label: "Byte Size".into(),
                        value: format!("{size} B"),
                        kind: InspectorFieldKind::NumericTabular,
                    },
                    InspectorField {
                        label: "Section".into(),
                        value: section.clone(),
                        kind: InspectorFieldKind::Badge,
                    },
                ],
            }],
            cli_equivalent: format!("nexa-binary-inspector {binary_path} --symbols --disasm {name}"),
            json_payload: json!({
                "binary_path": binary_path,
                "symbol": name,
                "vaddr": format!("0x{vaddr:016x}"),
                "size": size,
                "section": section,
            }),
        },

        SelectionTarget::SqlTable {
            db_path,
            table_name,
            row_count,
            indexed_columns,
        } => ContextualInspectorModel {
            title: table_name.clone(),
            subtitle: "SQLite WAL Table".into(),
            sections: vec![InspectorSection {
                title: "Storage & Indexing".into(),
                fields: vec![
                    InspectorField {
                        label: "Row Count".into(),
                        value: row_count.to_string(),
                        kind: InspectorFieldKind::NumericTabular,
                    },
                    InspectorField {
                        label: "Indexed Columns".into(),
                        value: if indexed_columns.is_empty() {
                            "(none)".into()
                        } else {
                            indexed_columns.join(", ")
                        },
                        kind: InspectorFieldKind::Text,
                    },
                ],
            }],
            cli_equivalent: format!(
                "nexa-data-studio {db_path} --advise \"SELECT * FROM {table_name} LIMIT 50\""
            ),
            json_payload: json!({
                "db_path": db_path,
                "table_name": table_name,
                "row_count": row_count,
                "indexed_columns": indexed_columns,
            }),
        },

        SelectionTarget::McpTool {
            server_id,
            tool_name,
            policy,
            cost_microusd,
        } => ContextualInspectorModel {
            title: format!("{server_id}:{tool_name}"),
            subtitle: "MCP 2026-07-28 Tool Policy".into(),
            sections: vec![InspectorSection {
                title: "Governance & Cost".into(),
                fields: vec![
                    InspectorField {
                        label: "Policy".into(),
                        value: policy.clone(),
                        kind: InspectorFieldKind::Badge,
                    },
                    InspectorField {
                        label: "Unit Cost".into(),
                        value: format!("${:.6}", (*cost_microusd as f64) / 1_000_000.0),
                        kind: InspectorFieldKind::NumericTabular,
                    },
                ],
            }],
            cli_equivalent: format!(
                "curl -X POST http://127.0.0.1:7788/mcp/enterprise/evaluate -d '{{\"server_id\":\"{server_id}\",\"tool_name\":\"{tool_name}\"}}'"
            ),
            json_payload: json!({
                "server_id": server_id,
                "tool_name": tool_name,
                "policy": policy,
                "cost_microusd": cost_microusd,
            }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contextual_inspector_adapts_fields_and_emits_cli_equivalent_per_target() {
        let meter = build_contextual_inspector(&SelectionTarget::MeterRegister {
            endpoint: "127.0.0.1:502".into(),
            address: 0x0001,
            di_code: "02010100".into(),
            value_display: "220.4".into(),
            unit: "V".into(),
            alarm_state: "OK".into(),
        });
        assert_eq!(meter.title, "Register 0x0001");
        assert!(meter.cli_equivalent.contains("--decode-di 02010100"));
        assert_eq!(
            meter.sections[0].fields[0].kind,
            InspectorFieldKind::NumericTabular
        );

        let elf = build_contextual_inspector(&SelectionTarget::ElfSymbol {
            binary_path: "firmware.elf".into(),
            name: "Reset_Handler".into(),
            vaddr: 0x0800_0100,
            size: 64,
            section: ".text".into(),
        });
        assert_eq!(elf.title, "Reset_Handler");
        assert!(elf.cli_equivalent.contains("--disasm Reset_Handler"));
        assert_eq!(elf.sections[0].fields[0].value, "0x0000000008000100");
    }
}
