//! Cross-platform desktop OS integration abstractions:
//! - Standard app directories (config / data / cache / logs)
//! - Single-instance lock file guard
//! - Deep-link URL router (`nexa://...`)
//! - System tray descriptor
//! - Credential store trait (Keyring / Credential Manager / Secret Service)
//! - Auto-updater manifest & semver comparison

pub mod delta_update;
pub mod sandbox_os;
pub mod signing;
pub use sandbox_os::{
    ChildSandboxGuard, LandlockApplyOutcome, ProcessSandboxPolicy, SandboxApplyReport,
    SandboxCompatibility, apply_current_process_sandbox, attach_child_to_sandbox,
    probe_linux_landlock_abi, validate_sandbox_policy,
};
pub use signing::{
    Ed25519KeyMaterial, SignedArtifactEnvelope, sign_delta_patch, verify_artifact_envelope,
    verify_delta_patch, verify_ed25519,
};
pub mod memory_reclaim;
pub mod sidecar;
pub use delta_update::{
    DELTA_MAX_RATIO, DeltaOp, NexaDeltaPatch, ReleaseArtifactPlan,
    apply_delta_verified, generate_delta_patch, plan_release_artifact,
};
pub use memory_reclaim::{
    LeakCheckReport, ProcessLeakGuard, ProcessMemorySnapshot, ReclaimReport,
    WindowLifecyclePolicy, reclaim_background_throttled, reclaim_on_rest, sample_process_memory,
};
pub use sidecar::{SidecarError, SidecarManager, SidecarSpec, SidecarStatus};

pub mod http_tls;
pub use http_tls::{connect_tls_stream, decode_chunked_bytes, http_request, shared_tls_client_config};
pub mod ipc;
pub mod menu;
pub mod gpu_guard;
pub mod serial;
pub mod vault;
pub mod settings_fs;
pub mod updater_client;
pub use updater_client::{RELEASE_MANIFEST_SCHEMA_V1, ReleaseAssetEntry, ReleaseManifestClient, ReleaseManifestV1, UpdatePlan, UpdaterClientError};
pub use serial::{DiscoveredSerialPort, Dlt645StreamFramer, LoopbackSerialTransport, SerialError, SerialPortKind, SerialTransport, discover_serial_ports, discover_serial_ports_in};
pub use gpu_guard::{GpuAdapterInfo, GpuAdapterPreference, GpuBackendKind, GpuDeviceError, GpuDeviceGuard, RecoverySnapshot};
pub use ipc::{IpcActivationPayload, SingleInstanceIpcServer};
pub use menu::{AppMenuSpec, KeyringBackendKind, MenuEntry, MenuSection, OsKeyringBridge};
pub use vault::{DesktopBridge, DesktopNotification, EncryptedFileSecretStore, FileDialogSpec, SystemDesktopBridge, TransactionalUpdater, UpdateTxState, sha256_hex, verify_and_apply_staged_update};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OsError {
    #[error("another instance of `{0}` is already running")]
    AlreadyRunning(String),
    #[error("invalid deep link URL: `{0}`")]
    InvalidDeepLink(String),
    #[error("secret `{0}` not found")]
    SecretNotFound(String),
    #[error("{0}")]
    Other(String),
}

/// Platform-appropriate directories for an application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub logs_dir: PathBuf,
}

impl AppPaths {
    pub fn under_root(root: impl AsRef<Path>, app_id: &str) -> Self {
        let base = root.as_ref().join(app_id);
        Self {
            config_dir: base.join("config"),
            data_dir: base.join("data"),
            cache_dir: base.join("cache"),
            logs_dir: base.join("logs"),
        }
    }

    pub fn ensure_all(&self) -> anyhow::Result<()> {
        fs::create_dir_all(&self.config_dir)?;
        fs::create_dir_all(&self.data_dir)?;
        fs::create_dir_all(&self.cache_dir)?;
        fs::create_dir_all(&self.logs_dir)?;
        Ok(())
    }
}

/// RAII single-instance lock backed by an exclusive lock file.
pub struct SingleInstanceLock {
    lock_path: PathBuf,
}

impl SingleInstanceLock {
    pub fn acquire(dir: &Path, app_id: &str) -> Result<Self, OsError> {
        let _ = fs::create_dir_all(dir);
        let lock_path = dir.join(format!("{app_id}.lock"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(_) => Ok(Self { lock_path }),
            Err(_) => Err(OsError::AlreadyRunning(app_id.to_string())),
        }
    }
}

impl Drop for SingleInstanceLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock_path);
    }
}

