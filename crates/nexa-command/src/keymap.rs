use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Precedence layer for keymap rules (`User > Plugin > Default`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ContextKeymapLayer {
    Default = 0,
    Plugin = 1,
    User = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeymapAction {
    Bind(String),
    Unbind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeymapRule {
    pub layer: ContextKeymapLayer,
    pub context: String,
    pub chord: String,
    pub action: KeymapAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeymapConflict {
    pub layer: ContextKeymapLayer,
    pub context: String,
    pub chord: String,
    pub command_a: String,
    pub command_b: String,
}

/// Deterministic context-aware keymap engine with explicit `Unbind` tombstones and conflict detection.
///
/// Resolution order:
/// 1. Walk active contexts from innermost focus to outermost (e.g. `["Editor", "Workspace", "Global"]`).
/// 2. Within a context, higher `ContextKeymapLayer` (`User > Plugin > Default`) wins; within the same layer,
///    later rules override earlier ones so `unbind` followed by `bind` in `User` works cleanly.
/// 3. An `Unbind` tombstone blocks lower layers in that context without preventing re-binding at the same layer.
#[derive(Debug, Default, Clone)]
pub struct ContextKeymap {
    rules: Vec<KeymapRule>,
}

impl ContextKeymap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind(
        &mut self,
        layer: ContextKeymapLayer,
        context: impl Into<String>,
        chord: impl Into<String>,
        command_id: impl Into<String>,
    ) {
        self.rules.push(KeymapRule {
            layer,
            context: context.into(),
            chord: normalize_chord(&chord.into()),
            action: KeymapAction::Bind(command_id.into()),
        });
    }

    pub fn unbind(
        &mut self,
        layer: ContextKeymapLayer,
        context: impl Into<String>,
        chord: impl Into<String>,
    ) {
        self.rules.push(KeymapRule {
            layer,
            context: context.into(),
            chord: normalize_chord(&chord.into()),
            action: KeymapAction::Unbind,
        });
    }

    /// Resolves `chord` against `active_contexts` ordered from innermost focus to outermost (`"Global"`).
    pub fn resolve(&self, chord: &str, active_contexts: &[&str]) -> Option<String> {
        let norm = normalize_chord(chord);
        for &ctx in active_contexts {
            let mut best_layer: Option<ContextKeymapLayer> = None;
            let mut best_action: Option<&KeymapAction> = None;
            for rule in &self.rules {
                if rule.context == ctx && rule.chord == norm {
                    match best_layer {
                        None => {
                            best_layer = Some(rule.layer);
                            best_action = Some(&rule.action);
                        }
                        Some(cur) if rule.layer >= cur => {
                            best_layer = Some(rule.layer);
                            best_action = Some(&rule.action);
                        }
                        _ => {}
                    }
                }
            }
            match best_action {
                Some(KeymapAction::Bind(cmd)) => return Some(cmd.clone()),
                Some(KeymapAction::Unbind) => continue,
                None => continue,
            }
        }
        None
    }

    /// Detects duplicate `Bind` rules targeting different commands at the exact same `(layer, context, chord)`.
    pub fn detect_conflicts(&self) -> Vec<KeymapConflict> {
        let mut seen: HashMap<(ContextKeymapLayer, String, String), String> = HashMap::new();
        let mut conflicts = Vec::new();
        for rule in &self.rules {
            let key = (rule.layer, rule.context.clone(), rule.chord.clone());
            match &rule.action {
                KeymapAction::Unbind => {
                    seen.remove(&key);
                }
                KeymapAction::Bind(cmd) => {
                    if let Some(prev) = seen.insert(key.clone(), cmd.clone()) {
                        if prev != *cmd {
                            conflicts.push(KeymapConflict {
                                layer: key.0,
                                context: key.1,
                                chord: key.2,
                                command_a: prev,
                                command_b: cmd.clone(),
                            });
                        }
                    }
                }
            }
        }
        conflicts
    }
}

fn normalize_chord(chord: &str) -> String {
    chord.trim().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_context_specificity_unbind_tombstones_and_conflicts() {
        let mut km = ContextKeymap::new();
        // Base Workspace default + Plugin Editor override
        km.bind(ContextKeymapLayer::Default, "Workspace", "Ctrl-R", "projects::OpenRecent");
        km.bind(ContextKeymapLayer::Plugin, "Editor", "Ctrl-R", "vim::Redo");

        // In Editor focus, Editor beats Workspace even if Workspace has a default
        assert_eq!(
            km.resolve("ctrl-r", &["Editor", "Workspace", "Global"]).as_deref(),
            Some("vim::Redo")
        );

        // User unbinds Workspace default Ctrl-R and rebinds it to workspace::Reload (Zed #52812 scenario)
        km.unbind(ContextKeymapLayer::User, "Workspace", "Ctrl-R");
        assert_eq!(km.resolve("Ctrl-R", &["Workspace", "Global"]), None);

        km.bind(ContextKeymapLayer::User, "Workspace", "Ctrl-R", "workspace::Reload");
        assert_eq!(
            km.resolve("Ctrl-R", &["Workspace", "Global"]).as_deref(),
            Some("workspace::Reload")
        );

        // Conflict detector catches two plugins binding the same (layer, context, chord)
        km.bind(ContextKeymapLayer::Plugin, "Editor", "Ctrl-R", "symbols::Search");
        let conflicts = km.detect_conflicts();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].command_a, "vim::Redo");
        assert_eq!(conflicts[0].command_b, "symbols::Search");
    }
}
