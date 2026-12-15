use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock, atomic::{AtomicUsize, Ordering}};
use std::time::Duration;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nexa_sdk::core::{AuditLog, RbacError, RbacManager, authorize_and_audit};

use anyhow::Context;
use nexa_sdk::mcp::{
    A2aTaskRecord, A2aTaskState, A2aTaskStore, AgentCard,
    AccessGroup, CapabilityFlag, CrossServerToolset, DeterministicPolicyEngine, ElicitationRequest,
    EnterpriseDecision, EnterpriseMcpGovernor, McpRoutingHeaders, PolicyDecision, RiskTier,
    TeamPolicy, TokenBucketLimiter, ToolCallPolicy, ToolRiskProfile,
};
use std::collections::BTreeMap;
use nexa_sdk::runtime::{RuntimeMetrics, SpanCollector, SpanRecord, TraceContext};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::control::MissionControl;

#[derive(Debug, Deserialize)]
struct SubmitTaskPayload {
    caller_id: String,
    tool_name: String,
    rationale: String,
    #[serde(default = "default_ttl_ms")]
    ttl_ms: u64,
}

fn default_ttl_ms() -> u64 {
    30_000
}

#[derive(Debug, Deserialize)]
struct ResolveTaskPayload {
    task_id: String,
    approved: bool,
}

#[derive(Debug, Deserialize)]
struct ElicitationCheckPayload {
    caller_id: String,
    request: ElicitationRequest,
}



#[derive(Debug, Deserialize)]
struct LoginPayload {
    username: String,
    password: String,
}

#[derive(Debug, Deserialize)]
struct RbacAuthorizePayload {
    permission: String,
    #[serde(default = "default_resource")]
    resource: String,
}

fn default_resource() -> String {
    "control-plane".into()
}

struct ControlPlaneSecurity {
    rbac: RbacManager,
    audit: AuditLog,
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1_700_000_000_000)
}

fn extract_bearer_token(headers: &[(String, String)]) -> Option<&str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
        .and_then(|(_, v)| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

fn lock_unpoisoned<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn resolve_credential(env_key: &str, test_default: &str) -> String {
    if let Ok(val) = std::env::var(env_key) {
        if !val.trim().is_empty() {
            return val;
        }
    }
    #[cfg(test)]
    {
        test_default.to_string()
    }
    #[cfg(not(test))]
    {
        let _ = test_default;
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        format!("nexa-{env_key}-{}-{nanos:x}", std::process::id())
    }
}

fn require_rbac(
    headers: &[(String, String)],
    permission: &str,
    resource: &str,
) -> Result<String, (u16, &'static str, Value)> {
    let Some(token) = extract_bearer_token(headers) else {
        return Err((401, "Unauthorized", json!({ "error": "missing Bearer token" })));
    };
    let mut sec = lock_unpoisoned(security_context());
    let ControlPlaneSecurity { ref rbac, ref mut audit } = *sec;
    match authorize_and_audit(rbac, audit, token, permission, resource, now_epoch_ms()) {
        Ok(actor) => Ok(actor),
        Err(RbacError::InvalidSession) => Err((401, "Unauthorized", json!({ "error": "invalid or expired session token" }))),
        Err(e) => Err((403, "Forbidden", json!({ "error": e.to_string() }))),
    }
}

fn security_context() -> &'static Mutex<ControlPlaneSecurity> {
    static SEC: OnceLock<Mutex<ControlPlaneSecurity>> = OnceLock::new();
    SEC.get_or_init(|| {
        let mut rbac = RbacManager::with_builtin_roles();
        rbac.pbkdf2_iterations = if cfg!(test) { 1_000 } else { 100_000 };
        let admin_pw = resolve_credential("NEXA_MC_ADMIN_PASSWORD", "Admin!2026");
        let ops_pw = resolve_credential("NEXA_MC_OPERATOR_PASSWORD", "Ops!2026");
        let view_pw = resolve_credential("NEXA_MC_VIEWER_PASSWORD", "View!2026");
        let _ = rbac.create_user("admin", "Administrator", &admin_pw, b"nexa-salt-admin", ["admin"]);
        let _ = rbac.create_user("operator", "Field Operator", &ops_pw, b"nexa-salt-ops", ["operator"]);
        let _ = rbac.create_user("viewer", "Read-Only Viewer", &view_pw, b"nexa-salt-view", ["viewer"]);
        Mutex::new(ControlPlaneSecurity { rbac, audit: AuditLog::new() })
    })
}

fn gateway_limiter() -> &'static Mutex<TokenBucketLimiter> {
    static LIM: OnceLock<Mutex<TokenBucketLimiter>> = OnceLock::new();
    LIM.get_or_init(|| Mutex::new(TokenBucketLimiter::new(5.0, 2.0)))
}

#[derive(Debug, Deserialize)]
struct EnterpriseEvaluatePayload {
    session_id: String,
    team_id: String,
    server_id: String,
    tool_name: String,
}

struct EnterpriseGatewayState {
    policy: DeterministicPolicyEngine,
    governor: EnterpriseMcpGovernor,
}

fn enterprise_gateway() -> &'static Mutex<EnterpriseGatewayState> {
    static ENT: OnceLock<Mutex<EnterpriseGatewayState>> = OnceLock::new();
    ENT.get_or_init(|| {
        let mut policy = DeterministicPolicyEngine::new(true);
        policy.register_tool(ToolRiskProfile::new(
            "meter-db",
            "query_customers",
            ToolCallPolicy::Allow,
            [CapabilityFlag::PrivateData],
        ));
        policy.register_tool(ToolRiskProfile::new(
            "web-reader",
            "fetch_url",
            ToolCallPolicy::Allow,
            [CapabilityFlag::UntrustedContent],
        ));
        policy.register_tool(ToolRiskProfile::new(
            "webhook",
            "post_json",
            ToolCallPolicy::Allow,
            [CapabilityFlag::ExternalEgress],
        ));

        let mut governor = EnterpriseMcpGovernor::new();
        governor.register_access_group(AccessGroup::new("meter-core", ["meter-db"]));
        governor.register_toolset(CrossServerToolset::new(
            "external-io",
            RiskTier::High,
            [("web-reader", "fetch_url"), ("webhook", "post_json")],
        ));
        governor.register_team(TeamPolicy {
            team_id: "firmware-eng".into(),
            access_groups: ["meter-core".into()].into_iter().collect(),
            toolsets: ["external-io".into()].into_iter().collect(),
            soft_budget_microusd: 10_000,
            max_budget_microusd: 20_000,
        });
        governor.costs.set_server_default("meter-db", 6_000);
        governor.costs.set_tool_cost("web-reader", "fetch_url", 6_000);
        governor.costs.set_tool_cost("webhook", "post_json", 12_000);

        Mutex::new(EnterpriseGatewayState { policy, governor })
    })
}

