#![forbid(unsafe_code)]
//! Model Context Protocol (MCP) Host runtime for Nexa desktop applications.

pub mod a2a;
pub use a2a::{A2A_PROTOCOL_VERSION, A2aTaskRecord, A2aTaskState, A2aTaskStore, AgentCapabilities, AgentCard, AgentSkill};
pub mod enterprise;
pub mod host;
pub mod http;
pub mod protocol;
pub mod resilience;
pub mod router;
pub use router::{DataClassification, HybridModelRouter, ModelEndpoint, RoutingDecision, redact_cloud_secrets};
pub use enterprise::{
    AccessGroup, CostCatalog, CrossServerToolset, EnterpriseDecision, EnterpriseMcpGovernor,
    RiskTier, TeamPolicy, TeamSpendSnapshot,
};
pub use resilience::{CircuitBreaker, CircuitState, TokenBucketLimiter};
pub mod spec_2026;
pub mod stdio_server;
pub use stdio_server::{McpServerResource, McpServerTool, McpToolHandler, StdioMcpServer};
pub mod transport;
pub mod trifecta;
pub use trifecta::{
    CapabilityFlag, DeterministicPolicyEngine, PolicyDecision, ToolCallPolicy, ToolRiskProfile,
};

pub use http::{StreamableHttpMcpTransport, ensure_loopback_bind_addr, validate_rfc8707_resource_indicator, validate_streamable_http_origin};
pub use host::{ApprovalCallback, ConsentPolicy, McpAuditRecord, McpHost, McpHostError};
pub use spec_2026::{ElicitationField, ElicitationRequest, MCP_PROTOCOL_VERSION_2026_07_28, McpSecurityError, McpTaskHandle, McpTaskPolicy, McpTaskRegistry, OAuth2PkceConfig, TaskStatus, ClientIdMetadataDocument, MCP_HEADER_METHOD, MCP_HEADER_NAME, McpRoutingHeaders, MultiRoundTripTask, ScopeGuard, base64url_encode_nopad, pkce_s256_challenge, validate_elicitation_request, verify_pkce_s256};
pub use protocol::{
    InitializeResult, JsonRpcError, JsonRpcRequest, JsonRpcResponse, MCP_PROTOCOL_VERSION,
    PromptDescriptor, ResourceDescriptor, ServerCapabilities, ToolCallResult, ToolDescriptor,
};
pub use transport::{McpTransport, McpTransportError, StdioMcpTransport, StreamableHttpConfig};

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use serde_json::json;

    use super::*;

    #[test]
    fn stdio_mcp_host_end_to_end_handshake_call_and_consent_enforcement() {
        // Real subprocess mock MCP server speaking newline-delimited JSON-RPC 2.0 over stdio.
        let py_server = r#"
import json, sys
for line in sys.stdin:
    req = json.loads(line)
    mid = req["id"]
    m = req["method"]
    if m == "initialize":
        res = {
            "protocol_version": "2025-11-25",
            "server_name": "meter-diag-mcp",
            "server_version": "0.3.0",
            "capabilities": {"tools": True, "resources": False, "prompts": False}
        }
    elif m == "tools/list":
        res = {
            "tools": [
                {"name": "read_register", "description": "Read DL/T645 register", "input_schema": {}, "destructive": False},
                {"name": "write_calibration", "description": "Write meter calibration", "input_schema": {}, "destructive": True}
            ]
        }
    elif m == "tools/call":
        name = req["params"]["name"]
        args = req["params"].get("arguments", {})
        res = {"content": [{"type": "text", "text": f"ok:{name}:{args.get('reg', '0x00')}"}], "is_error": False}
    else:
        res = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": mid, "result": res}) + "\n")
    sys.stdout.flush()
"#;
        let transport = Arc::new(
            StdioMcpTransport::spawn("python3", &["-u", "-c", py_server], &[])
                .or_else(|_| StdioMcpTransport::spawn("python", &["-u", "-c", py_server], &[]))
                .or_else(|_| StdioMcpTransport::spawn("py", &["-3", "-u", "-c", py_server], &[]))
                .unwrap(),
        );
        let host = McpHost::new(ConsentPolicy::ApproveDestructiveOnly);

        let info = host.connect_server("meter-diag", transport).unwrap();
        assert_eq!(info.server_name, "meter-diag-mcp");
        assert_eq!(host.list_all_tools().len(), 2);

        // Read-only tool executes automatically.
        let read_res = host
            .call_tool("meter-diag", "read_register", json!({"reg": "00010000"}))
            .unwrap();
        assert!(!read_res.is_error);
        assert_eq!(read_res.content[0]["text"], "ok:read_register:00010000");

        // Destructive tool is blocked without an approver.
        let err = host
            .call_tool("meter-diag", "write_calibration", json!({"reg": "04000101"}))
            .unwrap_err();
        assert!(matches!(err, McpHostError::ConsentDenied(_, _)));

        // Register an interactive approver and verify execution succeeds.
        host.set_approver(Arc::new(|_srv, tool, _args| tool.name == "write_calibration"));
        let write_res = host
            .call_tool("meter-diag", "write_calibration", json!({"reg": "04000101"}))
            .unwrap();
        assert_eq!(write_res.content[0]["text"], "ok:write_calibration:04000101");

        // Verify audit trail captured all 3 attempts (allow, deny, allow).
        let log = host.audit_log();
        assert_eq!(log.len(), 3);
        assert!(log[0].allowed);
        assert!(!log[1].allowed);
        assert!(log[2].allowed);
    }
}
