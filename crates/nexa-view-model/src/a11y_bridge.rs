//! AccessKit-schema-compatible native accessibility tree bridge (`--a11y-tree`).
//!
//! Solves GPUI's upstream accessibility gap: projects a single semantic [`UiTreeNode`]
//! into a flat, diffable [`A11yTreeUpdate`] (matching AccessKit's `TreeUpdate` contract
//! for Windows UIA, macOS NSAccessibility, and Linux AT-SPI2) so one semantic tree feeds
//! BOTH headless AI agents (`--tree`) AND OS screen readers / UI Automation.

use crate::headless_eyes::UiTreeNode;
use crate::live_data::LiveShellData;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Stable numeric node identifier compatible with AccessKit `NodeId(u64)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct A11yNodeId(pub u64);

/// Standard accessibility roles aligned with AccessKit / Win32 UIA / ARIA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum A11yRole {
    Window,
    TabList,
    Tab,
    Navigation,
    List,
    ListItem,
    Button,
    Region,
    Alert,
    TextInput,
    Status,
    Document,
    GenericContainer,
}

/// Supported accessibility actions aligned with AccessKit `Action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum A11yAction {
    Click,
    Focus,
    ScrollIntoView,
}

/// Single flattened accessibility node ready for OS bridge dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct A11yNode {
    pub id: A11yNodeId,
    pub automation_id: String,
    pub role: A11yRole,
    pub label: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<A11yNodeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<A11yAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_command: Option<String>,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub disabled: bool,
}

/// AccessKit-compatible incremental or full tree update payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct A11yTreeUpdate {
    pub root_id: A11yNodeId,
    pub focus_id: A11yNodeId,
    pub total_nodes: usize,
    pub is_incremental: bool,
    pub nodes: Vec<A11yNode>,
}

fn fnv1a_node_id(automation_id: &str) -> A11yNodeId {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in automation_id.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    A11yNodeId(hash.max(1))
}

fn map_role(role: &str) -> A11yRole {
    match role {
        "window" => A11yRole::Window,
        "tablist" => A11yRole::TabList,
        "tab" => A11yRole::Tab,
        "navigation" => A11yRole::Navigation,
        "list" => A11yRole::List,
        "listitem" => A11yRole::ListItem,
        "button" => A11yRole::Button,
        "region" => A11yRole::Region,
        "alert" => A11yRole::Alert,
        "textbox" | "input" => A11yRole::TextInput,
        "status" => A11yRole::Status,
        "document" => A11yRole::Document,
        _ => A11yRole::GenericContainer,
    }
}

fn flatten_node(
    node: &UiTreeNode,
    out: &mut Vec<A11yNode>,
    focus_id: &mut Option<A11yNodeId>,
) -> A11yNodeId {
    let id = fnv1a_node_id(&node.id);
    let mut child_ids = Vec::with_capacity(node.children.len());
    for child in &node.children {
        child_ids.push(flatten_node(child, out, focus_id));
    }
    let selected = node.state.as_deref() == Some("selected")
        || node.state.as_deref() == Some("active");
    if selected && focus_id.is_none() {
        *focus_id = Some(id);
    }
    let mut actions = Vec::new();
    if node.action.is_some() {
        actions.push(A11yAction::Click);
        actions.push(A11yAction::Focus);
    }
    out.push(A11yNode {
        id,
        automation_id: node.id.clone(),
        role: map_role(&node.role),
        label: node.label.clone(),
        children: child_ids,
        actions,
        action_command: node.action.clone(),
        selected,
        disabled: node.state.as_deref() == Some("disabled"),
    });
    id
}

/// Projects a full [`UiTreeNode`] hierarchy into a flat AccessKit-compatible [`A11yTreeUpdate`].
pub fn project_ui_tree(root: &UiTreeNode) -> A11yTreeUpdate {
    let mut nodes = Vec::new();
    let mut focus = None;
    let root_id = flatten_node(root, &mut nodes, &mut focus);
    let total_nodes = nodes.len();
    A11yTreeUpdate {
        root_id,
        focus_id: focus.unwrap_or(root_id),
        total_nodes,
        is_incremental: false,
        nodes,
    }
}

