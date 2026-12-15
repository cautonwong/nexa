//! Tamper-proof binary delta auto-update engine with strict `< 30%` size gate.
//!
//! Inspired by Velopack and `tauri-updater-delta-release`:
//! - Generates compact chunk-indexed binary patches (`Copy` + `Insert`) between release versions.
//! - Enforces `DELTA_MAX_RATIO` (30%): if a patch is not strictly smaller than 30% of the full
//!   target binary, release planning automatically falls back to full-binary distribution.
//! - Verifies SHA-256 of BOTH the base binary (pre-apply) and the reconstructed target binary
//!   (post-apply) so corrupted or tampered patches are never committed.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

use crate::OsError;

/// Maximum allowed `patch_size / target_size` ratio for publishing a delta update (30%).
pub const DELTA_MAX_RATIO: f64 = 0.30;
/// Maximum reconstructed binary length permitted by `apply_delta_verified` (256 MiB).
pub const MAX_DELTA_TARGET_LEN: u64 = 256 * 1024 * 1024;
const CHUNK_SIZE: usize = 64;

/// Single binary reconstruction instruction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeltaOp {
    /// Copy `len` bytes from `base[offset..offset + len]`.
    Copy { offset: u64, len: u64 },
    /// Append literal bytes not found in `base`.
    Insert { data: Vec<u8> },
}

/// Self-verifying binary delta patch between two release artifacts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexaDeltaPatch {
    pub magic: String,
    pub base_sha256: String,
    pub target_sha256: String,
    pub target_len: u64,
    pub ops: Vec<DeltaOp>,
}

impl NexaDeltaPatch {
    /// Estimates the compact binary wire size of this patch in bytes.
    pub fn wire_size_bytes(&self) -> usize {
        // Header (magic + two 32B hashes + 8B len) + per-op overhead.
        let mut size = 78usize;
        for op in &self.ops {
            match op {
                DeltaOp::Copy { .. } => size += 13,
                DeltaOp::Insert { data } => size += 5 + data.len(),
            }
        }
        size
    }
}

/// Release distribution decision governed by [`DELTA_MAX_RATIO`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ReleaseArtifactPlan {
    Delta {
        patch: NexaDeltaPatch,
        wire_bytes: usize,
        ratio: f64,
    },
    FullFallback {
        target_sha256: String,
        target_bytes: usize,
        rejected_delta_ratio: f64,
    },
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

