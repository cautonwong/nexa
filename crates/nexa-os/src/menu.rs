//! Cross-platform native application menu specifications and OS Keyring bridge.

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::{EncryptedFileSecretStore, OsError, SecretStore};

/// A single menu item inside a native top-level menu bar section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MenuEntry {
    Action {
        id: String,
        label: String,
        shortcut: Option<String>,
    },
    Separator,
}

/// A top-level menu section (e.g. File, Edit, View, Window, Help).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuSection {
    pub title: String,
    pub items: Vec<MenuEntry>,
}

/// Declarative desktop menu bar specification mapped to OS native menus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppMenuSpec {
    pub app_name: String,
    pub sections: Vec<MenuSection>,
}

impl AppMenuSpec {
    /// Standard desktop menu layout for Nexa applications.
    pub fn standard_desktop(app_name: impl Into<String>) -> Self {
        let app_name = app_name.into();
        Self {
            app_name,
            sections: vec![
                MenuSection {
                    title: "File".into(),
                    items: vec![
                        MenuEntry::Action {
                            id: "file.new_tab".into(),
                            label: "New Tab".into(),
                            shortcut: Some("cmd-t".into()),
                        },
                        MenuEntry::Action {
                            id: "file.save".into(),
                            label: "Save".into(),
                            shortcut: Some("cmd-s".into()),
                        },
                        MenuEntry::Separator,
                        MenuEntry::Action {
                            id: "app.quit".into(),
                            label: "Quit".into(),
                            shortcut: Some("cmd-q".into()),
                        },
                    ],
                },
                MenuSection {
                    title: "View".into(),
                    items: vec![
                        MenuEntry::Action {
                            id: "view.command_palette".into(),
                            label: "Command Palette".into(),
                            shortcut: Some("cmd-k".into()),
                        },
                        MenuEntry::Action {
                            id: "view.toggle_sidebar".into(),
                            label: "Toggle Sidebar".into(),
                            shortcut: Some("cmd-b".into()),
                        },
                        MenuEntry::Action {
                            id: "view.toggle_inspector".into(),
                            label: "Toggle Inspector".into(),
                            shortcut: Some("cmd-i".into()),
                        },
                        MenuEntry::Separator,
                        MenuEntry::Action {
                            id: "view.toggle_theme".into(),
                            label: "Switch Light/Dark Theme".into(),
                            shortcut: Some("cmd-shift-t".into()),
                        },
                    ],
                },
            ],
        }
    }
}

/// Detected OS native credential backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyringBackendKind {
    MacOsKeychain,
    LinuxSecretService,
    WindowsCredentialManager,
    EncryptedFileFallback,
}

/// Cross-platform OS keyring bridge that probes the native credential daemon
/// and gracefully falls back to `EncryptedFileSecretStore` in headless/CI environments.
pub struct OsKeyringBridge {
    backend: KeyringBackendKind,
    fallback: EncryptedFileSecretStore,
}

impl OsKeyringBridge {
    pub fn open(fallback_vault_path: impl AsRef<Path>, app_id: &str) -> anyhow::Result<Self> {
        let backend = Self::probe_native_backend();
        Ok(Self {
            backend,
            fallback: EncryptedFileSecretStore::open(fallback_vault_path.as_ref().to_path_buf(), app_id)?,
        })
    }

    pub fn backend(&self) -> KeyringBackendKind {
        self.backend
    }

    pub fn probe_native_backend() -> KeyringBackendKind {
        #[cfg(target_os = "macos")]
        {
            if Command::new("security").arg("-h").output().is_ok() {
                return KeyringBackendKind::MacOsKeychain;
            }
        }
        #[cfg(target_os = "linux")]
        {
            if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
                && Command::new("secret-tool").arg("--version").output().is_ok()
            {
                return KeyringBackendKind::LinuxSecretService;
            }
        }
        #[cfg(target_os = "windows")]
        {
            KeyringBackendKind::WindowsCredentialManager
        }
        #[cfg(not(target_os = "windows"))]
        {
            KeyringBackendKind::EncryptedFileFallback
        }
    }
}


#[cfg(target_os = "windows")]
mod win_cred {
    use std::ptr;
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn encode_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn write_generic(service: &str, account: &str, secret: &str) -> bool {
        let mut target = encode_wide_null(&format!("{service}/{account}"));
        let mut user = encode_wide_null(account);
        let secret_bytes = secret.as_bytes();
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: secret_bytes.len() as u32,
            CredentialBlob: secret_bytes.as_ptr() as *mut u8,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: ptr::null_mut(),
            TargetAlias: ptr::null_mut(),
            UserName: user.as_mut_ptr(),
        };
        unsafe { CredWriteW(&cred, 0) != 0 }
    }

    pub fn read_generic(service: &str, account: &str) -> Option<String> {
        let target = encode_wide_null(&format!("{service}/{account}"));
        let mut ptr_cred: *mut CREDENTIALW = ptr::null_mut();
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr_cred) != 0 };
        if !ok || ptr_cred.is_null() {
            return None;
        }
        let result = unsafe {
            let cred = &*ptr_cred;
            if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                Some(String::new())
            } else {
                let slice = std::slice::from_raw_parts(
                    cred.CredentialBlob,
                    cred.CredentialBlobSize as usize,
                );
                String::from_utf8(slice.to_vec()).ok()
            }
        };
        unsafe {
            CredFree(ptr_cred.cast());
        }
        result
    }

    pub fn delete_generic(service: &str, account: &str) -> bool {
        let target = encode_wide_null(&format!("{service}/{account}"));
        unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 }
    }
}

