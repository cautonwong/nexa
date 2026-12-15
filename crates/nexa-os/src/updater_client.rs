//! Release manifest parser, SemVer upgrade planner, and SHA-256 verified auto-update client.
//!
//! Connects GitHub Releases `release-manifest.json` (`nexa-release-manifest-v1`)
//! directly to `TransactionalUpdater` for atomic, rollback-safe desktop self-updates.

use std::fs;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::is_newer_semver;
use crate::vault::{TransactionalUpdater, sha256_hex};

pub const RELEASE_MANIFEST_SCHEMA_V1: &str = "nexa-release-manifest-v1";

#[derive(Debug, Error)]
pub enum UpdaterClientError {
    #[error("invalid release-manifest JSON: {0}")]
    ParseError(String),
    #[error("unsupported release manifest schema `{0}`")]
    UnsupportedSchema(String),
    #[error("SHA-256 verification failed for `{asset}`: expected {expected}, got {actual}")]
    ChecksumMismatch {
        asset: String,
        expected: String,
        actual: String,
    },
    #[error("update apply failed: {0}")]
    ApplyFailed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAssetEntry {
    pub name: String,
    pub target: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifestV1 {
    pub schema: String,
    pub tag: String,
    pub version: String,
    pub repository: String,
    pub assets: Vec<ReleaseAssetEntry>,
}

/// Concrete verified upgrade plan selected for the current host target and app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatePlan {
    pub current_version: String,
    pub latest_version: String,
    pub tag: String,
    pub asset_name: String,
    pub target: String,
    pub expected_sha256: String,
    pub size_bytes: u64,
    pub download_url: String,
}

fn is_safe_asset_name(name: &str) -> bool {
    if name.is_empty() || name.contains('/') || name.contains('\\') {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None))
}

/// Client that evaluates `release-manifest.json`, verifies SHA-256 digests, and
/// stages atomic updates via `TransactionalUpdater`.
pub struct ReleaseManifestClient {
    manifest: ReleaseManifestV1,
}

impl ReleaseManifestClient {
    pub fn from_json(raw: &str) -> Result<Self, UpdaterClientError> {
        let manifest: ReleaseManifestV1 = serde_json::from_str(raw)
            .map_err(|e| UpdaterClientError::ParseError(e.to_string()))?;
        if manifest.schema != RELEASE_MANIFEST_SCHEMA_V1 {
            return Err(UpdaterClientError::UnsupportedSchema(manifest.schema));
        }
        for asset in &manifest.assets {
            if !is_safe_asset_name(&asset.name) {
                return Err(UpdaterClientError::ParseError(format!(
                    "unsafe asset name `{}`",
                    asset.name
                )));
            }
        }
        Ok(Self { manifest })
    }

    pub fn manifest(&self) -> &ReleaseManifestV1 {
        &self.manifest
    }

    /// Checks whether `manifest.version` is newer than `current_version` and locates
    /// the best matching asset for `target_triple` and `app_slug_hint` (e.g. `"NexaMeterStudio"`).
    pub fn plan_upgrade(
        &self,
        current_version: &str,
        target_triple: &str,
        app_slug_hint: &str,
    ) -> Option<UpdatePlan> {
        if !is_newer_semver(current_version, &self.manifest.version) {
            return None;
        }
        let hint_lower = app_slug_hint.to_ascii_lowercase();
        let asset = self
            .manifest
            .assets
            .iter()
            .find(|a| {
                a.target == target_triple
                    && a.name.to_ascii_lowercase().contains(&hint_lower)
            })
            .or_else(|| self.manifest.assets.iter().find(|a| a.target == target_triple))?;

        let download_url = format!(
            "https://github.com/{}/releases/download/{}/{}",
            self.manifest.repository, self.manifest.tag, asset.name
        );

        Some(UpdatePlan {
            current_version: current_version.to_string(),
            latest_version: self.manifest.version.clone(),
            tag: self.manifest.tag.clone(),
            asset_name: asset.name.clone(),
            target: asset.target.clone(),
            expected_sha256: asset.sha256.clone(),
            size_bytes: asset.size_bytes,
            download_url,
        })
    }

    /// Verifies downloaded payload bytes against the plan's expected SHA-256 digest.
    pub fn verify_payload(plan: &UpdatePlan, bytes: &[u8]) -> Result<(), UpdaterClientError> {
        let actual = sha256_hex(bytes);
        if !actual.eq_ignore_ascii_case(plan.expected_sha256.trim()) {
            return Err(UpdaterClientError::ChecksumMismatch {
                asset: plan.asset_name.clone(),
                expected: plan.expected_sha256.clone(),
                actual,
            });
        }
        Ok(())
    }