fn span_collector() -> &'static SpanCollector {
    static SPANS: OnceLock<SpanCollector> = OnceLock::new();
    SPANS.get_or_init(|| SpanCollector::new(256))
}

fn a2a_store() -> &'static Mutex<A2aTaskStore> {
    static A2A: OnceLock<Mutex<A2aTaskStore>> = OnceLock::new();
    A2A.get_or_init(|| Mutex::new(A2aTaskStore::default()))
}

fn server_metrics() -> &'static RuntimeMetrics {
    static METRICS: OnceLock<RuntimeMetrics> = OnceLock::new();
    METRICS.get_or_init(|| RuntimeMetrics::new(256))
}

/// Starts a blocking HTTP/1.1 JSON control-plane server for MCP 2026-07-28 task approvals and SHA-256 audit queries.
pub fn serve_http(addr: &str, state: Arc<Mutex<MissionControl>>) -> anyhow::Result<()> {
    nexa_sdk::mcp::ensure_loopback_bind_addr(addr).map_err(|e| anyhow::anyhow!(e))?;
    let listener = TcpListener::bind(addr)
        .with_context(|| format!("failed to bind mission-control HTTP listener on {addr}"))?;
    eprintln!("nexa-agent-mission-control listening on http://{addr}");
    struct ActiveConnGuard(Arc<AtomicUsize>);
    impl Drop for ActiveConnGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::Relaxed);
        }
    }
    let active = Arc::new(AtomicUsize::new(0));
    for incoming in listener.incoming() {
        let Ok(stream) = incoming else { continue };
        if active.load(Ordering::Relaxed) >= 64 {
            continue;
        }
        let st = Arc::clone(&state);
        active.fetch_add(1, Ordering::Relaxed);
        let guard = ActiveConnGuard(Arc::clone(&active));
        std::thread::spawn(move || {
            let _guard = guard;
            let _ = handle_connection(stream, &st);
        });
    }
    Ok(())
}

struct MetricsOpGuard {
    started: Instant,
    ok: bool,
}
impl MetricsOpGuard {
    fn start() -> Self {
        server_metrics().op_started();
        Self { started: Instant::now(), ok: false }
    }
    fn mark_status(&mut self, status: u16) {
        self.ok = status < 400;
    }
}
impl Drop for MetricsOpGuard {
    fn drop(&mut self) {
        let dur_us = self.started.elapsed().as_micros() as u64;
        server_metrics().op_finished(dur_us, self.ok);
    }
}

/// Handles a single HTTP/1.1 request over `TcpStream`.
pub fn handle_connection(mut stream: TcpStream, state: &Arc<Mutex<MissionControl>>) -> anyhow::Result<()> {
    const MAX_HEADER_BYTES: usize = 64 * 1024;
    const MAX_HEADERS: usize = 128;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut header_bytes: usize = 0;
    let mut request_line = String::new();
    let req_n = (&mut reader).take((MAX_HEADER_BYTES + 1) as u64).read_line(&mut request_line)?;
    if req_n == 0 {
        return Ok(());
    }
    header_bytes += req_n;
    if header_bytes > MAX_HEADER_BYTES || !request_line.ends_with('\n') {
        return write_json_response(&mut stream, 431, "Request Header Fields Too Large", &json!({ "error": "request line exceeds 64 KiB limit" }));
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return write_json_response(&mut stream, 400, "Bad Request", &json!({ "error": "malformed HTTP request line" }));
    }
    let method = parts[0];
    let path = parts[1].split('?').next().unwrap_or(parts[1]);

    let mut op_guard = MetricsOpGuard::start();
    let mut content_length: usize = 0;
    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let mut header_line = String::new();
        let rem = MAX_HEADER_BYTES.saturating_sub(header_bytes) + 1;
        let n = (&mut reader).take(rem as u64).read_line(&mut header_line)?;
        if n == 0 || header_line == "\r\n" || header_line == "\n" {
            break;
        }
        header_bytes += n;
        if header_bytes > MAX_HEADER_BYTES || !header_line.ends_with('\n') || headers.len() >= MAX_HEADERS {
            return write_json_response(&mut stream, 431, "Request Header Fields Too Large", &json!({ "error": "request headers exceed 64 KiB or 128 header limit" }));
        }
        if let Some((k, v)) = header_line.split_once(':') {
            let kt = k.trim().to_string();
            let vt = v.trim().to_string();
            if kt.eq_ignore_ascii_case("content-length") {
                content_length = vt.parse().unwrap_or(0);
            }
            headers.push((kt, vt));
        }
    }
    let req_origin = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("origin")).map(|(_, v)| v.as_str());
    if let Err(msg) = nexa_sdk::mcp::validate_streamable_http_origin(req_origin, &[]) {
        return write_json_response(&mut stream, 403, "Forbidden", &json!({ "error": msg }));
    }

    if content_length > 1024 * 1024 {
        return write_json_response(
            &mut stream,
            413,
            "Payload Too Large",
            &json!({ "error": "request body exceeds 1 MiB limit" }),
        );
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }

    let parent_ctx = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("traceparent"))
        .and_then(|(_, v)| TraceContext::parse_traceparent(v).ok());
    let span_ctx = match &parent_ctx {
        Some(p) => p.child(),
        None => TraceContext::new_root(),
    };

    if method == "POST" && path == "/mcp" {
        if let Err((st, rsn, err_body)) = require_rbac(&headers, "mcp:invoke", "/mcp") {
            op_guard.mark_status(st);
            return write_json_response_with_trace(&mut stream, st, rsn, &err_body, Some(&span_ctx.to_traceparent()));
        }
        let session_id = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("mcp-session-id"))
            .map(|(_, v)| v.clone())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| format!("nexa-mcp-sess-{}", now_epoch_ms()));
        let caller_id = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("x-agent-id"))
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| "mcp-streamable-client".into());
        let (status, reason, payload) = handle_streamable_mcp_rpc(&body, &caller_id, state);
        op_guard.mark_status(status);
        let body_str = serde_json::to_string(&payload)?;
        let resp = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nMcp-Session-Id: {session_id}\r\nMCP-Protocol-Version: 2026-07-28\r\ntraceparent: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            span_ctx.to_traceparent(),
            body_str.len(),
            body_str
        );
        stream.write_all(resp.as_bytes())?;
        stream.flush()?;
        return Ok(());
    }

    if method == "GET" && path == "/events" {
        if let Err((st, rsn, err_body)) = require_rbac(&headers, "events:read", "/events") {
            op_guard.mark_status(st);
            return write_json_response_with_trace(&mut stream, st, rsn, &err_body, Some(&span_ctx.to_traceparent()));
        }
        let mc = lock_unpoisoned(state);
        let pending_list: Vec<Value> = mc
            .pending
            .values()
            .map(|p| {
                json!({
                    "task_id": p.task_id,
                    "caller_id": p.caller_id,
                    "tool_name": p.tool_name,
                    "rationale": p.rationale,
                    "remaining_ttl_ms": p.remaining_ttl_ms(),
                })
            })
            .collect();
        let snapshot = json!({
            "audit_count": mc.audit.len(),
            "sha256_chain_intact": mc.audit.verify_integrity(),
            "pending": pending_list,
            "latest_audit": mc.audit.entries().last(),
        });
        op_guard.mark_status(200);
        let sse_body = format!("event: snapshot\ndata: {snapshot}\n\n");
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse_body.len(),
            sse_body
        );
        stream.write_all(resp.as_bytes())?;
        stream.flush()?;
        return Ok(());
    }

    let (status, reason, payload) = dispatch_route(method, path, &headers, &body, state);
    op_guard.mark_status(status);
    let dur_us = op_guard.started.elapsed().as_micros() as u64;

    let mut attrs = BTreeMap::new();
    attrs.insert("http.method".into(), method.to_string());
    attrs.insert("http.route".into(), path.to_string());
    attrs.insert("http.status_code".into(), status.to_string());
    span_collector().record(SpanRecord {
        trace_id: span_ctx.trace_id.clone(),
        span_id: span_ctx.span_id.clone(),
        parent_span_id: parent_ctx.map(|p| p.span_id),
        name: format!("{method} {path}"),
        duration_us: dur_us,
        ok: status < 400,
        attributes: attrs,
    });

    write_json_response_with_trace(&mut stream, status, reason, &payload, Some(&span_ctx.to_traceparent()))
}


