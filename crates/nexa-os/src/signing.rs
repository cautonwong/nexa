//! RFC 8032 Ed25519 asymmetric cryptographic signing & verification for Nexa releases,
//! `.nexadelta` binary patches, and plugin packages.
//!
//! Replaces trust-on-checksum-only (SHA-256) with unforgeable publisher signatures powered
//! by `ring::signature::Ed25519KeyPair`, matching Tauri Updater / Minisign security guarantees.

use crate::delta_update::NexaDeltaPatch;
use crate::vault::sha256_hex;
use crate::OsError;
use ring::rand::SystemRandom;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

/// Canonical Ed25519 signature envelope stored alongside release binaries or `.nexadelta` patches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedArtifactEnvelope {
    pub algorithm: String,
    pub key_id: String,
    pub public_key_hex: String,
    pub payload_sha256: String,
    pub payload_bytes: u64,
    pub signature_hex: String,
}

/// Generated Ed25519 key material (PKCS#8 v2 private document + raw 32-byte public key).
#[derive(Debug, Clone)]
pub struct Ed25519KeyMaterial {
    pub pkcs8_der: Vec<u8>,
    pub public_key_bytes: Vec<u8>,
    pub key_id: String,
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn decode_hex(hex: &str) -> Result<Vec<u8>, OsError> {
    let clean = hex.trim();
    if !clean.len().is_multiple_of(2) {
        return Err(OsError::Other("hex string must have even length".into()));
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for pair in clean.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(pair)
            .map_err(|_| OsError::Other("non-UTF8 hex input".into()))?;
        let val = u8::from_str_radix(s, 16)
            .map_err(|_| OsError::Other(format!("invalid hex byte `{s}`")))?;
        out.push(val);
    }
    Ok(out)
}

impl Ed25519KeyMaterial {
    /// Generates a fresh cryptographically secure Ed25519 keypair using OS CSPRNG.
    pub fn generate() -> Result<Self, OsError> {
        let rng = SystemRandom::new();
        let doc = Ed25519KeyPair::generate_pkcs8(&rng)
            .map_err(|_| OsError::Other("failed to generate Ed25519 keypair".into()))?;
        Self::from_pkcs8(doc.as_ref())
    }

    /// Loads an existing Ed25519 keypair from PKCS#8 DER bytes.
    pub fn from_pkcs8(pkcs8_der: &[u8]) -> Result<Self, OsError> {
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8_der)
            .map_err(|_| OsError::Other("invalid Ed25519 PKCS#8 private key".into()))?;
        let pub_bytes = kp.public_key().as_ref().to_vec();
        let key_id = sha256_hex(&pub_bytes)[..16].to_string();
        Ok(Self {
            pkcs8_der: pkcs8_der.to_vec(),
            public_key_bytes: pub_bytes,
            key_id,
        })
    }

    pub fn public_key_hex(&self) -> String {
        encode_hex(&self.public_key_bytes)
    }

    /// Produces an RFC 8032 Ed25519 signature over `payload`.
    pub fn sign_bytes(&self, payload: &[u8]) -> Result<Vec<u8>, OsError> {
        let kp = Ed25519KeyPair::from_pkcs8(&self.pkcs8_der)
            .map_err(|_| OsError::Other("invalid Ed25519 PKCS#8 private key".into()))?;
        Ok(kp.sign(payload).as_ref().to_vec())
    }

    /// Signs `payload` and wraps the signature in a canonical [`SignedArtifactEnvelope`].
    pub fn sign_artifact(&self, payload: &[u8]) -> Result<SignedArtifactEnvelope, OsError> {
        let sig = self.sign_bytes(payload)?;
        Ok(SignedArtifactEnvelope {
            algorithm: "ed25519".into(),
            key_id: self.key_id.clone(),
            public_key_hex: self.public_key_hex(),
            payload_sha256: sha256_hex(payload),
            payload_bytes: payload.len() as u64,
            signature_hex: encode_hex(&sig),
        })
    }
}

