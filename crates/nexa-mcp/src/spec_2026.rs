//! MCP `2026-07-28` stateless specification primitives and security guards:
//! - Async background `tasks` with strict `max_ttl_ms` cap & caller-context binding
//! - Multi-round `elicitation` form validator blocking credential-phishing fields
//! - OAuth 2.1 + PKCE (`S256`) configuration validator

use std::collections::HashMap;
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MCP_PROTOCOL_VERSION_2026_07_28: &str = "2026-07-28";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum McpSecurityError {
    #[error("requested task ttl_ms={requested} exceeds policy max_ttl_ms={max}")]
    TaskTtlExceeded { requested: u64, max: u64 },
    #[error("task `{0}` not found")]
    TaskNotFound(String),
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
        let handle = McpTaskHandle {
            task_id: task_id.into(),
            server_id: server_id.into(),
            caller_id: caller_id.into(),
            tool_name: tool_name.into(),
            ttl_ms,
            created_at_ms: now_ms(),
            status: TaskStatus::Working,
        };
        self.tasks
            .write()
            .expect("task registry lock poisoned")
            .insert(handle.task_id.clone(), handle.clone());
        Ok(handle)
    }

    pub fn get_task(
        &self,
        task_id: &str,
        caller_id: &str,
    ) -> Result<McpTaskHandle, McpSecurityError> {
        let guard = self.tasks.read().expect("task registry lock poisoned");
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
        let mut guard = self.tasks.write().expect("task registry lock poisoned");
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
            let is_https = url.starts_with("https://");
            let is_loopback =
                url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost");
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

        // Another caller `mallory` cannot read or cancel `alice`'s task.
        let hijack = reg.get_task("t-1", "mallory").unwrap_err();
        assert!(matches!(hijack, McpSecurityError::TaskCallerMismatch { .. }));

        let cancelled = reg.cancel_task("t-1", "alice").unwrap();
        assert_eq!(cancelled.status, TaskStatus::Cancelled);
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
    }
}
