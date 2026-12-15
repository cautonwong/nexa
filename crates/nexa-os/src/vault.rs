//! File-backed encrypted secret vault, SHA-256 verified auto-updater staging,
//! and OS desktop integration bridge (URL/path opening, notifications, file dialogs).

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{OsError, SecretStore};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct VaultFile {
    entries: BTreeMap<String, String>,
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let mut raw = Vec::with_capacity(hex.len() / 2);
    for chunk in hex.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(chunk).ok()?;
        raw.push(u8::from_str_radix(s, 16).ok()?);
    }
    Some(raw)
}

/// File-backed credential vault with owner-only `0600` permissions on Unix and
/// ChaCha20-Poly1305 AEAD encryption (used when OS keyring daemon is unavailable).
pub struct EncryptedFileSecretStore {
    path: PathBuf,
    master_key: [u8; 32],
    cache: RwLock<VaultFile>,
}

impl EncryptedFileSecretStore {
    fn write_restricted_file(target: &Path, bytes: &[u8]) -> anyhow::Result<()> {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut opts = OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(target)?;
        file.write_all(bytes)?;
        file.sync_all().ok();
        Ok(())
    }

    fn load_or_create_key_material(vault_path: &Path, app_id: &str) -> anyhow::Result<[u8; 32]> {
        let key_path = vault_path.with_extension("vault.key");
        let raw_seed = if key_path.exists() {
            fs::read(&key_path)?
        } else {
            let rng = SystemRandom::new();
            let mut seed = [0u8; 32];
            rng.fill(&mut seed)
                .map_err(|_| anyhow::anyhow!("OS CSPRNG failed to generate vault master key"))?;
            let tmp = key_path.with_extension("key.tmp");
            Self::write_restricted_file(&tmp, &seed)?;
            fs::rename(&tmp, &key_path)?;
            seed.to_vec()
        };
        let mut hasher = Sha256::new();
        hasher.update(b"nexa-vault-v2:");
        hasher.update(app_id.as_bytes());
        hasher.update(&raw_seed);
        Ok(hasher.finalize().into())
    }

