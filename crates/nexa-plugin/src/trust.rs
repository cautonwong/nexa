use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Capability, PluginError, PluginPackageManifest};

/// Computes standard RFC 2104 HMAC-SHA256 using `sha2::Sha256` (block size 64 bytes).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5Cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let out = outer.finalize();
    let mut result = [0u8; 32];
    result.copy_from_slice(&out);
    result
}

pub fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    let mac = hmac_sha256(key, message);
    let mut hex = String::with_capacity(64);
    for b in mac {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

/// Constant-time verification of a hex-encoded HMAC-SHA256 signature.
pub fn verify_hmac_sha256_hex(key: &[u8], message: &[u8], expected_hex: &str) -> bool {
    let computed = hmac_sha256_hex(key, message);
    if computed.len() != expected_hex.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in computed.bytes().zip(expected_hex.bytes()) {
        diff |= a ^ b.to_ascii_lowercase();
    }
    diff == 0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginSignature {
    pub key_id: String,
    pub algorithm: String,
    pub signature_hex: String,
}

#[derive(Serialize)]
struct CanonicalManifestPayload<'a> {
    domain: &'static str,
    id: &'a str,
    version: &'a str,
    wit_contract: &'a str,
    wasm_file: &'a str,
    wasm_sha256: &'a str,
    capabilities: &'a [Capability],
}

/// Multi-key publisher trust store supporting key rotation by `key_id`.
#[derive(Debug, Default)]
pub struct PublisherKeyring {
    keys: HashMap<String, Vec<u8>>,
}

impl PublisherKeyring {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_key(&mut self, key_id: impl Into<String>, secret: impl Into<Vec<u8>>) {
        self.keys.insert(key_id.into(), secret.into());
    }

    fn canonical_payload(manifest: &PluginPackageManifest) -> Result<Vec<u8>, PluginError> {
        let payload = CanonicalManifestPayload {
            domain: "nexa-plugin-sig-v2",
            id: &manifest.id,
            version: &manifest.version,
            wit_contract: &manifest.wit_contract,
            wasm_file: &manifest.wasm_file,
            wasm_sha256: &manifest.wasm_sha256,
            capabilities: &manifest.capabilities,
        };
        serde_json::to_vec(&payload)
            .map_err(|e| PluginError::InvalidManifest(format!("failed to encode canonical payload: {e}")))
    }

    pub fn sign_manifest(
        &self,
        key_id: &str,
        manifest: &PluginPackageManifest,
    ) -> Result<PluginSignature, PluginError> {
        let key = self
            .keys
            .get(key_id)
            .ok_or_else(|| PluginError::InvalidManifest(format!("unknown signing key `{key_id}`")))?;
        let payload = Self::canonical_payload(manifest)?;
        Ok(PluginSignature {
            key_id: key_id.to_string(),
            algorithm: "HMAC-SHA256".into(),
            signature_hex: hmac_sha256_hex(key, &payload),
        })
    }

    pub fn verify_manifest(
        &self,
        manifest: &PluginPackageManifest,
        sig: &PluginSignature,
    ) -> Result<(), PluginError> {
        if sig.algorithm != "HMAC-SHA256" {
            return Err(PluginError::InvalidManifest(format!(
                "unsupported signature algorithm `{}`",
                sig.algorithm
            )));
        }
        let key = self
            .keys
            .get(&sig.key_id)
            .ok_or_else(|| PluginError::InvalidManifest(format!("untrusted key_id `{}`", sig.key_id)))?;
        let payload = Self::canonical_payload(manifest)?;
        if !verify_hmac_sha256_hex(key, &payload, &sig.signature_hex) {
            return Err(PluginError::InvalidManifest(format!(
                "signature verification failed for plugin `{}`",
                manifest.id
            )));
        }
        Ok(())
    }
}

/// Revocation list blocking compromised plugin IDs or specific WASM SHA-256 digests.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct PluginRevocationList {
    pub revoked_ids: HashSet<String>,
    pub revoked_sha256: HashSet<String>,
}

impl PluginRevocationList {
    pub fn revoke_plugin_id(&mut self, id: impl Into<String>) {
        self.revoked_ids.insert(id.into());
    }

    pub fn revoke_wasm_digest(&mut self, sha256_hex: impl Into<String>) {
        self.revoked_sha256.insert(sha256_hex.into().to_ascii_lowercase());
    }

