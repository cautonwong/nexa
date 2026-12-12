//! WASI 0.3 Plugin Packaging, SHA-256 Verification, and Atomic Local Registry Install (v3.0).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Capability, PluginError, WasmSandboxPolicy, validate_wasm_component};

pub const REQUIRED_WIT_CONTRACT: &str = "nexa:plugin@0.5.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginPackageManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub wit_contract: String,
    pub wasm_file: String,
    pub wasm_sha256: String,
    pub capabilities: Vec<Capability>,
    pub license: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstalledPluginIndex {
    pub plugins: BTreeMap<String, PluginPackageManifest>,
}

pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Packs a validated WASI 0.3 `.wasm` component into a distributable package directory.
pub fn pack_plugin(
    id: &str,
    name: &str,
    version: &str,
    wasm_src: impl AsRef<Path>,
    capabilities: Vec<Capability>,
    out_dir: impl AsRef<Path>,
) -> Result<PluginPackageManifest, PluginError> {
    if id.trim().is_empty() || name.trim().is_empty() || version.trim().is_empty() {
        return Err(PluginError::InvalidManifest(
            "id, name, and version must be non-empty".into(),
        ));
    }
    let wasm_bytes = fs::read(wasm_src.as_ref())
        .map_err(|e| PluginError::InvalidManifest(format!("failed to read wasm: {e}")))?;
    validate_wasm_component(id, wasm_src.as_ref(), &capabilities, &WasmSandboxPolicy::default())
        .map_err(|e| PluginError::InvalidManifest(e.to_string()))?;

    let wasm_sha256 = sha256_bytes_hex(&wasm_bytes);
    let wasm_file = format!("{id}.wasm");
    let manifest = PluginPackageManifest {
        id: id.to_string(),
        name: name.to_string(),
        version: version.to_string(),
        wit_contract: REQUIRED_WIT_CONTRACT.to_string(),
        wasm_file: wasm_file.clone(),
        wasm_sha256,
        capabilities,
        license: "Apache-2.0".to_string(),
    };

    let out = out_dir.as_ref();
    fs::create_dir_all(out)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to create out_dir: {e}")))?;
    fs::write(out.join(&wasm_file), &wasm_bytes)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to write wasm: {e}")))?;
    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| PluginError::InvalidManifest(e.to_string()))?;
    fs::write(out.join("nxpkg.json"), json)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to write nxpkg.json: {e}")))?;

    Ok(manifest)
}

/// Verifies a `.nxpkg` directory: WIT contract version, WASM magic bytes, and SHA-256 digest.
pub fn verify_plugin_package(pkg_dir: impl AsRef<Path>) -> Result<PluginPackageManifest, PluginError> {
    let dir = pkg_dir.as_ref();
    let raw = fs::read_to_string(dir.join("nxpkg.json"))
        .map_err(|e| PluginError::InvalidManifest(format!("missing nxpkg.json: {e}")))?;
    let manifest: PluginPackageManifest = serde_json::from_str(&raw)
        .map_err(|e| PluginError::InvalidManifest(format!("invalid nxpkg.json: {e}")))?;

    if manifest.wit_contract != REQUIRED_WIT_CONTRACT {
        return Err(PluginError::InvalidManifest(format!(
            "incompatible WIT contract `{}` (expected `{}`)",
            manifest.wit_contract, REQUIRED_WIT_CONTRACT
        )));
    }

    let wasm_bytes = fs::read(dir.join(&manifest.wasm_file))
        .map_err(|e| PluginError::InvalidManifest(format!("missing wasm file: {e}")))?;
    validate_wasm_component(&manifest.id, dir.join(&manifest.wasm_file), &manifest.capabilities, &WasmSandboxPolicy::default())
        .map_err(|e| PluginError::InvalidManifest(e.to_string()))?;

    let actual_sha = sha256_bytes_hex(&wasm_bytes);
    if actual_sha != manifest.wasm_sha256 {
        return Err(PluginError::InvalidManifest(format!(
            "SHA-256 mismatch: expected {}, got {}",
            manifest.wasm_sha256, actual_sha
        )));
    }

    Ok(manifest)
}

