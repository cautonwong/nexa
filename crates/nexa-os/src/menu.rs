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

impl SecretStore for OsKeyringBridge {
    fn set_secret(&self, service: &str, account: &str, secret: &str) -> anyhow::Result<()> {
        match self.backend {
            KeyringBackendKind::MacOsKeychain => {
                let status = Command::new("security")
                    .args(["add-generic-password", "-U", "-s", service, "-a", account, "-w", secret])
                    .status()?;
                if status.success() {
                    return Ok(());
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
            KeyringBackendKind::WindowsCredentialManager | KeyringBackendKind::EncryptedFileFallback => {}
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
            KeyringBackendKind::WindowsCredentialManager | KeyringBackendKind::EncryptedFileFallback => {}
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
            KeyringBackendKind::WindowsCredentialManager | KeyringBackendKind::EncryptedFileFallback => {}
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
}
