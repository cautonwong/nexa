//! Production Streamable HTTP MCP transport over `std::net::TcpStream`.
//!
//! Implements the MCP Streamable HTTP specification:
//! - `POST` JSON-RPC 2.0 requests with `Content-Type: application/json` and
//!   `Accept: application/json, text/event-stream`
//! - Tracks `Mcp-Session-Id` returned by the server and sends it on subsequent requests
//! - Supports `Content-Length`, `Transfer-Encoding: chunked`, and `text/event-stream` (SSE) responses

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::protocol::{JsonRpcRequest, JsonRpcResponse};
use crate::transport::{McpTransport, McpTransportError, StreamableHttpConfig};

/// Real HTTP/1.1 + SSE Streamable HTTP MCP client transport.
pub struct StreamableHttpMcpTransport {
    host: String,
    port: u16,
    path: String,
    headers: HashMap<String, String>,
    timeout: Duration,
    next_id: AtomicU64,
    session_id: Mutex<Option<String>>,
}

impl StreamableHttpMcpTransport {
    pub fn new(config: StreamableHttpConfig) -> Result<Self, McpTransportError> {
        let stripped = config
            .endpoint_url
            .strip_prefix("http://")
            .ok_or_else(|| {
                McpTransportError::Io(format!(
                    "unsupported URL scheme (expected http://): {}",
                    config.endpoint_url
                ))
            })?;
        let (host_port, path) = match stripped.split_once('/') {
            Some((hp, p)) => (hp, format!("/{p}")),
            None => (stripped, "/".to_string()),
        };
        let (host, port) = match host_port.rsplit_once(':') {
            Some((h, p)) => (
                h.to_string(),
                p.parse::<u16>()
                    .map_err(|_| McpTransportError::Io(format!("invalid port in {host_port}")))?,
            ),
            None => (host_port.to_string(), 80),
        };
        Ok(Self {
            host,
            port,
            path,
            headers: config.headers,
            timeout: Duration::from_secs(15),
            next_id: AtomicU64::new(1),
            session_id: Mutex::new(config.session_id),
        })
    }

    pub fn session_id(&self) -> Option<String> {
        self.session_id.lock().expect("session lock poisoned").clone()
    }
}

impl McpTransport for StreamableHttpMcpTransport {
    fn request(&self, method: &str, params: Option<Value>) -> Result<Value, McpTransportError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let req = JsonRpcRequest::new(id, method, params);
        let body = serde_json::to_string(&req)
            .map_err(|e| McpTransportError::InvalidJson(e.to_string()))?;

        let addr = format!("{}:{}", self.host, self.port);
        let mut stream = TcpStream::connect(&addr)
            .map_err(|e| McpTransportError::Io(format!("connect {addr}: {e}")))?;
        let _ = stream.set_read_timeout(Some(self.timeout));
        let _ = stream.set_write_timeout(Some(self.timeout));

        let mut raw_req = format!(
            "POST {} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMcp-Method: {}\r\nConnection: close\r\nContent-Length: {}\r\n",
            self.path,
            self.host,
            self.port,
            method,
            body.len()
        );
        if let Some(sid) = self.session_id() {
            raw_req.push_str(&format!("Mcp-Session-Id: {sid}\r\n"));
        }
        for (k, v) in &self.headers {
            raw_req.push_str(&format!("{k}: {v}\r\n"));
        }
        raw_req.push_str("\r\n");
        raw_req.push_str(&body);