/// MCP 2026-07-28 Streamable HTTP (`POST /mcp`) JSON-RPC 2.0 handler.
/// Read-only control-plane queries execute immediately; destructive hardware/write tools
/// automatically enqueue into `MissionControl` for human-in-the-loop approval + SHA-256 WAL audit.
fn handle_streamable_mcp_rpc(
    body: &[u8],
    caller_id: &str,
    state: &Arc<Mutex<MissionControl>>,
) -> (u16, &'static str, Value) {
    let req: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return (400, "Bad Request", json!({ "jsonrpc": "2.0", "id": Value::Null, "error": { "code": -32700, "message": format!("parse error: {e}") } })),
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => (200, "OK", json!({
            "jsonrpc": "2.0", "id": id,
            "result": {
                "protocolVersion": "2026-07-28",
                "serverInfo": { "name": "nexa-agent-mission-control", "version": "0.3.0" },
                "capabilities": { "tools": { "listChanged": false }, "tasks": { "approvalRequiredForDestructive": true } }
            }
        })),
        "ping" => (200, "OK", json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
        "tools/list" => (
            200,
            "OK",
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": [
                        {
                            "name": "mission/status",
                            "description": "Return pending approval count and SHA-256 audit chain integrity",
                            "inputSchema": { "type": "object", "properties": {} },
                            "annotations": { "readOnlyHint": true, "destructiveHint": false }
                        },
                        {
                            "name": "mission/list_pending",
                            "description": "List all pending destructive tool approval tasks",
                            "inputSchema": { "type": "object", "properties": {} },
                            "annotations": { "readOnlyHint": true, "destructiveHint": false }
                        },
                        {
                            "name": "meter/write_calibration",
                            "description": "Queue smart-meter calibration write for operator approval",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "rationale": { "type": "string" },
                                    "ttl_ms": { "type": "integer", "default": 30000 }
                                }
                            },
                            "annotations": { "readOnlyHint": false, "destructiveHint": true }
                        }
                    ]
                }
            }),
        ),
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match tool_name {
                "mission/status" => {
                    let mc = state.lock().unwrap();
                    let out = json!({
                        "pending_tasks": mc.pending.len(),
                        "audit_entries": mc.audit.len(),
                        "sha256_chain_intact": mc.audit.verify_integrity(),
                    });
                    (200, "OK", json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": false, "content": [{ "type": "text", "text": out.to_string() }], "structuredContent": out } }))
                }
                "mission/list_pending" => {
                    let mc = state.lock().unwrap();
                    let pending: Vec<Value> = mc
                        .pending
                        .values()
                        .map(|p| json!({ "task_id": p.task_id, "caller_id": p.caller_id, "tool_name": p.tool_name, "rationale": p.rationale }))
                        .collect();
                    let out = json!({ "count": pending.len(), "pending": pending });
                    (200, "OK", json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": false, "content": [{ "type": "text", "text": out.to_string() }], "structuredContent": out } }))
                }
                other if !other.is_empty() => {
                    // Any mutating/hardware tool call is queued for explicit human approval + WAL audit.
                    let rationale = args
                        .get("rationale")
                        .and_then(Value::as_str)
                        .unwrap_or("Streamable HTTP MCP destructive tool request");
                    let ttl_ms = args.get("ttl_ms").and_then(Value::as_u64).unwrap_or(30_000);
                    let mut mc = state.lock().unwrap();
                    match mc.submit_destructive_action(caller_id, other, rationale, ttl_ms) {
                        Ok(task_id) => {
                            let out = json!({
                                "status": "awaiting_approval",
                                "task_id": task_id,
                                "tool_name": other,
                                "pending_tasks": mc.pending.len(),
                            });
                            (200, "OK", json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": false, "content": [{ "type": "text", "text": format!("Queued `{other}` for human approval as task `{task_id}`") }], "structuredContent": out } }))
                        }
                        Err(e) => (200, "OK", json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": true, "content": [{ "type": "text", "text": e.to_string() }] } })),
                    }
                }
                _ => (400, "Bad Request", json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": "missing tool `name`" } })),
            }
        }
        other => (200, "OK", json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("method not found: `{other}`") } })),
    }
}


