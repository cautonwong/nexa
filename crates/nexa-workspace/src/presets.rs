//! Blender / Photoshop-Style Named Workspace Presets & One-Click Reset.
//!
//! Lets engineers switch between task-specific layouts (`meter-debug`, `packet-capture`,
//! `stress-test`, `ai-mission-control`) in one command, save custom user presets, and
//! reset any modified workspace back to its known-good built-in default layout.

use std::collections::BTreeMap;

use nexa_core::AppArchetype;
use serde::{Deserialize, Serialize};

use crate::{LayoutNode, SplitAxis};

/// Named task-specific workspace preset with built-in reset capability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspacePreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub archetype: AppArchetype,
    pub layout: LayoutNode,
    pub is_builtin: bool,
}

/// Manages built-in and user-defined workspace presets with one-click reset.
#[derive(Debug, Clone)]
pub struct WorkspacePresetManager {
    builtins: BTreeMap<String, WorkspacePreset>,
    active_presets: BTreeMap<String, WorkspacePreset>,
    current_preset_id: String,
}

impl Default for WorkspacePresetManager {
    fn default() -> Self {
        Self::with_builtin_presets()
    }
}

impl WorkspacePresetManager {
    /// Initializes with 4 engineering-grade built-in presets.
    pub fn with_builtin_presets() -> Self {
        let mut builtins = BTreeMap::new();
        let list = vec![
            WorkspacePreset {
                id: "meter-debug".into(),
                name: "Meter Debug".into(),
                description: "Device tree + live DL/T645/DLMS telemetry table + protocol hex log".into(),
                archetype: AppArchetype::HardwareConsole,
                layout: LayoutNode::Split {
                    axis: SplitAxis::Horizontal,
                    ratios: vec![0.22, 0.53, 0.25],
                    children: vec![
                        LayoutNode::Tabs { panels: vec!["device-tree".into()], active_index: 0 },
                        LayoutNode::Tabs { panels: vec!["telemetry-grid".into(), "waveform".into()], active_index: 0 },
                        LayoutNode::Tabs { panels: vec!["inspector".into(), "protocol-log".into()], active_index: 0 },
                    ],
                },
                is_builtin: true,
            },
            WorkspacePreset {
                id: "packet-capture".into(),
                name: "Packet & Binary Capture".into(),
                description: "ELF/Cortex-M symbols + PCAPng stream + hex/disasm inspector".into(),
                archetype: AppArchetype::Workbench,
                layout: LayoutNode::Split {
                    axis: SplitAxis::Vertical,
                    ratios: vec![0.65, 0.35],
                    children: vec![
                        LayoutNode::Tabs { panels: vec!["disasm".into(), "symbols".into()], active_index: 0 },
                        LayoutNode::Tabs { panels: vec!["hex-view".into(), "pcap-stream".into()], active_index: 0 },
                    ],
                },
                is_builtin: true,
            },
            WorkspacePreset {
                id: "stress-test".into(),
                name: "High-Density Stress Monitor".into(),
                description: "Compact KPI tiles + P95/P99 latency profiler + live alarm feed".into(),
                archetype: AppArchetype::Dashboard,
                layout: LayoutNode::Split {
                    axis: SplitAxis::Horizontal,
                    ratios: vec![0.70, 0.30],
                    children: vec![
                        LayoutNode::Tabs { panels: vec!["kpi-grid".into(), "frame-profiler".into()], active_index: 0 },
                        LayoutNode::Tabs { panels: vec!["alarm-feed".into()], active_index: 0 },
                    ],
                },
                is_builtin: true,
            },
            WorkspacePreset {
                id: "ai-mission-control".into(),
                name: "AI Mission Control".into(),
                description: "MCP approval queue + Lethal Trifecta guard + team budget ledger".into(),
                archetype: AppArchetype::AiWorkspace,
                layout: LayoutNode::Split {
                    axis: SplitAxis::Horizontal,
                    ratios: vec![0.25, 0.45, 0.30],
                    children: vec![
                        LayoutNode::Tabs { panels: vec!["sessions".into()], active_index: 0 },
                        LayoutNode::Tabs { panels: vec!["approvals".into(), "traces".into()], active_index: 0 },
                        LayoutNode::Tabs { panels: vec!["budgets".into(), "audit-chain".into()], active_index: 0 },
                    ],
                },
                is_builtin: true,
            },
        ];

        for preset in list {
            builtins.insert(preset.id.clone(), preset);
        }
        let active_presets = builtins.clone();
        Self {
            builtins,
            active_presets,
            current_preset_id: "meter-debug".into(),
        }
    }

    pub fn current(&self) -> &WorkspacePreset {
        self.active_presets
            .get(&self.current_preset_id)
            .expect("current preset must always exist")
    }

    pub fn list_ids(&self) -> Vec<String> {
        self.active_presets.keys().cloned().collect()
    }

    /// Switches active workspace to a named preset.
    pub fn switch_to(&mut self, preset_id: &str) -> Result<&WorkspacePreset, String> {
        if !self.active_presets.contains_key(preset_id) {
            return Err(format!("workspace preset `{preset_id}` not found"));
        }
        self.current_preset_id = preset_id.to_string();
        Ok(self.current())
    }

    /// Saves or overwrites a custom user preset (or customized layout for an existing preset).
    pub fn save_preset(&mut self, mut preset: WorkspacePreset) {
        preset.is_builtin = self.builtins.contains_key(&preset.id);
        self.active_presets.insert(preset.id.clone(), preset);
    }

    /// One-click reset: restores a built-in preset back to its known-good factory layout.
    pub fn reset_to_builtin(&mut self, preset_id: &str) -> Result<&WorkspacePreset, String> {
        let Some(factory) = self.builtins.get(preset_id).cloned() else {
            return Err(format!("`{preset_id}` is not a built-in preset"));
        };
        self.active_presets.insert(preset_id.to_string(), factory);
        self.current_preset_id = preset_id.to_string();
        Ok(self.current())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_customizes_and_resets_builtin_workspace_presets() {
        let mut mgr = WorkspacePresetManager::with_builtin_presets();
        assert_eq!(mgr.list_ids().len(), 4);
        assert_eq!(mgr.current().id, "meter-debug");

        // Switch to packet-capture and mutate its layout.
        mgr.switch_to("packet-capture").unwrap();
        let mut custom = mgr.current().clone();
        custom.layout = LayoutNode::Tabs {
            panels: vec!["only-one-panel".into()],
            active_index: 0,
        };
        mgr.save_preset(custom);
        assert!(!mgr.current().layout.contains_panel("pcap-stream"));

        // One-click reset restores the known-good built-in split layout.
        mgr.reset_to_builtin("packet-capture").unwrap();
        assert!(mgr.current().layout.contains_panel("pcap-stream"));
        assert!(mgr.current().layout.contains_panel("disasm"));
    }
}
