//! Capability-Based Extension Sandbox for Embedded Script / Plugin Runtimes.
//!
//! Grounded in `gpui-shell` (QuickJS) security architecture: when a native Rust desktop
//! host embeds a dynamic script or plugin runtime, executing unvetted community extensions
//! under the parent binary's ambient OS privileges exposes the user's filesystem and network.
//!
//! [`ExtensionSandbox`] enforces a strict **default-deny capability perimeter**:
//! - Every capability (`ReadWorkspaceFile`, `WriteWorkspaceFile`, `NetworkFetch`, etc.)
//!   must be explicitly granted per extension ID.
//! - File operations reject path traversal (`..` / null bytes) and enforce allowed path prefixes.
//! - Network fetches enforce host allowlists and block loopback / link-local cloud metadata
//!   SSRF targets (`127.*`, `localhost`, `169.254.*`, `0.0.0.0`, `::1`) unless explicitly allowlisted.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Granular host capabilities that can be granted to an embedded script/plugin extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionCapability {
    WindowTitle,
    WindowResize,
    ReadWorkspaceFile,
    WriteWorkspaceFile,
    NetworkFetch,
    ClipboardRead,
    ClipboardWrite,
    McpToolInvoke,
}

/// Declarative capability grant profile for an installed extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionGrant {
    pub extension_id: String,
    pub version: String,
    pub capabilities: BTreeSet<ExtensionCapability>,
    pub allowed_path_prefixes: Vec<String>,
    pub allowed_hosts: BTreeSet<String>,
}

/// Recorded allow/deny audit entry from the extension sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxAuditEvent {
    pub extension_id: String,
    pub capability: ExtensionCapability,
    pub target: String,
    pub allowed: bool,
    pub reason: String,
}

/// Default-deny capability sandbox governing embedded extensions/scripts.
#[derive(Debug, Default, Clone)]
pub struct ExtensionSandbox {
    grants: BTreeMap<String, ExtensionGrant>,
    audit: Vec<SandboxAuditEvent>,
}