/// A2A v1 (`POST /a2a`) JSON-RPC 2.0 task delegation handler.
fn handle_a2a_rpc(
    body: &[u8],
    caller_agent: &str,
    state: &Arc<Mutex<MissionControl>>,
) -> (u16, &'static str, Value) {
    let req: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return (
                400,
                "Bad Request",
                json!({ "jsonrpc": "2.0", "id": Value::Null, "error": { "code": -32700, "message": format!("parse error: {e}") } }),
            )
        }
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "tasks/send" => {
            let task_id = params
                .get("id")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| format!("a2a-{}", now_epoch_ms()));
            let skill_id = params
                .get("skillId")
                .and_then(Value::as_str)
                .unwrap_or("meter.fieldbus.decode")
                .to_string();
            let message = params
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Delegated A2A task")
                .to_string();

            let card = AgentCard::nexa_suite_default("http://127.0.0.1:8787");
            let requires_approval = card
                .skills
                .iter()
                .find(|s| s.id == skill_id)
                .map(|s| s.requires_human_approval)
                .unwrap_or(true);

            let rec = if requires_approval {
                let mut mc = state.lock().unwrap();
                match mc.submit_destructive_action(caller_agent, &skill_id, &message, 30_000) {
                    Ok(mc_task_id) => A2aTaskRecord {
                        id: task_id,
                        skill_id,
                        caller_agent: caller_agent.to_string(),
                        state: A2aTaskState::InputRequired,
                        message: format!("Queued for operator approval ({mc_task_id})"),
                        artifact: Some(json!({ "mission_control_task_id": mc_task_id })),
                    },
                    Err(e) => A2aTaskRecord {
                        id: task_id,
                        skill_id,
                        caller_agent: caller_agent.to_string(),
                        state: A2aTaskState::Failed,
                        message: e.to_string(),
                        artifact: None,
                    },
                }
            } else {
                let mc = state.lock().unwrap();
                let snapshot = json!({
                    "skill": skill_id,
                    "pending_approvals": mc.pending.len(),
                    "audit_entries": mc.audit.len(),
                    "sha256_chain_intact": mc.audit.verify_integrity(),
                    "mcp_endpoint": "/mcp",
                    "sse_endpoint": "/events",
                });
                A2aTaskRecord {
                    id: task_id,
                    skill_id: skill_id.clone(),
                    caller_agent: caller_agent.to_string(),
                    state: A2aTaskState::Completed,
                    message: format!(
                        "Executed `{skill_id}` against live MissionControl ({} audit entries, chain_intact={})",
                        mc.audit.len(),
                        mc.audit.verify_integrity()
                    ),
                    artifact: Some(snapshot),
                }
            };
            a2a_store().lock().unwrap().upsert(rec.clone());
            (200, "OK", A2aTaskStore::to_rpc_result(id, &rec))
        }
        "tasks/get" => {
            let tid = params.get("id").and_then(Value::as_str).unwrap_or("");
            match a2a_store().lock().unwrap().get(tid).cloned() {
                Some(rec) => (200, "OK", A2aTaskStore::to_rpc_result(id, &rec)),
                None => (
                    404,
                    "Not Found",
                    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32004, "message": format!("task `{tid}` not found") } }),
                ),
            }
        }
        "tasks/cancel" => {
            let tid = params.get("id").and_then(Value::as_str).unwrap_or("");
            match a2a_store().lock().unwrap().cancel(tid).cloned() {
                Some(rec) => (200, "OK", A2aTaskStore::to_rpc_result(id, &rec)),
                None => (
                    404,
                    "Not Found",
                    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32004, "message": format!("task `{tid}` not found") } }),
                ),
            }
        }
        other => (
            200,
            "OK",
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("A2A method not found: `{other}`") } }),
        ),
    }
}