/// Stateful bridge that computes minimal incremental [`A11yTreeUpdate`] diffs across frames.
#[derive(Debug, Default)]
pub struct A11yTreeBridge {
    last_nodes: HashMap<A11yNodeId, A11yNode>,
}

impl A11yTreeBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn diff_update(&mut self, root: &UiTreeNode) -> A11yTreeUpdate {
        let full = project_ui_tree(root);
        if self.last_nodes.is_empty() {
            for n in &full.nodes {
                self.last_nodes.insert(n.id, n.clone());
            }
            return full;
        }

        let mut changed = Vec::new();
        let mut next_map = HashMap::with_capacity(full.nodes.len());
        for n in full.nodes {
            if self.last_nodes.get(&n.id) != Some(&n) {
                changed.push(n.clone());
            }
            next_map.insert(n.id, n);
        }
        self.last_nodes = next_map;

        A11yTreeUpdate {
            root_id: full.root_id,
            focus_id: full.focus_id,
            total_nodes: self.last_nodes.len(),
            is_incremental: true,
            nodes: changed,
        }
    }

    /// Routes an incoming OS accessibility `ActionRequest::Click(node_id)` back to the
    /// underlying Nexa semantic command string (e.g., `"mail:surface:calendar"`).
    pub fn resolve_action(&self, node_id: A11yNodeId) -> Option<&str> {
        self.last_nodes
            .get(&node_id)
            .and_then(|n| n.action_command.as_deref())
    }
}

/// Builds a semantic [`UiTreeNode`] for ANY Nexa flagship app backed by [`LiveShellData`].
pub fn dump_live_shell_tree(app_title: &str, data: &LiveShellData) -> UiTreeNode {
    let mut actions_node = UiTreeNode::new("shell.actions", "tablist", "Shell Actions");
    for act in &data.actions {
        actions_node = actions_node.with_child(
            UiTreeNode::new(format!("action.{}", act.id), "button", &act.label)
                .with_action(act.id.clone()),
        );
    }

    let mut rows_node = UiTreeNode::new("shell.rows", "list", format!("Rows ({})", data.rows.len()));
    for (idx, row) in data.rows.iter().take(64).enumerate() {
        let mut item = UiTreeNode::new(
            format!("row.{idx}"),
            "listitem",
            format!("{} | {} | {}", row.key, row.label, row.value),
        )
        .with_action(format!("select-row:{idx}"));
        if data.selected_row == Some(idx) {
            item = item.with_state("selected");
        }
        rows_node = rows_node.with_child(item);
    }

    let status_node = UiTreeNode::new("shell.status", "status", &data.status_badge);

    UiTreeNode::new(
        "shell.root",
        "window",
        format!("{app_title} — {}", data.header_subtitle),
    )
    .with_child(actions_node)
    .with_child(rows_node)
    .with_child(status_node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless_eyes::dump_mail_tree;
    use crate::mail_suite::MailSuiteViewModel;

    #[test]
    fn projects_mail_tree_and_computes_minimal_incremental_diff() {
        let mut vm = MailSuiteViewModel::default();
        let tree1 = dump_mail_tree(&vm);
        let mut bridge = A11yTreeBridge::new();

        let full = bridge.diff_update(&tree1);
        assert!(!full.is_incremental);
        assert!(full.total_nodes >= 4);
        assert_eq!(full.nodes.len(), full.total_nodes);

        // Identical frame -> 0 dirty nodes!
        let noop = bridge.diff_update(&tree1);
        assert!(noop.is_incremental);
        assert!(noop.nodes.is_empty());

        // Mutate surface -> only changed nodes emitted.
        let _ = vm.apply_action("mail:surface:calendar");
        let tree2 = dump_mail_tree(&vm);
        let delta = bridge.diff_update(&tree2);
        assert!(delta.is_incremental);
        assert!(!delta.nodes.is_empty());
        assert!(delta.nodes.len() <= delta.total_nodes);
    }
}