/// Parsed custom URL scheme invocation (e.g. `nexa://open/workspace?id=42`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepLink {
    pub scheme: String,
    pub host: String,
    pub path: String,
    pub query: HashMap<String, String>,
}

impl DeepLink {
    pub fn parse(raw: &str) -> Result<Self, OsError> {
        let (scheme, rest) = raw
            .split_once("://")
            .ok_or_else(|| OsError::InvalidDeepLink(raw.to_string()))?;
        let (host_path, query_str) = match rest.split_once('?') {
            Some((hp, q)) => (hp, Some(q)),
            None => (rest, None),
        };
        let (host, path) = match host_path.split_once('/') {
            Some((h, p)) => (h.to_string(), format!("/{p}")),
            None => (host_path.to_string(), "/".to_string()),
        };
        let mut query = HashMap::new();
        if let Some(q) = query_str {
            for pair in q.split('&').filter(|s| !s.is_empty()) {
                if let Some((k, v)) = pair.split_once('=') {
                    query.insert(k.to_string(), v.to_string());
                }
            }
        }
        Ok(Self {
            scheme: scheme.to_string(),
            host,
            path,
            query,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayMenuItem {
    pub id: String,
    pub label: String,
    pub command_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraySpec {
    pub tooltip: String,
    pub icon: String,
    pub items: Vec<TrayMenuItem>,
}

/// Abstract secret storage (Keychain / Credential Manager / Secret Service).
pub trait SecretStore: Send + Sync + 'static {
    fn set_secret(&self, service: &str, account: &str, secret: &str) -> anyhow::Result<()>;
    fn get_secret(&self, service: &str, account: &str) -> Result<String, OsError>;
    fn delete_secret(&self, service: &str, account: &str) -> anyhow::Result<()>;
}

/// In-memory secret store for tests and headless environments.
#[derive(Default)]
pub struct MemorySecretStore {
    inner: RwLock<HashMap<(String, String), String>>,
}

impl SecretStore for MemorySecretStore {
    fn set_secret(&self, service: &str, account: &str, secret: &str) -> anyhow::Result<()> {
        self.inner
            .write()
            .expect("secret store lock poisoned")
            .insert((service.to_string(), account.to_string()), secret.to_string());
        Ok(())
    }

    fn get_secret(&self, service: &str, account: &str) -> Result<String, OsError> {
        self.inner
            .read()
            .expect("secret store lock poisoned")
            .get(&(service.to_string(), account.to_string()))
            .cloned()
            .ok_or_else(|| OsError::SecretNotFound(format!("{service}:{account}")))
    }

    fn delete_secret(&self, service: &str, account: &str) -> anyhow::Result<()> {
        self.inner
            .write()
            .expect("secret store lock poisoned")
            .remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    pub download_url: String,
    pub sha256: String,
    pub release_notes: String,
}

pub fn is_newer_semver(current: &str, candidate: &str) -> bool {
    let parse = |s: &str| -> Option<(u64, u64, u64)> {
        let mut parts = s.trim_start_matches('v').split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.split('-').next()?.parse().ok()?;
        Some((major, minor, patch))
    };
    match (parse(current), parse(candidate)) {
        (Some(c), Some(n)) => n > c,
        _ => false,
    }
}

pub fn default_secret_store() -> Arc<dyn SecretStore> {
    Arc::new(MemorySecretStore::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_instance_lock_prevents_second_acquire_and_releases_on_drop() {
        let tmp = std::env::temp_dir().join("nexa-os-lock-test");
        let _ = fs::remove_dir_all(&tmp);
        {
            let _guard = SingleInstanceLock::acquire(&tmp, "com.nexa.test").unwrap();
            assert!(SingleInstanceLock::acquire(&tmp, "com.nexa.test").is_err());
        }
        assert!(SingleInstanceLock::acquire(&tmp, "com.nexa.test").is_ok());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn deep_link_parsing_extracts_parts() {
        let link = DeepLink::parse("nexa://open/project?id=42&mode=edit").unwrap();
        assert_eq!(link.scheme, "nexa");
        assert_eq!(link.host, "open");
        assert_eq!(link.path, "/project");
        assert_eq!(link.query.get("id").map(String::as_str), Some("42"));
        assert_eq!(link.query.get("mode").map(String::as_str), Some("edit"));
    }

    #[test]
    fn semver_update_comparison() {
        assert!(is_newer_semver("0.1.0", "0.2.0"));
        assert!(is_newer_semver("1.2.3", "v1.2.4"));
        assert!(!is_newer_semver("1.2.3", "1.2.3"));
        assert!(!is_newer_semver("2.0.0", "1.9.9"));
    }
}