impl ExtensionSandbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an explicit capability grant for an extension.
    pub fn install_grant(&mut self, grant: ExtensionGrant) {
        self.grants.insert(grant.extension_id.clone(), grant);
    }

    /// Revokes all capabilities for an extension immediately.
    pub fn revoke_extension(&mut self, extension_id: &str) -> bool {
        self.grants.remove(extension_id).is_some()
    }

    pub fn audit_log(&self) -> &[SandboxAuditEvent] {
        &self.audit
    }

    fn record(
        &mut self,
        extension_id: &str,
        capability: ExtensionCapability,
        target: &str,
        allowed: bool,
        reason: impl Into<String>,
    ) -> Result<(), String> {
        const MAX_AUDIT: usize = 2048;
        let reason_str = reason.into();
        if self.audit.len() >= MAX_AUDIT {
            let excess = self.audit.len() + 1 - MAX_AUDIT;
            self.audit.drain(..excess);
        }
        self.audit.push(SandboxAuditEvent {
            extension_id: extension_id.to_string(),
            capability,
            target: target.to_string(),
            allowed,
            reason: reason_str.clone(),
        });
        if allowed {
            Ok(())
        } else {
            Err(reason_str)
        }
    }

    /// Checks a general host capability (e.g. `WindowTitle`, `ClipboardWrite`).
    pub fn check_capability(
        &mut self,
        extension_id: &str,
        capability: ExtensionCapability,
    ) -> Result<(), String> {
        let allowed = self
            .grants
            .get(extension_id)
            .is_some_and(|g| g.capabilities.contains(&capability));
        if allowed {
            self.record(extension_id, capability, "*", true, "capability explicitly granted")
        } else {
            self.record(
                extension_id,
                capability,
                "*",
                false,
                format!("extension '{extension_id}' lacks capability '{capability:?}'"),
            )
        }
    }

    /// Validates a workspace file read/write against granted capability, path traversal, and prefix allowlist.
    pub fn check_file_access(
        &mut self,
        extension_id: &str,
        write: bool,
        path: &str,
    ) -> Result<(), String> {
        let cap = if write {
            ExtensionCapability::WriteWorkspaceFile
        } else {
            ExtensionCapability::ReadWorkspaceFile
        };

        if path.contains('\0')
            || path
                .split(['/', '\\'])
                .any(|seg| seg == "..")
        {
            return self.record(
                extension_id,
                cap,
                path,
                false,
                format!("path traversal rejected for '{path}'"),
            );
        }

        let Some(grant) = self.grants.get(extension_id).cloned() else {
            return self.record(
                extension_id,
                cap,
                path,
                false,
                format!("unknown extension '{extension_id}' denied by default"),
            );
        };

        if !grant.capabilities.contains(&cap) {
            return self.record(
                extension_id,
                cap,
                path,
                false,
                format!("extension '{extension_id}' lacks {cap:?}"),
            );
        }

        let normalized = path.replace('\\', "/");
        let prefix_ok = grant.allowed_path_prefixes.iter().any(|prefix| {
            let p_owned = prefix.replace('\\', "/");
            let p = p_owned.trim_end_matches('/');
            !p.is_empty()
                && (normalized == p
                    || normalized
                        .strip_prefix(p)
                        .is_some_and(|r| r.starts_with('/')))
        });
        if !prefix_ok {
            return self.record(
                extension_id,
                cap,
                path,
                false,
                format!("path '{path}' is outside allowed workspace prefixes"),
            );
        }

        self.record(extension_id, cap, path, true, "workspace file access allowed")
    }

    /// Validates an outbound network fetch against `NetworkFetch` grant, host allowlist, and SSRF guards.
    pub fn check_network_fetch(&mut self, extension_id: &str, host: &str) -> Result<(), String> {
        let cap = ExtensionCapability::NetworkFetch;
        let h = host.trim().to_ascii_lowercase();

        let Some(grant) = self.grants.get(extension_id).cloned() else {
            return self.record(
                extension_id,
                cap,
                host,
                false,
                format!("unknown extension '{extension_id}' denied by default"),
            );
        };

        if !grant.capabilities.contains(&cap) {
            return self.record(
                extension_id,
                cap,
                host,
                false,
                format!("extension '{extension_id}' lacks NetworkFetch capability"),
            );
        }

        // SSRF defense: block loopback & cloud metadata IPs unless explicitly allowlisted.
        let is_ssrf_target = h == "localhost"
            || h == "::1"
            || h == "0.0.0.0"
            || h.starts_with("127.")
            || h.starts_with("169.254.");
        if is_ssrf_target && !grant.allowed_hosts.contains(&h) {
            return self.record(
                extension_id,
                cap,
                host,
                false,
                format!("SSRF target host '{host}' blocked by sandbox"),
            );
        }

        if !grant.allowed_hosts.contains(&h) {
            return self.record(
                extension_id,
                cap,
                host,
                false,
                format!("host '{host}' is not in extension allowlist"),
            );
        }

        self.record(extension_id, cap, host, true, "network host allowlisted")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_default_deny_path_traversal_and_ssrf_boundaries() {
        let mut sb = ExtensionSandbox::new();
        sb.install_grant(ExtensionGrant {
            extension_id: "meter-chart-plugin".into(),
            version: "1.0.0".into(),
            capabilities: [
                ExtensionCapability::ReadWorkspaceFile,
                ExtensionCapability::NetworkFetch,
            ]
            .into_iter()
            .collect(),
            allowed_path_prefixes: vec!["workspace/logs/".into()],
            allowed_hosts: ["api.nexa.local".into()].into_iter().collect(),
        });

        // Granted read inside allowed prefix succeeds.
        assert!(sb
            .check_file_access("meter-chart-plugin", false, "workspace/logs/dlms.json")
            .is_ok());

        // Path traversal is blocked even if prefix matches.
        assert!(sb
            .check_file_access("meter-chart-plugin", false, "workspace/logs/../../etc/passwd")
            .is_err());

        // Write capability was never granted -> denied.
        assert!(sb
            .check_file_access("meter-chart-plugin", true, "workspace/logs/out.json")
            .is_err());

        // Allowlisted host succeeds; cloud metadata SSRF IP is blocked.
        assert!(sb
            .check_network_fetch("meter-chart-plugin", "api.nexa.local")
            .is_ok());
        assert!(sb
            .check_network_fetch("meter-chart-plugin", "169.254.169.254")
            .is_err());
        assert!(sb
            .check_network_fetch("meter-chart-plugin", "127.0.0.1")
            .is_err());

        assert_eq!(sb.audit_log().len(), 6);

        // Segment-boundary prefix check rejects sibling paths like workspace/logs_secret.
        assert!(sb
            .check_file_access("meter-chart-plugin", false, "workspace/logs_secret")
            .is_err());
        assert!(sb
            .check_file_access("meter-chart-plugin", false, "workspace/logs_secret/token.txt")
            .is_err());
    }
}
