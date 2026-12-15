//! Hot-pluggable WASM protocol decoder registry (`nexa:protocol@1.0`).
//!
//! Allows third-party or proprietary industrial/smart-meter protocol decoders
//! (e.g. custom DL/T645 variants, proprietary RF/NB-IoT frames, CAN-FD rules)
//! to be distributed as sandboxed `.wasm` modules, verified by SHA-256 digest,
//! fuel-metered via `PureRustWasmExecutor`, and hot-loaded without recompiling Nexa.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::packaging::{sha256_bytes_hex, validate_safe_single_segment};
use crate::wasm_host::{
    PureRustWasmExecutor, WasmComponentDescriptor, WasmHostError, WasmSandboxPolicy,
    validate_wasm_bytes,
};
use crate::Capability;

pub const PROTOCOL_WIT_CONTRACT: &str = "nexa:protocol@1.0";

#[derive(Debug, Error)]
pub enum ProtocolPluginError {
    #[error("failed to read protocol manifest `{0}`: {1}")]
    ManifestRead(PathBuf, String),
    #[error("invalid protocol manifest JSON: {0}")]
    ManifestParse(String),
    #[error("unsupported protocol WIT contract `{0}` (expected `{PROTOCOL_WIT_CONTRACT}`)")]
    UnsupportedContract(String),
    #[error("WASM SHA-256 mismatch for `{protocol_id}`: expected {expected}, got {actual}")]
    ChecksumMismatch {
        protocol_id: String,
        expected: String,
        actual: String,
    },
    #[error("protocol plugin `{0}` not registered")]
    NotFound(String),
    #[error(transparent)]
    Wasm(#[from] WasmHostError),
}

/// On-disk manifest (`protocol.manifest.json`) accompanying a hot-pluggable `.wasm` decoder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolPluginManifest {
    pub protocol_id: String,
    pub display_name: String,
    pub version: String,
    pub wit_contract: String,
    pub wasm_file: String,
    pub expected_sha256: String,
    pub entry_export: String,
    #[serde(default)]
    pub requested_capabilities: Vec<Capability>,
}

#[derive(Debug, Clone)]
pub struct LoadedProtocolPlugin {
    pub manifest: ProtocolPluginManifest,
    pub descriptor: WasmComponentDescriptor,
    wasm_bytes: Vec<u8>,
}

/// Thread-safe registry for hot-loading and invoking sandboxed `.wasm` protocol plugins.
pub struct WasmProtocolRegistry {
    policy: WasmSandboxPolicy,
    executor: PureRustWasmExecutor,
    plugins: RwLock<HashMap<String, LoadedProtocolPlugin>>,
}

impl WasmProtocolRegistry {
    pub fn new(policy: WasmSandboxPolicy) -> Self {
        let executor = PureRustWasmExecutor::new(policy.clone());
        Self {
            policy,
            executor,
            plugins: RwLock::new(HashMap::new()),
        }
    }

    /// Validates manifest, SHA-256 integrity, WASM magic, and capability policy,
    /// then hot-registers (or atomically hot-reloads) the protocol plugin.
    pub fn load_from_dir(&self, plugin_dir: &Path) -> Result<WasmComponentDescriptor, ProtocolPluginError> {
        let manifest_path = plugin_dir.join("protocol.manifest.json");
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|e| ProtocolPluginError::ManifestRead(manifest_path.clone(), e.to_string()))?;
        let manifest: ProtocolPluginManifest = serde_json::from_str(&raw)
            .map_err(|e| ProtocolPluginError::ManifestParse(e.to_string()))?;

        validate_safe_single_segment(&manifest.protocol_id)
            .map_err(|e| ProtocolPluginError::ManifestParse(e.to_string()))?;
        validate_safe_single_segment(&manifest.version)
            .map_err(|e| ProtocolPluginError::ManifestParse(e.to_string()))?;
        validate_safe_single_segment(&manifest.wasm_file)
            .map_err(|e| ProtocolPluginError::ManifestParse(e.to_string()))?;

        if manifest.wit_contract != PROTOCOL_WIT_CONTRACT {
            return Err(ProtocolPluginError::UnsupportedContract(
                manifest.wit_contract,
            ));
        }

        let wasm_path = plugin_dir.join(&manifest.wasm_file);
        let wasm_bytes = fs::read(&wasm_path)
            .map_err(|e| WasmHostError::ReadFailed(wasm_path.clone(), e.to_string()))?;
        let actual_sha = sha256_bytes_hex(&wasm_bytes);
        if !actual_sha.eq_ignore_ascii_case(manifest.expected_sha256.trim()) {
            return Err(ProtocolPluginError::ChecksumMismatch {
                protocol_id: manifest.protocol_id,
                expected: manifest.expected_sha256,
                actual: actual_sha,
            });
        }

