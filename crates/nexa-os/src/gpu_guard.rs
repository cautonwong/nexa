//! GPU Device-Loss Resilience Guard & Crash-Safe Recovery Journal (v2.2).
//!
//! Inspired by production GPU failure modes on Vulkan/DX12/Metal (e.g. driver
//! resets, unsupported shader models, staging buffer exhaustion). Selects the
//! safest available adapter, degrades gracefully to software rendering
//! (Lavapipe) without panicking, and atomically persists dirty application
//! state with a SHA-256 integrity digest before closing or reopening.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::vault::sha256_hex;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GpuBackendKind {
    Vulkan,
    Metal,
    Dx12,
    SoftwareLavapipe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GpuAdapterPreference {
    Auto,
    LowPower,
    Named(String),
    SoftwareLavapipe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuAdapterInfo {
    pub id: String,
    pub name: String,
    pub backend: GpuBackendKind,
    pub is_low_power: bool,
    pub is_software: bool,
    pub driver_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
pub enum GpuDeviceError {
    #[error("GPU device lost: {0}")]
    DeviceLost(String),
    #[error("unsupported shader model: {0}")]
    UnsupportedShaderModel(String),
    #[error("staging buffer allocation failed: {0}")]
    StagingBufferExhausted(String),
    #[error("GPU driver crash: {0}")]
    DriverCrash(String),
}

/// Crash-safe snapshot persisted atomically when a GPU device is lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoverySnapshot {
    pub app_id: String,
    pub timestamp_ms: u128,
    pub failed_adapter_id: String,
    pub reason: String,
    pub dirty_entries: BTreeMap<String, String>,
    pub checksum_sha256: String,
}

impl RecoverySnapshot {
    fn compute_digest(
        app_id: &str,
        timestamp_ms: u128,
        failed_adapter_id: &str,
        reason: &str,
        dirty_entries: &BTreeMap<String, String>,
    ) -> String {
        let canonical = serde_json::json!({
            "app_id": app_id,
            "timestamp_ms": timestamp_ms,
            "failed_adapter_id": failed_adapter_id,
            "reason": reason,
            "dirty_entries": dirty_entries,
        });
        sha256_hex(canonical.to_string().as_bytes())
    }

    pub fn verify_integrity(&self) -> bool {
        let expected = Self::compute_digest(
            &self.app_id,
            self.timestamp_ms,
            &self.failed_adapter_id,
            &self.reason,
            &self.dirty_entries,
        );
        self.checksum_sha256 == expected
    }
}

/// Manages adapter selection, failure blacklisting, and crash-safe recovery snapshots.
pub struct GpuDeviceGuard {
    app_id: String,
    preference: GpuAdapterPreference,
    recovery_dir: PathBuf,
    blacklisted_adapters: RwLock<HashSet<String>>,
    error_log: RwLock<Vec<(String, GpuDeviceError)>>,
}

impl GpuDeviceGuard {
    pub fn new(
        app_id: impl Into<String>,
        preference: GpuAdapterPreference,
        recovery_dir: impl AsRef<Path>,
    ) -> Self {
        Self {
            app_id: app_id.into(),
            preference,
            recovery_dir: recovery_dir.as_ref().to_path_buf(),
            blacklisted_adapters: RwLock::new(HashSet::new()),
            error_log: RwLock::new(Vec::new()),
        }
    }

    /// Selects the highest-priority healthy adapter, falling back to software Lavapipe.
    pub fn select_adapter(&self, available: &[GpuAdapterInfo]) -> Option<GpuAdapterInfo> {
        let blacklisted = self
            .blacklisted_adapters
            .read()
            .expect("gpu guard blacklist lock poisoned");
        let healthy: Vec<&GpuAdapterInfo> = available
            .iter()
            .filter(|a| !blacklisted.contains(&a.id))
            .collect();

        if healthy.is_empty() {
            return None;
        }

        match &self.preference {
            GpuAdapterPreference::SoftwareLavapipe => healthy
                .iter()
                .find(|a| a.is_software || a.backend == GpuBackendKind::SoftwareLavapipe)
                .copied()
                .cloned(),
            GpuAdapterPreference::Named(target) => healthy
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(target) || a.id == *target)
                .or_else(|| healthy.iter().find(|a| !a.is_software))
                .or_else(|| healthy.first())
                .copied()
                .cloned(),
            GpuAdapterPreference::LowPower => healthy
                .iter()
                .find(|a| a.is_low_power && !a.is_software)
                .or_else(|| healthy.iter().find(|a| !a.is_software))
                .or_else(|| healthy.first())
                .copied()
                .cloned(),
            GpuAdapterPreference::Auto => healthy
                .iter()
                .find(|a| !a.is_software && !a.is_low_power)
                .or_else(|| healthy.iter().find(|a| !a.is_software))
                .or_else(|| healthy.first())
                .copied()
                .cloned(),
        }
    }

    /// Records a GPU failure without panicking, blacklists the failed adapter,
    /// and atomically saves unsaved dirty state to disk for recovery.
    pub fn record_device_loss(
        &self,
        adapter_id: &str,
        error: GpuDeviceError,
        dirty_entries: BTreeMap<String, String>,
    ) -> anyhow::Result<RecoverySnapshot> {
        self.blacklisted_adapters
            .write()
            .expect("gpu guard blacklist lock poisoned")
            .insert(adapter_id.to_string());
        self.error_log
            .write()
            .expect("gpu guard error log lock poisoned")
            .push((adapter_id.to_string(), error.clone()));

        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let reason = error.to_string();
        let checksum_sha256 = RecoverySnapshot::compute_digest(
            &self.app_id,
            timestamp_ms,
            adapter_id,
            &reason,
            &dirty_entries,
        );

        let snapshot = RecoverySnapshot {
            app_id: self.app_id.clone(),
            timestamp_ms,
            failed_adapter_id: adapter_id.to_string(),
            reason,
            dirty_entries,
            checksum_sha256,
        };

        fs::create_dir_all(&self.recovery_dir)?;
        let final_path = self.recovery_path();
        let tmp_path = final_path.with_extension("json.tmp");
        let payload = serde_json::to_string_pretty(&snapshot)?;
        fs::write(&tmp_path, payload)?;
        fs::rename(&tmp_path, &final_path)?;

        Ok(snapshot)
    }

    pub fn load_and_verify_recovery(&self) -> anyhow::Result<Option<RecoverySnapshot>> {
        let path = self.recovery_path();
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path)?;
        let snapshot: RecoverySnapshot = serde_json::from_str(&raw)?;
        if !snapshot.verify_integrity() {
            anyhow::bail!("recovery snapshot integrity check failed (SHA-256 mismatch)");
        }
        Ok(Some(snapshot))
    }

    pub fn clear_recovery(&self) -> anyhow::Result<()> {
        let path = self.recovery_path();
        if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }

    pub fn error_count(&self) -> usize {
        self.error_log
            .read()
            .expect("gpu guard error log lock poisoned")
            .len()
    }

    fn recovery_path(&self) -> PathBuf {
        self.recovery_dir
            .join(format!("recovery-{}.json", self.app_id))
    }
}

