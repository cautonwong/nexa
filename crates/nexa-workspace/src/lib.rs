#![forbid(unsafe_code)]
pub mod presets;
pub use presets::{WorkspacePreset, WorkspacePresetManager};
pub mod window_state;
pub use window_state::{DisplayRect, WindowPlacement, clamp_window_to_displays, load_window_placement, save_window_placement};

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::RwLock;

use nexa_core::AppArchetype;
use serde::{Deserialize, Serialize};
use thiserror::Error;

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

impl LayoutNode {
    pub fn contains_panel(&self, panel_id: &str) -> bool {
        match self {
            Self::Tabs { panels, .. } => panels.iter().any(|p| p == panel_id),
            Self::Split { children, .. } => children.iter().any(|c| c.contains_panel(panel_id)),
            Self::Grid { tiles, .. } => tiles.iter().any(|t| t.panel_id == panel_id),
        }
    }

    pub fn add_panel(&mut self, panel_id: String) {
        if self.contains_panel(&panel_id) {
            return;
        }
        match self {
            Self::Tabs {
                panels,
                active_index,
            } => {
                panels.push(panel_id);
                *active_index = panels.len().saturating_sub(1);
            }
            Self::Split { children, .. } => {
                if let Some(first) = children.first_mut() {
                    first.add_panel(panel_id);
                } else {
                    children.push(Self::Tabs {
                        panels: vec![panel_id],
                        active_index: 0,
                    });
                }
            }
            Self::Grid { columns, tiles } => {
                let next_row = tiles
                    .iter()
                    .map(|t| t.row + t.row_span)
                    .max()
                    .unwrap_or(0);
                tiles.push(GridTile {
                    panel_id,
                    col: 0,
                    row: next_row,
                    col_span: (*columns).max(1),
                    row_span: 3,
                });
            }
        }
    }

    pub fn remove_panel(&mut self, panel_id: &str) -> bool {
        match self {
            Self::Tabs {
                panels,
                active_index,
            } => {
                if let Some(pos) = panels.iter().position(|p| p == panel_id) {
                    panels.remove(pos);
                    if *active_index >= panels.len() && !panels.is_empty() {
                        *active_index = panels.len() - 1;
                    } else if panels.is_empty() {
                        *active_index = 0;
                    }
                    true
                } else {
                    false
                }
            }
            Self::Split { children, .. } => {
                let mut removed = false;
                for child in children.iter_mut() {
                    if child.remove_panel(panel_id) {
                        removed = true;
                    }
                }
                removed
            }
            Self::Grid { tiles, .. } => {
                let before = tiles.len();
                tiles.retain(|t| t.panel_id != panel_id);
                tiles.len() != before
            }
        }
    }

    pub fn focus_panel(&mut self, panel_id: &str) -> bool {
        match self {
            Self::Tabs {
                panels,
                active_index,
            } => {
                if let Some(pos) = panels.iter().position(|p| p == panel_id) {
                    *active_index = pos;
                    true
                } else {
                    false
                }
            }
            Self::Split { children, .. } => children.iter_mut().any(|c| c.focus_panel(panel_id)),
            Self::Grid { tiles, .. } => tiles.iter().any(|t| t.panel_id == panel_id),
        }
    }

