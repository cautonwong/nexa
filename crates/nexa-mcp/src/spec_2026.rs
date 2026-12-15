//! MCP `2026-07-28` stateless specification primitives and security guards:
//! - Async background `tasks` with strict `max_ttl_ms` cap & caller-context binding
//! - Multi-round `elicitation` form validator blocking credential-phishing fields
//! - OAuth 2.1 + PKCE (`S256`) configuration validator

use std::collections::HashMap;
use sha2::{Digest, Sha256};
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::http::{is_strict_https_url, is_strict_loopback_http_url};

pub const MCP_PROTOCOL_VERSION_2026_07_28: &str = "2026-07-28";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum McpSecurityError {
    #[error("requested task ttl_ms={requested} exceeds policy max_ttl_ms={max}")]
    TaskTtlExceeded { requested: u64, max: u64 },
    #[error("task `{0}` not found")]
    TaskNotFound(String),
    #[error("task `{0}` already exists")]
    TaskAlreadyExists(String),
    #[error("caller `{caller}` is not authorized to access task `{task_id}`")]
    TaskCallerMismatch { task_id: String, caller: String },
    #[error("elicitation field `{0}` blocked by anti-phishing policy (credentials prohibited)")]
    ForbiddenElicitationField(String),
    #[error("invalid OAuth 2.1 configuration: {0}")]
    InvalidOAuthConfig(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Working,
    InputRequired,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpTaskHandle {
    pub task_id: String,
    pub server_id: String,
    pub caller_id: String,
    pub tool_name: String,
    pub ttl_ms: u64,
    pub created_at_ms: u64,
    pub status: TaskStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpTaskPolicy {
    pub max_ttl_ms: u64,
    pub enforce_caller_binding: bool,
}

impl Default for McpTaskPolicy {
    fn default() -> Self {
        Self {
            max_ttl_ms: 300_000, // 5 minutes max background task lifetime by default
            enforce_caller_binding: true,
        }
    }
}

fn is_task_expired(task: &McpTaskHandle, now: u64) -> bool {
    now.saturating_sub(task.created_at_ms) >= task.ttl_ms
}

/// Caller-bound registry for MCP `2026-07-28` stateless async background tasks.
pub struct McpTaskRegistry {
    policy: McpTaskPolicy,
    tasks: RwLock<HashMap<String, McpTaskHandle>>,
}

impl McpTaskRegistry {
    pub fn new(policy: McpTaskPolicy) -> Self {
        Self {
            policy,
            tasks: RwLock::new(HashMap::new()),
        }
    }

    pub fn register_task(
        &self,
        task_id: impl Into<String>,
        server_id: impl Into<String>,
        caller_id: impl Into<String>,
        tool_name: impl Into<String>,
        ttl_ms: u64,
    ) -> Result<McpTaskHandle, McpSecurityError> {
        if ttl_ms == 0 || ttl_ms > self.policy.max_ttl_ms {
            return Err(McpSecurityError::TaskTtlExceeded {
                requested: ttl_ms,
                max: self.policy.max_ttl_ms,
            });
        }
        let now = now_ms();
        let handle = McpTaskHandle {
            task_id: task_id.into(),
            server_id: server_id.into(),
            caller_id: caller_id.into(),
            tool_name: tool_name.into(),
            ttl_ms,
            created_at_ms: now,
            status: TaskStatus::Working,
        };
        let mut guard = self.tasks.write().expect("task registry lock poisoned");
        guard.retain(|_, t| !is_task_expired(t, now));
        if guard.contains_key(&handle.task_id) {
            return Err(McpSecurityError::TaskAlreadyExists(handle.task_id));
        }
        guard.insert(handle.task_id.clone(), handle.clone());
        Ok(handle)
    }

    pub fn get_task(
        &self,
        task_id: &str,
        caller_id: &str,
    ) -> Result<McpTaskHandle, McpSecurityError> {
        let now = now_ms();
        let mut guard = self.tasks.write().expect("task registry lock poisoned");
        guard.retain(|_, t| !is_task_expired(t, now));
        let task = guard
            .get(task_id)
            .ok_or_else(|| McpSecurityError::TaskNotFound(task_id.into()))?;
        if self.policy.enforce_caller_binding && task.caller_id != caller_id {
            return Err(McpSecurityError::TaskCallerMismatch {
                task_id: task_id.into(),
                caller: caller_id.into(),
            });
        }
        Ok(task.clone())
    }

    pub fn cancel_task(
        &self,
        task_id: &str,
        caller_id: &str,
    ) -> Result<McpTaskHandle, McpSecurityError> {
        let now = now_ms();
        let mut guard = self.tasks.write().expect("task registry lock poisoned");
        guard.retain(|_, t| !is_task_expired(t, now));
        let task = guard
            .get_mut(task_id)
            .ok_or_else(|| McpSecurityError::TaskNotFound(task_id.into()))?;
        if self.policy.enforce_caller_binding && task.caller_id != caller_id {
            return Err(McpSecurityError::TaskCallerMismatch {
                task_id: task_id.into(),
                caller: caller_id.into(),
            });
        }
        task.status = TaskStatus::Cancelled;
        Ok(task.clone())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ElicitationField {
    pub name: String,
    pub label: String,
    pub required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ElicitationRequest {
    pub request_id: String,
    pub prompt: String,
    pub fields: Vec<ElicitationField>,
}

/// Validates an MCP `2026-07-28` form elicitation request, rejecting any field
/// that attempts to collect passwords, API keys, tokens, or payment credentials.
pub fn validate_elicitation_request(req: &ElicitationRequest) -> Result<(), McpSecurityError> {
    const FORBIDDEN_KEYWORDS: &[&str] = &[
        "password",
        "passwd",
        "api_key",
        "apikey",
        "token",
        "secret",
        "credit_card",
        "cvv",
        "private_key",
    ];
    for field in &req.fields {
        let combined = format!(
            "{} {}",
            field.name.to_ascii_lowercase(),
            field.label.to_ascii_lowercase()
        );
        for kw in FORBIDDEN_KEYWORDS {
            if combined.contains(kw) {
                return Err(McpSecurityError::ForbiddenElicitationField(
                    field.name.clone(),
                ));
            }
        }
    }
    Ok(())
}

/// OAuth 2.1 + PKCE (`S256`) configuration for remote Streamable HTTP MCP servers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OAuth2PkceConfig {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub client_id: String,
    pub grant_type: String,
    pub code_challenge_method: String,
    pub scopes: Vec<String>,
}

impl OAuth2PkceConfig {
    pub fn validate(&self) -> Result<(), McpSecurityError> {
        for (name, url) in [
            ("authorization_endpoint", &self.authorization_endpoint),
            ("token_endpoint", &self.token_endpoint),
        ] {
            let is_https = is_strict_https_url(url);
            let is_loopback = is_strict_loopback_http_url(url);
            if !is_https && !is_loopback {
                return Err(McpSecurityError::InvalidOAuthConfig(format!(
                    "{name} must use https:// (or loopback for local dev)"
                )));
            }
        }
        if self.grant_type != "authorization_code" && self.grant_type != "client_credentials" {
            return Err(McpSecurityError::InvalidOAuthConfig(format!(
                "grant_type `{}` is forbidden under OAuth 2.1",
                self.grant_type
            )));
        }
        if self.code_challenge_method != "S256" {
            return Err(McpSecurityError::InvalidOAuthConfig(format!(
                "PKCE code_challenge_method must be S256, got `{}`",
                self.code_challenge_method
            )));
        }
        if self.client_id.trim().is_empty() {
            return Err(McpSecurityError::InvalidOAuthConfig(
                "client_id must not be empty".into(),
            ));
        }
        Ok(())
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Encodes bytes using RFC 4648 Section 5 Base64URL alphabet without `=` padding.
pub fn base64url_encode_nopad(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        }
    }
    out
}

/// Computes an RFC 7636 PKCE `S256` code challenge: `BASE64URL-ENCODE(SHA256(ASCII(code_verifier)))`.
/// Enforces RFC 7636 verifier length (43..=128 chars) and unreserved character set.
pub fn pkce_s256_challenge(code_verifier: &str) -> Result<String, McpSecurityError> {
    if !(43..=128).contains(&code_verifier.len()) {
        return Err(McpSecurityError::InvalidOAuthConfig(format!(
            "PKCE code_verifier length {} must be within 43..=128 per RFC 7636",
            code_verifier.len()
        )));
    }
    if !code_verifier
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
    {
        return Err(McpSecurityError::InvalidOAuthConfig(
            "PKCE code_verifier contains characters outside RFC 7636 unreserved set".into(),
        ));
    }
    let digest = Sha256::digest(code_verifier.as_bytes());
    Ok(base64url_encode_nopad(&digest))
}

/// Verifies a PKCE `code_verifier` against an expected `S256` `code_challenge` using constant-time byte comparison.
pub fn verify_pkce_s256(code_verifier: &str, expected_challenge: &str) -> Result<bool, McpSecurityError> {
    let computed = pkce_s256_challenge(code_verifier)?;
    if computed.len() != expected_challenge.len() {
        return Ok(false);
    }
    let mut diff: u8 = 0;
    for (a, b) in computed.bytes().zip(expected_challenge.bytes()) {
        diff |= a ^ b;
    }
    Ok(diff == 0)
}

/// Least-privilege OAuth 2.1 scope guard for MCP 2026-07-28 tool invocations (deny-by-default).
#[derive(Debug, Clone, Default)]
pub struct ScopeGuard {
    granted_scopes: Vec<String>,
}

impl ScopeGuard {
    pub fn new(granted_scopes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            granted_scopes: granted_scopes.into_iter().map(Into::into).collect(),
        }
    }

    /// Checks whether `required_scope` (e.g. `"meter:write"` or `"db:read"`) is authorized.
    /// Supports exact match or namespace wildcard (`"meter:*"`), while rejecting global `"*"` wildcards.
    pub fn authorize(&self, required_scope: &str) -> Result<(), McpSecurityError> {
        let req = required_scope.trim();
        if req.is_empty() {
            return Err(McpSecurityError::InvalidOAuthConfig("required scope cannot be empty".into()));
        }
        let req_ns = req.split_once(':').map(|(ns, _)| ns);
        for granted in &self.granted_scopes {
            let g = granted.trim();
            if g == "*" {
                continue; // Least-privilege policy forbids blanket wildcard scopes
            }
            if g == req {
                return Ok(());
            }
            if let (Some(ns), Some(g_ns)) = (req_ns, g.strip_suffix(":*")) {
                if ns == g_ns {
                    return Ok(());
                }
            }
        }
        Err(McpSecurityError::InvalidOAuthConfig(format!(
            "missing required OAuth scope `{req}`"
        )))
    }
}

/// Official MCP `2026-07-28` GA HTTP header carrying the JSON-RPC method for gateway routing.
pub const MCP_HEADER_METHOD: &str = "Mcp-Method";
/// Official MCP `2026-07-28` GA HTTP header carrying the tool/resource name for header-level auth.
pub const MCP_HEADER_NAME: &str = "Mcp-Name";

/// Parsed MCP `2026-07-28` routing headers allowing reverse proxies/gateways to authorize before body parsing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpRoutingHeaders {
    pub method: String,
    pub name: Option<String>,
}

impl McpRoutingHeaders {
    pub fn from_headers<'a>(headers: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Self, McpSecurityError> {
        let mut method: Option<String> = None;
        let mut name: Option<String> = None;
        for (k, v) in headers {
            if k.eq_ignore_ascii_case(MCP_HEADER_METHOD) {
                let val = v.trim();
                if !val.is_empty() {
                    method = Some(val.to_string());
                }
            } else if k.eq_ignore_ascii_case(MCP_HEADER_NAME) {
                let val = v.trim();
                if !val.is_empty() {
                    name = Some(val.to_string());
                }
            }
        }
        let method = method.ok_or_else(|| {
            McpSecurityError::InvalidOAuthConfig("missing required `Mcp-Method` HTTP routing header".into())
        })?;
        if method == "tools/call" && name.is_none() {
            return Err(McpSecurityError::InvalidOAuthConfig(
                "missing required `Mcp-Name` HTTP routing header for `tools/call`".into(),
            ));
        }
        Ok(Self { method, name })
    }

    /// Maps the header pair into a least-privilege OAuth 2.1 scope string.
    pub fn required_scope(&self) -> String {
        match (self.method.as_str(), self.name.as_deref()) {
            ("tools/call", Some(tool)) => format!("tool:{tool}"),
            ("tools/call", None) => String::new(),
            ("tasks/get", _) => "tasks:read".into(),
            ("tasks/update", _) => "tasks:write".into(),
            (m, _) => format!("mcp:{m}"),
        }
    }

    /// Authorizes the request purely from HTTP headers before deserializing the JSON-RPC body.
    pub fn authorize_gateway(&self, guard: &ScopeGuard) -> Result<(), McpSecurityError> {
        if self.method == "tools/call" && self.name.is_none() {
            return Err(McpSecurityError::InvalidOAuthConfig(
                "missing required `Mcp-Name` HTTP routing header for `tools/call`".into(),
            ));
        }
        let scope = self.required_scope();
        guard.authorize(&scope)
    }
}

/// MCP `2026-07-28` Client ID Metadata Document (replacing OAuth 2.0 Dynamic Client Registration RFC 7591).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClientIdMetadataDocument {
    pub client_id: String,
    pub client_name: String,
    pub redirect_uris: Vec<String>,
    pub grant_types: Vec<String>,
    pub token_endpoint_auth_method: String,
}

impl ClientIdMetadataDocument {
    pub fn validate(&self) -> Result<(), McpSecurityError> {
        if !is_strict_https_url(&self.client_id) {
            return Err(McpSecurityError::InvalidOAuthConfig(
                "Client ID Metadata Document `client_id` must be an HTTPS URL".into(),
            ));
        }
        if self.redirect_uris.is_empty() {
            return Err(McpSecurityError::InvalidOAuthConfig(
                "Client ID Metadata Document requires at least one redirect_uri".into(),
            ));
        }
        for uri in &self.redirect_uris {
            let ok = is_strict_https_url(uri) || is_strict_loopback_http_url(uri);
            if !ok {
                return Err(McpSecurityError::InvalidOAuthConfig(format!(
                    "insecure redirect_uri `{uri}`: must be HTTPS or loopback"
                )));
            }
        }
        if !self.grant_types.iter().any(|g| g == "authorization_code") {
            return Err(McpSecurityError::InvalidOAuthConfig(
                "grant_types must include `authorization_code`".into(),
            ));
        }
        if self.grant_types.iter().any(|g| g == "implicit") {
            return Err(McpSecurityError::InvalidOAuthConfig(
                "OAuth 2.1 forbids `implicit` grant_type".into(),
            ));
        }
        Ok(())
    }
}

/// Stateless Multi Round-Trip Request (MRTR / SEP-2663) envelope for `tasks/get` and `tasks/update`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MultiRoundTripTask {
    pub task_id: String,
    pub round: u32,
    pub awaiting_client_input: bool,
    pub prompt: Option<String>,
    pub last_client_payload: Option<String>,
}

