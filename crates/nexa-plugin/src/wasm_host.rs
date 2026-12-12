//! WASM Component Model plugin contract, sandbox policy, and preflight validator.
//!
//! Aligns with `wit/nexa-plugin.wit` (`nexa:plugin@0.3.0`). Actual bytecode execution
//! can be plugged in via `WasmComponentExecutor` (e.g. `wasmtime` behind an opt-in feature)
//! without bloating default workspace builds.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::Capability;

pub const WASM_MAGIC: [u8; 4] = [0x00, b'a', b's', b'm'];

#[derive(Debug, Error)]
pub enum WasmHostError {
    #[error("failed to read WASM component `{0}`: {1}")]
    ReadFailed(PathBuf, String),
    #[error("invalid WASM binary header in `{0}`")]
    InvalidMagic(PathBuf),
    #[error("WASM component size {actual_bytes} exceeds policy limit {max_bytes}")]
    ModuleTooLarge { actual_bytes: usize, max_bytes: usize },
    #[error("capability `{0:?}` denied by WASM sandbox policy")]
    CapabilityDenied(Capability),
    #[error("WASM execution failed: {0}")]
    ExecutionFailed(String),
}

/// Resource and capability limits enforced on a sandboxed WASM Component plugin.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WasmSandboxPolicy {
    pub max_module_bytes: usize,
    pub max_linear_memory_bytes: usize,
    pub max_fuel_per_call: u64,
    pub allowed_capabilities: HashSet<Capability>,
}

impl Default for WasmSandboxPolicy {
    fn default() -> Self {
        let mut allowed = HashSet::new();
        allowed.insert(Capability::DockPanelMount);
        allowed.insert(Capability::ClipboardRead);
        Self {
            max_module_bytes: 16 * 1024 * 1024,
            max_linear_memory_bytes: 64 * 1024 * 1024,
            max_fuel_per_call: 50_000_000,
            allowed_capabilities: allowed,
        }
    }
}

/// Validated metadata for a discovered `.wasm` component module.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WasmComponentDescriptor {
    pub plugin_id: String,
    pub module_path: PathBuf,
    pub wit_world: String,
    pub size_bytes: usize,
    pub capabilities: Vec<Capability>,
}

/// Trait implemented by concrete WASM runtimes (e.g. Wasmtime Component Model backend).
pub trait WasmComponentExecutor: Send + Sync {
    fn invoke(
        &self,
        descriptor: &WasmComponentDescriptor,
        command_id: &str,
        payload: &Value,
    ) -> Result<Value, WasmHostError>;
}

/// Validates a WASM component binary and its requested capabilities against `WasmSandboxPolicy`.
pub fn validate_wasm_component(
    plugin_id: impl Into<String>,
    module_path: impl AsRef<Path>,
    requested_capabilities: &[Capability],
    policy: &WasmSandboxPolicy,
) -> Result<WasmComponentDescriptor, WasmHostError> {
    let path = module_path.as_ref().to_path_buf();
    let bytes = fs::read(&path)
        .map_err(|e| WasmHostError::ReadFailed(path.clone(), e.to_string()))?;
    if bytes.len() < 4 || bytes[..4] != WASM_MAGIC {
        return Err(WasmHostError::InvalidMagic(path));
    }
    if bytes.len() > policy.max_module_bytes {
        return Err(WasmHostError::ModuleTooLarge {
            actual_bytes: bytes.len(),
            max_bytes: policy.max_module_bytes,
        });
    }
    for cap in requested_capabilities {
        if !policy.allowed_capabilities.contains(cap) {
            return Err(WasmHostError::CapabilityDenied(cap.clone()));
        }
    }
    Ok(WasmComponentDescriptor {
        plugin_id: plugin_id.into(),
        module_path: path,
        wit_world: "nexa:plugin/nexa-plugin@0.3.0".into(),
        size_bytes: bytes.len(),
        capabilities: requested_capabilities.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_wasm_magic_and_enforces_sandbox_capabilities() {
        let path = std::env::temp_dir().join(format!("nexa-test-{}.wasm", std::process::id()));
        // Minimal valid WASM binary header: magic + version 1
        fs::write(&path, [0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00]).unwrap();

        let policy = WasmSandboxPolicy::default();
        let desc = validate_wasm_component(
            "acme.calc",
            &path,
            &[Capability::DockPanelMount],
            &policy,
        )
        .unwrap();
        assert_eq!(desc.size_bytes, 8);
        assert_eq!(desc.wit_world, "nexa:plugin/nexa-plugin@0.3.0");

        // Network capability is denied by default sandbox policy.
        let err = validate_wasm_component(
            "acme.net",
            &path,
            &[Capability::WebViewEmbed],
            &policy,
        )
        .unwrap_err();
        assert!(matches!(err, WasmHostError::CapabilityDenied(Capability::WebViewEmbed)));

        // Corrupt binary is rejected.
        fs::write(&path, b"not-wasm").unwrap();
        let bad = validate_wasm_component("acme.bad", &path, &[], &policy).unwrap_err();
        assert!(matches!(bad, WasmHostError::InvalidMagic(_)));

        let _ = fs::remove_file(&path);
    }
}
