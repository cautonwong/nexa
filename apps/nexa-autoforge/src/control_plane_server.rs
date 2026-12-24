//! Live Embedded 7x24 HTTP Control Plane & Webhook Ingress (zero extra deps).
//! Exposes:
//! - GET  /health          -> live holding status, missions, HITL queue, SHA-256 chain status
//! - GET  /v1/missions     -> JSON list of live MissionRuns
//! - POST /v1/inbox/push   -> idempotent external envelope ingress with signature metadata

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::mission_engine;
use crate::workspace::AutoForgeWorkspace;

/// Starts the embedded HTTP Control Plane listener strictly on `bind_addr`.
/// Never silently falls back to an ephemeral port on conflict.
pub fn spawn_control_plane_server(
    workspace: Arc<Mutex<AutoForgeWorkspace>>,
    bind_addr: &str,
) -> Result<String, String> {
    let listener = TcpListener::bind(bind_addr).map_err(|e| {
        let msg = format!("bind HTTP control plane on `{bind_addr}` failed: {e}");
        if let Ok(mut ws) = workspace.lock() {
            ws.push_log(format!("[control-plane] ERROR {msg}"));
        }
        msg
    })?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("resolve bound addr: {e}"))?
        .to_string();
    if let Ok(mut ws) = workspace.lock() {
        ws.state.control_plane_url = format!("http://{local_addr}");
        ws.push_log(format!("[control-plane] live HTTP ingress bound at http://{local_addr}"));
    }
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let ws = Arc::clone(&workspace);
            thread::spawn(move || handle_connection(stream, ws));
        }
    });
    Ok(local_addr)
}

fn extract_header<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    let target = name.to_ascii_lowercase();
    for line in headers.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().to_ascii_lowercase() == target
        {
            return Some(v.trim());
        }
    }
    None
}

