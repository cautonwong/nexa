#![forbid(unsafe_code)]
pub mod persistence;
pub use persistence::{MemorySettingsFs, ResilientSettingsStore, SettingsFsPort, SettingsLoadStatus, SettingsPersistenceError, VersionedSettingsEnvelope};
pub mod schema;
pub use schema::{SchemaValidationIssue, SettingConstraint, SettingsMigrator, SettingsSchemaValidator};

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingScope {
    Default,
    Workspace,
    User,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingSchema {
    pub key: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub default_value: Value,
}

/// Layered settings store (Default < Workspace < User) with JSON persistence
/// and schema metadata for automatic Settings UI generation.
#[derive(Default)]
pub struct SettingsStore {
    schemas: RwLock<BTreeMap<String, SettingSchema>>,
    defaults: RwLock<BTreeMap<String, Value>>,
    workspace: RwLock<BTreeMap<String, Value>>,
    user: RwLock<BTreeMap<String, Value>>,
}

impl SettingsStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_schema(&self, schema: SettingSchema) {
        self.defaults
            .write()
            .expect("settings lock poisoned")
            .insert(schema.key.clone(), schema.default_value.clone());
        self.schemas
            .write()
            .expect("settings lock poisoned")
            .insert(schema.key.clone(), schema);
    }

    pub fn set(&self, scope: SettingScope, key: impl Into<String>, value: Value) {
        let target = match scope {
            SettingScope::Default => &self.defaults,
            SettingScope::Workspace => &self.workspace,
            SettingScope::User => &self.user,
        };
        target
            .write()
            .expect("settings lock poisoned")
            .insert(key.into(), value);
    }

    /// Resolve effective value: User > Workspace > Default.
    pub fn get(&self, key: &str) -> Option<Value> {
        if let Some(v) = self.user.read().expect("settings lock poisoned").get(key) {
            return Some(v.clone());
        }
        if let Some(v) = self
            .workspace
            .read()
            .expect("settings lock poisoned")
            .get(key)
        {
            return Some(v.clone());
        }
        self.defaults
            .read()
            .expect("settings lock poisoned")
            .get(key)
            .cloned()
    }

    pub fn schemas(&self) -> Vec<SettingSchema> {
        self.schemas
            .read()
            .expect("settings lock poisoned")
            .values()
            .cloned()
            .collect()
    }

    pub fn save_scope_to_file(&self, scope: SettingScope, path: &Path) -> anyhow::Result<()> {
        let map = match scope {
            SettingScope::Default => self.defaults.read().expect("settings lock poisoned").clone(),
            SettingScope::Workspace => self.workspace.read().expect("settings lock poisoned").clone(),
            SettingScope::User => self.user.read().expect("settings lock poisoned").clone(),
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_string_pretty(&map)?)?;
        Ok(())
    }

    pub fn load_scope_from_file(&self, scope: SettingScope, path: &Path) -> anyhow::Result<()> {
        if !path.exists() {
            return Ok(());
        }
        let raw = fs::read_to_string(path)?;
        let parsed: BTreeMap<String, Value> = serde_json::from_str(&raw)?;
        let target = match scope {
            SettingScope::Default => &self.defaults,
            SettingScope::Workspace => &self.workspace,
            SettingScope::User => &self.user,
        };
        target
            .write()
            .expect("settings lock poisoned")
            .extend(parsed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settings_precedence_and_roundtrip() {
        let store = SettingsStore::new();
        store.register_schema(SettingSchema {
            key: "editor.font_size".into(),
            title: "Font Size".into(),
            description: "Editor font size in px".into(),
            category: "Editor".into(),
            default_value: json!(13),
        });
        assert_eq!(store.get("editor.font_size"), Some(json!(13)));

        store.set(SettingScope::Workspace, "editor.font_size", json!(14));
        assert_eq!(store.get("editor.font_size"), Some(json!(14)));

        store.set(SettingScope::User, "editor.font_size", json!(16));
        assert_eq!(store.get("editor.font_size"), Some(json!(16)));
    }
}