/// Verifies a raw Ed25519 signature against a pinned 32-byte public key.
pub fn verify_ed25519(
    pinned_public_key: &[u8],
    payload: &[u8],
    signature: &[u8],
) -> Result<(), OsError> {
    let verifier = UnparsedPublicKey::new(&ED25519, pinned_public_key);
    verifier
        .verify(payload, signature)
        .map_err(|_| OsError::Other("Ed25519 signature verification failed".into()))
}

/// Verifies a [`SignedArtifactEnvelope`] against a pinned public key hex string and raw payload bytes.
pub fn verify_artifact_envelope(
    pinned_public_key_hex: &str,
    payload: &[u8],
    envelope: &SignedArtifactEnvelope,
) -> Result<(), OsError> {
    if envelope.algorithm != "ed25519" {
        return Err(OsError::Other(format!(
            "unsupported signature algorithm `{}`",
            envelope.algorithm
        )));
    }
    if envelope.payload_bytes != payload.len() as u64 {
        return Err(OsError::Other("signed payload byte length mismatch".into()));
    }
    let actual_sha = sha256_hex(payload);
    if actual_sha != envelope.payload_sha256 {
        return Err(OsError::Other("signed payload SHA-256 mismatch".into()));
    }
    let pub_bytes = decode_hex(pinned_public_key_hex)?;
    let sig_bytes = decode_hex(&envelope.signature_hex)?;
    verify_ed25519(&pub_bytes, payload, &sig_bytes)
}

/// Signs a serialized [`NexaDeltaPatch`] for tamper-proof delta auto-updates.
pub fn sign_delta_patch(
    key: &Ed25519KeyMaterial,
    patch: &NexaDeltaPatch,
) -> Result<SignedArtifactEnvelope, OsError> {
    let wire = serde_json::to_vec(patch)
        .map_err(|e| OsError::Other(format!("failed to serialize delta patch: {e}")))?;
    key.sign_artifact(&wire)
}

/// Verifies a [`NexaDeltaPatch`] against a pinned publisher Ed25519 public key.
pub fn verify_delta_patch(
    pinned_public_key_hex: &str,
    patch: &NexaDeltaPatch,
    envelope: &SignedArtifactEnvelope,
) -> Result<(), OsError> {
    let wire = serde_json::to_vec(patch)
        .map_err(|e| OsError::Other(format!("failed to serialize delta patch: {e}")))?;
    verify_artifact_envelope(pinned_public_key_hex, &wire, envelope)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta_update::generate_delta_patch;

    #[test]
    fn ed25519_signs_and_verifies_artifact_and_rejects_tampering_or_wrong_key() {
        let key = Ed25519KeyMaterial::generate().unwrap();
        let other_key = Ed25519KeyMaterial::generate().unwrap();
        let payload = b"nexa-v18-release-binary-bytes";

        let env = key.sign_artifact(payload).unwrap();
        verify_artifact_envelope(&key.public_key_hex(), payload, &env).unwrap();

        // Tampered payload MUST fail
        assert!(verify_artifact_envelope(&key.public_key_hex(), b"nexa-v18-release-binary-byteX", &env).is_err());

        // Wrong pinned public key MUST fail
        assert!(verify_artifact_envelope(&other_key.public_key_hex(), payload, &env).is_err());
    }

    #[test]
    fn ed25519_signs_and_verifies_delta_patch_end_to_end() {
        let key = Ed25519KeyMaterial::generate().unwrap();
        let old_bin = b"NEXA-CORE-V1-".repeat(512);
        let mut new_bin = old_bin.clone();
        new_bin[256..264].copy_from_slice(b"PATCHED!");
        let patch = generate_delta_patch(&old_bin, &new_bin);

        let env = sign_delta_patch(&key, &patch).unwrap();
        verify_delta_patch(&key.public_key_hex(), &patch, &env).unwrap();

        let mut tampered = patch;
        tampered.target_len += 1;
        assert!(verify_delta_patch(&key.public_key_hex(), &tampered, &env).is_err());
    }
}
