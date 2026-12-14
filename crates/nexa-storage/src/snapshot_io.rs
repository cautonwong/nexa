//! Portable Authenticated-Encrypted Snapshot Envelope & Structural Snapshot Diff.
//!
//! Enables air-gapped export/import of sensitive desktop state (meter configs,
//! RBAC policies, SQLite exports) using Encrypt-then-MAC (SHA-256 CTR stream cipher
//! + HMAC-SHA256 authentication tag with domain-separated derived keys) and
//! deterministic key-level diffing.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SnapshotIoError {
    #[error("snapshot envelope authentication failed (wrong passphrase or tampered ciphertext)")]
    AuthenticationFailed,
    #[error("invalid hex encoding in snapshot envelope")]
    InvalidHex,
    #[error("snapshot JSON serialization error: {0}")]
    Serde(String),
    #[error("snapshot I/O error: {0}")]
    Io(String),
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5Cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

const SNAPSHOT_PBKDF2_ITERS: u32 = 100_000;

fn pbkdf2_hmac_sha256(passphrase: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(salt);
    salt_block.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(passphrase, &salt_block);
    let mut out = u;
    for _ in 1..iterations.max(1) {
        u = hmac_sha256(passphrase, &u);
        for (dst, src) in out.iter_mut().zip(u.iter()) {
            *dst ^= *src;
        }
    }
    out
}

fn derive_enc_and_mac_keys(passphrase: &[u8], nonce: &[u8]) -> ([u8; 32], [u8; 32]) {
    let master = pbkdf2_hmac_sha256(passphrase, nonce, SNAPSHOT_PBKDF2_ITERS);
    let mut enc_info = Vec::with_capacity(nonce.len() + 12);
    enc_info.extend_from_slice(b"nexa-enc-v2:");
    enc_info.extend_from_slice(nonce);
    let enc_key = hmac_sha256(&master, &enc_info);

    let mut mac_info = Vec::with_capacity(nonce.len() + 12);
    mac_info.extend_from_slice(b"nexa-mac-v2:");
    mac_info.extend_from_slice(nonce);
    let mac_key = hmac_sha256(&master, &mac_info);

    (enc_key, mac_key)
}

fn sha256_ctr_xor(enc_key: &[u8; 32], nonce: &[u8], input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut counter: u64 = 0;
    for chunk in input.chunks(32) {
        let mut hasher = Sha256::new();
        hasher.update(enc_key);
        hasher.update(nonce);
        hasher.update(counter.to_be_bytes());
        let block = hasher.finalize();
        for (i, &b) in chunk.iter().enumerate() {
            out.push(b ^ block[i]);
        }
        counter += 1;
    }
    out
}

fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn from_hex(hex: &str) -> Result<Vec<u8>, SnapshotIoError> {
    if hex.len() % 2 != 0 {
        return Err(SnapshotIoError::InvalidHex);
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    for chunk in hex.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(chunk).map_err(|_| SnapshotIoError::InvalidHex)?;
        let b = u8::from_str_radix(s, 16).map_err(|_| SnapshotIoError::InvalidHex)?;
        out.push(b);
    }
    Ok(out)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Self-describing authenticated-encrypted snapshot file envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedSnapshotEnvelope {
    pub format: String,
    pub cipher: String,
    pub label: String,
    pub nonce_hex: String,
    pub ciphertext_hex: String,
    pub mac_hex: String,
}

impl EncryptedSnapshotEnvelope {
    /// Encrypts `payload` with Encrypt-then-MAC (`SHA256-CTR + HMAC-SHA256`).
    pub fn seal(
        label: impl Into<String>,
        payload: &BTreeMap<String, Value>,
        passphrase: &str,
        nonce: &[u8],
    ) -> Result<Self, SnapshotIoError> {
        let label = label.into();
        let plaintext = serde_json::to_vec(payload)
            .map_err(|e| SnapshotIoError::Serde(e.to_string()))?;
        let (enc_key, mac_key) = derive_enc_and_mac_keys(passphrase.as_bytes(), nonce);
        let ciphertext = sha256_ctr_xor(&enc_key, nonce, &plaintext);

        let mut mac_input = Vec::with_capacity(label.len() + nonce.len() + ciphertext.len() + 2);
        mac_input.extend_from_slice(label.as_bytes());
        mac_input.push(0);
        mac_input.extend_from_slice(nonce);
        mac_input.push(0);
        mac_input.extend_from_slice(&ciphertext);
        let mac = hmac_sha256(&mac_key, &mac_input);

        Ok(Self {
            format: "nexa-snapshot-v1".into(),
            cipher: "SHA256-CTR+HMAC-SHA256".into(),
            label,
            nonce_hex: to_hex(nonce),
            ciphertext_hex: to_hex(&ciphertext),
            mac_hex: to_hex(&mac),
        })
    }

    /// Verifies the HMAC-SHA256 tag in constant time before decrypting and parsing JSON.
    pub fn open(&self, passphrase: &str) -> Result<BTreeMap<String, Value>, SnapshotIoError> {
        let nonce = from_hex(&self.nonce_hex)?;
        let ciphertext = from_hex(&self.ciphertext_hex)?;
        let expected_mac = from_hex(&self.mac_hex)?;

        let (enc_key, mac_key) = derive_enc_and_mac_keys(passphrase.as_bytes(), &nonce);
        let mut mac_input = Vec::with_capacity(self.label.len() + nonce.len() + ciphertext.len() + 2);
        mac_input.extend_from_slice(self.label.as_bytes());
        mac_input.push(0);
        mac_input.extend_from_slice(&nonce);
        mac_input.push(0);
        mac_input.extend_from_slice(&ciphertext);
        let actual_mac = hmac_sha256(&mac_key, &mac_input);

        if !constant_time_eq(&actual_mac, &expected_mac) {
            return Err(SnapshotIoError::AuthenticationFailed);
        }

        let plaintext = sha256_ctr_xor(&enc_key, &nonce, &ciphertext);
        serde_json::from_slice(&plaintext).map_err(|e| SnapshotIoError::Serde(e.to_string()))
    }

    pub fn save_atomic(&self, path: impl AsRef<Path>) -> Result<(), SnapshotIoError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| SnapshotIoError::Serde(e.to_string()))?;
        let tmp = path.with_extension("snap.tmp");
        fs::write(&tmp, body).map_err(|e| SnapshotIoError::Io(e.to_string()))?;
        fs::rename(&tmp, path).map_err(|e| SnapshotIoError::Io(e.to_string()))?;
        Ok(())
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, SnapshotIoError> {
        let raw = fs::read_to_string(path).map_err(|e| SnapshotIoError::Io(e.to_string()))?;
        serde_json::from_str(&raw).map_err(|e| SnapshotIoError::Serde(e.to_string()))
    }
}

