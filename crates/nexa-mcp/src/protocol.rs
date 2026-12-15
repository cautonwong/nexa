//! Model Context Protocol (MCP) JSON-RPC 2.0 wire types.

use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub const MCP_PROTOCOL_VERSION: &str = "2025-11-25";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: u64,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl JsonRpcRequest {
    pub fn new(id: u64, method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            method: method.into(),
            params,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(default)]
    pub data: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: u64,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<JsonRpcError>,
}

fn deserialize_capability_flag<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Bool(b)) => b,
        Some(Value::Object(_)) => true,
        _ => false,
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerCapabilities {
    #[serde(default, deserialize_with = "deserialize_capability_flag")]
    pub tools: bool,
    #[serde(default, deserialize_with = "deserialize_capability_flag")]
    pub resources: bool,
    #[serde(default, deserialize_with = "deserialize_capability_flag")]
    pub prompts: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct InitializeResult {
    pub protocol_version: String,
    pub server_name: String,
    pub server_version: String,
    #[serde(default)]
    pub capabilities: ServerCapabilities,
}

#[derive(Deserialize)]
struct ServerInfoWire {
    name: String,
    version: String,
}

#[derive(Deserialize)]
struct InitializeResultWire {
    #[serde(alias = "protocolVersion")]
    protocol_version: String,
    #[serde(default, alias = "serverName")]
    server_name: Option<String>,
    #[serde(default, alias = "serverVersion")]
    server_version: Option<String>,
    #[serde(default, alias = "serverInfo")]
    server_info: Option<ServerInfoWire>,
    #[serde(default)]
    capabilities: ServerCapabilities,
}

impl<'de> Deserialize<'de> for InitializeResult {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = InitializeResultWire::deserialize(deserializer)?;
        let (info_name, info_version) = match wire.server_info {
            Some(info) => (Some(info.name), Some(info.version)),
            None => (None, None),
        };
        let server_name = wire
            .server_name
            .or(info_name)
            .ok_or_else(|| D::Error::missing_field("server_name"))?;
        let server_version = wire
            .server_version
            .or(info_version)
            .ok_or_else(|| D::Error::missing_field("server_version"))?;
        Ok(Self {
            protocol_version: wire.protocol_version,
            server_name,
            server_version,
            capabilities: wire.capabilities,
        })
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ToolDescriptor {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub input_schema: Value,
    /// Hint indicating the tool mutates state and should require user consent.
    #[serde(default)]
    pub destructive: bool,
}

#[derive(Deserialize)]
struct ToolAnnotationsWire {
    #[serde(default, alias = "destructiveHint")]
    destructive_hint: Option<bool>,
}

#[derive(Deserialize)]
struct ToolDescriptorWire {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default, alias = "inputSchema")]
    input_schema: Value,
    #[serde(default)]
    destructive: Option<bool>,
    #[serde(default)]
    annotations: Option<ToolAnnotationsWire>,
}

impl<'de> Deserialize<'de> for ToolDescriptor {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = ToolDescriptorWire::deserialize(deserializer)?;
        let destructive = wire
            .destructive
            .or_else(|| wire.annotations.and_then(|a| a.destructive_hint))
            .unwrap_or(false);
        Ok(Self {
            name: wire.name,
            description: wire.description,
            input_schema: wire.input_schema,
            destructive,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolCallResult {
    pub content: Vec<Value>,
    #[serde(default, alias = "isError")]
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResourceDescriptor {
    pub uri: String,
    pub name: String,
    #[serde(default, alias = "mimeType")]
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PromptDescriptor {
    pub name: String,
    pub description: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deserializes_standard_mcp_camel_case_and_annotations_wire_format() {
        let init: InitializeResult = serde_json::from_value(json!({
            "protocolVersion": "2025-11-25",
            "serverInfo": { "name": "std-mcp", "version": "2.1.0" },
            "capabilities": { "tools": {}, "resources": { "subscribe": true } }
        }))
        .unwrap();
        assert_eq!(init.protocol_version, "2025-11-25");
        assert_eq!(init.server_name, "std-mcp");
        assert_eq!(init.server_version, "2.1.0");
        assert!(init.capabilities.tools);
        assert!(init.capabilities.resources);
        assert!(!init.capabilities.prompts);

        let tool: ToolDescriptor = serde_json::from_value(json!({
            "name": "reset_meter",
            "description": "Factory reset",
            "inputSchema": { "type": "object" },
            "annotations": { "destructiveHint": true }
        }))
        .unwrap();
        assert!(tool.destructive);
        assert_eq!(tool.input_schema["type"], "object");

        let res: ToolCallResult = serde_json::from_value(json!({
            "content": [{"type": "text", "text": "failed"}],
            "isError": true
        }))
        .unwrap();
        assert!(res.is_error);
    }
}
