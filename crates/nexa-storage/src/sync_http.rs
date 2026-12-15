//! Real HTTP/1.1 Local-First sync server & client over `std::net::TcpListener`/`TcpStream`.
//!
//! Endpoints:
//! - `POST /sync/push` — accepts a `SyncBatch` JSON payload and merges it into the hub store
//! - `GET  /sync/pull?since=<seq>` — returns a `SyncBatch` JSON payload of changes after `since`

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::sync::{ApplyReport, LocalFirstStore, MergeStrategy, SyncBatch};

/// Maximum HTTP sync payload size accepted by server and client (32 MiB).
pub const MAX_SYNC_BODY_BYTES: usize = 32 * 1024 * 1024;

/// Embedded HTTP/1.1 sync hub backed by a `LocalFirstStore`.
pub struct SyncHttpServer {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl SyncHttpServer {
    pub fn start(
        bind_addr: &str,
        store: Arc<LocalFirstStore>,
        strategy: MergeStrategy,
    ) -> anyhow::Result<Self> {
        let listener = TcpListener::bind(bind_addr)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&shutdown);

        let handle = thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = handle_sync_connection(stream, &store, strategy);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            addr,
            shutdown,
            handle: Some(handle),
        })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for SyncHttpServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn handle_sync_connection(
    mut stream: TcpStream,
    store: &LocalFirstStore,
    strategy: MergeStrategy,
) -> anyhow::Result<()> {
    stream.set_nonblocking(false)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone()?);

    let mut req_line = String::new();
    if reader.read_line(&mut req_line)? == 0 {
        return Ok(());
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");

    let mut content_len = 0usize;
    let mut payload_too_large = false;
    loop {
        let mut h = String::new();
        let n = reader.read_line(&mut h)?;
        if n == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            match v.trim().parse::<usize>() {
                Ok(len) if len <= MAX_SYNC_BODY_BYTES => content_len = len,
                _ => payload_too_large = true,
            }
        }
    }

    let (status, resp_body) = if payload_too_large {
        (
            "413 Payload Too Large",
            "{\"error\":\"payload too large\"}".to_string(),
        )
    } else {
        match method {
            "POST" if target == "/sync/push" => {
                let mut body = Vec::with_capacity(content_len.min(64 * 1024));
                reader.by_ref().take(content_len as u64).read_to_end(&mut body)?;
                if body.len() != content_len {
                    (
                        "400 Bad Request",
                        "{\"error\":\"truncated request body\"}".to_string(),
                    )
                } else {
                    let batch: SyncBatch = serde_json::from_slice(&body)?;
                    let report = store.apply_remote_batch(&batch, strategy)?;
                    // Re-export authoritative winning state into hub changelog so other peers can pull it.
                    for entry in &batch.entries {
                        let _ = store.record_authoritative_replicated_entry(entry, strategy);
                    }
                    (
                        "200 OK",
                        serde_json::to_string(&serde_json::json!({
                            "applied": report.applied,
                            "skipped_duplicate": report.skipped_duplicate,
                            "conflicts_resolved": report.conflicts_resolved
                        }))?,
                    )
                }
            }
            "GET" if target.starts_with("/sync/pull") => {
                let since = target
                    .split_once("since=")
                    .and_then(|(_, s)| s.split('&').next())
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0);
                let batch = store.pull_changes_since(since)?;
                ("200 OK", serde_json::to_string(&batch)?)
            }
            _ => ("404 Not Found", "{\"error\":\"not found\"}".to_string()),
        }
    };

    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
        resp_body.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()?;
    Ok(())
}

/// HTTP/1.1 sync client that pushes local offline changes and pulls remote changes.
pub struct SyncHttpClient {
    host_port: String,
    peer_id: String,
}

impl SyncHttpClient {
    pub fn new(base_url: &str, peer_id: impl Into<String>) -> anyhow::Result<Self> {
        let host_port = base_url
            .strip_prefix("http://")
            .ok_or_else(|| anyhow::anyhow!("expected http:// URL, got {base_url}"))?
            .trim_end_matches('/')
            .to_string();
        Ok(Self {
            host_port,
            peer_id: peer_id.into(),
        })
    }

    pub fn push_batch(&self, batch: &SyncBatch) -> anyhow::Result<ApplyReport> {
        let body = serde_json::to_string(batch)?;
        let resp_body = self.http_request("POST", "/sync/push", Some(&body))?;
        let val: serde_json::Value = serde_json::from_str(&resp_body)?;
        Ok(ApplyReport {
            applied: val["applied"].as_u64().unwrap_or(0) as usize,
            skipped_duplicate: val["skipped_duplicate"].as_u64().unwrap_or(0) as usize,
            conflicts_resolved: val["conflicts_resolved"].as_u64().unwrap_or(0) as usize,
        })
    }

    pub fn pull_since(&self, since_seq: i64) -> anyhow::Result<SyncBatch> {
        let resp_body = self.http_request("GET", &format!("/sync/pull?since={since_seq}"), None)?;
        Ok(serde_json::from_str(&resp_body)?)
    }

