//! Connectors to external systems (mail, webhooks, MCP, git, calendars, file spools).
//! A connector is a typed, named bridge with a direction, an endpoint, a credential
//! reference, and an optional position it feeds.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bot_foundry::validate_slug;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConnectorKind {
    EmailImap,
    EmailSmtp,
    InboundWebhook,
    OutboundWebhook,
    McpStdio,
    McpHttp,
    GitRepo,
    CalendarCalDav,
    FileSpool,
    Custom,
}

impl ConnectorKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::EmailImap => "Email · IMAP",
            Self::EmailSmtp => "Email · SMTP",
            Self::InboundWebhook => "Webhook · Inbound",
            Self::OutboundWebhook => "Webhook · Outbound",
            Self::McpStdio => "MCP · stdio",
            Self::McpHttp => "MCP · HTTP",
            Self::GitRepo => "Git repository",
            Self::CalendarCalDav => "Calendar · CalDAV",
            Self::FileSpool => "File spool (NDJSON)",
            Self::Custom => "Custom adapter",
        }
    }

    pub fn default_direction(&self) -> ConnectorDirection {
        match self {
            Self::EmailImap | Self::InboundWebhook | Self::FileSpool | Self::CalendarCalDav => {
                ConnectorDirection::Inbound
            }
            Self::EmailSmtp | Self::OutboundWebhook => ConnectorDirection::Outbound,
            Self::McpStdio | Self::McpHttp | Self::GitRepo | Self::Custom => {
                ConnectorDirection::Bidirectional
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConnectorDirection {
    Inbound,
    Outbound,
    Bidirectional,
}

impl ConnectorDirection {
    pub fn accepts_inbound(&self) -> bool {
        !matches!(self, Self::Outbound)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorSpec {
    pub connector_id: String,
    pub name: String,
    pub kind: ConnectorKind,
    pub direction: ConnectorDirection,
    pub endpoint: String,
    /// Name of the secret in the OS keyring; the secret value itself is never stored here.
    pub credential_ref: Option<String>,
    pub event_filter: Vec<String>,
    /// Position that receives routed inbound events from this connector.
    pub feeds_position: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorHealth {
    pub connector_id: String,
    pub reachable: bool,
    pub detail: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConnectorError {
    #[error("invalid connector slug: `{0}`")]
    InvalidSlug(String),
    #[error("duplicate connector `{0}`")]
    DuplicateConnector(String),
    #[error("connector `{0}` not found")]
    NotFound(String),
    #[error("connector `{0}` is disabled")]
    Disabled(String),
    #[error("connector `{0}` does not accept inbound events")]
    OutboundOnly(String),
    #[error("connector io failed: {0}")]
    Io(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConnectorRegistry {
    connectors: BTreeMap<String, ConnectorSpec>,
}

impl ConnectorRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, spec: ConnectorSpec) -> Result<(), ConnectorError> {
        validate_slug(&spec.connector_id)
            .map_err(|_| ConnectorError::InvalidSlug(spec.connector_id.clone()))?;
        if self.connectors.contains_key(&spec.connector_id) {
            return Err(ConnectorError::DuplicateConnector(spec.connector_id));
        }
        self.connectors.insert(spec.connector_id.clone(), spec);
        Ok(())
    }

    pub fn remove(&mut self, connector_id: &str) -> Result<ConnectorSpec, ConnectorError> {
        self.connectors
            .remove(connector_id)
            .ok_or_else(|| ConnectorError::NotFound(connector_id.to_string()))
    }

    pub fn set_enabled(&mut self, connector_id: &str, enabled: bool) -> Result<(), ConnectorError> {
        let conn = self
            .connectors
            .get_mut(connector_id)
            .ok_or_else(|| ConnectorError::NotFound(connector_id.to_string()))?;
        conn.enabled = enabled;
        Ok(())
    }

    pub fn get(&self, connector_id: &str) -> Option<&ConnectorSpec> {
        self.connectors.get(connector_id)
    }

    pub fn list(&self) -> Vec<&ConnectorSpec> {
        self.connectors.values().collect()
    }

    /// Reads a single pending NDJSON event pushed for `connector_id` from its file spool.
    /// Each line is returned verbatim and the spool cursor is advanced by the caller.
    pub fn pull_spool_lines(
        &self,
        connector_id: &str,
    ) -> Result<Vec<String>, ConnectorError> {
        let conn = self
            .connectors
            .get(connector_id)
            .ok_or_else(|| ConnectorError::NotFound(connector_id.to_string()))?;
        if !conn.enabled {
            return Err(ConnectorError::Disabled(connector_id.to_string()));
        }
        if !conn.direction.accepts_inbound() {
            return Err(ConnectorError::OutboundOnly(connector_id.to_string()));
        }
        match conn.kind {
            ConnectorKind::FileSpool => {
                let raw = fs::read_to_string(Path::new(&conn.endpoint))
                    .map_err(|e| ConnectorError::Io(e.to_string()))?;
                Ok(raw
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(str::to_string)
                    .collect())
            }
            _ => Err(ConnectorError::Io(format!(
                "`{}` adapter is configured but has no live transport in this build",
                conn.kind.label()
            ))),
        }
    }

    /// Static health probe. Real network transports report their live socket state;
    /// file spools check that the path exists and is readable.
    pub fn probe(&self, connector_id: &str) -> Result<ConnectorHealth, ConnectorError> {
        let conn = self
            .connectors
            .get(connector_id)
            .ok_or_else(|| ConnectorError::NotFound(connector_id.to_string()))?;
        let (reachable, detail) = if !conn.enabled {
            (false, "disabled".to_string())
        } else {
            match conn.kind {
                ConnectorKind::FileSpool => match fs::metadata(Path::new(&conn.endpoint)) {
                    Ok(meta) => (true, format!("{} bytes readable", meta.len())),
                    Err(e) => (false, format!("spool unreadable: {e}")),
                },
                _ => (
                    false,
                    format!(
                        "{} endpoint configured; live transport not attached",
                        conn.kind.label()
                    ),
                ),
            }
        };
        Ok(ConnectorHealth {
            connector_id: connector_id.to_string(),
            reachable,
            detail,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spool_connector(id: &str, path: &str) -> ConnectorSpec {
        ConnectorSpec {
            connector_id: id.into(),
            name: "Inbox spool".into(),
            kind: ConnectorKind::FileSpool,
            direction: ConnectorDirection::Inbound,
            endpoint: path.into(),
            credential_ref: None,
            event_filter: vec!["mail.received".into()],
            feeds_position: Some("pos-inbox".into()),
            enabled: true,
        }
    }

    #[test]
    fn file_spool_connector_pulls_lines_and_reports_health() {
        let tmp = std::env::temp_dir().join("autoforge-connector-spool.ndjson");
        fs::write(&tmp, "{\"kind\":\"mail.received\"}\n\n{\"kind\":\"mail.received\"}\n").unwrap();
        let mut reg = ConnectorRegistry::new();
        reg.add(spool_connector("inbox", tmp.to_str().unwrap())).unwrap();
        let lines = reg.pull_spool_lines("inbox").unwrap();
        assert_eq!(lines.len(), 2);
        let health = reg.probe("inbox").unwrap();
        assert!(health.reachable);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn registry_rejects_duplicates_unknown_and_outbound_inbound_pull() {
        let mut reg = ConnectorRegistry::new();
        reg.add(spool_connector("inbox", "x.ndjson")).unwrap();
        assert_eq!(
            reg.add(spool_connector("inbox", "y.ndjson")),
            Err(ConnectorError::DuplicateConnector("inbox".into()))
        );
        assert_eq!(
            reg.probe("missing").unwrap_err(),
            ConnectorError::NotFound("missing".into())
        );
        let mut smtp = spool_connector("smtp", "z.ndjson");
        smtp.kind = ConnectorKind::EmailSmtp;
        smtp.direction = ConnectorDirection::Outbound;
        reg.add(smtp).unwrap();
        assert_eq!(
            reg.pull_spool_lines("smtp").unwrap_err(),
            ConnectorError::OutboundOnly("smtp".into())
        );
    }
}