/// Structural diff between two key-value snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub modified: Vec<String>,
    pub unchanged_count: usize,
}

pub fn diff_snapshots(
    before: &BTreeMap<String, Value>,
    after: &BTreeMap<String, Value>,
) -> SnapshotDiff {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();
    let mut unchanged_count = 0;

    for (k, v_before) in before {
        match after.get(k) {
            None => removed.push(k.clone()),
            Some(v_after) if v_after != v_before => modified.push(k.clone()),
            Some(_) => unchanged_count += 1,
        }
    }
    for k in after.keys() {
        if !before.contains_key(k) {
            added.push(k.clone());
        }
    }
    SnapshotDiff {
        added,
        removed,
        modified,
        unchanged_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn encrypted_snapshot_roundtrips_rejects_tampering_and_computes_diff() {
        let mut snap_a = BTreeMap::new();
        snap_a.insert("meter.addr".into(), json!("200000000001"));
        snap_a.insert("baud".into(), json!(2400));
        snap_a.insert("legacy_flag".into(), json!(true));

        let env = EncryptedSnapshotEnvelope::seal(
            "station-north",
            &snap_a,
            "AirGap-Secret-2026!",
            b"nonce-0123456789",
        )
        .unwrap();

        // Ciphertext must not leak plaintext strings
        assert!(!env.ciphertext_hex.contains("200000000001"));

        let path = std::env::temp_dir().join("nexa-storage-enc-snap.json");
        env.save_atomic(&path).unwrap();
        let loaded = EncryptedSnapshotEnvelope::load(&path).unwrap();
        let _ = fs::remove_file(&path);

        // Wrong passphrase rejected
        assert_eq!(
            loaded.open("wrong-passphrase").unwrap_err(),
            SnapshotIoError::AuthenticationFailed
        );

        // Tampered ciphertext rejected before decryption
        let mut tampered = loaded.clone();
        let first = tampered.ciphertext_hex.as_bytes()[0];
        let flipped = if first == b'0' { "1" } else { "0" };
        tampered.ciphertext_hex.replace_range(0..1, flipped);
        assert_eq!(
            tampered.open("AirGap-Secret-2026!").unwrap_err(),
            SnapshotIoError::AuthenticationFailed
        );

        // Valid open recovers exact payload
        let opened = loaded.open("AirGap-Secret-2026!").unwrap();
        assert_eq!(opened, snap_a);

        // Structural diff
        let mut snap_b = snap_a.clone();
        snap_b.insert("baud".into(), json!(9600));
        snap_b.remove("legacy_flag");
        snap_b.insert("parity".into(), json!("Even"));

        let diff = diff_snapshots(&snap_a, &snap_b);
        assert_eq!(diff.added, vec!["parity"]);
        assert_eq!(diff.removed, vec!["legacy_flag"]);
        assert_eq!(diff.modified, vec!["baud"]);
        assert_eq!(diff.unchanged_count, 1);
    }
}