    /// Performs a full bidirectional sync (push local delta -> pull remote delta)
    /// while persisting peer cursors inside SQLite.
    pub fn sync_bidirectional(
        &self,
        local: &LocalFirstStore,
        strategy: MergeStrategy,
    ) -> anyhow::Result<(ApplyReport, ApplyReport)> {
        let (last_pushed, last_pulled) = local.get_peer_cursors(&self.peer_id)?;
        let local_delta = local.pull_changes_since(last_pushed)?;
        let push_report = if local_delta.entries.is_empty() {
            ApplyReport::default()
        } else {
            let rep = self.push_batch(&local_delta)?;
            local.set_peer_cursors(&self.peer_id, local_delta.to_seq, last_pulled)?;
            rep
        };

        let remote_delta = self.pull_since(last_pulled)?;
        let pull_report = local.apply_remote_batch(&remote_delta, strategy)?;
        local.set_peer_cursors(
            &self.peer_id,
            local_delta.to_seq.max(last_pushed),
            remote_delta.to_seq,
        )?;
        Ok((push_report, pull_report))
    }

    fn http_request(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> anyhow::Result<String> {
        let mut stream = TcpStream::connect(&self.host_port)?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let payload = body.unwrap_or("");
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            self.host_port,
            payload.len()
        );
        stream.write_all(req.as_bytes())?;
        stream.flush()?;

        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader.read_line(&mut status_line)?;
        if !status_line.contains(" 200 ") {
            anyhow::bail!("sync HTTP request failed: {status_line}");
        }
        let mut content_len = 0usize;
        loop {
            let mut h = String::new();
            let n = reader.read_line(&mut h)?;
            if n == 0 || h == "\r\n" || h == "\n" {
                break;
            }
            if let Some((k, v)) = h.split_once(':')
                && k.trim().eq_ignore_ascii_case("content-length")
            {
                let parsed = v.trim().parse::<usize>().map_err(|_| {
                    anyhow::anyhow!("invalid sync HTTP Content-Length header")
                })?;
                if parsed > MAX_SYNC_BODY_BYTES {
                    anyhow::bail!(
                        "sync HTTP response Content-Length {parsed} exceeds cap {MAX_SYNC_BODY_BYTES}"
                    );
                }
                content_len = parsed;
            }
        }
        let mut out = Vec::with_capacity(content_len.min(64 * 1024));
        reader.by_ref().take(content_len as u64).read_to_end(&mut out)?;
        if out.len() != content_len {
            anyhow::bail!(
                "truncated sync HTTP response body: expected {content_len}, got {}",
                out.len()
            );
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn two_offline_sqlite_nodes_converge_over_real_http_sync_server() {
        let hub_store = Arc::new(LocalFirstStore::open_in_memory("hub").unwrap());
        let server = SyncHttpServer::start(
            "127.0.0.1:0",
            Arc::clone(&hub_store),
            MergeStrategy::JsonObjectFieldMerge,
        )
        .unwrap();

        let node_a = LocalFirstStore::open_in_memory("bench-a").unwrap();
        let node_b = LocalFirstStore::open_in_memory("bench-b").unwrap();

        // Both nodes work offline and edit different fields of the same meter record.
        node_a
            .put("calibration", "meter-645", json!({"gain_a": 1.004, "site": "tokyo"}))
            .unwrap();
        node_b
            .put("calibration", "meter-645", json!({"phase_deg": -0.02, "site": "osaka"}))
            .unwrap();

        let client_a = SyncHttpClient::new(&server.base_url(), "hub").unwrap();
        let client_b = SyncHttpClient::new(&server.base_url(), "hub").unwrap();

        // Round 1: A pushes, B pushes & pulls A's changes, A pulls B's changes.
        client_a
            .sync_bidirectional(&node_a, MergeStrategy::JsonObjectFieldMerge)
            .unwrap();
        client_b
            .sync_bidirectional(&node_b, MergeStrategy::JsonObjectFieldMerge)
            .unwrap();
        client_a
            .sync_bidirectional(&node_a, MergeStrategy::JsonObjectFieldMerge)
            .unwrap();

        let doc_a = node_a.get("calibration", "meter-645").unwrap().unwrap();
        let doc_b = node_b.get("calibration", "meter-645").unwrap().unwrap();
        assert_eq!(doc_a, doc_b);
        assert_eq!(doc_a["gain_a"], json!(1.004));
        assert_eq!(doc_a["phase_deg"], json!(-0.02));
    }

    #[test]
    fn sync_http_rejects_oversized_content_length_with_413() {
        let hub_store = Arc::new(LocalFirstStore::open_in_memory("hub").unwrap());
        let server = SyncHttpServer::start(
            "127.0.0.1:0",
            Arc::clone(&hub_store),
            MergeStrategy::LastWriteWins,
        )
        .unwrap();
        let addr = server
            .base_url()
            .strip_prefix("http://")
            .unwrap()
            .to_string();
        let mut stream = TcpStream::connect(&addr).unwrap();
        let oversized = MAX_SYNC_BODY_BYTES + 1;
        let req = format!(
            "POST /sync/push HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {oversized}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 413 "), "expected 413, got: {resp}");
    }
}
