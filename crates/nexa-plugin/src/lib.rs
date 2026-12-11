use std::collections::{HashMap, HashSet};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginRuntimeKind {
    /// Compiled Rust native module linked into host.
    RustNative,
    /// JavaScript/TypeScript extension running inside gpui-shell (QuickJS).
    GpuiShellJs,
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
}

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("plugin `{0}` is already installed")]
    AlreadyInstalled(String),
    #[error("plugin `{0}` not found")]
    NotFound(String),
    #[error("capability denied for plugin `{plugin_id}`: {capability:?}")]
    CapabilityDenied {
        plugin_id: String,
        capability: Capability,
    },
}

/// Multi-plugin manager providing isolation, capability gating, and Dock panel bridging.
#[derive(Default)]
pub struct MultiPluginManager {
    plugins: RwLock<HashMap<String, LoadedPlugin>>,
}

impl MultiPluginManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn install(
        &self,
        manifest: PluginManifest,
        initial_grants: Vec<Capability>,
    ) -> Result<(), PluginError> {
        let mut map = self.plugins.write().expect("plugin lock poisoned");
        if map.contains_key(&manifest.id) {
            return Err(PluginError::AlreadyInstalled(manifest.id));
        }
        let granted_capabilities: HashSet<Capability> = initial_grants.into_iter().collect();
        map.insert(
            manifest.id.clone(),
            LoadedPlugin {
                manifest,
                state: PluginState::Installed,
                granted_capabilities,
            },
        );
        Ok(())
    }

    pub fn activate(&self, plugin_id: &str) -> Result<(), PluginError> {
        let mut map = self.plugins.write().expect("plugin lock poisoned");
        let plugin = map
            .get_mut(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;
        plugin.state = PluginState::Active;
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
        plugin.granted_capabilities.insert(capability);
        Ok(())
    }

    pub fn check_capability(
        &self,
        plugin_id: &str,
        capability: &Capability,
    ) -> Result<(), PluginError> {
        let map = self.plugins.read().expect("plugin lock poisoned");
        let plugin = map
            .get(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;
        if plugin.state == PluginState::Active && plugin.granted_capabilities.contains(capability) {
            Ok(())
        } else {
            Err(PluginError::CapabilityDenied {
                plugin_id: plugin_id.to_string(),
                capability: capability.clone(),
            })
        }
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
