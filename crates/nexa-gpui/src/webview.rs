use std::collections::BTreeSet;
use serde::{Deserialize, Serialize};

/// Preferred WebView backend strategy (OS-native `wry` by default; optional out-of-process CEF plugin).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WebViewBackendKind {
    /// OS-native WebView2 (Windows) / WKWebView (macOS) / WebKitGTK (Linux) via `wry` (~0 MB bundle overhead).
    NativeSystemWebView,
    /// Out-of-process Chromium/CEF plugin for air-gapped legacy environments (never linked into core microkernel).
    OutOfProcessCefPlugin,
}

/// Security policy governing embedded WebView panels (requires `Capability::WebViewEmbed`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebViewPolicy {
    pub backend: WebViewBackendKind,
    pub capability_granted: bool,
    pub allow_loopback_http: bool,
    pub allowed_hosts: Vec<String>,
}

impl Default for WebViewPolicy {
    fn default() -> Self {
        Self {
            backend: WebViewBackendKind::NativeSystemWebView,
            capability_granted: false,
            allow_loopback_http: true,
            allowed_hosts: Vec::new(),
        }
    }
}

impl WebViewPolicy {
    /// Validates whether `url` may be loaded inside a Nexa WebView panel.
    /// Blocks `file://`, `javascript:`, `data:`, and unauthorized hosts.
    pub fn validate_url(&self, url: &str) -> Result<(), String> {
        if !self.capability_granted {
            return Err("Capability::WebViewEmbed is not granted for this panel".into());
        }
        let trimmed = url.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("javascript:") || lower.starts_with("data:") || lower.starts_with("file:") {
            return Err(format!("forbidden WebView scheme in `{trimmed}`"));
        }
        let (is_https, rest) = if let Some(r) = lower.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = lower.strip_prefix("http://") {
            (false, r)
        } else {
            return Err(format!("unsupported URL scheme in `{trimmed}`"));
        };
        let authority = rest.split('/').next().unwrap_or("");
        if authority.contains('@')
            || authority.contains('\\')
            || authority.contains('?')
            || authority.contains('#')
        {
            return Err(format!("forbidden authority character in `{trimmed}`"));
        }
        let host = if let Some(after_open) = authority.strip_prefix('[') {
            let Some(end_bracket) = after_open.find(']') else {
                return Err(format!("unclosed IPv6 bracket in `{trimmed}`"));
            };
            let rest_after = &after_open[end_bracket + 1..];
            if !rest_after.is_empty() && !rest_after.starts_with(':') {
                return Err(format!("invalid IPv6 authority in `{trimmed}`"));
            }
            &authority[..=end_bracket + 1]
        } else {
            authority.split(':').next().unwrap_or("")
        };
        if host.is_empty() {
            return Err("URL missing host".into());
        }
        let is_loopback = host == "127.0.0.1" || host == "localhost" || host == "[::1]";
        if !is_https && !(self.allow_loopback_http && is_loopback) {
            return Err(format!("plaintext HTTP forbidden for non-loopback host `{host}`"));
        }
        if !self.allowed_hosts.is_empty()
            && !is_loopback
            && !self.allowed_hosts.iter().any(|h| h.eq_ignore_ascii_case(host))
        {
            return Err(format!("host `{host}` is not in WebViewPolicy.allowed_hosts"));
        }
        Ok(())
    }
}

/// Trait seam implemented by optional `wry` or out-of-process CEF backends without bloating `nexa-gpui`.
pub trait WebViewHost: Send + Sync {
    fn backend_kind(&self) -> WebViewBackendKind;
    fn navigate(&self, panel_id: &str, url: &str, policy: &WebViewPolicy) -> Result<(), String>;
}


/// Coordinates visibility of OS-native WebView surfaces when GPUI overlays
/// (Command Palette, MCP Approval Dialog, Context Menus) are open.
///
/// Native OS WebViews live in a separate OS compositor layer above GPU-rendered
/// GPUI quads; keeping them visible while a modal is open causes z-order occlusion.
/// `WebViewOverlayCoordinator` reference-counts active overlays so embedded WebViews
/// are deterministically hidden on the first overlay and restored only when all close.
#[derive(Debug, Default, Clone)]
pub struct WebViewOverlayCoordinator {
    active_overlays: BTreeSet<String>,
}

impl WebViewOverlayCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an open GPUI overlay. Returns `true` if the WebView should transition to hidden.
    pub fn begin_overlay(&mut self, overlay_id: impl Into<String>) -> bool {
        let was_visible = self.active_overlays.is_empty();
        self.active_overlays.insert(overlay_id.into());
        was_visible && !self.active_overlays.is_empty()
    }

    /// Unregisters a closed GPUI overlay. Returns `true` if the WebView can now be restored.
    pub fn end_overlay(&mut self, overlay_id: &str) -> bool {
        let removed = self.active_overlays.remove(overlay_id);
        removed && self.active_overlays.is_empty()
    }

    pub fn should_hide_webview(&self) -> bool {
        !self.active_overlays.is_empty()
    }

    pub fn active_overlay_count(&self) -> usize {
        self.active_overlays.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_webview_capability_scheme_safety_and_host_allowlist() {
        let mut policy = WebViewPolicy::default();
        // Denied by default without Capability::WebViewEmbed
        assert!(policy.validate_url("https://docs.nexa.dev").is_err());

        policy.capability_granted = true;
        policy.allowed_hosts = vec!["docs.nexa.dev".into()];

        assert!(policy.validate_url("https://docs.nexa.dev/guide").is_ok());
        assert!(policy.validate_url("http://127.0.0.1:8787/health").is_ok());
        assert!(policy.validate_url("https://evil.example.com").is_err());
        assert!(policy.validate_url("http://docs.nexa.dev").is_err());
        assert!(policy.validate_url("javascript:alert(1)").is_err());
        assert!(policy.validate_url("file:///etc/passwd").is_err());
        assert!(policy.validate_url("http://127.0.0.1:80@evil.com").is_err());
        assert!(policy.validate_url("http://[::1]:8080/").is_ok());
    }

    #[test]
    fn overlay_coordinator_hides_webview_for_nested_modals_and_restores_cleanly() {
        let mut coord = WebViewOverlayCoordinator::new();
        assert!(!coord.should_hide_webview());

        // First overlay (Command Palette) triggers hide
        assert!(coord.begin_overlay("command-palette"));
        assert!(coord.should_hide_webview());

        // Second concurrent overlay (MCP Approval Modal) keeps hidden without redundant hide event
        assert!(!coord.begin_overlay("mcp-approval-modal"));
        assert_eq!(coord.active_overlay_count(), 2);

        // Closing first overlay must NOT restore WebView while second is still open
        assert!(!coord.end_overlay("command-palette"));
        assert!(coord.should_hide_webview());

        // Closing final overlay restores WebView
        assert!(coord.end_overlay("mcp-approval-modal"));
        assert!(!coord.should_hide_webview());
    }
}