/// Surface recovery state machine guarding against `zed-industries/gpui#242`
/// (`gpui_wgpu`: failed depth-attachment allocation leaving the window permanently blank).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurfaceRecoveryState {
    Healthy,
    DepthAllocationFailed,
    RecreatingSurface,
    SoftwareFallback,
}

/// Deterministic recovery transition on GPU surface/depth-attachment failure.
pub fn step_surface_recovery(
    state: SurfaceRecoveryState,
    consecutive_failures: u32,
) -> SurfaceRecoveryState {
    match state {
        SurfaceRecoveryState::Healthy => SurfaceRecoveryState::DepthAllocationFailed,
        SurfaceRecoveryState::DepthAllocationFailed => SurfaceRecoveryState::RecreatingSurface,
        SurfaceRecoveryState::RecreatingSurface if consecutive_failures >= 2 => {
            SurfaceRecoveryState::SoftwareFallback
        }
        SurfaceRecoveryState::RecreatingSurface => SurfaceRecoveryState::Healthy,
        SurfaceRecoveryState::SoftwareFallback => SurfaceRecoveryState::SoftwareFallback,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_adapters() -> Vec<GpuAdapterInfo> {
        vec![
            GpuAdapterInfo {
                id: "rx6900xt".into(),
                name: "AMD Radeon RX 6900 XT".into(),
                backend: GpuBackendKind::Vulkan,
                is_low_power: false,
                is_software: false,
                driver_version: "24.3.1".into(),
            },
            GpuAdapterInfo {
                id: "intel-igpu".into(),
                name: "Intel UHD 770".into(),
                backend: GpuBackendKind::Vulkan,
                is_low_power: true,
                is_software: false,
                driver_version: "24.3.1".into(),
            },
            GpuAdapterInfo {
                id: "lavapipe".into(),
                name: "llvmpipe (LLVM 19)".into(),
                backend: GpuBackendKind::SoftwareLavapipe,
                is_low_power: true,
                is_software: true,
                driver_version: "mesa-24.3".into(),
            },
        ]
    }

    #[test]
    fn gpu_guard_falls_back_deterministically_and_persists_verified_recovery_snapshot() {
        let dir = std::env::temp_dir().join("nexa-gpu-guard-test");
        let _ = fs::remove_dir_all(&dir);

        let guard = GpuDeviceGuard::new("meter-studio", GpuAdapterPreference::Auto, &dir);
        let adapters = sample_adapters();

        // 1. Primary discrete GPU selected first
        let first = guard.select_adapter(&adapters).unwrap();
        assert_eq!(first.id, "rx6900xt");

        // 2. Simulate DeviceLost -> saves dirty calibration register & blacklists discrete GPU
        let mut dirty = BTreeMap::new();
        dirty.insert("0x0004:CFG_MODE".into(), "0x00FF".into());
        let snap = guard
            .record_device_loss(
                &first.id,
                GpuDeviceError::DeviceLost("VK_ERROR_DEVICE_LOST".into()),
                dirty,
            )
            .unwrap();
        assert!(snap.verify_integrity());
        assert_eq!(guard.error_count(), 1);

        // 3. Fallback picks integrated GPU next
        let second = guard.select_adapter(&adapters).unwrap();
        assert_eq!(second.id, "intel-igpu");

        // 4. Second failure falls back cleanly to software Lavapipe
        guard
            .record_device_loss(
                &second.id,
                GpuDeviceError::UnsupportedShaderModel("metal3.2 required".into()),
                BTreeMap::new(),
            )
            .unwrap();
        let third = guard.select_adapter(&adapters).unwrap();
        assert_eq!(third.id, "lavapipe");
        assert!(third.is_software);

        // 5. Recovery snapshot reloads and verifies SHA-256
        let loaded = guard.load_and_verify_recovery().unwrap().unwrap();
        assert_eq!(loaded.failed_adapter_id, "intel-igpu");
        assert!(loaded.verify_integrity());

        guard.clear_recovery().unwrap();
        assert!(guard.load_and_verify_recovery().unwrap().is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn surface_recovery_state_machine_falls_back_after_repeated_depth_failures() {
        let s1 = step_surface_recovery(SurfaceRecoveryState::Healthy, 1);
        assert_eq!(s1, SurfaceRecoveryState::DepthAllocationFailed);
        let s2 = step_surface_recovery(s1, 1);
        assert_eq!(s2, SurfaceRecoveryState::RecreatingSurface);
        assert_eq!(step_surface_recovery(s2, 1), SurfaceRecoveryState::Healthy);
        assert_eq!(step_surface_recovery(s2, 2), SurfaceRecoveryState::SoftwareFallback);
    }
}
