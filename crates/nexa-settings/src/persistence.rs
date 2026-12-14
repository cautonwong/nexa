//! Resilient settings persistence with `.bak` auto-recovery and forward-schema protection.
//!
//! Follows the `user alloc` boundary: this module performs zero direct OS filesystem I/O and
//! operates solely through the consumer-defined [`SettingsFsPort`] trait.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsPersistenceError {
    Io(String),
    Corrupt { primary: String, backup: Option<String> },
    NewerSchemaOnDisk { disk_version: u32, supported_version: u32 },
    Serialize(String),
}

impl std::fmt::Display for SettingsPersistenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "settings I/O error: {e}"),
            Self::Corrupt { primary, backup } => {
                write!(f, "settings corrupt (primary: {primary}; backup: {:?})", backup)
            }
            Self::NewerSchemaOnDisk {
                disk_version,
                supported_version,
            } => write!(
                f,
                "refusing to overwrite newer settings schema v{disk_version} (supported <= v{supported_version})"
            ),
            Self::Serialize(e) => write!(f, "settings serialization error: {e}"),
        }
    }
}

impl std::error::Error for SettingsPersistenceError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsLoadStatus {
    Fresh,
    RecoveredFromBackup,
    Defaulted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionedSettingsEnvelope<T> {
    pub schema_version: u32,
    pub payload: T,
}

/// Consumer-defined storage port injected by the composition root (e.g. `nexa-os`).
pub trait SettingsFsPort: Send + Sync {
    fn read_text(&self, key: &str) -> Result<Option<String>, String>;
    fn write_atomic_with_backup(
        &self,
        primary_key: &str,
        backup_key: &str,
        content: &str,
    ) -> Result<(), String>;
}

pub struct ResilientSettingsStore<P: SettingsFsPort> {
    port: P,
    primary_key: String,
    backup_key: String,
    current_schema_version: u32,
}

impl<P: SettingsFsPort> ResilientSettingsStore<P> {
    pub fn new(port: P, current_schema_version: u32) -> Self {
        Self {
            port,
            primary_key: "settings.json".into(),
            backup_key: "settings.json.bak".into(),
            current_schema_version,
        }
    }

    pub fn load_or_default<T>(&self) -> (T, SettingsLoadStatus)
    where
        T: Default + DeserializeOwned,
    {
        if let Ok(Some(raw)) = self.port.read_text(&self.primary_key) {
            if let Ok(env) = serde_json::from_str::<VersionedSettingsEnvelope<T>>(&raw) {
                return (env.payload, SettingsLoadStatus::Fresh);
            }
        }
        if let Ok(Some(bak)) = self.port.read_text(&self.backup_key) {
            if let Ok(env) = serde_json::from_str::<VersionedSettingsEnvelope<T>>(&bak) {
                return (env.payload, SettingsLoadStatus::RecoveredFromBackup);
            }
        }
        (T::default(), SettingsLoadStatus::Defaulted)
    }

    pub fn save<T: Serialize>(&self, payload: &T) -> Result<(), SettingsPersistenceError> {
        if let Ok(Some(existing)) = self.port.read_text(&self.primary_key) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&existing) {
                if let Some(disk_ver) = v.get("schema_version").and_then(|x| x.as_u64()) {
                    if disk_ver as u32 > self.current_schema_version {
                        return Err(SettingsPersistenceError::NewerSchemaOnDisk {
                            disk_version: disk_ver as u32,
                            supported_version: self.current_schema_version,
                        });
                    }
                }
            }
        }

        let env = VersionedSettingsEnvelope {
            schema_version: self.current_schema_version,
            payload,
        };
        let body = serde_json::to_string_pretty(&env)
            .map_err(|e| SettingsPersistenceError::Serialize(e.to_string()))?;
        self.port
            .write_atomic_with_backup(&self.primary_key, &self.backup_key, &body)
            .map_err(SettingsPersistenceError::Io)
    }
}

/// Deterministic in-memory port for pure unit tests (zero disk I/O).
#[derive(Default)]
pub struct MemorySettingsFs {
    files: Mutex<BTreeMap<String, String>>,
}

impl MemorySettingsFs {
    pub fn seed(&self, key: &str, content: &str) {
        let mut map = self.files.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(key.to_string(), content.to_string());
    }

    pub fn snapshot(&self, key: &str) -> Option<String> {
        let map = self.files.lock().unwrap_or_else(|e| e.into_inner());
        map.get(key).cloned()
    }
}

impl SettingsFsPort for MemorySettingsFs {
    fn read_text(&self, key: &str) -> Result<Option<String>, String> {
        let map = self.files.lock().unwrap_or_else(|e| e.into_inner());
        Ok(map.get(key).cloned())
    }

    fn write_atomic_with_backup(
        &self,
        primary_key: &str,
        backup_key: &str,
        content: &str,
    ) -> Result<(), String> {
        let mut map = self.files.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = map.get(primary_key).cloned() {
            map.insert(backup_key.to_string(), prev);
        }
        map.insert(primary_key.to_string(), content.to_string());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct AppPrefs {
        theme: String,
        locale: String,
    }

    impl Default for AppPrefs {
        fn default() -> Self {
            Self {
                theme: "dark".into(),
                locale: "zh-CN".into(),
            }
        }
    }

    #[test]
    fn recovers_from_backup_when_primary_corrupt_and_blocks_downgrade_overwrite() {
        let mem = MemorySettingsFs::default();
        let store = ResilientSettingsStore::new(mem, 2);

        // Defaulted on empty store
        let (p0, st0) = store.load_or_default::<AppPrefs>();
        assert_eq!(st0, SettingsLoadStatus::Defaulted);
        assert_eq!(p0.theme, "dark");

        // Save v1 then v2 -> rotates v1 into .bak
        store
            .save(&AppPrefs {
                theme: "light".into(),
                locale: "en-US".into(),
            })
            .unwrap();
        store
            .save(&AppPrefs {
                theme: "dark-high-contrast".into(),
                locale: "zh-CN".into(),
            })
            .unwrap();

        let (p1, st1) = store.load_or_default::<AppPrefs>();
        assert_eq!(st1, SettingsLoadStatus::Fresh);
        assert_eq!(p1.theme, "dark-high-contrast");

        // Corrupt primary settings.json -> automatically recovers previous valid state from .bak
        store.port.seed("settings.json", "{truncated-json");
        let (p_rec, st_rec) = store.load_or_default::<AppPrefs>();
        assert_eq!(st_rec, SettingsLoadStatus::RecoveredFromBackup);
        assert_eq!(p_rec.theme, "light");

        // Newer schema on disk (v99) -> save must refuse to overwrite
        store
            .port
            .seed("settings.json", r#"{"schema_version":99,"payload":{"theme":"future","locale":"zh-CN"}}"#);
        let err = store.save(&AppPrefs::default()).unwrap_err();
        assert_eq!(
            err,
            SettingsPersistenceError::NewerSchemaOnDisk {
                disk_version: 99,
                supported_version: 2
            }
        );
    }
}