        let descriptor = validate_wasm_bytes(
            &manifest.protocol_id,
            &wasm_path,
            &wasm_bytes,
            &manifest.requested_capabilities,
            &self.policy,
        )?;

        let id = manifest.protocol_id.clone();
        self.plugins
            .write()
            .expect("protocol registry lock poisoned")
            .insert(
                id,
                LoadedProtocolPlugin {
                    manifest,
                    descriptor: descriptor.clone(),
                    wasm_bytes,
                },
            );
        Ok(descriptor)
    }

    /// Invokes the plugin's default `entry_export` (or an explicit exported `i32` function)
    /// under strict fuel metering.
    pub fn invoke_i32(
        &self,
        protocol_id: &str,
        export_override: Option<&str>,
        args: &[i32],
    ) -> Result<i32, ProtocolPluginError> {
        let (bytes, export_name) = {
            let guard = self.plugins.read().expect("protocol registry lock poisoned");
            let loaded = guard
                .get(protocol_id)
                .ok_or_else(|| ProtocolPluginError::NotFound(protocol_id.to_string()))?;
            let name = export_override
                .unwrap_or(loaded.manifest.entry_export.as_str())
                .to_string();
            (loaded.wasm_bytes.clone(), name)
        };
        Ok(self.executor.call_i32_export(&bytes, &export_name, args)?)
    }

    /// Passes raw protocol frame bytes into WASM linear memory at offset 0 and invokes
    /// `export(ptr=0, len=frame.len()) -> i32` under strict fuel metering.
    pub fn invoke_bytes(
        &self,
        protocol_id: &str,
        export_override: Option<&str>,
        frame_bytes: &[u8],
    ) -> Result<i32, ProtocolPluginError> {
        let (bytes, export_name) = {
            let guard = self.plugins.read().expect("protocol registry lock poisoned");
            let loaded = guard
                .get(protocol_id)
                .ok_or_else(|| ProtocolPluginError::NotFound(protocol_id.to_string()))?;
            let name = export_override
                .unwrap_or(loaded.manifest.entry_export.as_str())
                .to_string();
            (loaded.wasm_bytes.clone(), name)
        };
        Ok(self.executor.call_bytes_export(&bytes, &export_name, frame_bytes)?)
    }

    pub fn list_protocol_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .plugins
            .read()
            .expect("protocol registry lock poisoned")
            .keys()
            .cloned()
            .collect();
        ids.sort();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal valid WebAssembly MVP module exporting `frame_cs(a: i32, b: i32) -> i32 { a + b }`.
    fn sample_add_wasm() -> Vec<u8> {
        vec![
            0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, // magic + version 1
            // Type section (id=1): 1 func (i32, i32) -> i32
            0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f,
            // Function section (id=3): 1 func of type 0
            0x03, 0x02, 0x01, 0x00,
            // Export section (id=7): export "frame_cs" -> func 0
            0x07, 0x0c, 0x01, 0x08, b'f', b'r', b'a', b'm', b'e', b'_', b'c', b's', 0x00, 0x00,
            // Code section (id=10): local.get 0; local.get 1; i32.add; end
            0x0a, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b,
        ]
    }

    #[test]
    fn hot_loads_verified_wasm_protocol_plugin_and_rejects_tampering() {
        let root = std::env::temp_dir().join("nexa-wasm-protocol-plugin-test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let wasm = sample_add_wasm();
        let sha = sha256_bytes_hex(&wasm);
        fs::write(root.join("custom_cs.wasm"), &wasm).unwrap();

        let manifest = ProtocolPluginManifest {
            protocol_id: "vendor.custom-dlt645".into(),
            display_name: "Vendor Custom DL/T645 Checksum".into(),
            version: "1.0.0".into(),
            wit_contract: PROTOCOL_WIT_CONTRACT.into(),
            wasm_file: "custom_cs.wasm".into(),
            expected_sha256: sha,
            entry_export: "frame_cs".into(),
            requested_capabilities: vec![],
        };
        fs::write(
            root.join("protocol.manifest.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let reg = WasmProtocolRegistry::new(WasmSandboxPolicy::default());
        let desc = reg.load_from_dir(&root).unwrap();
        assert_eq!(desc.plugin_id, "vendor.custom-dlt645");
        assert_eq!(reg.list_protocol_ids(), vec!["vendor.custom-dlt645"]);

        let sum = reg
            .invoke_i32("vendor.custom-dlt645", None, &[0x68, 0x16])
            .unwrap();
        assert_eq!(sum, 0x7E);

        // Tamper with wasm file -> SHA-256 verification must reject reload.
        let mut tampered = wasm.clone();
        tampered.push(0x00);
        fs::write(root.join("custom_cs.wasm"), &tampered).unwrap();
        let err = reg.load_from_dir(&root).unwrap_err();
        assert!(matches!(err, ProtocolPluginError::ChecksumMismatch { .. }));

        let _ = fs::remove_dir_all(&root);
    }

    /// Real WebAssembly MVP module with linear-memory loop computing DL/T645-2007 CS = (sum(mem[ptr..ptr+len])) & 0xFF.
    /// Locals: 0=ptr, 1=len, 2=idx, 3=sum.
    fn real_dlt645_checksum_loop_wasm() -> Vec<u8> {
        let body: Vec<u8> = vec![
            0x01, 0x02, 0x7f, // 2 extra i32 locals (idx=2, sum=3)
            0x02, 0x40,       // block (void)
            0x03, 0x40,       //   loop (void)
            0x20, 0x02,       //     local.get 2 (idx)
            0x20, 0x01,       //     local.get 1 (len)
            0x4d,             //     i32.ge_u
            0x0d, 0x01,       //     br_if 1 (break block)
            0x20, 0x03,       //     local.get 3 (sum)
            0x20, 0x00,       //     local.get 0 (ptr)
            0x20, 0x02,       //     local.get 2 (idx)
            0x6a,             //     i32.add
            0x2d, 0x00, 0x00, //     i32.load8_u align=0 offset=0
            0x6a,             //     i32.add
            0x41, 0xff, 0x01, //     i32.const 255 (signed LEB128 for 255 = 0xFF 0x01)
            0x71,             //     i32.and
            0x21, 0x03,       //     local.set 3 (sum)
            0x20, 0x02,       //     local.get 2 (idx)
            0x41, 0x01,       //     i32.const 1
            0x6a,             //     i32.add
            0x21, 0x02,       //     local.set 2 (idx)
            0x0c, 0x00,       //     br 0 (continue loop)
            0x0b,             //   end loop
            0x0b,             // end block
            0x20, 0x03,       // local.get 3 (sum)
            0x0b,             // end func
        ];
        let mut wasm = vec![
            0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00,
            0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f, // type (i32, i32) -> i32
            0x03, 0x02, 0x01, 0x00,                               // func 0 -> type 0
            0x07, 0x0e, 0x01, 0x0a, b'd', b'l', b't', b'6', b'4', b'5', b'_', b'c', b's', b'8', 0x00, 0x00,
        ];
        // Code section (id=10)
        let mut code_sec = vec![0x01, body.len() as u8];
        code_sec.extend_from_slice(&body);
        wasm.push(0x0a);
        wasm.push(code_sec.len() as u8);
        wasm.extend_from_slice(&code_sec);
        wasm
    }

    #[test]
    fn executes_real_linear_memory_loop_dlt645_checksum_over_wire_frame() {
        let root = std::env::temp_dir().join("nexa-wasm-dlt645-loop-test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let wasm = real_dlt645_checksum_loop_wasm();
        let sha = sha256_bytes_hex(&wasm);
        fs::write(root.join("dlt645_cs.wasm"), &wasm).unwrap();
        let manifest = ProtocolPluginManifest {
            protocol_id: "dlt645.cs8.wasm".into(),
            display_name: "DL/T645-2007 Mod-256 WASM Checksum".into(),
            version: "1.0.0".into(),
            wit_contract: PROTOCOL_WIT_CONTRACT.into(),
            wasm_file: "dlt645_cs.wasm".into(),
            expected_sha256: sha,
            entry_export: "dlt645_cs8".into(),
            requested_capabilities: vec![],
        };
        fs::write(
            root.join("protocol.manifest.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let reg = WasmProtocolRegistry::new(WasmSandboxPolicy::default());
        reg.load_from_dir(&root).unwrap();

        // Real DL/T645-2007 read-voltage frame (everything before CS & 0x16)
        let frame_body: &[u8] = &[0x68, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0x68, 0x11, 0x04, 0x33, 0x34, 0x34, 0x35];
        let expected_cs: u8 = frame_body.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        let actual_cs = reg.invoke_bytes("dlt645.cs8.wasm", None, frame_body).unwrap();
        assert_eq!(actual_cs, expected_cs as i32);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn load_from_dir_rejects_path_traversal_in_manifest() {
        let root = std::env::temp_dir().join("nexa-wasm-protocol-traversal-test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let wasm = sample_add_wasm();
        let sha = sha256_bytes_hex(&wasm);
        let manifest = ProtocolPluginManifest {
            protocol_id: "vendor.ok".into(),
            display_name: "Traversal Attempt".into(),
            version: "1.0.0".into(),
            wit_contract: PROTOCOL_WIT_CONTRACT.into(),
            wasm_file: "../escape.wasm".into(),
            expected_sha256: sha,
            entry_export: "frame_cs".into(),
            requested_capabilities: vec![],
        };
        fs::write(
            root.join("protocol.manifest.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let reg = WasmProtocolRegistry::new(WasmSandboxPolicy::default());
        assert!(matches!(
            reg.load_from_dir(&root),
            Err(ProtocolPluginError::ManifestParse(_))
        ));

        let _ = fs::remove_dir_all(&root);
    }
}
