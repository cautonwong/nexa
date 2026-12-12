//! MCP transports: local stdio subprocess transport and remote Streamable HTTP config.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::protocol::{JsonRpcRequest, JsonRpcResponse};

#[derive(Debug, Error)]
pub enum McpTransportError {
    #[error("failed to spawn MCP server process: {0}")]
    SpawnFailed(String),
    #[error("transport I/O error: {0}")]
    Io(String),
    #[error("invalid JSON-RPC response: {0}")]
    InvalidJson(String),
    #[error("MCP RPC error {code}: {message}")]
    RpcError { code: i64, message: String },
}

/// Abstract bidirectional JSON-RPC 2.0 transport for MCP servers.
pub trait McpTransport: Send + Sync {
    fn request(&self, method: &str, params: Option<Value>) -> Result<Value, McpTransportError>;
}

/// Configuration for a remote Streamable HTTP MCP endpoint.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StreamableHttpConfig {
    pub endpoint_url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub session_id: Option<String>,
}

/// Real local stdio transport communicating with a child MCP server process
/// via newline-delimited JSON-RPC 2.0 messages.
pub struct StdioMcpTransport {
    next_id: AtomicU64,
    io: Mutex<StdioPipe>,
}

struct StdioPipe {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for StdioPipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl StdioMcpTransport {
    pub fn spawn(
        program: &str,
        args: &[&str],
        env: &[(String, String)],
    ) -> Result<Self, McpTransportError> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| McpTransportError::SpawnFailed(e.to_string()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpTransportError::SpawnFailed("missing stdin pipe".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpTransportError::SpawnFailed("missing stdout pipe".into()))?;
        Ok(Self {
            next_id: AtomicU64::new(1),
            io: Mutex::new(StdioPipe {
                child,
                stdin,
                stdout: BufReader::new(stdout),
            }),
        })
    }
}

impl McpTransport for StdioMcpTransport {
    fn request(&self, method: &str, params: Option<Value>) -> Result<Value, McpTransportError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let req = JsonRpcRequest::new(id, method, params);
        let payload = serde_json::to_string(&req)
            .map_err(|e| McpTransportError::InvalidJson(e.to_string()))?;

        let mut pipe = self
            .io
            .lock()
            .map_err(|_| McpTransportError::Io("stdio lock poisoned".into()))?;
        writeln!(pipe.stdin, "{payload}").map_err(|e| McpTransportError::Io(e.to_string()))?;
        pipe.stdin
            .flush()
            .map_err(|e| McpTransportError::Io(e.to_string()))?;

        let mut line = String::new();
        let read = pipe
            .stdout
            .read_line(&mut line)
            .map_err(|e| McpTransportError::Io(e.to_string()))?;
        if read == 0 {
            return Err(McpTransportError::Io("MCP server closed stdout".into()));
        }

        let resp: JsonRpcResponse = serde_json::from_str(line.trim())
            .map_err(|e| McpTransportError::InvalidJson(format!("{e}: {line}")))?;
        if let Some(err) = resp.error {
            return Err(McpTransportError::RpcError {
                code: err.code,
                message: err.message,
            });
        }
        Ok(resp.result.unwrap_or(Value::Null))
    }
}
