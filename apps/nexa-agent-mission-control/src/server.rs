use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use anyhow::Context;
use nexa_sdk::mcp::{ElicitationRequest, McpRoutingHeaders, ScopeGuard};
use nexa_sdk::runtime::RuntimeMetrics;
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


fn server_metrics() -> &'static RuntimeMetrics {
    static METRICS: OnceLock<RuntimeMetrics> = OnceLock::new();
    METRICS.get_or_init(|| RuntimeMetrics::new(256))
}

/// Starts a blocking HTTP/1.1 JSON control-plane server for MCP 2026-07-28 task approvals and SHA-256 audit queries.
pub fn serve_http(addr: &str, state: Arc<Mutex<MissionControl>>) -> anyhow::Result<()> {
    let listener = TcpListener::bind(addr)
        .with_context(|| format!("failed to bind mission-control HTTP listener on {addr}"))?;
    eprintln!("nexa-agent-mission-control listening on http://{addr}");
    for incoming in listener.incoming() {
        let stream = match incoming {
            Ok(s) => s,
            Err(e) => {
                eprintln!("accept error: {e}");
                continue;
            }
        };
        let st = Arc::clone(&state);
        if let Err(e) = handle_connection(stream, &st) {
            eprintln!("request error: {e}");
        }
    }
    Ok(())
}

/// Handles a single HTTP/1.1 request over `TcpStream`.
pub fn handle_connection(mut stream: TcpStream, state: &Arc<Mutex<MissionControl>>) -> anyhow::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return write_json_response(&mut stream, 400, "Bad Request", &json!({ "error": "malformed HTTP request line" }));
    }
    let method = parts[0];
    let path = parts[1].split('?').next().unwrap_or(parts[1]);

    let started = Instant::now();
    server_metrics().op_started();
    let mut content_length: usize = 0;
    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let mut header_line = String::new();
        let n = reader.read_line(&mut header_line)?;
        if n == 0 || header_line == "\r\n" || header_line == "\n" {
            break;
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

    let (status, reason, payload) = dispatch_route(method, path, &headers, &body, state);
    server_metrics().op_finished(started.elapsed().as_micros() as u64, status < 400);
    write_json_response(&mut stream, status, reason, &payload)
}

fn dispatch_route(
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &[u8],
    state: &Arc<Mutex<MissionControl>>,
) -> (u16, &'static str, Value) {
    match (method, path) {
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
            let hdr_refs: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let routing = match McpRoutingHeaders::from_headers(hdr_refs) {
                Ok(r) => r,
                Err(e) => return (400, "Bad Request", json!({ "authorized": false, "error": e.to_string() })),
            };
            let granted: Vec<String> = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("x-nexa-scopes"))
                .map(|(_, v)| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            let guard = ScopeGuard::new(granted);
            match routing.authorize_gateway(&guard) {
                Ok(()) => (
                    200,
                    "OK",
                    json!({
                        "authorized": true,
                        "method": routing.method,
                        "name": routing.name,
                        "required_scope": routing.required_scope(),
                    }),
                ),
                Err(e) => (
                    403,
                    "Forbidden",
                    json!({
                        "authorized": false,
                        "required_scope": routing.required_scope(),
                        "error": e.to_string(),
                    }),
                ),
            }
        }
        ("GET", "/audit") => {
            let mc = state.lock().unwrap();
            (
                200,
                "OK",
                json!({
                    "entries": mc.audit.entries(),
                    "count": mc.audit.len(),
                    "sha256_chain_intact": mc.audit.verify_integrity(),
                }),
            )
        }
        ("POST", "/tasks/submit") => {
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
    let bytes = serde_json::to_vec(body)?;
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nMcp-Protocol-Version: 2026-07-28\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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
            for _ in 0..8 {
                let (stream, _) = listener.accept().unwrap();
                handle_connection(stream, &st).unwrap();
            }
        });

        // 1. GET /health
        let (code, body) = send_http(addr, "GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert_eq!(code, 200);
        assert_eq!(body["protocol"], "mcp-2026-07-28");
        assert_eq!(body["sha256_chain_intact"], true);

        // 2. POST /tasks/submit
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
                "POST /tasks/submit HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                submit_body.len(),
                submit_body
            ),
        );
        assert_eq!(code, 201);
        let task_id = body["task_id"].as_str().unwrap().to_string();

        // 3. POST /tasks/resolve
        let resolve_body = serde_json::to_string(&json!({ "task_id": task_id, "approved": true })).unwrap();
        let (code, body) = send_http(
            addr,
            &format!(
                "POST /tasks/resolve HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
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

        // 6. GET /audit
        let (code, body) = send_http(addr, "GET /audit HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert_eq!(code, 200);
        assert_eq!(body["sha256_chain_intact"], true);
        assert!(body["count"].as_u64().unwrap() >= 3);

        // 7. POST /mcp/gateway (authorized via Mcp-Method/Mcp-Name + X-Nexa-Scopes)
        let (code, body) = send_http(
            addr,
            "POST /mcp/gateway HTTP/1.1\r\nHost: localhost\r\nMcp-Method: tools/call\r\nMcp-Name: meter_read\r\nX-Nexa-Scopes: tool:meter_read\r\nContent-Length: 0\r\n\r\n",
        );
        assert_eq!(code, 200);
        assert_eq!(body["authorized"], true);

        // 8. POST /mcp/gateway (unauthorized tool rejected at header layer -> 403)
        let (code, body) = send_http(
            addr,
            "POST /mcp/gateway HTTP/1.1\r\nHost: localhost\r\nMcp-Method: tools/call\r\nMcp-Name: meter_write\r\nX-Nexa-Scopes: tool:meter_read\r\nContent-Length: 0\r\n\r\n",
        );
        assert_eq!(code, 403);
        assert_eq!(body["authorized"], false);

        handle.join().unwrap();
    }
}
