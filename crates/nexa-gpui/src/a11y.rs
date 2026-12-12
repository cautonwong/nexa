//! Accessibility Tree, Keyboard `FocusRing` Navigator (`Tab`/`Shift-Tab`), and A11y Audit Gate.
//!
//! Aligned with Zed GPUI's accessibility architecture (`gpui/docs/src/app/accessibility.md`):
//! - Every interactive control declares an `A11yRole`, human-readable label, and `tab_stop`
//! - `FocusRing` provides deterministic `Tab` / `Shift-Tab` traversal skipping disabled/hidden nodes
//! - `A11yPreferences` tracks `reduced_motion`, `high_contrast`, and `text_scale`
//! - `audit_a11y_tree` enforces CI-verifiable accessibility invariants (no duplicate IDs,
//!   no unlabeled interactive controls, valid focus target)

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum A11yRole {
    Window,
    Region,
    Button,
    TextInput,
    Tab,
    Table,
    Row,
    MenuItem,
    Dialog,
    Alert,
}

impl A11yRole {
    pub fn is_interactive(self) -> bool {
        matches!(
            self,
            Self::Button | Self::TextInput | Self::Tab | Self::MenuItem
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct A11yNode {
    pub id: String,
    pub role: A11yRole,
    pub label: String,
    pub tab_stop: bool,
    pub disabled: bool,
    pub hidden: bool,
    pub value: Option<String>,
    pub expanded: Option<bool>,
}

impl A11yNode {
    pub fn interactive(id: impl Into<String>, role: A11yRole, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            role,
            label: label.into(),
            tab_stop: true,
            disabled: false,
            hidden: false,
            value: None,
            expanded: None,
        }
    }

    pub fn is_focusable(&self) -> bool {
        self.tab_stop && !self.disabled && !self.hidden
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A11yPreferences {
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub text_scale: f32,
}

impl Default for A11yPreferences {
    fn default() -> Self {
        Self {
            reduced_motion: false,
            high_contrast: false,
            text_scale: 1.0,
        }
    }
}

impl A11yPreferences {
    pub fn set_text_scale(&mut self, scale: f32) {
        self.text_scale = scale.clamp(0.75, 2.0);
    }

    /// Returns effective animation duration in ms (0 ms when `reduced_motion` is active).
    pub fn effective_duration_ms(&self, nominal_ms: u32) -> u32 {
        if self.reduced_motion {
            0
        } else {
            nominal_ms
        }
    }
}

/// Deterministic keyboard focus ring (`Tab` / `Shift-Tab`) over an accessibility node list.
#[derive(Debug, Clone, Default)]
pub struct FocusRing {
    nodes: Vec<A11yNode>,
    focused_id: Option<String>,
}

impl FocusRing {
    pub fn new(nodes: Vec<A11yNode>) -> Self {
        let focused_id = nodes.iter().find(|n| n.is_focusable()).map(|n| n.id.clone());
        Self { nodes, focused_id }
    }

    pub fn nodes(&self) -> &[A11yNode] {
        &self.nodes
    }

    pub fn focused_id(&self) -> Option<&str> {
        self.focused_id.as_deref()
    }

    pub fn focus(&mut self, id: &str) -> bool {
        if self.nodes.iter().any(|n| n.id == id && n.is_focusable()) {
            self.focused_id = Some(id.to_string());
            true
        } else {
            false
        }
    }

    /// Moves keyboard focus forward (`Tab`), wrapping around and skipping disabled/hidden controls.
    pub fn focus_next(&mut self) -> Option<&str> {
        let focusable: Vec<&str> = self
            .nodes
            .iter()
            .filter(|n| n.is_focusable())
            .map(|n| n.id.as_str())
            .collect();
        if focusable.is_empty() {
            self.focused_id = None;
            return None;
        }
        let next_idx = match self.focused_id.as_deref() {
            Some(cur) => focusable
                .iter()
                .position(|&id| id == cur)
                .map(|i| (i + 1) % focusable.len())
                .unwrap_or(0),
            None => 0,
        };
        self.focused_id = Some(focusable[next_idx].to_string());
        self.focused_id.as_deref()
    }

    /// Moves keyboard focus backward (`Shift-Tab`), wrapping around cleanly.
    pub fn focus_prev(&mut self) -> Option<&str> {
        let focusable: Vec<&str> = self
            .nodes
            .iter()
            .filter(|n| n.is_focusable())
            .map(|n| n.id.as_str())
            .collect();
        if focusable.is_empty() {
            self.focused_id = None;
            return None;
        }
        let prev_idx = match self.focused_id.as_deref() {
            Some(cur) => focusable
                .iter()
                .position(|&id| id == cur)
                .map(|i| if i == 0 { focusable.len() - 1 } else { i - 1 })
                .unwrap_or(0),
            None => focusable.len() - 1,
        };
        self.focused_id = Some(focusable[prev_idx].to_string());
        self.focused_id.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum A11yViolation {
    DuplicateNodeId(String),
    MissingLabel { id: String, role: A11yRole },
    UnreachableInteractiveControl { id: String, role: A11yRole },
}

/// Audits an accessibility tree for CI quality gates.
pub fn audit_a11y_tree(nodes: &[A11yNode]) -> Result<(), Vec<A11yViolation>> {
    let mut seen = HashSet::new();
    let mut violations = Vec::new();

    for node in nodes {
        if !seen.insert(node.id.as_str()) {
            violations.push(A11yViolation::DuplicateNodeId(node.id.clone()));
        }
        if node.role.is_interactive() && node.label.trim().is_empty() {
            violations.push(A11yViolation::MissingLabel {
                id: node.id.clone(),
                role: node.role,
            });
        }
        if node.role.is_interactive() && !node.disabled && !node.hidden && !node.tab_stop {
            violations.push(A11yViolation::UnreachableInteractiveControl {
                id: node.id.clone(),
                role: node.role,
            });
        }
    }

    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_ring_cycles_tab_and_shift_tab_skipping_disabled_and_audits_tree() {
        let mut disabled_btn = A11yNode::interactive("btn-delete", A11yRole::Button, "Delete");
        disabled_btn.disabled = true;

        let nodes = vec![
            A11yNode::interactive("cmd-palette", A11yRole::Button, "Open Command Palette"),
            disabled_btn,
            A11yNode::interactive("search-input", A11yRole::TextInput, "Filter rows"),
            A11yNode::interactive("tab-overview", A11yRole::Tab, "Overview"),
        ];
        assert!(audit_a11y_tree(&nodes).is_ok());

        let mut ring = FocusRing::new(nodes);
        assert_eq!(ring.focused_id(), Some("cmd-palette"));
        assert_eq!(ring.focus_next(), Some("search-input")); // skipped disabled btn-delete
        assert_eq!(ring.focus_next(), Some("tab-overview"));
        assert_eq!(ring.focus_next(), Some("cmd-palette")); // wrap around
        assert_eq!(ring.focus_prev(), Some("tab-overview")); // Shift-Tab wrap back
        assert!(!ring.focus("btn-delete")); // cannot focus disabled control

        // Preferences: reduced_motion zeroes durations, text_scale clamps
        let mut prefs = A11yPreferences::default();
        assert_eq!(prefs.effective_duration_ms(180), 180);
        prefs.reduced_motion = true;
        assert_eq!(prefs.effective_duration_ms(180), 0);
        prefs.set_text_scale(3.5);
        assert!((prefs.text_scale - 2.0).abs() < 1e-6);

        // Audit catches missing label and duplicate ID
        let bad = vec![
            A11yNode::interactive("dup", A11yRole::Button, "   "),
            A11yNode::interactive("dup", A11yRole::Button, "Valid"),
        ];
        let errs = audit_a11y_tree(&bad).unwrap_err();
        assert!(errs.iter().any(|e| matches!(e, A11yViolation::MissingLabel { .. })));
        assert!(errs.iter().any(|e| matches!(e, A11yViolation::DuplicateNodeId(_))));
    }
}