/// Verifies and installs a plugin package into the local Nexa plugin registry.
pub fn install_plugin_package(
    pkg_dir: impl AsRef<Path>,
    registry_root: impl AsRef<Path>,
) -> Result<PathBuf, PluginError> {
    let manifest = verify_plugin_package(&pkg_dir)?;
    let target = registry_root
        .as_ref()
        .join(&manifest.id)
        .join(&manifest.version);
    fs::create_dir_all(&target)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to create target dir: {e}")))?;

    fs::copy(
        pkg_dir.as_ref().join(&manifest.wasm_file),
        target.join(&manifest.wasm_file),
    )
    .map_err(|e| PluginError::InvalidManifest(format!("failed to copy wasm: {e}")))?;
    fs::copy(pkg_dir.as_ref().join("nxpkg.json"), target.join("nxpkg.json"))
        .map_err(|e| PluginError::InvalidManifest(format!("failed to copy manifest: {e}")))?;

    let index_path = registry_root.as_ref().join("installed.json");
    let mut index: InstalledPluginIndex = if index_path.exists() {
        let raw = fs::read_to_string(&index_path).unwrap_or_default();
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        InstalledPluginIndex::default()
    };
    index.plugins.insert(manifest.id.clone(), manifest);
    let tmp = index_path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(&index)
        .map_err(|e| PluginError::InvalidManifest(e.to_string()))?;
    fs::write(&tmp, json)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to write index: {e}")))?;
    fs::rename(&tmp, &index_path)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to commit index: {e}")))?;

    Ok(target)
}


/// Parses a strict `MAJOR.MINOR.PATCH` semantic version string.
pub fn parse_semver(version: &str) -> Result<(u64, u64, u64), PluginError> {
    let core = version.trim().split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err(PluginError::InvalidManifest(format!(
            "invalid semver `{version}`: expected MAJOR.MINOR.PATCH"
        )));
    }
    let major = parts[0].parse::<u64>().map_err(|_| PluginError::InvalidManifest(format!("invalid major in `{version}`")))?;
    let minor = parts[1].parse::<u64>().map_err(|_| PluginError::InvalidManifest(format!("invalid minor in `{version}`")))?;
    let patch = parts[2].parse::<u64>().map_err(|_| PluginError::InvalidManifest(format!("invalid patch in `{version}`")))?;
    Ok((major, minor, patch))
}

/// Checks caret-style SemVer compatibility of `candidate` against `minimum_required`.
pub fn is_semver_compatible(candidate: &str, minimum_required: &str) -> Result<bool, PluginError> {
    let (c_maj, c_min, c_pat) = parse_semver(candidate)?;
    let (m_maj, m_min, m_pat) = parse_semver(minimum_required)?;
    if m_maj > 0 {
        Ok(c_maj == m_maj && (c_min, c_pat) >= (m_min, m_pat))
    } else {
        Ok(c_maj == 0 && c_min == m_min && c_pat >= m_pat)
    }
}

/// Lists all installed plugin manifests recorded in `<registry_dir>/installed.json`.
pub fn list_installed_plugins(registry_dir: impl AsRef<Path>) -> Result<Vec<PluginPackageManifest>, PluginError> {
    let index_path = registry_dir.as_ref().join("installed.json");
    if !index_path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&index_path)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to read installed.json: {e}")))?;
    let index: InstalledPluginIndex = serde_json::from_str(&raw)
        .map_err(|e| PluginError::InvalidManifest(format!("corrupt installed.json: {e}")))?;
    Ok(index.plugins.into_values().collect())
}