    /// Verifies `payload_bytes`, stages it into `staging_dir`, and applies it atomically
    /// with rollback protection via `TransactionalUpdater`.
    pub fn verify_and_apply(
        plan: &UpdatePlan,
        payload_bytes: &[u8],
        staging_dir: &Path,
        active_binary_path: &Path,
    ) -> Result<TransactionalUpdater, UpdaterClientError> {
        if !is_safe_asset_name(&plan.asset_name) {
            return Err(UpdaterClientError::ApplyFailed(format!(
                "unsafe asset name `{}`",
                plan.asset_name
            )));
        }
        Self::verify_payload(plan, payload_bytes)?;
        fs::create_dir_all(staging_dir)
            .map_err(|e| UpdaterClientError::ApplyFailed(e.to_string()))?;
        let staged_file = staging_dir.join(&plan.asset_name);
        fs::write(&staged_file, payload_bytes)
            .map_err(|e| UpdaterClientError::ApplyFailed(e.to_string()))?;
        TransactionalUpdater::apply_with_rollback_guard(
            &staged_file,
            active_binary_path,
            &plan.expected_sha256,
        )
        .map_err(|e| UpdaterClientError::ApplyFailed(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_manifest_plans_upgrade_and_applies_with_sha256_guard() {
        let new_payload = b"NEXA_V0_2_0_BINARY_IMAGE";
        let good_sha = sha256_hex(new_payload);

        let manifest_json = serde_json::json!({
            "schema": "nexa-release-manifest-v1",
            "tag": "v0.2.0",
            "version": "0.2.0",
            "repository": "cautonwong/nexa",
            "assets": [
                {
                    "name": "NexaMeterStudio-0.2.0-x86_64.msi",
                    "target": "x86_64-pc-windows-msvc",
                    "sha256": good_sha,
                    "size_bytes": new_payload.len()
                },
                {
                    "name": "NexaMeterStudio-0.2.0-aarch64.dmg",
                    "target": "aarch64-apple-darwin",
                    "sha256": "deadbeef",
                    "size_bytes": 1234
                }
            ]
        })
        .to_string();

        let client = ReleaseManifestClient::from_json(&manifest_json).unwrap();
        // Already on 0.2.0 -> no upgrade needed.
        assert!(client
            .plan_upgrade("0.2.0", "x86_64-pc-windows-msvc", "NexaMeterStudio")
            .is_none());

        // On 0.1.3 -> plans upgrade to 0.2.0 Windows MSI.
        let plan = client
            .plan_upgrade("0.1.3", "x86_64-pc-windows-msvc", "NexaMeterStudio")
            .expect("upgrade plan");
        assert_eq!(plan.asset_name, "NexaMeterStudio-0.2.0-x86_64.msi");
        assert_eq!(
            plan.download_url,
            "https://github.com/cautonwong/nexa/releases/download/v0.2.0/NexaMeterStudio-0.2.0-x86_64.msi"
        );

        // Tampered bytes must be rejected before touching the active binary.
        assert!(matches!(
            ReleaseManifestClient::verify_payload(&plan, b"TAMPERED"),
            Err(UpdaterClientError::ChecksumMismatch { .. })
        ));

        // Valid bytes apply transactionally and can be rolled back cleanly.
        let root = std::env::temp_dir().join("nexa-updater-client-test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let active = root.join("nexa-meter-studio.bin");
        fs::write(&active, b"NEXA_V0_1_3_OLD").unwrap();

        let mut tx = ReleaseManifestClient::verify_and_apply(
            &plan,
            new_payload,
            &root.join("staging"),
            &active,
        )
        .unwrap();
        assert_eq!(fs::read(&active).unwrap(), new_payload);
        tx.rollback_to_previous().unwrap();
        assert_eq!(fs::read(&active).unwrap(), b"NEXA_V0_1_3_OLD");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_path_traversal_asset_names_in_manifest_and_apply() {
        let payload = b"evil-payload";
        let sha = sha256_hex(payload);
        for bad_name in ["../evil.bin", "sub/evil.bin", "sub\\evil.bin", "/abs.bin", "..", "."] {
            let manifest_json = serde_json::json!({
                "schema": "nexa-release-manifest-v1",
                "tag": "v0.2.0",
                "version": "0.2.0",
                "repository": "cautonwong/nexa",
                "assets": [{
                    "name": bad_name,
                    "target": "x86_64-unknown-linux-gnu",
                    "sha256": sha,
                    "size_bytes": payload.len()
                }]
            })
            .to_string();
            assert!(
                matches!(
                    ReleaseManifestClient::from_json(&manifest_json),
                    Err(UpdaterClientError::ParseError(_))
                ),
                "from_json must reject `{bad_name}`"
            );

            let plan = UpdatePlan {
                current_version: "0.1.0".into(),
                latest_version: "0.2.0".into(),
                tag: "v0.2.0".into(),
                asset_name: bad_name.into(),
                target: "x86_64-unknown-linux-gnu".into(),
                expected_sha256: sha.clone(),
                size_bytes: payload.len() as u64,
                download_url: "https://example.invalid/evil".into(),
            };
            let root = std::env::temp_dir().join("nexa-updater-traversal-test");
            assert!(
                matches!(
                    ReleaseManifestClient::verify_and_apply(
                        &plan,
                        payload,
                        &root.join("staging"),
                        &root.join("active.bin")
                    ),
                    Err(UpdaterClientError::ApplyFailed(_))
                ),
                "verify_and_apply must reject `{bad_name}`"
            );
        }
    }
}
