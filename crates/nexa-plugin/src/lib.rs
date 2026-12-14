#![forbid(unsafe_code)]
pub mod hot_reload;
pub use hot_reload::{HotCommandSpec, HotPanelSpec, HotPluginManifest, HotPluginRegistry, HotPluginSnapshot, HotPluginWatcher};
pub mod packaging;
pub mod trust;
pub use trust::{PluginRevocationList, PluginSignature, PublisherKeyring, diff_capability_escalation, hmac_sha256, hmac_sha256_hex, verify_hmac_sha256_hex};
pub use packaging::{InstalledPluginIndex, PluginPackageManifest, REQUIRED_WIT_CONTRACT, install_plugin_package, is_semver_compatible, list_installed_plugins, pack_plugin, parse_semver, sha256_bytes_hex, uninstall_plugin_package, verify_plugin_package};
pub mod process_host;
pub mod wasm_host;
pub mod protocol_plugin;
pub use protocol_plugin::{LoadedProtocolPlugin, PROTOCOL_WIT_CONTRACT, ProtocolPluginError, ProtocolPluginManifest, WasmProtocolRegistry};
pub use process_host::ProcessPluginHost;
pub use wasm_host::{PureRustWasmExecutor, WasmComponentDescriptor, WasmComponentExecutor, WasmHostError, WasmSandboxPolicy, validate_wasm_component};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::RwLock;

use nexa_workspace::{DockPlacement, PanelDescriptor, PanelRegistry, WorkspaceManager};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginRuntimeKind {
    /// Compiled Rust native module linked into host.
    RustNative,
    /// JavaScript/TypeScript extension running inside gpui-shell (QuickJS).
    GpuiShellJs,
    /// Isolated out-of-process JSON-RPC extension over stdio.
    OutOfProcessRpc,
    /// Sandboxed WASI / WIT WASM Component plugin.
    WasmComponent,
}

/// Capability-gated permissions inspired by gpui-shell's least-privilege model.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "capability", rename_all = "kebab-case")]
pub enum Capability {
    FsRead { scope: String },
    FsWrite { scope: String },
    HttpFetch { allowed_hosts: Vec<String> },
    ClipboardRead,
    ClipboardWrite,
    ProcessSpawn { command: String },
    CommandInvoke { prefix: String },
    DockPanelMount,
    WebViewEmbed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub runtime: PluginRuntimeKind,
    pub entrypoint: String,
    pub requested_capabilities: Vec<Capability>,
    pub contributed_panels: Vec<String>,
    pub contributed_commands: Vec<String>,
}