impl SecretStore for OsKeyringBridge {
    fn set_secret(&self, service: &str, account: &str, secret: &str) -> anyhow::Result<()> {
        match self.backend {
            KeyringBackendKind::MacOsKeychain => {
                use std::io::Write;
                use std::process::Stdio;
                let escape_sec = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
                if !secret.contains(['\r', '\n'])
                    && !service.contains(['\r', '\n'])
                    && !account.contains(['\r', '\n'])
                    && let Ok(mut child) = Command::new("security")
                        .arg("-i")
                        .stdin(Stdio::piped())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                {
                    if let Some(mut stdin) = child.stdin.take() {
                        let cmd = format!(
                            "add-generic-password -U -s \"{}\" -a \"{}\" -w \"{}\"\n",
                            escape_sec(service),
                            escape_sec(account),
                            escape_sec(secret),
                        );
                        let _ = stdin.write_all(cmd.as_bytes());
                    }
                    if child.wait().map(|s| s.success()).unwrap_or(false) {
                        return Ok(());
                    }
                }
            }
            KeyringBackendKind::LinuxSecretService => {
                use std::io::Write;
                use std::process::Stdio;
                if let Ok(mut child) = Command::new("secret-tool")
                    .args(["store", "--label", service, "service", service, "account", account])
                    .stdin(Stdio::piped())
                    .spawn()
                {
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = stdin.write_all(secret.as_bytes());
                    }
                    if child.wait().map(|s| s.success()).unwrap_or(false) {
                        return Ok(());
                    }
                }
            }
            KeyringBackendKind::WindowsCredentialManager => {
                #[cfg(target_os = "windows")]
                if win_cred::write_generic(service, account, secret) {
                    return Ok(());
                }
            }
            KeyringBackendKind::EncryptedFileFallback => {}
        }
        self.fallback.set_secret(service, account, secret)
    }

    fn get_secret(&self, service: &str, account: &str) -> Result<String, OsError> {
        match self.backend {
            KeyringBackendKind::MacOsKeychain => {
                if let Ok(out) = Command::new("security")
                    .args(["find-generic-password", "-s", service, "-a", account, "-w"])
                    .output()
                    && out.status.success()
                {
                    return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
                }
            }
            KeyringBackendKind::LinuxSecretService => {
                if let Ok(out) = Command::new("secret-tool")
                    .args(["lookup", "service", service, "account", account])
                    .output()
                    && out.status.success()
                {
                    return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
                }
            }
            KeyringBackendKind::WindowsCredentialManager => {
                #[cfg(target_os = "windows")]
                if let Some(val) = win_cred::read_generic(service, account) {
                    return Ok(val);
                }
            }
            KeyringBackendKind::EncryptedFileFallback => {}
        }
        self.fallback.get_secret(service, account)
    }

    fn delete_secret(&self, service: &str, account: &str) -> anyhow::Result<()> {
        match self.backend {
            KeyringBackendKind::MacOsKeychain => {
                let _ = Command::new("security")
                    .args(["delete-generic-password", "-s", service, "-a", account])
                    .status();
            }
            KeyringBackendKind::LinuxSecretService => {
                let _ = Command::new("secret-tool")
                    .args(["clear", "service", service, "account", account])
                    .status();
            }
            KeyringBackendKind::WindowsCredentialManager => {
                #[cfg(target_os = "windows")]
                {
                    let _ = win_cred::delete_generic(service, account);
                }
            }
            KeyringBackendKind::EncryptedFileFallback => {}
        }
        self.fallback.delete_secret(service, account)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_desktop_menu_contains_file_and_view() {
        let menu = AppMenuSpec::standard_desktop("Nexa Studio");
        assert_eq!(menu.app_name, "Nexa Studio");
        assert_eq!(menu.sections.len(), 2);
        assert_eq!(menu.sections[0].title, "File");
        assert_eq!(menu.sections[1].title, "View");
    }

    #[test]
    fn os_keyring_bridge_round_trips_secrets() {
        let path = std::env::temp_dir().join(format!(
            "nexa-keyring-test-{}.vault",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);

        let bridge = OsKeyringBridge::open(&path, "nexa-test-master").unwrap();
        bridge.set_secret("nexa.mcp", "api-key", "sk-test-12345").unwrap();
        assert_eq!(
            bridge.get_secret("nexa.mcp", "api-key").unwrap(),
            "sk-test-12345"
        );
        bridge.delete_secret("nexa.mcp", "api-key").unwrap();
        assert!(bridge.get_secret("nexa.mcp", "api-key").is_err());

        let _ = std::fs::remove_file(&path);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_credential_manager_roundtrip_write_read_delete() {
        let svc = "nexa-ci-test-cred";
        let acct = "unit-test";
        assert!(win_cred::write_generic(svc, acct, "secret-token-42"));
        assert_eq!(win_cred::read_generic(svc, acct).as_deref(), Some("secret-token-42"));
        assert!(win_cred::delete_generic(svc, acct));
        assert!(win_cred::read_generic(svc, acct).is_none());
    }
}
