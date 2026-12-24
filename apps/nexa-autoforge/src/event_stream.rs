//! Append-only event stream fed by external connectors and internal subsystems.
//!
//! Every inbound event carries a source, a kind, an optional subject (company,
//! position, bot, envelope, gate), and a JSON payload hashed with SHA-256. Events
//! are chained by hash for tamper evidence, deduplicated by idempotency key, and
//! routed to a position or gate for handling.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ed25519_rfc8032::sha256_hex;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StreamSource {
    ControlPlane,
    Workspace,
    MetaBot,
    Connector(String),
}

impl StreamSource {
    pub fn label(&self) -> String {
        match self {
            Self::ControlPlane => "control-plane".into(),
            Self::Workspace => "workspace".into(),
            Self::MetaBot => "meta-bot".into(),
            Self::Connector(id) => format!("connector:{id}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EventKind {
    MailReceived,
    MailSent,
    GateSignoffRequested,
    GateApproved,
    GateRejected,
    EnvelopeUpdated,
    P0SecurityAlert,
    BotCertified,
    TrainingFeedback,
    ConnectorHealth,
    Custom(String),
}

impl EventKind {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "mail.received" | "MAIL_RECEIVED" => Self::MailReceived,
            "mail.sent" | "MAIL_SENT" => Self::MailSent,
            "gate.signoff.requested" | "GATE_SIGNOFF_REQUESTED" => Self::GateSignoffRequested,
            "gate.approved" | "GATE_APPROVED" => Self::GateApproved,
            "gate.rejected" | "GATE_REJECTED" => Self::GateRejected,
            "envelope.updated" | "ENVELOPE_UPDATED" => Self::EnvelopeUpdated,
            "p0.security.alert" | "P0_SECURITY_ALERT" => Self::P0SecurityAlert,
            "bot.certified" | "BOT_CERTIFIED" => Self::BotCertified,
            "training.feedback" | "TRAINING_FEEDBACK" => Self::TrainingFeedback,
            "connector.health" | "CONNECTOR_HEALTH" => Self::ConnectorHealth,
            other => Self::Custom(other.to_string()),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::MailReceived => "mail.received".into(),
            Self::MailSent => "mail.sent".into(),
            Self::GateSignoffRequested => "gate.signoff.requested".into(),
            Self::GateApproved => "gate.approved".into(),
            Self::GateRejected => "gate.rejected".into(),
            Self::EnvelopeUpdated => "envelope.updated".into(),
            Self::P0SecurityAlert => "p0.security.alert".into(),
            Self::BotCertified => "bot.certified".into(),
            Self::TrainingFeedback => "training.feedback".into(),
            Self::ConnectorHealth => "connector.health".into(),
            Self::Custom(s) => s.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventSubject {
    pub company_id: Option<String>,
    pub position_id: Option<String>,
    pub bot_id: Option<String>,
    pub envelope_id: Option<String>,
    pub gate_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EventRouting {
    Unrouted,
    Routed { position_id: String },
    Ignored { reason: String },
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamEvent {
    pub seq: u64,
    pub event_id: String,
    pub source: StreamSource,
    pub kind: EventKind,
    pub occurred_at: String,
    pub received_at: String,
    pub actor: Option<String>,
    pub subject: EventSubject,
    pub payload: serde_json::Value,
    pub payload_sha256: String,
    pub idempotency_key: Option<String>,
    pub routing: EventRouting,
    pub prev_hash: String,
    pub entry_hash: String,
}

/// Event as supplied by a connector or internal caller before it is appended.
#[derive(Debug, Clone, Deserialize)]
pub struct InboundEvent {
    #[serde(default)]
    pub event_id: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub occurred_at: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub subject: EventSubject,
    #[serde(default)]
    pub payload: serde_json::Value,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EventStreamError {
    #[error("empty event kind")]
    EmptyKind,
    #[error("event `{0}` not found")]
    EventNotFound(String),
    #[error("event stream hash chain broken at seq {0}")]
    ChainBroken(u64),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EventStream {
    events: Vec<StreamEvent>,
    next_seq: u64,
    last_hash: String,
    seen_idempotency: BTreeSet<String>,
}

impl EventStream {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn events(&self) -> &[StreamEvent] {
        &self.events
    }

    pub fn has_idempotency_key(&self, key: &str) -> bool {
        self.seen_idempotency.contains(key)
    }

    fn signing_payload(fields: &SigningFields<'_>) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "seq": fields.seq,
            "event_id": fields.event_id,
            "source": fields.source,
            "kind": fields.kind.label(),
            "occurred_at": fields.occurred_at,
            "received_at": fields.received_at,
            "payload_sha256": fields.payload_sha256,
            "prev_hash": fields.prev_hash,
        }))
        .unwrap_or_default()
    }

    /// Appends an inbound event. Returns `Ok(None)` when the idempotency key was seen before.
    pub fn ingest(
        &mut self,
        source: StreamSource,
        inbound: InboundEvent,
        received_at: &str,
    ) -> Result<Option<&StreamEvent>, EventStreamError> {
        if inbound.kind.trim().is_empty() {
            return Err(EventStreamError::EmptyKind);
        }
        if let Some(key) = &inbound.idempotency_key
            && self.seen_idempotency.contains(key)
        {
            return Ok(None);
        }
        let seq = self.next_seq;
        let event_id = inbound
            .event_id
            .unwrap_or_else(|| format!("evt-{seq:06}"));
        let kind = EventKind::parse(&inbound.kind);
        let occurred_at = inbound.occurred_at.unwrap_or_else(|| received_at.to_string());
        let payload_sha256 = sha256_hex(
            serde_json::to_string(&inbound.payload)
                .unwrap_or_default()
                .as_bytes(),
        );
        let prev_hash = self.last_hash.clone();
        let entry_hash = sha256_hex(&Self::signing_payload(&SigningFields {
            seq,
            event_id: &event_id,
            source: &source,
            kind: &kind,
            occurred_at: &occurred_at,
            received_at,
            payload_sha256: &payload_sha256,
            prev_hash: &prev_hash,
        }));
        let event = StreamEvent {
            seq,
            event_id,
            source,
            kind,
            occurred_at,
            received_at: received_at.to_string(),
            actor: inbound.actor,
            subject: inbound.subject,
            payload: inbound.payload,
            payload_sha256,
            idempotency_key: inbound.idempotency_key.clone(),
            routing: EventRouting::Unrouted,
            prev_hash,
            entry_hash: entry_hash.clone(),
        };
        if let Some(key) = inbound.idempotency_key {
            self.seen_idempotency.insert(key);
        }
        self.events.push(event);
        self.next_seq += 1;
        self.last_hash = entry_hash;
        Ok(self.events.last())
    }

    pub fn route(&mut self, event_id: &str, routing: EventRouting) -> Result<(), EventStreamError> {
        let existing = self
            .events
            .iter_mut()
            .rev()
            .find(|e| e.event_id == event_id)
            .ok_or_else(|| EventStreamError::EventNotFound(event_id.to_string()))?;
        existing.routing = routing;
        Ok(())
    }

    pub fn tail(&self, limit: usize) -> Vec<&StreamEvent> {
        let len = self.events.len();
        let start = len.saturating_sub(limit);
        self.events[start..].iter().collect()
    }

    pub fn events_for_position(&self, position_id: &str) -> Vec<&StreamEvent> {
        self.events
            .iter()
            .filter(|e| e.subject.position_id.as_deref() == Some(position_id))
            .collect()
    }

    /// Recomputes every entry hash from the genesis hash to prove the stream was not altered.
    pub fn verify_chain(&self) -> Result<(), EventStreamError> {
        let mut prev = String::new();
        for event in &self.events {
            if event.prev_hash != prev {
                return Err(EventStreamError::ChainBroken(event.seq));
            }
            let payload_sha256 = sha256_hex(
                serde_json::to_string(&event.payload)
                    .unwrap_or_default()
                    .as_bytes(),
            );
            if payload_sha256 != event.payload_sha256 {
                return Err(EventStreamError::ChainBroken(event.seq));
            }
            let expected = sha256_hex(&Self::signing_payload(&SigningFields {
                seq: event.seq,
                event_id: &event.event_id,
                source: &event.source,
                kind: &event.kind,
                occurred_at: &event.occurred_at,
                received_at: &event.received_at,
                payload_sha256: &event.payload_sha256,
                prev_hash: &event.prev_hash,
            }));
            if expected != event.entry_hash {
                return Err(EventStreamError::ChainBroken(event.seq));
            }
            prev = event.entry_hash.clone();
        }
        Ok(())
    }
}

struct SigningFields<'a> {
    seq: u64,
    event_id: &'a str,
    source: &'a StreamSource,
    kind: &'a EventKind,
    occurred_at: &'a str,
    received_at: &'a str,
    payload_sha256: &'a str,
    prev_hash: &'a str,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn inbound(kind: &str, idem: Option<&str>) -> InboundEvent {
        InboundEvent {
            event_id: None,
            kind: kind.into(),
            occurred_at: Some("2026-12-22T04:00:00Z".into()),
            actor: Some("mail-bridge".into()),
            subject: EventSubject {
                company_id: Some("nordic-dtc-brand".into()),
                position_id: Some("pos-inbox".into()),
                ..Default::default()
            },
            payload: json!({"from": "buyer@example.com", "subject": "sample lot"}),
            idempotency_key: idem.map(str::to_string),
        }
    }

    #[test]
    fn ingest_dedupes_by_idempotency_and_chains_hashes() {
        let mut stream = EventStream::new();
        let first = stream
            .ingest(
                StreamSource::Connector("inbox".into()),
                inbound("mail.received", Some("msg-1")),
                "2026-12-22T04:00:01Z",
            )
            .unwrap()
            .cloned()
            .expect("first accepted");
        assert_eq!(first.seq, 0);
        assert_eq!(first.kind, EventKind::MailReceived);
        let dup = stream
            .ingest(
                StreamSource::Connector("inbox".into()),
                inbound("mail.received", Some("msg-1")),
                "2026-12-22T04:00:02Z",
            )
            .unwrap();
        assert!(dup.is_none(), "duplicate idempotency key must be dropped");
        assert_eq!(stream.events().len(), 1);

        stream
            .ingest(
                StreamSource::Connector("inbox".into()),
                inbound("gate.signoff.requested", Some("msg-2")),
                "2026-12-22T04:00:03Z",
            )
            .unwrap();
        stream.verify_chain().unwrap();

        let mut tampered = stream.clone();
        tampered.events[0].payload = json!({"tampered": true});
        assert_eq!(tampered.verify_chain(), Err(EventStreamError::ChainBroken(0)));
    }

    #[test]
    fn routing_moves_event_to_position_and_tail_returns_latest() {
        let mut stream = EventStream::new();
        for i in 0..5 {
            stream
                .ingest(
                    StreamSource::Workspace,
                    InboundEvent {
                        kind: "envelope.updated".into(),
                        idempotency_key: Some(format!("k-{i}")),
                        ..inbound("envelope.updated", None)
                    },
                    "2026-12-22T04:00:00Z",
                )
                .unwrap();
        }
        let id = stream.events()[0].event_id.clone();
        stream
            .route(
                &id,
                EventRouting::Routed {
                    position_id: "pos-inbox".into(),
                },
            )
            .unwrap();
        assert!(matches!(
            stream.events()[0].routing,
            EventRouting::Routed { .. }
        ));
        assert_eq!(stream.tail(2).len(), 2);
        assert_eq!(stream.tail(2)[1].seq, 4);
        assert_eq!(stream.events_for_position("pos-inbox").len(), 5);
        assert_eq!(
            stream.route("missing", EventRouting::Ignored { reason: "x".into() }),
            Err(EventStreamError::EventNotFound("missing".into()))
        );
    }
}
