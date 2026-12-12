//! Multi-server MCP Host with consent enforcement and full audit trail.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::protocol::{
    InitializeResult, MCP_PROTOCOL_VERSION, PromptDescriptor, ResourceDescriptor, ToolCallResult,
    ToolDescriptor,
};
use crate::transport::{McpTransport, McpTransportError};

#[derive(Debug, Error)]
pub enum McpHostError {
    #[error("MCP server `{0}` not registered")]
    ServerNotFound(String),
    #[error("tool `{0}` not found on server `{1}`")]
    ToolNotFound(String, String),
    #[error("consent denied for `{0}`: {1}")]
    ConsentDenied(String, String),
    #[error("transport error: {0}")]
    Transport(#[from] McpTransportError),
    #[error("protocol decode error: {0}")]
    Decode(String),
}

/// Security policy governing whether an MCP tool invocation is permitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsentPolicy {
    AllowAll,
    AllowList(HashSet<String>),
    DenyList(HashSet<String>),
    /// Only allow non-destructive tools automatically; destructive tools require explicit approval.
    ApproveDestructiveOnly,
}

pub type ApprovalCallback = Arc<dyn Fn(&str, &ToolDescriptor, &Value) -> bool + Send + Sync>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct McpAuditRecord {
    pub server_id: String,
    pub tool_name: String,
    pub allowed: bool,
    pub reason: String,
}

struct RegisteredServer {
    info: InitializeResult,
    transport: Arc<dyn McpTransport>,
    tools: Vec<ToolDescriptor>,
    resources: Vec<ResourceDescriptor>,
    prompts: Vec<PromptDescriptor>,
}

/// Central MCP Host coordinating multiple local/remote MCP servers,
/// capability discovery, consent enforcement, and audit logging.
pub struct McpHost {
    servers: RwLock<HashMap<String, RegisteredServer>>,
    policy: RwLock<ConsentPolicy>,
    approver: RwLock<Option<ApprovalCallback>>,
    audit_log: RwLock<Vec<McpAuditRecord>>,
}

impl Default for McpHost {
    fn default() -> Self {
        Self::new(ConsentPolicy::ApproveDestructiveOnly)
    }
}

impl McpHost {
    pub fn new(policy: ConsentPolicy) -> Self {
        Self {
            servers: RwLock::new(HashMap::new()),
            policy: RwLock::new(policy),
            approver: RwLock::new(None),
            audit_log: RwLock::new(Vec::new()),
        }
    }

    pub fn set_policy(&self, policy: ConsentPolicy) {
        *self.policy.write().expect("policy lock poisoned") = policy;
    }

    pub fn set_approver(&self, callback: ApprovalCallback) {
        *self.approver.write().expect("approver lock poisoned") = Some(callback);
    }

