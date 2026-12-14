//! Zero-compile hot-reloading declarative plugin manifests (`--plugin-hot`).
//!
//! Inspired by `opencode-rune`'s Tier 1 `plugins/*` layer: lightweight panels, commands,
//! and keybindings live in declarative `plugin.json` manifests that reload in `< 1 ms`
//! whenever their `mtime` changes without touching `rustc`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotCommandSpec {
    pub id: String,
    pub label: String,
    pub action: String,
    #[serde(default)]
    pub shortcut: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotPanelSpec {
    pub id: String,
    pub title: String,
    pub placement: String,
    pub badge: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotPluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub commands: Vec<HotCommandSpec>,
    #[serde(default)]
    pub panels: Vec<HotPanelSpec>,
}

#[derive(Debug, Clone)]
struct LoadedPluginEntry {
    path: PathBuf,
    modified: Option<SystemTime>,
    manifest: HotPluginManifest,
}

/// Watches a `plugins/` root directory and hot-reloads `*/plugin.json` on change.
#[derive(Debug, Default)]
pub struct HotPluginRegistry {
    root: PathBuf,
    entries: HashMap<String, LoadedPluginEntry>,
    reload_generation: u64,
}

impl HotPluginRegistry {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            entries: HashMap::new(),
            reload_generation: 0,
        }
    }

    /// Scans `root/*/plugin.json` and reloads any newly added or modified manifests.
    /// Returns the list of plugin IDs reloaded during this pass.
    pub fn reload_if_changed(&mut self) -> Vec<String> {
        let mut reloaded = Vec::new();
        let Ok(read_dir) = fs::read_dir(&self.root) else {
            return reloaded;
        };

        for entry in read_dir.flatten() {
            let manifest_path = entry.path().join("plugin.json");
            if !manifest_path.is_file() {
                continue;
            }
            let modified = fs::metadata(&manifest_path)
                .ok()
                .and_then(|m| m.modified().ok());

            let already_fresh = self
                .entries
                .values()
                .any(|e| e.path == manifest_path && e.modified == modified);
            if already_fresh {
                continue;
            }

            if let Ok(raw) = fs::read_to_string(&manifest_path) {
                if let Ok(manifest) = serde_json::from_str::<HotPluginManifest>(&raw) {
                    let id = manifest.id.clone();
                    self.entries.insert(
                        id.clone(),
                        LoadedPluginEntry {
                            path: manifest_path,
                            modified,
                            manifest,
                        },
                    );
                    reloaded.push(id);
                }
            }
        }

        if !reloaded.is_empty() {
            self.reload_generation += 1;
            reloaded.sort();
        }
        reloaded
    }

    pub fn generation(&self) -> u64 {
        self.reload_generation
    }

    pub fn manifests(&self) -> Vec<&HotPluginManifest> {
        let mut list: Vec<&HotPluginManifest> =
            self.entries.values().map(|e| &e.manifest).collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }

    pub fn all_commands(&self) -> Vec<&HotCommandSpec> {
        let mut cmds = Vec::new();
        for m in self.manifests() {
            cmds.extend(m.commands.iter());
        }
        cmds
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hot_plugin_registry_loads_and_reloads_on_manifest_change() {
        let dir = std::env::temp_dir().join(format!(
            "nexa_hot_plugin_test_{}",
            std::process::id()
        ));
        let plugin_dir = dir.join("quick-triage");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&plugin_dir).expect("mkdir");

        let manifest_path = plugin_dir.join("plugin.json");
        let v1 = r#"{
            "id": "quick-triage",
            "name": "Quick Triage",
            "version": "1.0.0",
            "commands": [{"id": "triage.snooze", "label": "Snooze Selected", "action": "mail:snooze-selected", "shortcut": "z"}],
            "panels": []
        }"#;
        fs::write(&manifest_path, v1).expect("write v1");

        let mut reg = HotPluginRegistry::new(&dir);
        let first = reg.reload_if_changed();
        assert_eq!(first, vec!["quick-triage"]);
        assert_eq!(reg.generation(), 1);
        assert_eq!(reg.all_commands().len(), 1);

        // No change -> 0 reloads.
        assert!(reg.reload_if_changed().is_empty());
        assert_eq!(reg.generation(), 1);

        // Touch with updated content (sleep 15ms to guarantee mtime tick on coarse filesystems).
        std::thread::sleep(std::time::Duration::from_millis(15));
        let v2 = r#"{
            "id": "quick-triage",
            "name": "Quick Triage",
            "version": "1.1.0",
            "commands": [
                {"id": "triage.snooze", "label": "Snooze Selected", "action": "mail:snooze-selected", "shortcut": "z"},
                {"id": "triage.trim", "label": "Trim to Tray", "action": "mail:tray-trim", "shortcut": "t"}
            ],
            "panels": []
        }"#;
        fs::write(&manifest_path, v2).expect("write v2");

        let second = reg.reload_if_changed();
        assert_eq!(second, vec!["quick-triage"]);
        assert_eq!(reg.generation(), 2);
        assert_eq!(reg.all_commands().len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }
}