    pub fn validate(&self) -> Result<(), WorkspaceError> {
        match self {
            Self::Tabs {
                panels,
                active_index,
            } => {
                if !panels.is_empty() && *active_index >= panels.len() {
                    return Err(WorkspaceError::InvalidLayout(format!(
                        "active_index {} out of bounds for {} panels",
                        active_index,
                        panels.len()
                    )));
                }
                Ok(())
            }
            Self::Split {
                ratios, children, ..
            } => {
                if ratios.len() != children.len() || children.is_empty() {
                    return Err(WorkspaceError::InvalidLayout(
                        "split ratios must match non-empty children count".into(),
                    ));
                }
                if ratios.iter().any(|r| !r.is_finite() || *r <= 0.0) {
                    return Err(WorkspaceError::InvalidLayout(
                        "split ratios must be finite and strictly positive".into(),
                    ));
                }
                for child in children {
                    child.validate()?;
                }
                Ok(())
            }
            Self::Grid { columns, tiles } => {
                if *columns == 0 {
                    return Err(WorkspaceError::InvalidLayout(
                        "grid columns must be >= 1".into(),
                    ));
                }
                for tile in tiles {
                    if tile.col_span == 0 || tile.row_span == 0 {
                        return Err(WorkspaceError::InvalidLayout(format!(
                            "grid tile `{}` must have non-zero span",
                            tile.panel_id
                        )));
                    }
                }
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridTile {
    pub panel_id: String,
    pub col: u32,
    pub row: u32,
    pub col_span: u32,
    pub row_span: u32,
}

#[derive(Debug, Error)]
pub enum WorkspaceError {
    #[error("perspective `{0}` not found")]
    PerspectiveNotFound(String),
    #[error("invalid workspace layout: {0}")]
    InvalidLayout(String),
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

    pub fn validate(&self) -> Result<(), WorkspaceError> {
        self.center.validate()?;
        let mut seen = HashSet::new();
        for id in self
            .left_dock
            .iter()
            .chain(self.right_dock.iter())
            .chain(self.bottom_dock.iter())
        {
            if !seen.insert(id) {
                return Err(WorkspaceError::InvalidLayout(format!(
                    "duplicate dock panel `{id}`"
                )));
            }
        }
        Ok(())
    }

    pub fn open_panel(&mut self, panel_id: impl Into<String>, placement: DockPlacement) {
        let panel_id = panel_id.into();
        match placement {
            DockPlacement::Left => {
                self.right_dock.retain(|p| p != &panel_id);
                self.bottom_dock.retain(|p| p != &panel_id);
                if !self.left_dock.contains(&panel_id) {
                    self.left_dock.push(panel_id);
                }
            }
            DockPlacement::Right => {
                self.left_dock.retain(|p| p != &panel_id);
                self.bottom_dock.retain(|p| p != &panel_id);
                if !self.right_dock.contains(&panel_id) {
                    self.right_dock.push(panel_id);
                }
            }
            DockPlacement::Bottom => {
                self.left_dock.retain(|p| p != &panel_id);
                self.right_dock.retain(|p| p != &panel_id);
                if !self.bottom_dock.contains(&panel_id) {
                    self.bottom_dock.push(panel_id);
                }
            }
            DockPlacement::Center => {
                self.center.add_panel(panel_id);
            }
        }
    }

    pub fn close_panel(&mut self, panel_id: &str) -> bool {
        let mut removed = false;
        let before = self.left_dock.len();
        self.left_dock.retain(|p| p != panel_id);
        removed |= self.left_dock.len() != before;

        let before = self.right_dock.len();
        self.right_dock.retain(|p| p != panel_id);
        removed |= self.right_dock.len() != before;

        let before = self.bottom_dock.len();
        self.bottom_dock.retain(|p| p != panel_id);
        removed |= self.bottom_dock.len() != before;

        removed |= self.center.remove_panel(panel_id);
        removed
    }

    pub fn move_panel(&mut self, panel_id: &str, target: DockPlacement) {
        self.close_panel(panel_id);
        self.open_panel(panel_id.to_string(), target);
    }

    pub fn split_center(&mut self, axis: SplitAxis, new_panel_id: impl Into<String>) {
        let existing = self.center.clone();
        self.center = LayoutNode::Split {
            axis,
            ratios: vec![0.5, 0.5],
            children: vec![
                existing,
                LayoutNode::Tabs {
                    panels: vec![new_panel_id.into()],
                    active_index: 0,
                },
            ],
        };
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WorkspaceSnapshot {
    active_perspective_id: String,
    perspectives: Vec<WorkspacePerspective>,
}

struct WorkspaceState {
    active_id: String,
    perspectives: HashMap<String, WorkspacePerspective>,
}

/// Manages active workspace layout, multi-perspective switching, and JSON persistence.
pub struct WorkspaceManager {
    state: RwLock<WorkspaceState>,
}

impl WorkspaceManager {
    pub fn with_default_archetype(archetype: AppArchetype) -> Self {
        let preset = WorkspacePerspective::preset_for(archetype);
        let active_id = preset.id.clone();
        let mut perspectives = HashMap::new();
        perspectives.insert(preset.id.clone(), preset);
        Self {
            state: RwLock::new(WorkspaceState {
                active_id,
                perspectives,
            }),
        }
    }

    pub fn register_perspective(&self, perspective: WorkspacePerspective) -> Result<(), WorkspaceError> {
        perspective.validate()?;
        self.state
            .write()
            .expect("workspace lock poisoned")
            .perspectives
            .insert(perspective.id.clone(), perspective);
        Ok(())
    }

    pub fn switch_perspective(&self, id: &str) -> Result<WorkspacePerspective, WorkspaceError> {
        let mut state = self.state.write().expect("workspace lock poisoned");
        let target = state
            .perspectives
            .get(id)
            .cloned()
            .ok_or_else(|| WorkspaceError::PerspectiveNotFound(id.to_string()))?;
        state.active_id = id.to_string();
        Ok(target)
    }

    pub fn active_perspective(&self) -> WorkspacePerspective {
        let state = self.state.read().expect("workspace lock poisoned");
        state
            .perspectives
            .get(&state.active_id)
            .cloned()
            .expect("active perspective must exist")
    }

    pub fn update_active<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut WorkspacePerspective) -> R,
    {
        let mut state = self.state.write().expect("workspace lock poisoned");
        let active_id = state.active_id.clone();
        let active = state
            .perspectives
            .get_mut(&active_id)
            .expect("active perspective must exist");
        f(active)
    }

    pub fn open_panel(&self, panel_id: impl Into<String>, placement: DockPlacement) {
        self.update_active(|p| p.open_panel(panel_id, placement));
    }

    pub fn close_panel(&self, panel_id: &str) -> bool {
        self.update_active(|p| p.close_panel(panel_id))
    }

    pub fn move_panel(&self, panel_id: &str, target: DockPlacement) {
        self.update_active(|p| p.move_panel(panel_id, target));
    }

    pub fn split_center(&self, axis: SplitAxis, new_panel_id: impl Into<String>) {
        self.update_active(|p| p.split_center(axis, new_panel_id));
    }

    pub fn toggle_sidebar(&self) -> bool {
        self.update_active(|p| {
            p.show_sidebar = !p.show_sidebar;
            p.show_sidebar
        })
    }

    pub fn list_perspectives(&self) -> Vec<WorkspacePerspective> {
        let mut items: Vec<_> = self
            .state
            .read()
            .expect("workspace lock poisoned")
            .perspectives
            .values()
            .cloned()
            .collect();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        items
    }

    pub fn save_to_file(&self, path: &Path) -> anyhow::Result<()> {
        let snapshot = {
            let state = self.state.read().expect("workspace lock poisoned");
            let mut perspectives: Vec<_> = state.perspectives.values().cloned().collect();
            perspectives.sort_by(|a, b| a.id.cmp(&b.id));
            WorkspaceSnapshot {
                active_perspective_id: state.active_id.clone(),
                perspectives,
            }
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(name) => format!(".{name}.{seq}.tmp"),
            None => format!(".workspace.{seq}.tmp"),
        };
        let tmp_path = path.with_file_name(tmp_name);
        fs::write(&tmp_path, serde_json::to_string_pretty(&snapshot)?)?;
        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.into());
        }
        Ok(())
    }

    pub fn load_from_file(&self, path: &Path) -> anyhow::Result<()> {
        if !path.exists() {
            return Ok(());
        }
        let raw = fs::read_to_string(path)?;
        let snapshot: WorkspaceSnapshot = serde_json::from_str(&raw)?;
        let mut map = HashMap::new();
        for p in snapshot.perspectives {
            p.validate()?;
            map.insert(p.id.clone(), p);
        }
        if !map.contains_key(&snapshot.active_perspective_id) {
            return Err(WorkspaceError::PerspectiveNotFound(snapshot.active_perspective_id).into());
        }
        let mut state = self.state.write().expect("workspace lock poisoned");
        state.perspectives = map;
        state.active_id = snapshot.active_perspective_id;
        Ok(())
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
            p.validate().unwrap();
            let json = serde_json::to_string(&p).unwrap();
            let decoded: WorkspacePerspective = serde_json::from_str(&json).unwrap();
            assert_eq!(p, decoded);
        }
    }

    #[test]
    fn dynamic_open_move_split_close_panel_operations() {
        let mgr = WorkspaceManager::with_default_archetype(AppArchetype::Workbench);
        mgr.open_panel("git-graph", DockPlacement::Left);
        assert!(mgr.active_perspective().left_dock.contains(&"git-graph".into()));

        mgr.move_panel("git-graph", DockPlacement::Bottom);
        assert!(!mgr.active_perspective().left_dock.contains(&"git-graph".into()));
        assert!(mgr.active_perspective().bottom_dock.contains(&"git-graph".into()));

        mgr.split_center(SplitAxis::Horizontal, "diff-viewer");
        let active = mgr.active_perspective();
        assert!(active.center.contains_panel("diff-viewer"));
        active.validate().unwrap();

        assert!(mgr.close_panel("diff-viewer"));
        assert!(!mgr.active_perspective().center.contains_panel("diff-viewer"));
    }

    #[test]
    fn perspective_switching_and_json_persistence() {
        let mgr = WorkspaceManager::with_default_archetype(AppArchetype::Workbench);
        let debug_p = WorkspacePerspective::preset_for(AppArchetype::HardwareConsole);
        mgr.register_perspective(debug_p.clone()).unwrap();
        mgr.switch_perspective(&debug_p.id).unwrap();
        assert_eq!(mgr.active_perspective().id, "default-hardware");

        let tmp = std::env::temp_dir().join("nexa-workspace-persist.json");
        mgr.save_to_file(&tmp).unwrap();

        let restored = WorkspaceManager::with_default_archetype(AppArchetype::Dashboard);
        restored.load_from_file(&tmp).unwrap();
        assert_eq!(restored.active_perspective().id, "default-hardware");
        assert_eq!(restored.list_perspectives().len(), 2);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn layout_validation_rejects_bad_split_ratios() {
        for bad_ratio in [0.0f32, -0.5, f32::NAN, f32::INFINITY] {
            let invalid = LayoutNode::Split {
                axis: SplitAxis::Horizontal,
                ratios: vec![bad_ratio, 1.0],
                children: vec![
                    LayoutNode::Tabs {
                        panels: vec!["a".into()],
                        active_index: 0,
                    },
                    LayoutNode::Tabs {
                        panels: vec!["b".into()],
                        active_index: 0,
                    },
                ],
            };
            assert!(invalid.validate().is_err());
        }
    }

    #[test]
    fn cross_dock_open_panel_avoids_duplicates_and_reloads_cleanly() {
        let mgr = WorkspaceManager::with_default_archetype(AppArchetype::Workbench);
        // "explorer" starts in left_dock; opening it in right_dock must move it without duplication.
        mgr.open_panel("explorer", DockPlacement::Right);
        let active = mgr.active_perspective();
        assert!(!active.left_dock.contains(&"explorer".into()));
        assert!(active.right_dock.contains(&"explorer".into()));
        active.validate().unwrap();

        let tmp = std::env::temp_dir().join("nexa-workspace-cross-dock-reload.json");
        mgr.save_to_file(&tmp).unwrap();
        let reloaded = WorkspaceManager::with_default_archetype(AppArchetype::Dashboard);
        reloaded.load_from_file(&tmp).unwrap();
        assert!(!reloaded.active_perspective().left_dock.contains(&"explorer".into()));
        assert!(reloaded.active_perspective().right_dock.contains(&"explorer".into()));
        let _ = fs::remove_file(&tmp);
    }
}