impl PluginManifest {
    pub fn validate(&self) -> Result<(), PluginError> {
        if self.id.trim().is_empty()
            || self.name.trim().is_empty()
            || self.version.trim().is_empty()
            || self.entrypoint.trim().is_empty()
        {
            return Err(PluginError::InvalidManifest(
                "id, name, version, and entrypoint must be non-empty".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginState {
    Installed,
    Active,
    Disabled,
    Faulted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub state: PluginState,
    pub granted_capabilities: HashSet<Capability>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub plugin_id: String,
    pub action: String,
    pub allowed: bool,
    pub detail: String,
}

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("plugin `{0}` is already installed")]
    AlreadyInstalled(String),
    #[error("plugin `{0}` not found")]
    NotFound(String),
    #[error("invalid plugin manifest: {0}")]
    InvalidManifest(String),
    #[error("capability denied for plugin `{plugin_id}`: {capability:?}")]
    CapabilityDenied {
        plugin_id: String,
        capability: Capability,
    },
}

/// Multi-plugin manager providing disk discovery, capability gating, audit logging,
/// fault isolation, and Dock panel bridging.
#[derive(Default)]
pub struct MultiPluginManager {
    plugins: RwLock<HashMap<String, LoadedPlugin>>,
    audit: RwLock<Vec<AuditEntry>>,
}

impl MultiPluginManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn record_audit(&self, plugin_id: &str, action: &str, allowed: bool, detail: impl Into<String>) {
        self.audit
            .write()
            .expect("audit lock poisoned")
            .push(AuditEntry {
                plugin_id: plugin_id.to_string(),
                action: action.to_string(),
                allowed,
                detail: detail.into(),
            });
    }

    pub fn install(
        &self,
        manifest: PluginManifest,
        initial_grants: Vec<Capability>,
    ) -> Result<(), PluginError> {
        manifest.validate()?;
        let mut map = self.plugins.write().expect("plugin lock poisoned");
        if map.contains_key(&manifest.id) {
            return Err(PluginError::AlreadyInstalled(manifest.id));
        }
        let id = manifest.id.clone();
        let granted_capabilities: HashSet<Capability> = initial_grants.into_iter().collect();
        map.insert(
            id.clone(),
            LoadedPlugin {
                manifest,
                state: PluginState::Installed,
                granted_capabilities,
                last_error: None,
            },
        );
        drop(map);
        self.record_audit(&id, "install", true, "plugin installed");
        Ok(())
    }

    /// Scans `plugins_root` for `<subdir>/plugin.manifest.json` files and installs each
    /// discovered plugin with zero default grants (least-privilege).
    pub fn discover_from_dir(&self, plugins_root: &Path) -> anyhow::Result<Vec<String>> {
        if !plugins_root.exists() {
            return Ok(Vec::new());
        }
        let mut discovered = Vec::new();
        for entry in fs::read_dir(plugins_root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let manifest_path = entry.path().join("plugin.manifest.json");
            if !manifest_path.exists() {
                continue;
            }
            let raw = fs::read_to_string(&manifest_path)?;
            let manifest: PluginManifest = serde_json::from_str(&raw)?;
            let id = manifest.id.clone();
            self.install(manifest, Vec::new())?;
            discovered.push(id);
        }
        discovered.sort();
        Ok(discovered)
    }

    pub fn activate(&self, plugin_id: &str) -> Result<(), PluginError> {
        let mut map = self.plugins.write().expect("plugin lock poisoned");
        let plugin = map
            .get_mut(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;
        plugin.state = PluginState::Active;
        plugin.last_error = None;
        drop(map);
        self.record_audit(plugin_id, "activate", true, "plugin activated");
        Ok(())
    }

    pub fn disable(&self, plugin_id: &str) -> Result<(), PluginError> {
        let mut map = self.plugins.write().expect("plugin lock poisoned");
        let plugin = map
            .get_mut(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;
        plugin.state = PluginState::Disabled;
        drop(map);
        self.record_audit(plugin_id, "disable", true, "plugin disabled");
        Ok(())
    }

    /// Isolates a misbehaving plugin into `Faulted` state without crashing the host.
    pub fn mark_faulted(&self, plugin_id: &str, reason: impl Into<String>) -> Result<(), PluginError> {
        let reason = reason.into();
        let mut map = self.plugins.write().expect("plugin lock poisoned");
        let plugin = map
            .get_mut(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;
        plugin.state = PluginState::Faulted;
        plugin.last_error = Some(reason.clone());
        drop(map);
        self.record_audit(plugin_id, "fault", false, reason);
        Ok(())
    }

    pub fn grant_capability(
        &self,
        plugin_id: &str,
        capability: Capability,
    ) -> Result<(), PluginError> {
        let mut map = self.plugins.write().expect("plugin lock poisoned");
        let plugin = map
            .get_mut(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;
        plugin.granted_capabilities.insert(capability.clone());
        drop(map);
        self.record_audit(plugin_id, "grant", true, format!("{capability:?}"));
        Ok(())
    }

    pub fn revoke_capability(
        &self,
        plugin_id: &str,
        capability: &Capability,
    ) -> Result<(), PluginError> {
        let mut map = self.plugins.write().expect("plugin lock poisoned");
        let plugin = map
            .get_mut(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;
        plugin.granted_capabilities.remove(capability);
        drop(map);
        self.record_audit(plugin_id, "revoke", true, format!("{capability:?}"));
        Ok(())
    }

    pub fn check_capability(
        &self,
        plugin_id: &str,
        capability: &Capability,
    ) -> Result<(), PluginError> {
        let allowed = {
            let map = self.plugins.read().expect("plugin lock poisoned");
            let plugin = map
                .get(plugin_id)
                .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;
            plugin.state == PluginState::Active && plugin.granted_capabilities.contains(capability)
        };
        self.record_audit(plugin_id, "check", allowed, format!("{capability:?}"));
        if allowed {
            Ok(())
        } else {
            Err(PluginError::CapabilityDenied {
                plugin_id: plugin_id.to_string(),
                capability: capability.clone(),
            })
        }
    }

    pub fn get(&self, plugin_id: &str) -> Option<LoadedPlugin> {
        self.plugins
            .read()
            .expect("plugin lock poisoned")
            .get(plugin_id)
            .cloned()
    }

    pub fn list(&self) -> Vec<LoadedPlugin> {
        let mut list: Vec<_> = self
            .plugins
            .read()
            .expect("plugin lock poisoned")
            .values()
            .cloned()
            .collect();
        list.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        list
    }

    pub fn audit_log(&self) -> Vec<AuditEntry> {
        self.audit.read().expect("audit lock poisoned").clone()
    }
}

/// Bridges active plugins (including `gpui-shell` JS panels) into the host Dock workspace.
pub struct DockPanelBridge;

impl DockPanelBridge {
    pub fn mount_plugin_panels(
        manager: &MultiPluginManager,
        plugin_id: &str,
        panels: &PanelRegistry,
        workspace: &WorkspaceManager,
        placement: DockPlacement,
    ) -> Result<Vec<String>, PluginError> {
        manager.check_capability(plugin_id, &Capability::DockPanelMount)?;
        let plugin = manager
            .get(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;

        let mut mounted = Vec::new();
        for panel_id in &plugin.manifest.contributed_panels {
            let scoped_id = format!("plugin:{plugin_id}:{panel_id}");
            panels.register(PanelDescriptor {
                id: scoped_id.clone(),
                title: format!("{} ({})", panel_id, plugin.manifest.name),
                icon: "puzzle".into(),
                default_placement: placement,
                closable: true,
            });
            workspace.open_panel(scoped_id.clone(), placement);
            mounted.push(scoped_id);
        }
        Ok(mounted)
    }

    pub fn unmount_plugin_panels(
        manager: &MultiPluginManager,
        plugin_id: &str,
        workspace: &WorkspaceManager,
    ) -> Result<usize, PluginError> {
        let plugin = manager
            .get(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;
        let mut removed = 0;
        for panel_id in &plugin.manifest.contributed_panels {
            let scoped_id = format!("plugin:{plugin_id}:{panel_id}");
            if workspace.close_panel(&scoped_id) {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_core::AppArchetype;

    #[test]
    fn capability_sandbox_blocks_ungranted_and_allows_granted() {
        let mgr = MultiPluginManager::new();
        let manifest = PluginManifest {
            id: "com.nexa.sample-js".into(),
            name: "Sample JS Panel".into(),
            version: "0.1.0".into(),
            runtime: PluginRuntimeKind::GpuiShellJs,
            entrypoint: "dist/index.js".into(),
            requested_capabilities: vec![Capability::DockPanelMount, Capability::ClipboardRead],
            contributed_panels: vec!["sample-panel".into()],
            contributed_commands: vec!["sample.hello".into()],
        };
        mgr.install(manifest, vec![Capability::DockPanelMount])
            .unwrap();
        mgr.activate("com.nexa.sample-js").unwrap();

        assert!(mgr
            .check_capability("com.nexa.sample-js", &Capability::DockPanelMount)
            .is_ok());
        assert!(mgr
            .check_capability("com.nexa.sample-js", &Capability::ClipboardRead)
            .is_err());

        mgr.grant_capability("com.nexa.sample-js", Capability::ClipboardRead)
            .unwrap();
        assert!(mgr
            .check_capability("com.nexa.sample-js", &Capability::ClipboardRead)
            .is_ok());
        assert!(mgr.audit_log().len() >= 5);
    }

    #[test]
    fn disk_discovery_and_dock_panel_bridge_with_fault_isolation() {
        let root = std::env::temp_dir().join("nexa-plugin-discover-test");
        let plugin_dir = root.join("clock-widget");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&plugin_dir).unwrap();

        let manifest = PluginManifest {
            id: "com.nexa.clock".into(),
            name: "Clock Widget".into(),
            version: "1.0.0".into(),
            runtime: PluginRuntimeKind::GpuiShellJs,
            entrypoint: "index.js".into(),
            requested_capabilities: vec![Capability::DockPanelMount],
            contributed_panels: vec!["clock".into()],
            contributed_commands: vec![],
        };
        fs::write(
            plugin_dir.join("plugin.manifest.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let mgr = MultiPluginManager::new();
        let found = mgr.discover_from_dir(&root).unwrap();
        assert_eq!(found, vec!["com.nexa.clock".to_string()]);
        mgr.activate("com.nexa.clock").unwrap();

        let panels = PanelRegistry::new();
        let ws = WorkspaceManager::with_default_archetype(AppArchetype::Workbench);

        // Must fail before DockPanelMount is granted.
        assert!(DockPanelBridge::mount_plugin_panels(
            &mgr,
            "com.nexa.clock",
            &panels,
            &ws,
            DockPlacement::Right,
        )
        .is_err());

        mgr.grant_capability("com.nexa.clock", Capability::DockPanelMount)
            .unwrap();
        let mounted = DockPanelBridge::mount_plugin_panels(
            &mgr,
            "com.nexa.clock",
            &panels,
            &ws,
            DockPlacement::Right,
        )
        .unwrap();
        assert_eq!(mounted, vec!["plugin:com.nexa.clock:clock"]);
        assert!(ws
            .active_perspective()
            .right_dock
            .contains(&"plugin:com.nexa.clock:clock".to_string()));

        // Fault isolation blocks further capability checks and allows clean unmount.
        mgr.mark_faulted("com.nexa.clock", "script panic: division by zero")
            .unwrap();
        assert_eq!(mgr.get("com.nexa.clock").unwrap().state, PluginState::Faulted);
        assert!(mgr
            .check_capability("com.nexa.clock", &Capability::DockPanelMount)
            .is_err());

        let removed = DockPanelBridge::unmount_plugin_panels(&mgr, "com.nexa.clock", &ws).unwrap();
        assert_eq!(removed, 1);
        let _ = fs::remove_dir_all(&root);
    }
}
