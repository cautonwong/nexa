//! Standard MCP 2026-07-28 JSON-RPC 2.0 `stdio` server runtime.
//!
//! Enables any Nexa desktop application (`nexa-meter-studio --mcp-stdio`,
//! `nexa-binary-inspector --mcp-stdio`, etc.) to act as a first-class local
//! MCP server for Claude Desktop, Cursor, Zed, and Nexa Agent Mission Control.
//!
//! Strictly writes ONLY newline-delimited JSON-RPC 2.0 frames to `stdout`;
//! all human diagnostics go to `stderr`.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::spec_2026::MCP_PROTOCOL_VERSION_2026_07_28;

pub type McpToolHandler = Arc<dyn Fn(&Value) -> Result<Value, String> + Send + Sync>;

/// Registered MCP tool descriptor + execution handler.
pub struct McpServerTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub destructive: bool,
    pub handler: McpToolHandler,
}

/// Registered MCP resource descriptor.
#[derive(Debug, Clone)]
pub struct McpServerResource {
    pub uri: String,
    pub name: String,
    pub description: String,
    pub mime_type: String,
}

/// Reusable MCP 2026-07-28 JSON-RPC 2.0 server over `stdio` (or any line stream).
pub struct StdioMcpServer {
    pub server_name: String,
    pub server_version: String,
    pub allow_destructive: bool,
    tools: BTreeMap<String, McpServerTool>,
    resources: Vec<McpServerResource>,
    resource_contents: BTreeMap<String, (String, String)>,
}

impl StdioMcpServer {
    pub fn new(server_name: impl Into<String>, server_version: impl Into<String>) -> Self {
        Self {
            server_name: server_name.into(),
            server_version: server_version.into(),
            allow_destructive: false,
            tools: BTreeMap::new(),
            resources: Vec::new(),
            resource_contents: BTreeMap::new(),
        }
    }

    pub fn with_allow_destructive(mut self, allow: bool) -> Self {
        self.allow_destructive = allow;
        self
    }

    pub fn register_tool<F>(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
        destructive: bool,
        handler: F,
    ) where
        F: Fn(&Value) -> Result<Value, String> + Send + Sync + 'static,
    {
        let name = name.into();
        self.tools.insert(
            name.clone(),
            McpServerTool {
                name,
                description: description.into(),
                input_schema,
                destructive,
                handler: Arc::new(handler),
            },
        );
    }

    pub fn register_resource(&mut self, resource: McpServerResource) {
        self.resources.push(resource);
    }

    pub fn register_resource_with_text(
        &mut self,
        resource: McpServerResource,
        text_content: impl Into<String>,
    ) {
        self.resource_contents
            .insert(resource.uri.clone(), (resource.mime_type.clone(), text_content.into()));
        self.resources.push(resource);
    }

    pub fn tool_count(&self) -> usize {
        self.tools.len()
    }