    /// Handshakes with an MCP server (`initialize`), discovers its tools/resources/prompts,
    /// and registers it under `server_id`.
    pub fn connect_server(
        &self,
        server_id: impl Into<String>,
        transport: Arc<dyn McpTransport>,
    ) -> Result<InitializeResult, McpHostError> {
        let server_id = server_id.into();
        let init_raw = transport.request(
            "initialize",
            Some(json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "clientInfo": { "name": "nexa-mcp-host", "version": env!("CARGO_PKG_VERSION") }
            })),
        )?;
        let info: InitializeResult = serde_json::from_value(init_raw)
            .map_err(|e| McpHostError::Decode(e.to_string()))?;

        let tools = if info.capabilities.tools {
            let val = transport.request("tools/list", None)?;
            serde_json::from_value(val.get("tools").cloned().unwrap_or_else(|| json!([])))
                .map_err(|e| McpHostError::Decode(e.to_string()))?
        } else {
            Vec::new()
        };

        let resources = if info.capabilities.resources {
            let val = transport.request("resources/list", None)?;
            serde_json::from_value(val.get("resources").cloned().unwrap_or_else(|| json!([])))
                .map_err(|e| McpHostError::Decode(e.to_string()))?
        } else {
            Vec::new()
        };

        let prompts = if info.capabilities.prompts {
            let val = transport.request("prompts/list", None)?;
            serde_json::from_value(val.get("prompts").cloned().unwrap_or_else(|| json!([])))
                .map_err(|e| McpHostError::Decode(e.to_string()))?
        } else {
            Vec::new()
        };

        self.servers.write().expect("servers lock poisoned").insert(
            server_id,
            RegisteredServer {
                info: info.clone(),
                transport,
                tools,
                resources,
                prompts,
            },
        );
        Ok(info)
    }

    /// Lists all discovered tools across all connected servers as `(server_id, ToolDescriptor)`.
    pub fn list_all_tools(&self) -> Vec<(String, ToolDescriptor)> {
        let guard = self.servers.read().expect("servers lock poisoned");
        let mut out = Vec::new();
        for (id, srv) in guard.iter() {
            for tool in &srv.tools {
                out.push((id.clone(), tool.clone()));
            }
        }
        out
    }

    pub fn list_resources(&self, server_id: &str) -> Result<Vec<ResourceDescriptor>, McpHostError> {
        let guard = self.servers.read().expect("servers lock poisoned");
        let srv = guard
            .get(server_id)
            .ok_or_else(|| McpHostError::ServerNotFound(server_id.into()))?;
        Ok(srv.resources.clone())
    }

    pub fn list_prompts(&self, server_id: &str) -> Result<Vec<PromptDescriptor>, McpHostError> {
        let guard = self.servers.read().expect("servers lock poisoned");
        let srv = guard
            .get(server_id)
            .ok_or_else(|| McpHostError::ServerNotFound(server_id.into()))?;
        Ok(srv.prompts.clone())
    }

    pub fn server_info(&self, server_id: &str) -> Option<InitializeResult> {
        self.servers
            .read()
            .expect("servers lock poisoned")
            .get(server_id)
            .map(|s| s.info.clone())
    }

    /// Invokes a tool on a registered MCP server after enforcing `ConsentPolicy`
    /// and recording an audit entry.
    pub fn call_tool(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: Value,
    ) -> Result<ToolCallResult, McpHostError> {
        let (transport, descriptor) = {
            let guard = self.servers.read().expect("servers lock poisoned");
            let srv = guard
                .get(server_id)
                .ok_or_else(|| McpHostError::ServerNotFound(server_id.into()))?;
            let desc = srv
                .tools
                .iter()
                .find(|t| t.name == tool_name)
                .cloned()
                .ok_or_else(|| McpHostError::ToolNotFound(tool_name.into(), server_id.into()))?;
            (Arc::clone(&srv.transport), desc)
        };

        let fq_name = format!("{server_id}/{tool_name}");
        let decision = self.check_consent(server_id, &fq_name, &descriptor, &arguments);
        if let Err(reason) = decision {
            self.record_audit(server_id, tool_name, false, &reason);
            return Err(McpHostError::ConsentDenied(fq_name, reason));
        }

        let raw = transport.request(
            "tools/call",
            Some(json!({
                "name": tool_name,
                "arguments": arguments,
            })),
        )?;
        let result: ToolCallResult =
            serde_json::from_value(raw).map_err(|e| McpHostError::Decode(e.to_string()))?;
        self.record_audit(server_id, tool_name, true, "executed");
        Ok(result)
    }

    pub fn audit_log(&self) -> Vec<McpAuditRecord> {
        self.audit_log.read().expect("audit lock poisoned").clone()
    }

    fn check_consent(
        &self,
        server_id: &str,
        fq_name: &str,
        descriptor: &ToolDescriptor,
        args: &Value,
    ) -> Result<(), String> {
        let policy = self.policy.read().expect("policy lock poisoned").clone();
        match policy {
            ConsentPolicy::AllowAll => Ok(()),
            ConsentPolicy::AllowList(set) => {
                if set.contains(fq_name) || set.contains(&descriptor.name) {
                    Ok(())
                } else {
                    Err("not in allowlist".into())
                }
            }
            ConsentPolicy::DenyList(set) => {
                if set.contains(fq_name) || set.contains(&descriptor.name) {
                    Err("blocked by denylist".into())
                } else {
                    Ok(())
                }
            }
            ConsentPolicy::ApproveDestructiveOnly => {
                if !descriptor.destructive {
                    return Ok(());
                }
                let approver = self.approver.read().expect("approver lock poisoned").clone();
                match approver {
                    Some(cb) if cb(server_id, descriptor, args) => Ok(()),
                    Some(_) => Err("user rejected destructive tool call".into()),
                    None => Err("destructive tool requires interactive approver".into()),
                }
            }
        }
    }

    fn record_audit(&self, server_id: &str, tool_name: &str, allowed: bool, reason: &str) {
        self.audit_log
            .write()
            .expect("audit lock poisoned")
            .push(McpAuditRecord {
                server_id: server_id.into(),
                tool_name: tool_name.into(),
                allowed,
                reason: reason.into(),
            });
    }
}