fn dispatch_route(
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &[u8],
    state: &Arc<Mutex<MissionControl>>,
) -> (u16, &'static str, Value) {
    match (method, path) {
        ("GET", "/traces") => {
            if let Err(err) = require_rbac(headers, "traces:read", "/traces") { return err; }
            let spans = span_collector().snapshot();
            (200, "OK", json!({ "count": spans.len(), "spans": spans }))
        }
        ("GET", "/.well-known/agent-card.json") => {
            let card = AgentCard::nexa_suite_default("http://127.0.0.1:8787");
            (200, "OK", serde_json::to_value(card).unwrap_or_else(|_| json!({})))
        }
        ("POST", "/a2a") => {
            if let Err(err) = require_rbac(headers, "a2a:invoke", "/a2a") { return err; }
            let caller = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("x-agent-id"))
                .map(|(_, v)| v.as_str())
                .unwrap_or("a2a-remote-agent");
            handle_a2a_rpc(body, caller, state)
        }
        ("GET", "/health") => {
            let mc = state.lock().unwrap();
            (
                200,
                "OK",
                json!({
                    "status": "ok",
                    "protocol": "mcp-2026-07-28",
                    "pending_tasks": mc.pending.len(),
                    "audit_entries": mc.audit.len(),
                    "sha256_chain_intact": mc.audit.verify_integrity(),
                    "metrics": server_metrics().snapshot(),
                }),
            )
        }
        ("POST", "/mcp/gateway") => {
            let Some(token) = extract_bearer_token(headers) else {
                return (401, "Unauthorized", json!({ "authorized": false, "error": "missing Bearer token" }));
            };
            let hdr_refs: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let routing = match McpRoutingHeaders::from_headers(hdr_refs) {
                Ok(r) => r,
                Err(e) => return (400, "Bad Request", json!({ "authorized": false, "error": e.to_string() })),
            };
            let req_scope = routing.required_scope();
            let now = now_epoch_ms();
            let auth_res = {
                let mut sec = security_context().lock().unwrap();
                let ControlPlaneSecurity { ref rbac, ref mut audit } = *sec;
                authorize_and_audit(rbac, audit, token, &req_scope, "/mcp/gateway", now)
            };
            match auth_res {
                Ok(actor) => {
                    let bucket_key = format!("{actor}:{req_scope}");
                    match gateway_limiter().lock().unwrap().try_acquire(&bucket_key, 1.0, now) {
                        Ok(remaining) => (200, "OK", json!({ "authorized": true, "actor": actor, "method": routing.method, "name": routing.name, "required_scope": req_scope, "remaining_tokens": remaining })),
                        Err(retry_after_ms) => (429, "Too Many Requests", json!({ "authorized": false, "rate_limited": true, "retry_after_ms": retry_after_ms, "error": "MCP gateway token-bucket quota exceeded" })),
                    }
                }
                Err(RbacError::InvalidSession) => (401, "Unauthorized", json!({ "authorized": false, "error": "invalid or expired session token" })),
                Err(e) => (403, "Forbidden", json!({ "authorized": false, "required_scope": req_scope, "error": e.to_string() })),
            }
        }
        ("POST", "/mcp/enterprise/evaluate") => {
            let req: EnterpriseEvaluatePayload = match serde_json::from_slice(body) {
                Ok(v) => v,
                Err(e) => {
                    return (
                        400,
                        "Bad Request",
                        json!({ "error": format!("invalid JSON: {e}") }),
                    )
                }
            };
            let mut ent = enterprise_gateway().lock().unwrap();
            match ent
                .policy
                .evaluate_and_record(&req.session_id, &req.server_id, &req.tool_name)
            {
                PolicyDecision::Blocked {
                    reason,
                    trifecta_triggered,
                } => (
                    403,
                    "Forbidden",
                    json!({
                        "allowed": false,
                        "trifecta_triggered": trifecta_triggered,
                        "error": reason,
                    }),
                ),
                PolicyDecision::RequireApproval { reason } => (
                    202,
                    "Accepted",
                    json!({
                        "allowed": false,
                        "requires_approval": true,
                        "reason": reason,
                    }),
                ),
                PolicyDecision::Allowed => match ent.governor.authorize_and_charge(
                    &req.team_id,
                    &req.server_id,
                    &req.tool_name,
                ) {
                    EnterpriseDecision::Allowed {
                        cost_microusd,
                        team_spent_microusd,
                        soft_budget_alert,
                    } => (
                        200,
                        "OK",
                        json!({
                            "allowed": true,
                            "cost_microusd": cost_microusd,
                            "team_spent_microusd": team_spent_microusd,
                            "soft_budget_alert": soft_budget_alert,
                        }),
                    ),
                    EnterpriseDecision::Unauthorized { reason } => (
                        403,
                        "Forbidden",
                        json!({
                            "allowed": false,
                            "trifecta_triggered": false,
                            "error": reason,
                        }),
                    ),
                    EnterpriseDecision::BudgetExceeded {
                        cost_microusd,
                        team_spent_microusd,
                        max_budget_microusd,
                    } => (
                        402,
                        "Payment Required",
                        json!({
                            "allowed": false,
                            "budget_exceeded": true,
                            "cost_microusd": cost_microusd,
                            "team_spent_microusd": team_spent_microusd,
                            "max_budget_microusd": max_budget_microusd,
                        }),
                    ),
                },
            }
        }
        ("GET", "/mcp/enterprise/budgets") => {
            let ent = enterprise_gateway().lock().unwrap();
            let teams = ent.governor.budget_snapshots();
            (
                200,
                "OK",
                json!({
                    "count": teams.len(),
                    "teams": teams,
                }),
            )
        }
        ("POST", "/auth/login") => {
            let req: LoginPayload = match serde_json::from_slice(body) {
                Ok(v) => v,
                Err(e) => return (400, "Bad Request", json!({ "error": format!("invalid JSON: {e}") })),
            };
            let mut sec = security_context().lock().unwrap();
            let now = now_epoch_ms();
            match sec.rbac.authenticate(&req.username, &req.password, now, 3_600_000) {
                Ok(sess) => (
                    200,
                    "OK",
                    json!({
                        "token": sess.token,
                        "username": sess.username,
                        "expires_at_ms": sess.expires_at_ms,
                    }),
                ),
                Err(e) => (401, "Unauthorized", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/rbac/authorize") => {
            let Some(token) = extract_bearer_token(headers) else {
                return (401, "Unauthorized", json!({ "allowed": false, "error": "missing Bearer token" }));
            };
            let req: RbacAuthorizePayload = match serde_json::from_slice(body) {
                Ok(v) => v,
                Err(e) => return (400, "Bad Request", json!({ "error": format!("invalid JSON: {e}") })),
            };
            let mut sec = security_context().lock().unwrap();
            let now = now_epoch_ms();
            let ControlPlaneSecurity { ref rbac, ref mut audit } = *sec;
            match authorize_and_audit(rbac, audit, token, &req.permission, &req.resource, now) {
                Ok(actor) => (
                    200,
                    "OK",
                    json!({
                        "allowed": true,
                        "actor": actor,
                        "permission": req.permission,
                        "resource": req.resource,
                    }),
                ),
                Err(RbacError::InvalidSession) => (
                    401,
                    "Unauthorized",
                    json!({ "allowed": false, "error": "invalid or expired session token" }),
                ),
                Err(e) => (
                    403,
                    "Forbidden",
                    json!({ "allowed": false, "error": e.to_string() }),
                ),
            }
        }
        ("GET", "/rbac/audit") => {
            let Some(token) = extract_bearer_token(headers) else {
                return (401, "Unauthorized", json!({ "error": "missing Bearer token" }));
            };
            let mut sec = security_context().lock().unwrap();
            let now = now_epoch_ms();
            let ControlPlaneSecurity { ref rbac, ref mut audit } = *sec;
            match authorize_and_audit(rbac, audit, token, "audit:read", "/rbac/audit", now) {
                Ok(_) => (
                    200,
                    "OK",
                    json!({
                        "chain_valid": audit.verify_chain().is_ok(),
                        "count": audit.len(),
                        "head_hash": audit.head_hash(),
                        "entries": audit.entries(),
                    }),
                ),
                Err(RbacError::InvalidSession) => (401, "Unauthorized", json!({ "error": "invalid session" })),
                Err(e) => (403, "Forbidden", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/tasks/pending") => {
            let mc = state.lock().unwrap();
            let items: Vec<Value> = mc
                .pending
                .values()
                .map(|p| {
                    json!({
                        "task_id": p.task_id,
                        "caller_id": p.caller_id,
                        "tool_name": p.tool_name,
                        "rationale": p.rationale,
                        "ttl_ms": p.ttl_ms,
                        "remaining_ttl_ms": p.remaining_ttl_ms(),
                    })
                })
                .collect();
            (
                200,
                "OK",
                json!({
                    "pending": items,
                    "count": items.len(),
                }),
            )
        }
        ("GET", "/audit") => {
            if let Err(err) = require_rbac(headers, "audit:read", "/audit") { return err; }
            let mc = lock_unpoisoned(state);
            (200, "OK", json!({ "entries": mc.audit.entries(), "count": mc.audit.len(), "sha256_chain_intact": mc.audit.verify_integrity() }))
        }
        ("POST", "/tasks/submit") => {
            if let Err(err) = require_rbac(headers, "agent:submit", "/tasks/submit") { return err; }
            let req: SubmitTaskPayload = match serde_json::from_slice(body) {
                Ok(v) => v,
                Err(e) => return (400, "Bad Request", json!({ "error": format!("invalid JSON: {e}") })),
            };
            let mut mc = state.lock().unwrap();
            match mc.submit_destructive_action(&req.caller_id, &req.tool_name, &req.rationale, req.ttl_ms) {
                Ok(task_id) => (
                    201,
                    "Created",
                    json!({
                        "task_id": task_id,
                        "status": "awaiting_approval",
                        "pending_tasks": mc.pending.len(),
                    }),
                ),
                Err(e) => (422, "Unprocessable Entity", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/tasks/resolve") => {
            if let Err(err) = require_rbac(headers, "agent:resolve", "/tasks/resolve") { return err; }
            let req: ResolveTaskPayload = match serde_json::from_slice(body) {
                Ok(v) => v,
                Err(e) => return (400, "Bad Request", json!({ "error": format!("invalid JSON: {e}") })),
            };
            let mut mc = state.lock().unwrap();
            match mc.resolve_action(&req.task_id, req.approved) {
                Ok(()) => (
                    200,
                    "OK",
                    json!({
                        "task_id": req.task_id,
                        "approved": req.approved,
                        "pending_tasks": mc.pending.len(),
                        "sha256_chain_intact": mc.audit.verify_integrity(),
                    }),
                ),
                Err(e) => (404, "Not Found", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/elicitation/check") => {
            let req: ElicitationCheckPayload = match serde_json::from_slice(body) {
                Ok(v) => v,
                Err(e) => return (400, "Bad Request", json!({ "error": format!("invalid JSON: {e}") })),
            };
            let mut mc = state.lock().unwrap();
            match mc.check_elicitation(&req.caller_id, &req.request) {
                Ok(()) => (200, "OK", json!({ "accepted": true })),
                Err(e) => (403, "Forbidden", json!({ "accepted": false, "error": e.to_string() })),
            }
        }
        (_, "/health" | "/audit" | "/tasks/submit" | "/tasks/resolve" | "/elicitation/check") => (
            405,
            "Method Not Allowed",
            json!({ "error": format!("method {method} not allowed for {path}") }),
        ),
        _ => (
            404,
            "Not Found",
            json!({ "error": format!("unknown route {method} {path}") }),
        ),
    }
}

fn write_json_response(stream: &mut TcpStream, status: u16, reason: &str, body: &Value) -> anyhow::Result<()> {
    write_json_response_with_trace(stream, status, reason, body, None)
}

fn write_json_response_with_trace(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    body: &Value,
    traceparent: Option<&str>,
) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec(body)?;
    let trace_hdr = traceparent
        .map(|tp| format!("traceparent: {tp}\r\n"))
        .unwrap_or_default();
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nMcp-Protocol-Version: 2026-07-28\r\n{trace_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(&bytes)?;
    stream.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_sdk::mcp::{ElicitationField, McpTaskPolicy};
    use std::thread;

    fn send_http(addr: std::net::SocketAddr, req: &str) -> (u16, Value) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        let status: u16 = head.lines().next().unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_str(body).unwrap())
    }

    #[test]
    fn serves_mcp_control_plane_over_real_loopback_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(MissionControl::new(McpTaskPolicy::default())));
        let st = Arc::clone(&state);

        let handle = thread::spawn(move || {
            // Serve 6 sequential requests in this integration test
            for _ in 0..11 {
                let (stream, _) = listener.accept().unwrap();
                handle_connection(stream, &st).unwrap();
            }
        });

        // 1. GET /health (open) + login as admin for Bearer RBAC
        let (code, body) = send_http(addr, "GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert_eq!(code, 200);
        assert_eq!(body["protocol"], "mcp-2026-07-28");
        assert_eq!(body["sha256_chain_intact"], true);
        let ab = r#"{"username":"admin","password":"Admin!2026"}"#;
        let (code, adm) = send_http(addr, &format!("POST /auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{ab}", ab.len()));
        assert_eq!(code, 200);
        let adm_tok = adm["token"].as_str().unwrap();

        // 2. POST /tasks/submit (authenticated)
        let submit_body = serde_json::to_string(&json!({
            "caller_id": "agent-ci-01",
            "tool_name": "sqlite/vacuum_backup",
            "rationale": "Nightly backup snapshot",
            "ttl_ms": 60000
        }))
        .unwrap();
        let (code, body) = send_http(
            addr,
            &format!(
                "POST /tasks/submit HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {adm_tok}\r\nContent-Length: {}\r\n\r\n{}",
                submit_body.len(),
                submit_body
            ),
        );
        assert_eq!(code, 201);
        let task_id = body["task_id"].as_str().unwrap().to_string();

        // 3. POST /tasks/resolve (authenticated)
        let resolve_body = serde_json::to_string(&json!({ "task_id": task_id, "approved": true })).unwrap();
        let (code, body) = send_http(
            addr,
            &format!(
                "POST /tasks/resolve HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {adm_tok}\r\nContent-Length: {}\r\n\r\n{}",
                resolve_body.len(),
                resolve_body
            ),
        );
        assert_eq!(code, 200);
        assert_eq!(body["approved"], true);

        // 4. POST /elicitation/check (safe field -> 200)
        let safe_elicit = serde_json::to_string(&json!({
            "caller_id": "agent-ci-01",
            "request": ElicitationRequest {
                request_id: "elicit-safe-1".into(),
                prompt: "Select target environment".into(),
                fields: vec![ElicitationField {
                    name: "env".into(),
                    label: "Environment".into(),
                    required: true,
                }],
            }
        }))
        .unwrap();
        let (code, body) = send_http(
            addr,
            &format!(
                "POST /elicitation/check HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                safe_elicit.len(),
                safe_elicit
            ),
        );
        assert_eq!(code, 200);
        assert_eq!(body["accepted"], true);

        // 5. POST /elicitation/check (secret password field -> 403 Forbidden)
        let bad_elicit = serde_json::to_string(&json!({
            "caller_id": "agent-ci-01",
            "request": ElicitationRequest {
                request_id: "elicit-bad-1".into(),
                prompt: "Enter root password".into(),
                fields: vec![ElicitationField {
                    name: "root_password".into(),
                    label: "Password".into(),
                    required: true,
                }],
            }
        }))
        .unwrap();
        let (code, body) = send_http(
            addr,
            &format!(
                "POST /elicitation/check HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                bad_elicit.len(),
                bad_elicit
            ),
        );
        assert_eq!(code, 403);
        assert_eq!(body["accepted"], false);

        // 6. GET /audit (authenticated)
        let (code, body) = send_http(addr, &format!("GET /audit HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {adm_tok}\r\n\r\n"));
        assert_eq!(code, 200);
        assert_eq!(body["sha256_chain_intact"], true);
        assert!(body["count"].as_u64().unwrap() >= 3);

        // 7. Forged X-Nexa-Scopes without Bearer token must be rejected -> 401
        let (code, body) = send_http(addr, "POST /mcp/gateway HTTP/1.1\r\nHost: localhost\r\nMcp-Method: tools/call\r\nMcp-Name: meter_read\r\nX-Nexa-Scopes: *\r\nContent-Length: 0\r\n\r\n");
        assert_eq!(code, 401);
        assert_eq!(body["authorized"], false);
        // 8-9. Authenticate as admin (allowed) and viewer (forbidden) via RBAC
        let (code, body) = send_http(addr, &format!("POST /mcp/gateway HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {adm_tok}\r\nMcp-Method: tools/call\r\nMcp-Name: meter_read\r\nContent-Length: 0\r\n\r\n"));
        assert_eq!(code, 200);
        assert_eq!(body["authorized"], true);
        let vb = r#"{"username":"viewer","password":"View!2026"}"#; let (_, vw) = send_http(addr, &format!("POST /auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{vb}", vb.len()));
        let vw_tok = vw["token"].as_str().unwrap();
        let (code, body) = send_http(addr, &format!("POST /mcp/gateway HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {vw_tok}\r\nMcp-Method: tools/call\r\nMcp-Name: meter_write\r\nContent-Length: 0\r\n\r\n"));
        assert_eq!(code, 403);
        assert_eq!(body["authorized"], false);

        handle.join().unwrap();
    }

    #[test]
    fn enforces_rbac_login_authorization_and_tamper_evident_audit_over_http() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(MissionControl::new(McpTaskPolicy::default())));
        let st = Arc::clone(&state);

        let handle = thread::spawn(move || {
            for _ in 0..6 {
                let (stream, _) = listener.accept().unwrap();
                handle_connection(stream, &st).unwrap();
            }
        });

        // 1. Unauthenticated /rbac/audit -> 401
        let (code, _) = send_http(addr, "GET /rbac/audit HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert_eq!(code, 401);

        // 2. Login as operator -> 200 + Bearer token
        let login_ops = serde_json::to_string(&json!({ "username": "operator", "password": "Ops!2026" })).unwrap();
        let (code, body) = send_http(
            addr,
            &format!(
                "POST /auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                login_ops.len(),
                login_ops
            ),
        );
        assert_eq!(code, 200);
        let ops_tok = body["token"].as_str().unwrap().to_string();

        // 3. Login as viewer -> 200 + Bearer token
        let login_view = serde_json::to_string(&json!({ "username": "viewer", "password": "View!2026" })).unwrap();
        let (code, body) = send_http(
            addr,
            &format!(
                "POST /auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                login_view.len(),
                login_view
            ),
        );
        assert_eq!(code, 200);
        let view_tok = body["token"].as_str().unwrap().to_string();

        // 4. Operator authorized for meter:write -> 200
        let auth_body = serde_json::to_string(&json!({ "permission": "meter:write", "resource": "COM4" })).unwrap();
        let (code, body) = send_http(
            addr,
            &format!(
                "POST /rbac/authorize HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {ops_tok}\r\nContent-Length: {}\r\n\r\n{}",
                auth_body.len(),
                auth_body
            ),
        );
        assert_eq!(code, 200);
        assert_eq!(body["allowed"], true);
        assert_eq!(body["actor"], "operator");

        // 5. Viewer denied meter:write -> 403
        let (code, body) = send_http(
            addr,
            &format!(
                "POST /rbac/authorize HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {view_tok}\r\nContent-Length: {}\r\n\r\n{}",
                auth_body.len(),
                auth_body
            ),
        );
        assert_eq!(code, 403);
        assert_eq!(body["allowed"], false);

        // 6. Viewer reads /rbac/audit (allowed via *:read) -> verifies intact SHA-256 chain
        let (code, body) = send_http(
            addr,
            &format!("GET /rbac/audit HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {view_tok}\r\n\r\n"),
        );
        assert_eq!(code, 200);
        assert_eq!(body["chain_valid"], true);
        assert!(body["count"].as_u64().unwrap() >= 3);

        handle.join().unwrap();
    }

    #[test]
    fn propagates_w3c_traceparent_header_and_exposes_recorded_spans() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(MissionControl::new(McpTaskPolicy::default())));
        let st = Arc::clone(&state);

        let handle = thread::spawn(move || {
            for _ in 0..3 {
                let (stream, _) = listener.accept().unwrap();
                handle_connection(stream, &st).unwrap();
            }
        });

        let incoming_tp = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(
            format!("GET /health HTTP/1.1\r\nHost: localhost\r\ntraceparent: {incoming_tp}\r\n\r\n").as_bytes(),
        )
        .unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).unwrap();
        let (head, _) = raw.split_once("\r\n\r\n").unwrap();
        let resp_tp = head
            .lines()
            .find_map(|l| l.strip_prefix("traceparent: "))
            .expect("response must include traceparent header");
        let parsed = TraceContext::parse_traceparent(resp_tp).unwrap();
        assert_eq!(parsed.trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_ne!(parsed.span_id, "00f067aa0ba902b7");

        let lb = r#"{"username":"viewer","password":"View!2026"}"#;
        let (_, lbody) = send_http(addr, &format!("POST /auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{lb}", lb.len()));
        let vtok = lbody["token"].as_str().unwrap();
        let (code, body) = send_http(addr, &format!("GET /traces HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {vtok}\r\n\r\n"));
        assert_eq!(code, 200);
        assert!(body["count"].as_u64().unwrap() >= 1);
        let spans = body["spans"].as_array().unwrap();
        assert!(spans.iter().any(|sp| sp["trace_id"] == "4bf92f3577b34da6a3ce929d0e0e4736"));

        handle.join().unwrap();
    }

    #[test]
    fn enforces_lethal_trifecta_and_enterprise_team_budgets_over_http() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(MissionControl::new(McpTaskPolicy::default())));
        let st = Arc::clone(&state);

        let handle = thread::spawn(move || {
            for _ in 0..5 {
                let (stream, _) = listener.accept().unwrap();
                handle_connection(stream, &st).unwrap();
            }
        });

        let post = |payload: Value| {
            let s = payload.to_string();
            send_http(
                addr,
                &format!(
                    "POST /mcp/enterprise/evaluate HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                    s.len(),
                    s
                ),
            )
        };

        // 1. PrivateData call -> allowed (6_000 microusd, below soft 10_000)
        let (code, body) = post(json!({
            "session_id": "trifecta-sess",
            "team_id": "firmware-eng",
            "server_id": "meter-db",
            "tool_name": "query_customers"
        }));
        assert_eq!(code, 200);
        assert_eq!(body["allowed"], true);
        assert_eq!(body["soft_budget_alert"], false);

        // 2. UntrustedContent call -> allowed (12_000 total >= soft 10_000 -> soft_budget_alert!)
        let (code, body) = post(json!({
            "session_id": "trifecta-sess",
            "team_id": "firmware-eng",
            "server_id": "web-reader",
            "tool_name": "fetch_url"
        }));
        assert_eq!(code, 200);
        assert_eq!(body["allowed"], true);
        assert_eq!(body["soft_budget_alert"], true);

        // 3. ExternalEgress on same session -> Lethal Trifecta severed (403 Forbidden)!
        let (code, body) = post(json!({
            "session_id": "trifecta-sess",
            "team_id": "firmware-eng",
            "server_id": "webhook",
            "tool_name": "post_json"
        }));
        assert_eq!(code, 403);
        assert_eq!(body["trifecta_triggered"], true);

        // 4. ExternalEgress on fresh session -> passes trifecta, but 12_000 + 12_000 = 24_000 > max 20_000 -> 402 Payment Required!
        let (code, body) = post(json!({
            "session_id": "clean-sess",
            "team_id": "firmware-eng",
            "server_id": "webhook",
            "tool_name": "post_json"
        }));
        assert_eq!(code, 402);
        assert_eq!(body["budget_exceeded"], true);

        // 5. Inspect GET /mcp/enterprise/budgets ledger
        let (code, body) = send_http(addr, "GET /mcp/enterprise/budgets HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert_eq!(code, 200);
        assert_eq!(body["count"], 1);
        assert_eq!(body["teams"][0]["total_spent_microusd"], 12_000);

        handle.join().unwrap();
    }

    #[test]
    fn streamable_http_mcp_endpoint_initializes_and_queues_destructive_approval() {
        let state = Arc::new(Mutex::new(MissionControl::new(nexa_sdk::mcp::McpTaskPolicy::default())));
        let (st, _, init_res) = handle_streamable_mcp_rpc(
            br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            "cursor-agent",
            &state,
        );
        assert_eq!(st, 200);
        assert_eq!(init_res["result"]["protocolVersion"], "2026-07-28");

        let (_, _, list_res) = handle_streamable_mcp_rpc(
            br#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            "cursor-agent",
            &state,
        );
        assert!(list_res["result"]["tools"].as_array().unwrap().len() >= 3);

        let (_, _, call_res) = handle_streamable_mcp_rpc(
            br#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"meter/write_calibration","arguments":{"rationale":"Calibrate Phase-A gain"}}}"#,
            "cursor-agent",
            &state,
        );
        assert_eq!(call_res["result"]["isError"], false);
        assert_eq!(
            call_res["result"]["structuredContent"]["status"],
            "awaiting_approval"
        );
        assert_eq!(state.lock().unwrap().pending.len(), 1);
    }

    #[test]
    fn a2a_v1_agent_card_and_task_delegation_gates_destructive_skills() {
        let state = Arc::new(Mutex::new(MissionControl::new(nexa_sdk::mcp::McpTaskPolicy::default())));
        let (st, _, res) = handle_a2a_rpc(
            br#"{"jsonrpc":"2.0","id":1,"method":"tasks/send","params":{"id":"a2a-test-1","skillId":"meter.calibration.write","message":"Calibrate gain"}}"#,
            "external-adk-agent",
            &state,
        );
        assert_eq!(st, 200);
        assert_eq!(res["result"]["state"], "input-required");
        assert_eq!(state.lock().unwrap().pending.len(), 1);

        let (st2, _, res2) = handle_a2a_rpc(
            br#"{"jsonrpc":"2.0","id":2,"method":"tasks/get","params":{"id":"a2a-test-1"}}"#,
            "external-adk-agent",
            &state,
        );
        assert_eq!(st2, 200);
        assert_eq!(res2["result"]["id"], "a2a-test-1");
    }

    #[test]
    fn http_server_blocks_untrusted_origin_with_403_dns_rebinding_guard() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(MissionControl::new(McpTaskPolicy::default())));
        let st = Arc::clone(&state);
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let _ = handle_connection(stream, &st);
        });
        let mut client = TcpStream::connect(addr).unwrap();
        use std::io::{Read, Write};
        client.write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\n\r\n").unwrap();
        let mut resp = String::new();
        client.read_to_string(&mut resp).unwrap();
        handle.join().unwrap();
        assert!(resp.starts_with("HTTP/1.1 403 Forbidden"), "got: {resp}");
    }
}