    /// Processes a single JSON-RPC 2.0 request object and returns an optional response value.
    /// Returns `None` for JSON-RPC notifications (no `"id"` field).
    pub fn handle_value(&self, req: &Value) -> Option<Value> {
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        // JSON-RPC notifications omit `id` and expect no response.
        if id.is_none() || method.starts_with("notifications/") {
            return None;
        }
        let id = id.unwrap_or(Value::Null);

        match method {
            // MCP 2026-07-28 modern stateless discovery + 2025-11-25 legacy `initialize` fallback
            "server/discover" | "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": MCP_PROTOCOL_VERSION_2026_07_28,
                    "stateless": method == "server/discover",
                    "serverInfo": {
                        "name": self.server_name,
                        "version": self.server_version,
                    },
                    "capabilities": {
                        "tools": { "listChanged": false, "ttlMs": 30_000 },
                        "resources": { "subscribe": false, "listChanged": false }
                    }
                }
            })),
            "ping" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            })),
            "tools/list" => {
                let tools: Vec<Value> = self
                    .tools
                    .values()
                    .map(|t| {
                        json!({
                            "name": t.name,
                            "description": t.description,
                            "inputSchema": t.input_schema,
                            "annotations": {
                                "destructiveHint": t.destructive,
                                "readOnlyHint": !t.destructive,
                            }
                        })
                    })
                    .collect();
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "tools": tools, "ttlMs": 30_000 }
                }))
            }
            "resources/list" => {
                let resources: Vec<Value> = self
                    .resources
                    .iter()
                    .map(|r| {
                        json!({
                            "uri": r.uri,
                            "name": r.name,
                            "description": r.description,
                            "mimeType": r.mime_type,
                        })
                    })
                    .collect();
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "resources": resources }
                }))
            }
            "resources/read" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
                if let Some((mime, text)) = self.resource_contents.get(uri) {
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "contents": [{
                                "uri": uri,
                                "mimeType": mime,
                                "text": text,
                            }]
                        }
                    }))
                } else {
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": format!("resource not found: `{uri}`") }
                    }))
                }
            }
            "tools/call" => {
                let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));

                let Some(tool) = self.tools.get(tool_name) else {
                    return Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {
                            "code": -32602,
                            "message": format!("unknown tool `{tool_name}`")
                        }
                    }));
                };

                if tool.destructive && !self.allow_destructive {
                    return Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "isError": true,
                            "content": [{
                                "type": "text",
                                "text": format!(
                                    "CONSENT_REQUIRED: destructive tool `{tool_name}` is blocked in safe stdio mode; route through Nexa Agent Mission Control or pass explicit approval."
                                )
                            }]
                        }
                    }));
                }

                match (tool.handler)(&args) {
                    Ok(out) => {
                        let text = serde_json::to_string_pretty(&out).unwrap_or_else(|_| out.to_string());
                        Some(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "isError": false,
                                "content": [{ "type": "text", "text": text }],
                                "structuredContent": out,
                            }
                        }))
                    }
                    Err(err) => Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "isError": true,
                            "content": [{ "type": "text", "text": err }]
                        }
                    })),
                }
            }
            other => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("method not found: `{other}`")
                }
            })),
        }
    }

    /// Processes a single JSON-RPC 2.0 text line.
    pub fn handle_line(&self, line: &str) -> Option<String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => self
                .handle_value(&req)
                .and_then(|resp| serde_json::to_string(&resp).ok()),
            Err(e) => serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": {
                    "code": -32700,
                    "message": format!("parse error: {e}")
                }
            }))
            .ok(),
        }
    }

    /// Runs the blocking newline-delimited JSON-RPC loop over arbitrary `BufRead` + `Write`.
    pub fn serve_io<R: BufRead, W: Write>(&self, reader: R, mut writer: W) -> io::Result<()> {
        for line in reader.lines() {
            let line = line?;
            if let Some(resp) = self.handle_line(&line) {
                writeln!(writer, "{resp}")?;
                writer.flush()?;
            }
        }
        Ok(())
    }

    /// Runs the blocking MCP `stdio` server on process stdin/stdout.
    pub fn serve_stdio(&self) -> io::Result<()> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        self.serve_io(stdin.lock(), stdout.lock())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdio_mcp_server_handles_initialize_list_call_and_destructive_gate() {
        let mut srv = StdioMcpServer::new("nexa-test-mcp", "0.2.0");
        srv.register_tool(
            "meter/decode_obis",
            "Decode DLMS/COSEM OBIS code",
            json!({ "type": "object", "properties": { "code": { "type": "string" } }, "required": ["code"] }),
            false,
            |args| {
                let code = args
                    .get("code")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing `code`".to_string())?;
                Ok(json!({ "obis": code, "name": "Active Energy Import (+A)" }))
            },
        );
        srv.register_tool(
            "meter/write_calibration",
            "Write meter calibration register (destructive)",
            json!({ "type": "object" }),
            true,
            |_args| Ok(json!({ "written": true })),
        );

        let init_resp: Value = serde_json::from_str(
            &srv.handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(init_resp["result"]["protocolVersion"], "2026-07-28");
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "nexa-test-mcp");

        // Notification produces no response.
        assert!(srv
            .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none());

        let list_resp: Value = serde_json::from_str(
            &srv.handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(list_resp["result"]["tools"].as_array().unwrap().len(), 2);

        let call_resp: Value = serde_json::from_str(
            &srv.handle_line(
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"meter/decode_obis","arguments":{"code":"1-0:1.8.0.255"}}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(call_resp["result"]["isError"], false);
        assert_eq!(
            call_resp["result"]["structuredContent"]["obis"],
            "1-0:1.8.0.255"
        );

        // Destructive call is blocked by default.
        let blocked_resp: Value = serde_json::from_str(
            &srv.handle_line(
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"meter/write_calibration","arguments":{}}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(blocked_resp["result"]["isError"], true);
        assert!(blocked_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("CONSENT_REQUIRED"));
    }

    #[test]
    fn mcp_2026_07_28_stateless_server_discover_and_tools_ttl_ms() {
        let mut srv = StdioMcpServer::new("nexa-test", "18.0.0");
        srv.register_tool("ping_tool", "test", json!({"type": "object"}), false, |_| Ok(json!({"ok": true})));
        let disc = srv.handle_value(&json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover"})).expect("discover resp");
        assert_eq!(disc["result"]["protocolVersion"], MCP_PROTOCOL_VERSION_2026_07_28);
        assert_eq!(disc["result"]["stateless"], true);
        let list = srv.handle_value(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).expect("list resp");
        assert_eq!(list["result"]["ttlMs"], 30_000);
    }
}