        stream
            .write_all(raw_req.as_bytes())
            .map_err(|e| McpTransportError::Io(e.to_string()))?;
        stream
            .flush()
            .map_err(|e| McpTransportError::Io(e.to_string()))?;

        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader
            .read_line(&mut status_line)
            .map_err(|e| McpTransportError::Io(e.to_string()))?;
        let status_code: u16 = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| McpTransportError::Io(format!("malformed HTTP status: {status_line}")))?;

        let mut resp_headers = HashMap::new();
        loop {
            let mut line = String::new();
            let n = reader
                .read_line(&mut line)
                .map_err(|e| McpTransportError::Io(e.to_string()))?;
            if n == 0 || line == "\r\n" || line == "\n" {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                resp_headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }

        if let Some(sid) = resp_headers.get("mcp-session-id") {
            *self.session_id.lock().expect("session lock poisoned") = Some(sid.clone());
        }

        let is_chunked = resp_headers
            .get("transfer-encoding")
            .map(|v| v.to_ascii_lowercase().contains("chunked"))
            .unwrap_or(false);
        let raw_body = if is_chunked {
            read_chunked_body(&mut reader)?
        } else if let Some(len) = resp_headers
            .get("content-length")
            .and_then(|v| v.parse::<usize>().ok())
        {
            let mut buf = vec![0u8; len];
            reader
                .read_exact(&mut buf)
                .map_err(|e| McpTransportError::Io(e.to_string()))?;
            String::from_utf8_lossy(&buf).into_owned()
        } else {
            let mut buf = String::new();
            reader
                .read_to_string(&mut buf)
                .map_err(|e| McpTransportError::Io(e.to_string()))?;
            buf
        };

        if !(200..300).contains(&status_code) {
            return Err(McpTransportError::Io(format!(
                "HTTP {status_code}: {raw_body}"
            )));
        }

        let is_sse = resp_headers
            .get("content-type")
            .map(|v| v.to_ascii_lowercase().contains("text/event-stream"))
            .unwrap_or(false);
        let json_payload = if is_sse {
            extract_sse_json_payload(&raw_body).ok_or_else(|| {
                McpTransportError::InvalidJson(format!("no SSE data frame in response: {raw_body}"))
            })?
        } else {
            raw_body
        };

        let resp: JsonRpcResponse = serde_json::from_str(json_payload.trim())
            .map_err(|e| McpTransportError::InvalidJson(format!("{e}: {json_payload}")))?;
        if let Some(err) = resp.error {
            return Err(McpTransportError::RpcError {
                code: err.code,
                message: err.message,
            });
        }
        Ok(resp.result.unwrap_or(Value::Null))
    }
}

fn read_chunked_body<R: BufRead>(reader: &mut R) -> Result<String, McpTransportError> {
    let mut out = Vec::new();
    loop {
        let mut size_line = String::new();
        reader
            .read_line(&mut size_line)
            .map_err(|e| McpTransportError::Io(e.to_string()))?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| McpTransportError::Io(format!("invalid chunk size: {size_line}")))?;
        if size == 0 {
            break;
        }
        let mut chunk = vec![0u8; size];
        reader
            .read_exact(&mut chunk)
            .map_err(|e| McpTransportError::Io(e.to_string()))?;
        out.extend_from_slice(&chunk);
        let mut crlf = String::new();
        let _ = reader.read_line(&mut crlf);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn extract_sse_json_payload(body: &str) -> Option<String> {
    let mut last_data = None;
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(data) = trimmed.strip_prefix("data:") {
            let payload = data.trim();
            if !payload.is_empty() {
                last_data = Some(payload.to_string());
            }
        }
    }
    last_data
}


/// MCP 2026-07-28 Streamable HTTP anti-DNS-rebinding `Origin` validator.
///
/// Allows requests without an `Origin` header (native desktop/CLI clients), and verifies any
/// present `Origin` strictly matches loopback (`http://127.0.0.1` / `http://localhost`) or an
/// explicitly allowlisted origin; otherwise returns HTTP 403 error message.
pub fn validate_streamable_http_origin(
    origin: Option<&str>,
    allowed_origins: &[&str],
) -> Result<(), String> {
    let Some(raw) = origin.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let lower = raw.to_ascii_lowercase();
    let is_loopback = lower == "http://127.0.0.1"
        || lower.starts_with("http://127.0.0.1:")
        || lower == "http://localhost"
        || lower.starts_with("http://localhost:")
        || lower == "http://[::1]"
        || lower.starts_with("http://[::1]:");
    if is_loopback
        || allowed_origins
            .iter()
            .any(|a| a.eq_ignore_ascii_case(raw))
    {
        Ok(())
    } else {
        Err(format!(
            "403 Forbidden: rejected untrusted MCP Origin `{raw}` (DNS rebinding guard)"
        ))
    }
}

/// Enforces MCP 2026-07-28 local server bind-address policy (`127.0.0.1`, `[::1]`, or `localhost`).
pub fn ensure_loopback_bind_addr(addr: &str) -> Result<(), String> {
    let host = addr
        .rsplit_once(':')
        .map(|(h, _)| h)
        .unwrap_or(addr)
        .trim();
    if matches!(host, "127.0.0.1" | "::1" | "[::1]" | "localhost") {
        Ok(())
    } else {
        Err(format!(
            "refusing non-loopback local MCP bind address `{addr}` (must bind 127.0.0.1 or [::1])"
        ))
    }
}

