//! M6 GA Live GUI <-> `--serve` HTTP/SSE Control-Plane Sync Client (zero external HTTP crates).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemotePendingTask {
    pub task_id: String,
    pub caller_id: String,
    pub tool_name: String,
    pub rationale: String,
    pub remaining_ttl_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlPlaneSnapshot {
    pub endpoint: String,
    pub audit_count: usize,
    pub sha256_chain_intact: bool,
    pub pending: Vec<RemotePendingTask>,
}

pub struct ControlPlaneClient {
    pub endpoint: String,
    pub timeout: Duration,
    pub bearer_token: Option<String>,
}

impl ControlPlaneClient {
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            timeout: Duration::from_millis(800),
            bearer_token: std::env::var("NEXA_MC_TOKEN").ok().filter(|t| !t.is_empty()),
        }
    }

    #[allow(dead_code)]
    pub fn login(&mut self, username: &str, password: &str) -> anyhow::Result<String> {
        let payload = json!({ "username": username, "password": password }).to_string();
        let (status, body) = self.raw_request("POST", "/auth/login", Some(&payload))?;
        if status != 200 {
            bail!("POST /auth/login failed (HTTP {status}): {body}");
        }
        let val: Value = serde_json::from_str(&body)?;
        let token = val
            .get("token")
            .and_then(Value::as_str)
            .context("missing token in /auth/login response")?
            .to_string();
        self.bearer_token = Some(token.clone());
        Ok(token)
    }

    fn host_port(&self) -> String {
        let stripped = self
            .endpoint
            .trim()
            .trim_start_matches("http://")
            .trim_start_matches("https://");
        stripped.split('/').next().unwrap_or("127.0.0.1:8787").to_string()
    }

    fn raw_request(&self, method: &str, path: &str, body: Option<&str>) -> anyhow::Result<(u16, String)> {
        let addr_str = self.host_port();
        let sock_addr = addr_str
            .to_socket_addrs()
            .with_context(|| format!("invalid control-plane address `{addr_str}`"))?
            .next()
            .context("no socket address resolved")?;
        let mut stream = TcpStream::connect_timeout(&sock_addr, self.timeout)
            .with_context(|| format!("failed to connect to control-plane `{addr_str}`"))?;
        stream.set_read_timeout(Some(self.timeout))?;
        stream.set_write_timeout(Some(self.timeout))?;

        let auth_hdr = self
            .bearer_token
            .as_deref()
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        let payload = body.unwrap_or("");
        let req = if body.is_some() {
            format!(
                "{method} {path} HTTP/1.1\r\nHost: {addr_str}\r\n{auth_hdr}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            )
        } else {
            format!(
                "{method} {path} HTTP/1.1\r\nHost: {addr_str}\r\n{auth_hdr}Accept: text/event-stream, application/json\r\nConnection: close\r\n\r\n"
            )
        };
        stream.write_all(req.as_bytes())?;
        stream.flush()?;

        let mut buf = String::new();
        let _ = stream.read_to_string(&mut buf);
        let (head, body_part) = buf
            .split_once("\r\n\r\n")
            .context("malformed HTTP response from control-plane")?;
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(500);
        Ok((status, body_part.to_string()))
    }

    /// Reads a live SSE snapshot frame from `GET /events`.
    pub fn fetch_sse_snapshot(&self) -> anyhow::Result<ControlPlaneSnapshot> {
        let (status, body) = self.raw_request("GET", "/events", None)?;
        if status != 200 {
            bail!("control-plane /events returned HTTP {status}");
        }
        let data_line = body
            .lines()
            .find_map(|l| l.strip_prefix("data:"))
            .map(str::trim)
            .context("missing SSE `data:` frame in /events response")?;
        let val: Value = serde_json::from_str(data_line)?;
        let pending: Vec<RemotePendingTask> = val
            .get("pending")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        Ok(ControlPlaneSnapshot {
            endpoint: self.endpoint.clone(),
            audit_count: val
                .get("audit_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize,
            sha256_chain_intact: val
                .get("sha256_chain_intact")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            pending,
        })
    }

    /// Resolves a pending task remotely on the `--serve` control plane.
    pub fn resolve_remote_task(&self, task_id: &str, approved: bool) -> anyhow::Result<Value> {
        let payload = json!({
            "task_id": task_id,
            "approved": approved,
        })
        .to_string();
        let (status, body) = self.raw_request("POST", "/tasks/resolve", Some(&payload))?;
        if status >= 400 {
            bail!("POST /tasks/resolve failed (HTTP {status}): {body}");
        }
        Ok(serde_json::from_str(&body)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use nexa_sdk::mcp::McpTaskPolicy;

    use crate::control::MissionControl;

    #[test]
    fn gui_sync_client_reads_live_sse_snapshot_and_resolves_remote_task() {
        // Bind an ephemeral loopback port and run a 2-request live control-plane server
        let probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = probe.local_addr().unwrap();
        drop(probe);

        let mut mc = MissionControl::new(McpTaskPolicy::default());
        let tid = mc
            .submit_destructive_action("agent-ci", "dlt645/write_calib", "Sync test", 60_000)
            .unwrap();
        let state = Arc::new(Mutex::new(mc));
        let state_bg = Arc::clone(&state);
        let addr_str = addr.to_string();
        thread::spawn(move || {
            let _ = crate::server::serve_http(&addr_str, state_bg);
        });

        thread::sleep(Duration::from_millis(60));
        let mut client = ControlPlaneClient::new(format!("http://{addr}"));
        client.login("admin", "Admin!2026").unwrap();
        let snap = client.fetch_sse_snapshot().unwrap();
        assert!(snap.sha256_chain_intact);
        assert_eq!(snap.pending.len(), 1);
        assert_eq!(snap.pending[0].task_id, tid);
        assert!(snap.pending[0].remaining_ttl_ms > 0);

        let res = client.resolve_remote_task(&tid, true).unwrap();
        assert_eq!(res["approved"], Value::Bool(true));
        assert_eq!(res["pending_tasks"], Value::from(0));
    }
}
