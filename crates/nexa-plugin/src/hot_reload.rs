//! Zero-compile hot-reloading declarative plugin manifests (`--plugin-hot`).
//!
//! Inspired by `opencode-rune`'s Tier 1 `plugins/*` layer: lightweight panels, commands,
//! and keybindings live in declarative `plugin.json` manifests that reload in `< 1 ms`
//! whenever their `mtime` changes without touching `rustc`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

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

/// Snapshot returned by [`HotPluginWatcher::snapshot`] for lock-free UI/CLI inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotPluginSnapshot {
    pub root: String,
    pub generation: u64,
    pub reload_events: u64,
    pub manifests: Vec<HotPluginManifest>,
}

/// Live background file watcher for `--plugin-hot` mode.
///
/// Performs an initial synchronous scan on [`HotPluginWatcher::start`] and then polls
/// `plugins/*/plugin.json` on a dedicated daemon thread until dropped or stopped.
pub struct HotPluginWatcher {
    registry: Arc<RwLock<HotPluginRegistry>>,
    stop_flag: Arc<AtomicBool>,
    reload_events: Arc<AtomicU64>,
    handle: Option<JoinHandle<()>>,
}

impl HotPluginWatcher {
    pub fn start(root: impl Into<PathBuf>, poll_interval: Duration) -> Self {
        let mut reg = HotPluginRegistry::new(root);
        let initial = reg.reload_if_changed();
        let initial_events = if initial.is_empty() { 0 } else { 1 };

        let registry = Arc::new(RwLock::new(reg));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let reload_events = Arc::new(AtomicU64::new(initial_events));

        let reg_bg = Arc::clone(&registry);
        let stop_bg = Arc::clone(&stop_flag);
        let events_bg = Arc::clone(&reload_events);
        let interval = poll_interval.max(Duration::from_millis(10));

        let handle = thread::Builder::new()
            .name("nexa-plugin-hot".to_string())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    thread::sleep(interval);
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(mut guard) = reg_bg.write() {
                        let changed = guard.reload_if_changed();
                        if !changed.is_empty() {
                            events_bg.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            })
            .ok();

        Self {
            registry,
            stop_flag,
            reload_events,
            handle,
        }
    }

    pub fn generation(&self) -> u64 {
        self.registry
            .read()
            .map(|r| r.generation())
            .unwrap_or(0)
    }

    pub fn reload_events(&self) -> u64 {
        self.reload_events.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> HotPluginSnapshot {
        match self.registry.read() {
            Ok(reg) => HotPluginSnapshot {
                root: reg.root().to_string_lossy().into_owned(),
                generation: reg.generation(),
                reload_events: self.reload_events.load(Ordering::Relaxed),
                manifests: reg.manifests().into_iter().cloned().collect(),
            },
            Err(_) => HotPluginSnapshot {
                root: String::new(),
                generation: 0,
                reload_events: self.reload_events.load(Ordering::Relaxed),
                manifests: Vec::new(),
            },
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for HotPluginWatcher {
    fn drop(&mut self) {
        self.stop();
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

    #[test]
    fn hot_plugin_watcher_auto_reloads_on_live_disk_edit() {
        let dir = std::env::temp_dir().join(format!(
            "nexa_hot_plugin_watcher_{}",
            std::process::id()
        ));
        let plugin_dir = dir.join("live-triage");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&plugin_dir).expect("mkdir");

        let manifest_path = plugin_dir.join("plugin.json");
        fs::write(
            &manifest_path,
            r#"{"id":"live-triage","name":"Live Triage","version":"1.0.0","commands":[],"panels":[]}"#,
        )
        .expect("write v1");

        let mut watcher = HotPluginWatcher::start(&dir, Duration::from_millis(15));
        assert_eq!(watcher.generation(), 1);
        assert_eq!(watcher.reload_events(), 1);

        thread::sleep(Duration::from_millis(25));
        fs::write(
            &manifest_path,
            r#"{"id":"live-triage","name":"Live Triage","version":"2.0.0","commands":[{"id":"c1","label":"One","action":"mail:tray-trim"}],"panels":[]}"#,
        )
        .expect("write v2");

        let mut reloaded = false;
        for _ in 0..30 {
            if watcher.generation() >= 2 {
                reloaded = true;
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        assert!(reloaded, "background watcher must detect live plugin.json edit");
        let snap = watcher.snapshot();
        assert_eq!(snap.manifests.len(), 1);
        assert_eq!(snap.manifests[0].version, "2.0.0");
        assert_eq!(snap.manifests[0].commands.len(), 1);

        watcher.stop();
        let _ = fs::remove_dir_all(&dir);
    }
}
