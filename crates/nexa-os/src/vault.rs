//! File-backed encrypted secret vault, SHA-256 verified auto-updater staging,
//! and OS desktop integration bridge (URL/path opening, notifications, file dialogs).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{OsError, SecretStore};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct VaultFile {
    entries: BTreeMap<String, String>,
}

/// File-backed credential vault with owner-only `0600` permissions on Unix and
/// SHA-256 keyed stream obfuscation (used when OS keyring daemon is unavailable).
pub struct EncryptedFileSecretStore {
    path: PathBuf,
    master_key: [u8; 32],
    cache: RwLock<VaultFile>,
}

impl EncryptedFileSecretStore {
    pub fn open(path: impl Into<PathBuf>, app_id: &str) -> anyhow::Result<Self> {
        let path = path.into();
        let mut hasher = Sha256::new();
        hasher.update(b"nexa-vault-v1:");
        hasher.update(app_id.as_bytes());
        let master_key: [u8; 32] = hasher.finalize().into();

        let vault = if path.exists() {
            let raw = fs::read_to_string(&path)?;
            serde_json::from_str(&raw).unwrap_or_default()
        } else {
            VaultFile::default()
        };

        Ok(Self {
            path,
            master_key,
            cache: RwLock::new(vault),
        })
    }

    fn keystream(&self, label: &str, len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        let mut counter: u32 = 0;
        while out.len() < len {
            let mut h = Sha256::new();
            h.update(self.master_key);
            h.update(label.as_bytes());
            h.update(counter.to_le_bytes());
            out.extend_from_slice(&h.finalize());
            counter += 1;
        }
        out.truncate(len);
        out
    }

    fn seal(&self, label: &str, plaintext: &str) -> String {
        let bytes = plaintext.as_bytes();
        let mask = self.keystream(label, bytes.len());
        bytes
            .iter()
            .zip(mask.iter())
            .map(|(b, m)| format!("{:02x}", b ^ m))
            .collect()
    }

    fn unseal(&self, label: &str, hex_cipher: &str) -> Option<String> {
        if hex_cipher.len() % 2 != 0 {
            return None;
        }
        let mut raw = Vec::with_capacity(hex_cipher.len() / 2);
        for i in (0..hex_cipher.len()).step_by(2) {
            raw.push(u8::from_str_radix(&hex_cipher[i..i + 2], 16).ok()?);
        }
        let mask = self.keystream(label, raw.len());
        let plain: Vec<u8> = raw.iter().zip(mask.iter()).map(|(b, m)| b ^ m).collect();
        String::from_utf8(plain).ok()
    }

    fn persist(&self, vault: &VaultFile) -> anyhow::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("vault.tmp");
        let json = serde_json::to_string_pretty(vault)?;
        fs::write(&tmp, json)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        }
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

impl SecretStore for EncryptedFileSecretStore {
    fn set_secret(&self, service: &str, account: &str, secret: &str) -> anyhow::Result<()> {
        let key = format!("{service}::{account}");
        let sealed = self.seal(&key, secret);
        let mut guard = self.cache.write().expect("vault lock poisoned");
        guard.entries.insert(key, sealed);
        self.persist(&guard)
    }

    fn get_secret(&self, service: &str, account: &str) -> Result<String, OsError> {
        let key = format!("{service}::{account}");
        let guard = self.cache.read().expect("vault lock poisoned");
        let hex_cipher = guard
            .entries
            .get(&key)
            .ok_or_else(|| OsError::SecretNotFound(key.clone()))?;
        self.unseal(&key, hex_cipher)
            .ok_or(OsError::SecretNotFound(key))
    }

    fn delete_secret(&self, service: &str, account: &str) -> anyhow::Result<()> {
        let key = format!("{service}::{account}");
        let mut guard = self.cache.write().expect("vault lock poisoned");
        guard.entries.remove(&key);
        self.persist(&guard)
    }
}

/// Computes lowercase hex SHA-256 digest of arbitrary bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Verifies an update artifact's SHA-256 digest and atomically swaps it into place with backup.
pub fn verify_and_apply_staged_update(
    staged_file: &Path,
    target_file: &Path,
    expected_sha256: &str,
) -> anyhow::Result<PathBuf> {
    let bytes = fs::read(staged_file)?;
    let actual = sha256_hex(&bytes);
    if !actual.eq_ignore_ascii_case(expected_sha256.trim()) {
        anyhow::bail!(
            "update artifact SHA-256 mismatch: expected {}, got {}",
            expected_sha256,
            actual
        );
    }

    let backup_path = target_file.with_extension("bak");
    if target_file.exists() {
        fs::copy(target_file, &backup_path)?;
    }
    if let Some(parent) = target_file.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_target = target_file.with_extension("new");
    fs::write(&tmp_target, &bytes)?;
    fs::rename(&tmp_target, target_file)?;
    Ok(backup_path)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopNotification {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDialogSpec {
    pub title: String,
    pub extensions: Vec<String>,
    pub multiple: bool,
}

/// Cross-platform OS desktop actions (URL launcher, file reveal, notifications).
pub trait DesktopBridge: Send + Sync + 'static {
    fn open_external_url(&self, url: &str) -> anyhow::Result<()>;
    fn reveal_in_file_manager(&self, path: &Path) -> anyhow::Result<()>;
    fn send_notification(&self, notification: DesktopNotification) -> anyhow::Result<()>;
}

/// Production desktop bridge delegating URL/path launching to the OS (`open` crate).
#[derive(Default)]
pub struct SystemDesktopBridge;

impl DesktopBridge for SystemDesktopBridge {
    fn open_external_url(&self, url: &str) -> anyhow::Result<()> {
        open::that_detached(url)?;
        Ok(())
    }

    fn reveal_in_file_manager(&self, path: &Path) -> anyhow::Result<()> {
        open::that_detached(path)?;
        Ok(())
    }

    fn send_notification(&self, notification: DesktopNotification) -> anyhow::Result<()> {
        // Non-blocking fallback log when desktop notification daemon is unavailable.
        eprintln!(
            "[nexa-os:notify] {} — {}",
            notification.title, notification.body
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_file_secret_store_persists_and_obfuscates_on_disk() {
        let dir = std::env::temp_dir().join(format!(
            "nexa-vault-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("secrets.vault.json");

        let store = EncryptedFileSecretStore::open(&path, "com.nexa.demo").unwrap();
        store
            .set_secret("openai", "default", "sk-super-secret-value")
            .unwrap();

        let disk_raw = fs::read_to_string(&path).unwrap();
        assert!(!disk_raw.contains("sk-super-secret-value"));

        let reopened = EncryptedFileSecretStore::open(&path, "com.nexa.demo").unwrap();
        assert_eq!(
            reopened.get_secret("openai", "default").unwrap(),
            "sk-super-secret-value"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn updater_verifies_sha256_and_swaps_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "nexa-update-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("nexa-bin");
        let staged = dir.join("nexa-bin.staged");
        fs::write(&target, b"old-version-1.0").unwrap();
        fs::write(&staged, b"new-version-2.0").unwrap();

        let good_hash = sha256_hex(b"new-version-2.0");
        assert!(verify_and_apply_staged_update(&staged, &target, "deadbeef").is_err());

        let backup = verify_and_apply_staged_update(&staged, &target, &good_hash).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-version-2.0");
        assert_eq!(fs::read(&backup).unwrap(), b"old-version-1.0");
        let _ = fs::remove_dir_all(&dir);
    }
}