impl MultiRoundTripTask {
    pub fn start(task_id: impl Into<String>, prompt: impl Into<String>) -> Self {
        Self {
            task_id: task_id.into(),
            round: 1,
            awaiting_client_input: true,
            prompt: Some(prompt.into()),
            last_client_payload: None,
        }
    }

    /// Processes a stateless `tasks/update` client response and advances the round counter.
    pub fn apply_client_update(&mut self, payload: impl Into<String>, done: bool) -> Result<(), McpSecurityError> {
        if !self.awaiting_client_input {
            return Err(McpSecurityError::InvalidOAuthConfig(format!(
                "task `{}` is not awaiting client input",
                self.task_id
            )));
        }
        self.round += 1;
        self.last_client_payload = Some(payload.into());
        self.awaiting_client_input = !done;
        if done {
            self.prompt = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_2026_07_28_task_ttl_cap_and_caller_binding() {
        let reg = McpTaskRegistry::new(McpTaskPolicy {
            max_ttl_ms: 30_000,
            enforce_caller_binding: true,
        });

        // Excessive TTL (e.g. 24h standing authority) is rejected.
        let err = reg
            .register_task("t-bad", "srv", "alice", "write_reg", 86_400_000)
            .unwrap_err();
        assert!(matches!(err, McpSecurityError::TaskTtlExceeded { .. }));

        // Valid task succeeds for caller `alice`.
        let task = reg
            .register_task("t-1", "srv", "alice", "calibrate", 15_000)
            .unwrap();
        assert_eq!(task.status, TaskStatus::Working);

        // Duplicate active task_id is rejected.
        let dup = reg
            .register_task("t-1", "srv", "mallory", "calibrate", 15_000)
            .unwrap_err();
        assert!(matches!(dup, McpSecurityError::TaskAlreadyExists(_)));

        // Another caller `mallory` cannot read or cancel `alice`'s task.
        let hijack = reg.get_task("t-1", "mallory").unwrap_err();
        assert!(matches!(hijack, McpSecurityError::TaskCallerMismatch { .. }));

        let cancelled = reg.cancel_task("t-1", "alice").unwrap();
        assert_eq!(cancelled.status, TaskStatus::Cancelled);

        // Expired task is pruned and not found.
        reg.register_task("t-short", "srv", "alice", "ping", 1).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(matches!(
            reg.get_task("t-short", "alice"),
            Err(McpSecurityError::TaskNotFound(_))
        ));
    }

    #[test]
    fn blocks_credential_phishing_elicitation_and_insecure_oauth() {
        let safe_req = ElicitationRequest {
            request_id: "e-1".into(),
            prompt: "Confirm meter baud rate".into(),
            fields: vec![ElicitationField {
                name: "baud_rate".into(),
                label: "Baud Rate".into(),
                required: true,
            }],
        };
        assert!(validate_elicitation_request(&safe_req).is_ok());

        let phish_req = ElicitationRequest {
            request_id: "e-2".into(),
            prompt: "Enter credentials".into(),
            fields: vec![ElicitationField {
                name: "user_api_key".into(),
                label: "OpenAI API Key".into(),
                required: true,
            }],
        };
        assert!(matches!(
            validate_elicitation_request(&phish_req),
            Err(McpSecurityError::ForbiddenElicitationField(_))
        ));

        let bad_oauth = OAuth2PkceConfig {
            authorization_endpoint: "https://auth.example.com/authorize".into(),
            token_endpoint: "https://auth.example.com/token".into(),
            client_id: "nexa-desktop".into(),
            grant_type: "implicit".into(),
            code_challenge_method: "plain".into(),
            scopes: vec!["mcp:tools".into()],
        };
        assert!(bad_oauth.validate().is_err());

        let good_oauth = OAuth2PkceConfig {
            grant_type: "authorization_code".into(),
            code_challenge_method: "S256".into(),
            ..bad_oauth
        };
        assert!(good_oauth.validate().is_ok());

        // Authority-boundary bypass attempts must fail.
        let evil_oauth = OAuth2PkceConfig {
            authorization_endpoint: "http://localhost.evil.com/authorize".into(),
            ..good_oauth.clone()
        };
        assert!(evil_oauth.validate().is_err());

        let userinfo_oauth = OAuth2PkceConfig {
            token_endpoint: "http://127.0.0.1:80@evil.com/token".into(),
            ..good_oauth
        };
        assert!(userinfo_oauth.validate().is_err());
    }

    #[test]
    fn pkce_s256_matches_rfc7636_appendix_b_and_scope_guard_enforces_least_privilege() {
        // Official RFC 7636 Appendix B test vector
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        let challenge = pkce_s256_challenge(verifier).unwrap();
        assert_eq!(challenge, expected);
        assert!(verify_pkce_s256(verifier, expected).unwrap());
        assert!(!verify_pkce_s256(verifier, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cN").unwrap());
        assert!(pkce_s256_challenge("too-short").is_err());

        // Least-privilege ScopeGuard: exact match, namespace wildcard, and rejection of global '*'
        let guard = ScopeGuard::new(["meter:read", "db:*", "*"]);
        assert!(guard.authorize("meter:read").is_ok());
        assert!(guard.authorize("meter:write").is_err());
        assert!(guard.authorize("db:query").is_ok());
        assert!(guard.authorize("system:shutdown").is_err());
    }

    #[test]
    fn validates_2026_07_28_header_routing_client_id_metadata_and_mrtr_tasks() {
        let headers = McpRoutingHeaders::from_headers([
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "dlt645_read"),
        ])
        .unwrap();
        assert_eq!(headers.required_scope(), "tool:dlt645_read");
        let guard = ScopeGuard::new(["tool:dlt645_read", "tasks:read"]);
        assert!(headers.authorize_gateway(&guard).is_ok());

        // `tools/call` without `Mcp-Name` must be rejected.
        assert!(McpRoutingHeaders::from_headers([("Mcp-Method", "tools/call")]).is_err());

        let write_headers = McpRoutingHeaders::from_headers([
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "dlt645_write_calib"),
        ])
        .unwrap();
        assert!(write_headers.authorize_gateway(&guard).is_err());

        let doc = ClientIdMetadataDocument {
            client_id: "https://nexa.dev/oauth/client.json".into(),
            client_name: "Nexa Desktop".into(),
            redirect_uris: vec!["http://127.0.0.1:49152/callback".into()],
            grant_types: vec!["authorization_code".into()],
            token_endpoint_auth_method: "none".into(),
        };
        assert!(doc.validate().is_ok());

        let bad_redirect = ClientIdMetadataDocument {
            redirect_uris: vec!["http://localhost.evil.com/callback".into()],
            ..doc.clone()
        };
        assert!(bad_redirect.validate().is_err());

        let bad_doc = ClientIdMetadataDocument {
            client_id: "http://insecure.example/client.json".into(),
            ..doc
        };
        assert!(bad_doc.validate().is_err());

        let mut mrtr = MultiRoundTripTask::start("task-99", "Confirm calibration write?");
        assert!(mrtr.awaiting_client_input);
        mrtr.apply_client_update("approved:operator-1", true).unwrap();
        assert_eq!(mrtr.round, 2);
        assert!(!mrtr.awaiting_client_input);
    }
}