fn handle_connection(mut stream: TcpStream, workspace: Arc<Mutex<AutoForgeWorkspace>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf = vec![0u8; 65536];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let raw = String::from_utf8_lossy(&buf[..n]);
    let (header_block, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let req_line = header_block.lines().next().unwrap_or_default();
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let (status, payload) = match (method, path) {
        ("GET", "/health") => handle_health(&workspace),
        ("GET", "/v1/missions") => handle_missions(&workspace),
        ("POST", "/v1/inbox/push") => handle_inbox_push(&workspace, header_block, body.trim()),
        _ => (
            "404 Not Found",
            serde_json::json!({"error": "not_found", "endpoints": ["GET /health", "GET /v1/missions", "POST /v1/inbox/push"]}).to_string(),
        ),
    };

    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn handle_health(workspace: &Arc<Mutex<AutoForgeWorkspace>>) -> (&'static str, String) {
    let Ok(ws) = workspace.lock() else {
        return ("503 Service Unavailable", "{\"error\":\"lock_poisoned\"}".into());
    };
    let active_co = ws
        .active_enterprise()
        .map(|e| e.enterprise_id.as_str())
        .unwrap_or("none");
    let hitl_pending = ws
        .state
        .missions
        .iter()
        .filter(|m| matches!(m.status, mission_engine::MissionStatus::AwaitingHitl))
        .count();
    let body = serde_json::json!({
        "ok": true,
        "service": "nexa-autoforge-control-plane",
        "active_company": active_co,
        "companies": ws.state.enterprises.len(),
        "missions_total": ws.state.missions.len(),
        "hitl_pending": hitl_pending,
        "feedback_queued": ws.state.feedback_queue.len(),
        "events_total": ws.state.stream.events().len(),
        "chain_valid": ws.state.stream.verify_chain().is_ok(),
    });
    ("200 OK", body.to_string())
}

fn handle_missions(workspace: &Arc<Mutex<AutoForgeWorkspace>>) -> (&'static str, String) {
    let Ok(ws) = workspace.lock() else {
        return ("503 Service Unavailable", "{\"error\":\"lock_poisoned\"}".into());
    };
    let body = serde_json::to_string(&ws.state.missions).unwrap_or_else(|_| "[]".into());
    ("200 OK", body)
}

fn handle_inbox_push(
    workspace: &Arc<Mutex<AutoForgeWorkspace>>,
    headers: &str,
    body: &str,
) -> (&'static str, String) {
    let parsed: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(err) => {
            return (
                "400 Bad Request",
                serde_json::json!({"ok": false, "error": format!("invalid json: {err}")}).to_string(),
            );
        }
    };
    let directive = parsed
        .get("directive")
        .or_else(|| parsed.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let base_source = parsed
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("webhook-ingress");
    let idem_key = parsed
        .get("idempotency_key")
        .and_then(|v| v.as_str())
        .or_else(|| extract_header(headers, "x-idempotency-key"));
    let has_sig = parsed.get("signature").and_then(|v| v.as_str()).is_some()
        || extract_header(headers, "x-autoforge-signature").is_some();
    let source = if has_sig {
        format!("{base_source}:signed")
    } else {
        format!("{base_source}:unsigned")
    };

    if directive.is_empty() {
        return (
            "400 Bad Request",
            serde_json::json!({"ok": false, "error": "missing directive field"}).to_string(),
        );
    }
    let Ok(mut ws) = workspace.lock() else {
        return ("503 Service Unavailable", "{\"error\":\"lock_poisoned\"}".into());
    };
    if let Some(key) = idem_key
        && ws.state.stream.has_idempotency_key(key)
    {
        return (
            "200 OK",
            serde_json::json!({"ok": true, "deduplicated": true, "idempotency_key": key}).to_string(),
        );
    }
    match mission_engine::dispatch_mission_with_key(&mut ws, directive, &source, idem_key) {
        Ok(msg) => {
            let mission_id = ws
                .state
                .missions
                .first()
                .map(|m| m.mission_id.clone())
                .unwrap_or_default();
            (
                "200 OK",
                serde_json::json!({
                    "ok": true,
                    "deduplicated": false,
                    "signed": has_sig,
                    "mission_id": mission_id,
                    "message": msg
                })
                .to_string(),
            )
        }
        Err(err) => (
            "422 Unprocessable Entity",
            serde_json::json!({"ok": false, "error": err}).to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_http_control_plane_handles_health_and_idempotent_push() {
        let ws = Arc::new(Mutex::new(
            AutoForgeWorkspace::open_or_seed("http://127.0.0.1:0", None).expect("seed"),
        ));
        let addr = spawn_control_plane_server(Arc::clone(&ws), "127.0.0.1:0").expect("bind");

        let mut s = TcpStream::connect(&addr).expect("connect health");
        s.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n").expect("write");
        let mut resp = String::new();
        s.read_to_string(&mut resp).expect("read");
        assert!(resp.contains("200 OK"));
        assert!(resp.contains("\"ok\":true"));

        let payload = r#"{"source":"gemini-web","idempotency_key":"idem-001","directive":"Verify Q2 smart meter edge wedge"}"#;
        let req = format!(
            "POST /v1/inbox/push HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{payload}",
            payload.len()
        );
        let mut s2 = TcpStream::connect(&addr).expect("connect push");
        s2.write_all(req.as_bytes()).expect("write push");
        let mut resp2 = String::new();
        s2.read_to_string(&mut resp2).expect("read push");
        assert!(resp2.contains("200 OK"));
        assert!(resp2.contains("msn-"));
        assert_eq!(ws.lock().expect("lock").state.missions.len(), 1);

        // Replay with same idempotency_key must deduplicate
        let mut s3 = TcpStream::connect(&addr).expect("connect replay");
        s3.write_all(req.as_bytes()).expect("write replay");
        let mut resp3 = String::new();
        s3.read_to_string(&mut resp3).expect("read replay");
        assert!(resp3.contains("\"deduplicated\":true"));
        assert_eq!(ws.lock().expect("lock").state.missions.len(), 1);
    }
}
