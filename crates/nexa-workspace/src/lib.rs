use std::collections::HashMap;
use std::sync::RwLock;

use nexa_core::AppArchetype;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockPlacement {
    Left,
    Right,
    Bottom,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelDescriptor {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub default_placement: DockPlacement,
    pub closable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum LayoutNode {
    Tabs {
        panels: Vec<String>,
        active_index: usize,
    },
    Split {
        axis: SplitAxis,
        ratios: Vec<f32>,
        children: Vec<LayoutNode>,
    },
    Grid {
        columns: u32,
        tiles: Vec<GridTile>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridTile {
    pub panel_id: String,
    pub col: u32,
    pub row: u32,
    pub col_span: u32,
    pub row_span: u32,
}

/// Serializable workspace perspective supporting Dock, Split, and Grid layouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspacePerspective {
    pub id: String,
    pub name: String,
    pub archetype: AppArchetype,
    pub show_sidebar: bool,
    pub show_statusbar: bool,
    pub left_dock: Vec<String>,
    pub right_dock: Vec<String>,
    pub bottom_dock: Vec<String>,
    pub center: LayoutNode,
}

impl WorkspacePerspective {
    /// Generates a production-ready default workspace layout for any of the 5 PC archetypes.
    pub fn preset_for(archetype: AppArchetype) -> Self {
        match archetype {
            AppArchetype::Workbench => Self {
                id: "default-workbench".into(),
                name: "Workbench".into(),
                archetype,
                show_sidebar: true,
                show_statusbar: true,
                left_dock: vec!["explorer".into(), "search".into()],
                right_dock: vec!["inspector".into()],
                bottom_dock: vec!["terminal".into(), "problems".into()],
                center: LayoutNode::Tabs {
                    panels: vec!["editor".into()],
                    active_index: 0,
                },
            },
            AppArchetype::Dashboard => Self {
                id: "default-dashboard".into(),
                name: "Terminal Grid".into(),
                archetype,
                show_sidebar: false,
                show_statusbar: true,
                left_dock: vec![],
                right_dock: vec!["watchlist".into()],
                bottom_dock: vec![],
                center: LayoutNode::Grid {
                    columns: 12,
                    tiles: vec![
                        GridTile {
                            panel_id: "primary-chart".into(),
                            col: 0,
                            row: 0,
                            col_span: 8,
                            row_span: 6,
                        },
                        GridTile {
                            panel_id: "orderbook-table".into(),
                            col: 8,
                            row: 0,
                            col_span: 4,
                            row_span: 6,
                        },
                        GridTile {
                            panel_id: "event-stream".into(),
                            col: 0,
                            row: 6,
                            col_span: 12,
                            row_span: 3,
                        },
                    ],
                },
            },
            AppArchetype::AiWorkspace => Self {
                id: "default-ai".into(),
                name: "AI Studio".into(),
                archetype,
                show_sidebar: true,
                show_statusbar: true,
                left_dock: vec!["sessions".into(), "knowledge".into()],
                right_dock: vec!["tool-trace".into(), "context-inspector".into()],
                bottom_dock: vec![],
                center: LayoutNode::Tabs {
                    panels: vec!["chat-canvas".into()],
                    active_index: 0,
                },
            },
            AppArchetype::HardwareConsole => Self {
                id: "default-hardware".into(),
                name: "Hardware Console".into(),
                archetype,
                show_sidebar: true,
                show_statusbar: true,
                left_dock: vec!["device-tree".into(), "registers".into()],
                right_dock: vec!["telemetry-inspector".into()],
                bottom_dock: vec!["serial-log".into(), "protocol-decoder".into()],
                center: LayoutNode::Split {
                    axis: SplitAxis::Vertical,
                    ratios: vec![0.65, 0.35],
                    children: vec![
                        LayoutNode::Tabs {
                            panels: vec!["live-waveform".into()],
                            active_index: 0,
                        },
                        LayoutNode::Tabs {
                            panels: vec!["command-console".into()],
                            active_index: 0,
                        },
                    ],
                },
            },
            AppArchetype::EnterpriseApp => Self {
                id: "default-enterprise".into(),
                name: "Enterprise Workspace".into(),
                archetype,
                show_sidebar: true,
                show_statusbar: true,
                left_dock: vec!["navigation".into()],
                right_dock: vec!["approval-detail".into()],
                bottom_dock: vec![],
                center: LayoutNode::Tabs {
                    panels: vec!["data-grid".into(), "webview-portal".into()],
                    active_index: 0,
                },
            },
        }
    }
}

#[derive(Default)]
pub struct PanelRegistry {
    panels: RwLock<HashMap<String, PanelDescriptor>>,
}

impl PanelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, descriptor: PanelDescriptor) {
        self.panels
            .write()
            .expect("panel registry lock poisoned")
            .insert(descriptor.id.clone(), descriptor);
    }

    pub fn get(&self, id: &str) -> Option<PanelDescriptor> {
        self.panels
            .read()
            .expect("panel registry lock poisoned")
            .get(id)
            .cloned()
    }

    pub fn list(&self) -> Vec<PanelDescriptor> {
        let mut items: Vec<_> = self
            .panels
            .read()
            .expect("panel registry lock poisoned")
            .values()
            .cloned()
            .collect();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_five_archetype_perspectives_serialize_roundtrip() {
        let archetypes = [
            AppArchetype::Workbench,
            AppArchetype::Dashboard,
            AppArchetype::AiWorkspace,
            AppArchetype::HardwareConsole,
            AppArchetype::EnterpriseApp,
        ];
        for archetype in archetypes {
            let p = WorkspacePerspective::preset_for(archetype);
            let json = serde_json::to_string(&p).unwrap();
            let decoded: WorkspacePerspective = serde_json::from_str(&json).unwrap();
            assert_eq!(p, decoded);
        }
    }
}