    pub fn check_allowed(&self, manifest: &PluginPackageManifest) -> Result<(), PluginError> {
        if self.revoked_ids.contains(&manifest.id) {
            return Err(PluginError::InvalidManifest(format!(
                "plugin `{}` is revoked by security policy",
                manifest.id
            )));
        }
        if self
            .revoked_sha256
            .contains(&manifest.wasm_sha256.to_ascii_lowercase())
        {
            return Err(PluginError::InvalidManifest(format!(
                "plugin `{}` binary digest `{}` is revoked",
                manifest.id, manifest.wasm_sha256
            )));
        }
        Ok(())
    }
}

/// Returns capabilities present in `new_caps` that were NOT granted in `old_caps` (privilege escalation guard).
pub fn diff_capability_escalation(
    old_caps: &[Capability],
    new_caps: &[Capability],
) -> Vec<Capability> {
    let old_set: HashSet<&Capability> = old_caps.iter().collect();
    new_caps
        .iter()
        .filter(|c| !old_set.contains(c))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::REQUIRED_WIT_CONTRACT;

    #[test]
    fn hmac_sha256_matches_rfc4231_official_test_vectors() {
        // RFC 4231 Test Case 1
        let key1 = [0x0bu8; 20];
        let data1 = b"Hi There";
        assert_eq!(
            hmac_sha256_hex(&key1, data1),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );

        // RFC 4231 Test Case 2
        let key2 = b"Jefe";
        let data2 = b"what do ya want for nothing?";
        assert_eq!(
            hmac_sha256_hex(key2, data2),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn keyring_verifies_signatures_enforces_revocation_and_detects_capability_escalation() {
        let mut keyring = PublisherKeyring::new();
        keyring.add_key("pub-2026-v1", b"super-secret-signing-key-32bytes".to_vec());

        let manifest = PluginPackageManifest {
            id: "dlt645-pro".into(),
            name: "DL/T645 Pro".into(),
            version: "2.0.0".into(),
            wit_contract: REQUIRED_WIT_CONTRACT.into(),
            wasm_file: "dlt645-pro.wasm".into(),
            wasm_sha256: "abcdef0123456789".into(),
            license: "MIT".into(),
            capabilities: vec![Capability::DockPanelMount],
        };

        let sig = keyring.sign_manifest("pub-2026-v1", &manifest).unwrap();
        assert!(keyring.verify_manifest(&manifest, &sig).is_ok());

        // Tampered version must fail verification
        let mut tampered = manifest.clone();
        tampered.version = "2.0.1".into();
        assert!(keyring.verify_manifest(&tampered, &sig).is_err());

        // Revocation list blocks compromised digest
        let mut crl = PluginRevocationList::default();
        assert!(crl.check_allowed(&manifest).is_ok());
        crl.revoke_wasm_digest("ABCDEF0123456789");
        assert!(crl.check_allowed(&manifest).is_err());

        // Capability escalation detector catches newly requested capabilities
        let escalated = diff_capability_escalation(
            &[Capability::DockPanelMount],
            &[Capability::DockPanelMount, Capability::ClipboardWrite],
        );
        assert_eq!(escalated, vec![Capability::ClipboardWrite]);
    }

    #[test]
    fn tampering_with_capabilities_or_wasm_file_invalidates_signature() {
        let mut keyring = PublisherKeyring::new();
        keyring.add_key("pub-2026-v2", b"signing-key-material-for-tests".to_vec());

        let manifest = PluginPackageManifest {
            id: "meter-plugin".into(),
            name: "Meter Plugin".into(),
            version: "1.0.0".into(),
            wit_contract: REQUIRED_WIT_CONTRACT.into(),
            wasm_file: "meter-plugin.wasm".into(),
            wasm_sha256: "0123456789abcdef".into(),
            license: "Apache-2.0".into(),
            capabilities: vec![Capability::DockPanelMount],
        };

        let sig = keyring.sign_manifest("pub-2026-v2", &manifest).unwrap();
        assert!(keyring.verify_manifest(&manifest, &sig).is_ok());

        let mut cap_tampered = manifest.clone();
        cap_tampered.capabilities.push(Capability::ClipboardWrite);
        assert!(keyring.verify_manifest(&cap_tampered, &sig).is_err());

        let mut file_tampered = manifest.clone();
        file_tampered.wasm_file = "other.wasm".into();
        assert!(keyring.verify_manifest(&file_tampered, &sig).is_err());
    }
}