fn hash_chunk(chunk: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in chunk {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Generates a binary delta patch from `base` to `target` using fixed-block indexing and
/// greedy forward match extension.
pub fn generate_delta_patch(base: &[u8], target: &[u8]) -> NexaDeltaPatch {
    let mut index: HashMap<u64, usize> = HashMap::new();
    let mut pos = 0usize;
    while pos + CHUNK_SIZE <= base.len() {
        let h = hash_chunk(&base[pos..pos + CHUNK_SIZE]);
        index.entry(h).or_insert(pos);
        pos += CHUNK_SIZE;
    }

    let mut ops: Vec<DeltaOp> = Vec::new();
    let mut pending_insert: Vec<u8> = Vec::new();
    let mut i = 0usize;

    while i < target.len() {
        let mut matched = None;
        if i + CHUNK_SIZE <= target.len() {
            let h = hash_chunk(&target[i..i + CHUNK_SIZE]);
            if let Some(&base_off) = index.get(&h) {
                if base[base_off..base_off + CHUNK_SIZE] == target[i..i + CHUNK_SIZE] {
                    let mut len = CHUNK_SIZE;
                    while base_off + len < base.len()
                        && i + len < target.len()
                        && base[base_off + len] == target[i + len]
                    {
                        len += 1;
                    }
                    matched = Some((base_off, len));
                }
            }
        }

        if let Some((base_off, len)) = matched {
            if !pending_insert.is_empty() {
                ops.push(DeltaOp::Insert {
                    data: std::mem::take(&mut pending_insert),
                });
            }
            // Coalesce adjacent Copy ops if contiguous.
            let coalesced = match ops.last_mut() {
                Some(DeltaOp::Copy { offset, len: prev_len })
                    if *offset + *prev_len == base_off as u64 =>
                {
                    *prev_len += len as u64;
                    true
                }
                _ => false,
            };
            if !coalesced {
                ops.push(DeltaOp::Copy {
                    offset: base_off as u64,
                    len: len as u64,
                });
            }
            i += len;
        } else {
            pending_insert.push(target[i]);
            i += 1;
        }
    }

    if !pending_insert.is_empty() {
        ops.push(DeltaOp::Insert {
            data: pending_insert,
        });
    }

    NexaDeltaPatch {
        magic: "NXDLT1".into(),
        base_sha256: sha256_hex(base),
        target_sha256: sha256_hex(target),
        target_len: target.len() as u64,
        ops,
    }
}

/// Plans whether to publish a delta patch or fall back to full binary using the `< 30%` gate.
pub fn plan_release_artifact(base: &[u8], target: &[u8]) -> ReleaseArtifactPlan {
    let patch = generate_delta_patch(base, target);
    let wire_bytes = patch.wire_size_bytes();
    let ratio = if target.is_empty() {
        1.0
    } else {
        (wire_bytes as f64) / (target.len() as f64)
    };
    if ratio < DELTA_MAX_RATIO {
        ReleaseArtifactPlan::Delta {
            patch,
            wire_bytes,
            ratio,
        }
    } else {
        ReleaseArtifactPlan::FullFallback {
            target_sha256: patch.target_sha256,
            target_bytes: target.len(),
            rejected_delta_ratio: ratio,
        }
    }
}

/// Reconstructs the target binary from `base` and `patch`, enforcing pre- and post-SHA-256 checks.
pub fn apply_delta_verified(base: &[u8], patch: &NexaDeltaPatch) -> Result<Vec<u8>, OsError> {
    if patch.magic != "NXDLT1" {
        return Err(OsError::Other("invalid delta patch magic".into()));
    }
    if patch.target_len > MAX_DELTA_TARGET_LEN {
        return Err(OsError::Other(format!(
            "delta target_len {} exceeds cap {MAX_DELTA_TARGET_LEN}",
            patch.target_len
        )));
    }
    let target_len = usize::try_from(patch.target_len)
        .map_err(|_| OsError::Other("delta target_len overflow".into()))?;
    let actual_base = sha256_hex(base);
    if actual_base != patch.base_sha256 {
        return Err(OsError::Other(format!(
            "delta base SHA-256 mismatch: expected {}, got {}",
            patch.base_sha256, actual_base
        )));
    }

    let mut out = Vec::with_capacity(target_len);
    for op in &patch.ops {
        match op {
            DeltaOp::Copy { offset, len } => {
                let start = usize::try_from(*offset)
                    .map_err(|_| OsError::Other("delta copy offset overflow".into()))?;
                let copy_len = usize::try_from(*len)
                    .map_err(|_| OsError::Other("delta copy length overflow".into()))?;
                let end = start
                    .checked_add(copy_len)
                    .ok_or_else(|| OsError::Other("delta copy overflow".into()))?;
                if end > base.len() {
                    return Err(OsError::Other("delta copy out of base bounds".into()));
                }
                let next_len = out
                    .len()
                    .checked_add(copy_len)
                    .ok_or_else(|| OsError::Other("delta output length overflow".into()))?;
                if next_len > target_len {
                    return Err(OsError::Other("delta output exceeds target_len".into()));
                }
                out.extend_from_slice(&base[start..end]);
            }
            DeltaOp::Insert { data } => {
                let next_len = out
                    .len()
                    .checked_add(data.len())
                    .ok_or_else(|| OsError::Other("delta output length overflow".into()))?;
                if next_len > target_len {
                    return Err(OsError::Other("delta output exceeds target_len".into()));
                }
                out.extend_from_slice(data);
            }
        }
    }

    if out.len() as u64 != patch.target_len {
        return Err(OsError::Other("delta output length mismatch".into()));
    }
    let actual_target = sha256_hex(&out);
    if actual_target != patch.target_sha256 {
        return Err(OsError::Other("delta target SHA-256 verification failed".into()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_binary_upgrade_produces_sub_30pct_delta_and_applies_bit_exact() {
        let mut base = vec![0u8; 64 * 1024];
        for (i, b) in base.iter_mut().enumerate() {
            *b = ((i * 31 + 7) & 0xff) as u8;
        }
        let mut target = base.clone();
        // Patch 128 bytes in the middle (typical point release).
        for b in &mut target[20_000..20_128] {
            *b ^= 0xA5;
        }

        match plan_release_artifact(&base, &target) {
            ReleaseArtifactPlan::Delta { patch, ratio, .. } => {
                assert!(ratio < 0.05, "expected tiny delta ratio, got {ratio}");
                let rebuilt = apply_delta_verified(&base, &patch).expect("apply delta");
                assert_eq!(rebuilt, target);
            }
            ReleaseArtifactPlan::FullFallback { .. } => {
                panic!("small binary edit must produce a delta artifact");
            }
        }
    }

    #[test]
    fn completely_different_binary_triggers_30pct_full_fallback_and_rejects_tampering() {
        let base: Vec<u8> = (0..4096u32).map(|i| (i & 0xff) as u8).collect();
        let target: Vec<u8> = (0..4096u32).map(|i| ((i * 17 + 13) & 0xff) as u8).collect();
        assert!(matches!(
            plan_release_artifact(&base, &target),
            ReleaseArtifactPlan::FullFallback { .. }
        ));

        let patch = generate_delta_patch(&base, &target);
        let mut tampered_base = base.clone();
        tampered_base[0] ^= 0xff;
        assert!(apply_delta_verified(&tampered_base, &patch).is_err());
    }
}