/// Atomically uninstalls a plugin from `<registry_dir>`, updating `installed.json` and removing its directory.
pub fn uninstall_plugin_package(
    plugin_id: &str,
    registry_dir: impl AsRef<Path>,
) -> Result<PluginPackageManifest, PluginError> {
    let reg = registry_dir.as_ref();
    let index_path = reg.join("installed.json");
    if !index_path.exists() {
        return Err(PluginError::NotFound(plugin_id.to_string()));
    }
    let raw = fs::read_to_string(&index_path)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to read installed.json: {e}")))?;
    let mut index: InstalledPluginIndex = serde_json::from_str(&raw)
        .map_err(|e| PluginError::InvalidManifest(format!("corrupt installed.json: {e}")))?;
    let removed = index
        .plugins
        .remove(plugin_id)
        .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;

    let tmp = index_path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(&index)
        .map_err(|e| PluginError::InvalidManifest(e.to_string()))?;
    fs::write(&tmp, json)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to write index: {e}")))?;
    fs::rename(&tmp, &index_path)
        .map_err(|e| PluginError::InvalidManifest(format!("failed to commit index: {e}")))?;

    let plugin_dir = reg.join(plugin_id);
    if plugin_dir.exists() {
        let _ = fs::remove_dir_all(&plugin_dir);
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_verify_install_and_tamper_detection_work_end_to_end() {
        let base = std::env::temp_dir().join("nexa-plugin-pack-test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let wasm_src = base.join("sensor.wasm");
        // Valid minimal WASM binary header
        fs::write(&wasm_src, [0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00]).unwrap();

        let pkg_dir = base.join("dist-pkg");
        let manifest = pack_plugin(
            "dlt645-decoder",
            "DL/T645-2007 Telemetry Decoder",
            "1.0.0",
            &wasm_src,
            vec![Capability::DockPanelMount],
            &pkg_dir,
        )
        .unwrap();
        assert_eq!(manifest.wit_contract, REQUIRED_WIT_CONTRACT);

        let verified = verify_plugin_package(&pkg_dir).unwrap();
        assert_eq!(verified.wasm_sha256, manifest.wasm_sha256);

        let registry = base.join("registry");
        let installed_path = install_plugin_package(&pkg_dir, &registry).unwrap();
        assert!(installed_path.join("dlt645-decoder.wasm").exists());
        assert!(registry.join("installed.json").exists());

        // Tampering with the wasm binary must fail verification
        fs::write(
            pkg_dir.join("dlt645-decoder.wasm"),
            [0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0xFF],
        )
        .unwrap();
        assert!(verify_plugin_package(&pkg_dir).is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn list_uninstall_and_semver_compatibility_work_cleanly() {
        assert!(is_semver_compatible("1.4.2", "1.2.0").unwrap());
        assert!(!is_semver_compatible("2.0.0", "1.2.0").unwrap());
        assert!(is_semver_compatible("0.3.5", "0.3.2").unwrap());
        assert!(!is_semver_compatible("0.4.0", "0.3.2").unwrap());
        assert!(parse_semver("bad-ver").is_err());

        let base = std::env::temp_dir().join("nexa-plugin-uninstall-test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let wasm_src = base.join("mod.wasm");
        fs::write(&wasm_src, [0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00]).unwrap();
        let pkg = base.join("pkg");
        pack_plugin("modbus-ext", "Modbus TCP Ext", "1.2.0", &wasm_src, vec![Capability::DockPanelMount], &pkg).unwrap();

        let reg = base.join("reg");
        assert!(list_installed_plugins(&reg).unwrap().is_empty());
        install_plugin_package(&pkg, &reg).unwrap();
        let listed = list_installed_plugins(&reg).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "modbus-ext");

        let removed = uninstall_plugin_package("modbus-ext", &reg).unwrap();
        assert_eq!(removed.version, "1.2.0");
        assert!(list_installed_plugins(&reg).unwrap().is_empty());
        assert!(!reg.join("modbus-ext").exists());
        assert!(uninstall_plugin_package("modbus-ext", &reg).is_err());

        let _ = fs::remove_dir_all(&base);
    }
}