    pub fn open(path: impl Into<PathBuf>, app_id: &str) -> anyhow::Result<Self> {
        let path = path.into();
        let master_key = Self::load_or_create_key_material(&path, app_id)?;

        let vault = if path.exists() {
            let raw = fs::read_to_string(&path)?;
            serde_json::from_str(&raw)?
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

    fn seal(&self, label: &str, plaintext: &str) -> anyhow::Result<String> {
        let rng = SystemRandom::new();
        let mut nonce_bytes = [0u8; 12];
        rng.fill(&mut nonce_bytes)
            .map_err(|_| anyhow::anyhow!("OS CSPRNG failed to generate vault nonce"))?;
        let unbound = UnboundKey::new(&CHACHA20_POLY1305, &self.master_key)
            .map_err(|_| anyhow::anyhow!("failed to construct vault AEAD key"))?;
        let key = LessSafeKey::new(unbound);
        let mut in_out = plaintext.as_bytes().to_vec();
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(label.as_bytes()),
            &mut in_out,
        )
        .map_err(|_| anyhow::anyhow!("vault AEAD seal failed"))?;
        Ok(format!(
            "{}:{}",
            encode_hex(&nonce_bytes),
            encode_hex(&in_out)
        ))
    }

    fn unseal(&self, label: &str, stored: &str) -> Option<String> {
        if let Some((nonce_hex, cipher_hex)) = stored.split_once(':') {
            let nonce_vec = decode_hex(nonce_hex)?;
            let nonce_bytes: [u8; 12] = nonce_vec.try_into().ok()?;
            let mut cipher = decode_hex(cipher_hex)?;
            let unbound = UnboundKey::new(&CHACHA20_POLY1305, &self.master_key).ok()?;
            let key = LessSafeKey::new(unbound);
            let plain = key
                .open_in_place(
                    Nonce::assume_unique_for_key(nonce_bytes),
                    Aad::from(label.as_bytes()),
                    &mut cipher,
                )
                .ok()?;
            return String::from_utf8(plain.to_vec()).ok();
        }

        // Legacy fallback for pre-AEAD hex-encoded stream entries without `nonce:cipher`.
        let raw = decode_hex(stored)?;
        let mask = self.keystream(label, raw.len());
        let plain: Vec<u8> = raw.iter().zip(mask.iter()).map(|(b, m)| b ^ m).collect();
        String::from_utf8(plain).ok()
    }

    fn persist(&self, vault: &VaultFile) -> anyhow::Result<()> {
        let tmp = self.path.with_extension("vault.tmp");
        let json = serde_json::to_string_pretty(vault)?;
        Self::write_restricted_file(&tmp, json.as_bytes())?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

impl SecretStore for EncryptedFileSecretStore {
    fn set_secret(&self, service: &str, account: &str, secret: &str) -> anyhow::Result<()> {
        let key = format!("{service}::{account}");
        let sealed = self.seal(&key, secret)?;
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


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateTxState {
    PendingVerification,
    Committed,
    RolledBack,
}

/// Anti-brick transactional desktop updater (aligned with Tauri v2 #3578 rollback discipline).
/// Preserves `<target>.bak` across restart until `confirm_healthy()` succeeds; if the new
/// binary fails post-update self-check, `rollback_to_previous()` atomically restores the prior build.
#[derive(Debug, Clone)]
pub struct TransactionalUpdater {
    pub target_file: PathBuf,
    pub backup_file: PathBuf,
    pub state: UpdateTxState,
}

impl TransactionalUpdater {
    /// Verifies `staged_file` against `expected_sha256`, backs up `target_file`, and swaps atomically.
    pub fn apply_with_rollback_guard(
        staged_file: &Path,
        target_file: &Path,
        expected_sha256: &str,
    ) -> anyhow::Result<Self> {
        let backup_file = verify_and_apply_staged_update(staged_file, target_file, expected_sha256)?;
        Ok(Self {
            target_file: target_file.to_path_buf(),
            backup_file,
            state: UpdateTxState::PendingVerification,
        })
    }

    /// Marks the new version healthy and cleans up the previous backup copy.
    pub fn confirm_healthy(&mut self) -> anyhow::Result<()> {
        if self.backup_file.exists() {
            let _ = fs::remove_file(&self.backup_file);
        }
        self.state = UpdateTxState::Committed;
        Ok(())
    }

    /// Atomically restores the previous working binary if post-update startup/health check fails.
    pub fn rollback_to_previous(&mut self) -> anyhow::Result<()> {
        if !self.backup_file.exists() {
            anyhow::bail!("previous backup `{}` missing; cannot roll back", self.backup_file.display());
        }
        let tmp_restore = self.target_file.with_extension("restore.tmp");
        fs::copy(&self.backup_file, &tmp_restore)?;
        fs::rename(&tmp_restore, &self.target_file)?;
        self.state = UpdateTxState::RolledBack;
        Ok(())
    }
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

/// Cross-platform OS desktop actions (URL launcher, file reveal, native dialogs, notifications).
pub trait DesktopBridge: Send + Sync + 'static {
    fn open_external_url(&self, url: &str) -> anyhow::Result<()>;
    fn reveal_in_file_manager(&self, path: &Path) -> anyhow::Result<()>;
    fn send_notification(&self, notification: DesktopNotification) -> anyhow::Result<()>;
    fn open_file_dialog(&self, spec: &FileDialogSpec) -> anyhow::Result<Vec<PathBuf>>;
}

/// Production desktop bridge delegating URL/path launching, native file dialogs,
/// and OS notifications to native platform utilities (`open`, `osascript`, `zenity`/`notify-send`, PowerShell).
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
        #[cfg(target_os = "macos")]
        {
            let script = format!(
                "display notification {:?} with title {:?}",
                notification.body, notification.title
            );
            if std::process::Command::new("osascript")
                .args(["-e", &script])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return Ok(());
            }
        }
        #[cfg(target_os = "linux")]
        {
            if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
                if std::process::Command::new("notify-send")
                    .args([&notification.title, &notification.body])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                {
                    return Ok(());
                }
            }
        }
        eprintln!(
            "[nexa-os:notify] {} — {}",
            notification.title, notification.body
        );
        Ok(())
    }

    fn open_file_dialog(&self, spec: &FileDialogSpec) -> anyhow::Result<Vec<PathBuf>> {
        #[cfg(target_os = "macos")]
        {
            let script = format!("POSIX path of (choose file with prompt {:?})", spec.title);
            if let Ok(out) = std::process::Command::new("osascript")
                .args(["-e", &script])
                .output()
                && out.status.success()
            {
                let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !p.is_empty() {
                    return Ok(vec![PathBuf::from(p)]);
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
                let mut args = vec!["--file-selection", "--title", &spec.title];
                if spec.multiple {
                    args.push("--multiple");
                }
                if let Ok(out) = std::process::Command::new("zenity").args(&args).output()
                    && out.status.success()
                {
                    let paths: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout)
                        .trim()
                        .split('|')
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .collect();
                    return Ok(paths);
                }
            }
        }
        #[cfg(target_os = "windows")]
        {
            let ps = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = $env:NEXA_DIALOG_TITLE; if ($d.ShowDialog() -eq 'OK') { $d.FileName }";
            if let Ok(out) = std::process::Command::new("powershell")
                .env("NEXA_DIALOG_TITLE", &spec.title)
                .args(["-NoProfile", "-Command", ps])
                .output()
                && out.status.success()
            {
                let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !p.is_empty() {
                    return Ok(vec![PathBuf::from(p)]);
                }
            }
        }
        let _ = spec;
        Ok(Vec::new())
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

    #[test]
    fn transactional_updater_rolls_back_on_unhealthy_release_and_commits_on_healthy() {
        let dir = std::env::temp_dir().join("nexa-os-tx-updater-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let target = dir.join("nexa-app.bin");
        let staged_bad = dir.join("staged-bad.bin");
        let staged_good = dir.join("staged-good.bin");

        fs::write(&target, b"v9-working-binary").unwrap();
        fs::write(&staged_bad, b"v10-broken-binary").unwrap();
        fs::write(&staged_good, b"v10-healthy-binary").unwrap();

        let bad_sha = sha256_hex(b"v10-broken-binary");
        let mut tx = TransactionalUpdater::apply_with_rollback_guard(&staged_bad, &target, &bad_sha).unwrap();
        assert_eq!(tx.state, UpdateTxState::PendingVerification);
        assert_eq!(fs::read(&target).unwrap(), b"v10-broken-binary");

        // Post-update health check fails -> rollback restores v9 working binary
        tx.rollback_to_previous().unwrap();
        assert_eq!(tx.state, UpdateTxState::RolledBack);
        assert_eq!(fs::read(&target).unwrap(), b"v9-working-binary");

        // Next update succeeds health check -> commit cleans up backup
        let good_sha = sha256_hex(b"v10-healthy-binary");
        let mut tx2 = TransactionalUpdater::apply_with_rollback_guard(&staged_good, &target, &good_sha).unwrap();
        tx2.confirm_healthy().unwrap();
        assert_eq!(tx2.state, UpdateTxState::Committed);
        assert_eq!(fs::read(&target).unwrap(), b"v10-healthy-binary");
        assert!(!tx2.backup_file.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