/// Validates RFC 8707 Resource Indicator audience binding to prevent OAuth token passthrough
/// and confused-deputy attacks on remote MCP servers.
pub fn validate_rfc8707_resource_indicator(
    token_audience: &str,
    server_resource_uri: &str,
) -> Result<(), String> {
    let aud = token_audience.trim().trim_end_matches('/');
    let res = server_resource_uri.trim().trim_end_matches('/');
    if !aud.is_empty() && aud.eq_ignore_ascii_case(res) {
        Ok(())
    } else {
        Err(format!(
            "RFC 8707 audience mismatch: token audience `{aud}` != server resource `{res}`"
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    use serde_json::json;

    use super::*;
    use crate::{ConsentPolicy, McpHost};

    #[test]
    fn streamable_http_mcp_transport_handles_json_sse_and_session_id() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let server_thread = thread::spawn(move || {
            for idx in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                reader.read_line(&mut req_line).unwrap();
                let mut content_len = 0usize;
                let mut seen_session = None;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h == "\r\n" || h == "\n" || h.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = h.split_once(':') {
                        match k.trim().to_ascii_lowercase().as_str() {
                            "content-length" => content_len = v.trim().parse().unwrap_or(0),
                            "mcp-session-id" => seen_session = Some(v.trim().to_string()),
                            _ => {}
                        }
                    }
                }
                let mut body = vec![0u8; content_len];
                reader.read_exact(&mut body).unwrap();
                let req: JsonRpcRequest = serde_json::from_slice(&body).unwrap();

                let (ctype, payload) = match req.method.as_str() {
                    "initialize" => (
                        "application/json",
                        serde_json::to_string(&json!({
                            "jsonrpc": "2.0",
                            "id": req.id,
                            "result": {
                                "protocol_version": "2025-11-25",
                                "server_name": "remote-http-mcp",
                                "server_version": "1.0.0",
                                "capabilities": {"tools": true}
                            }
                        }))
                        .unwrap(),
                    ),
                    "tools/list" => {
                        assert_eq!(seen_session.as_deref(), Some("sess-42"));
                        (
                            "application/json",
                            serde_json::to_string(&json!({
                                "jsonrpc": "2.0",
                                "id": req.id,
                                "result": {
                                    "tools": [{"name": "ping", "description": "Ping remote", "input_schema": {}, "destructive": false}]
                                }
                            }))
                            .unwrap(),
                        )
                    }
                    "tools/call" => {
                        assert_eq!(seen_session.as_deref(), Some("sess-42"));
                        let rpc = serde_json::to_string(&json!({
                            "jsonrpc": "2.0",
                            "id": req.id,
                            "result": {
                                "content": [{"type": "text", "text": format!("sse-pong-{idx}")}],
                                "is_error": false
                            }
                        }))
                        .unwrap();
                        ("text/event-stream", format!("event: message\ndata: {rpc}\n\n"))
                    }
                    _ => ("application/json", "{}".into()),
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nMcp-Session-Id: sess-42\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
        });

        let transport = Arc::new(
            StreamableHttpMcpTransport::new(StreamableHttpConfig {
                endpoint_url: format!("http://127.0.0.1:{port}/mcp"),
                headers: HashMap::new(),
                session_id: None,
            })
            .unwrap(),
        );
        let host = McpHost::new(ConsentPolicy::ApproveDestructiveOnly);
        let info = host.connect_server("remote", Arc::clone(&transport) as Arc<dyn McpTransport>).unwrap();
        assert_eq!(info.server_name, "remote-http-mcp");
        assert_eq!(transport.session_id().as_deref(), Some("sess-42"));

        let res = host.call_tool("remote", "ping", json!({})).unwrap();
        assert_eq!(res.content[0]["text"], "sse-pong-2");
        server_thread.join().unwrap();
    }

    #[test]
    fn mcp_2026_07_28_origin_loopback_and_rfc8707_security_guards() {
        assert!(validate_streamable_http_origin(None, &[]).is_ok());
        assert!(validate_streamable_http_origin(Some("http://127.0.0.1:8787"), &[]).is_ok());
        assert!(validate_streamable_http_origin(Some("https://evil.example"), &[]).is_err());
        assert!(validate_streamable_http_origin(Some("https://trusted.nexa.dev"), &["https://trusted.nexa.dev"]).is_ok());

        assert!(ensure_loopback_bind_addr("127.0.0.1:9090").is_ok());
        assert!(ensure_loopback_bind_addr("0.0.0.0:9090").is_err());

        assert!(validate_rfc8707_resource_indicator("https://mcp.nexa.dev/v1/", "https://mcp.nexa.dev/v1").is_ok());
        assert!(validate_rfc8707_resource_indicator("https://other.api", "https://mcp.nexa.dev/v1").is_err());
    }
}
