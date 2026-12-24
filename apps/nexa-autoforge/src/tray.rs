//! System tray strong-reminder badge & quick-approval state machine.
//! Subscribes to `/api/v1/ws/events` event payloads and enforces frozen 5-role RBAC.

#![cfg_attr(not(test), allow(dead_code))]

use serde::{Deserialize, Serialize};

use crate::ed25519_rfc8032::{b64_encode, Ed25519Keypair};
use crate::protocol::{
    authorize_quick_approval, ControlPlaneEvent, ControlPlaneEventKind, ProtocolError,
    QuickApprovalDecision, QuickApprovalRequest, RbacRole,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TraySeverity {
    Normal,
    Warning,
    CriticalP0,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayBadgeState {
    pub unread_count: usize,
    pub p0_count: usize,
    pub pending_signoffs: usize,
    pub severity: TraySeverity,
    pub strong_reminder_active: bool,
    pub banner_text: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TrayNotifier {
    ws_endpoint: String,
    pending_events: Vec<ControlPlaneEvent>,
}

impl TrayNotifier {
    pub fn new(control_plane_base_url: &str) -> Self {
        let trimmed = control_plane_base_url.trim_end_matches('/');
        let ws_endpoint = if let Some(rest) = trimmed.strip_prefix("https://") {
            format!("wss://{rest}/api/v1/ws/events")
        } else if let Some(rest) = trimmed.strip_prefix("http://") {
            format!("ws://{rest}/api/v1/ws/events")
        } else {
            format!("{trimmed}/api/v1/ws/events")
        };
        Self {
            ws_endpoint,
            pending_events: Vec::new(),
        }
    }

    pub fn ws_endpoint(&self) -> &str {
        &self.ws_endpoint
    }

    pub fn first_pending_event_id(&self) -> Option<String> {
        self.pending_events.first().map(|e| e.event_id.clone())
    }

    pub fn pending_events(&self) -> &[ControlPlaneEvent] {
        &self.pending_events
    }

    pub fn ingest_event(&mut self, event: ControlPlaneEvent) {
        self.pending_events.retain(|e| e.event_id != event.event_id);
        self.pending_events.push(event);
    }

    pub fn acknowledge(&mut self, event_id: &str) -> Result<ControlPlaneEvent, ProtocolError> {
        let pos = self
            .pending_events
            .iter()
            .position(|e| e.event_id == event_id)
            .ok_or_else(|| ProtocolError::AlertNotFound(event_id.to_string()))?;
        Ok(self.pending_events.remove(pos))
    }

    pub fn badge_state(&self) -> TrayBadgeState {
        let mut p0_count = 0usize;
        let mut pending_signoffs = 0usize;
        let mut severity = TraySeverity::Normal;
        let mut banner_text: Option<String> = None;

        for ev in &self.pending_events {
            match ev.kind {
                ControlPlaneEventKind::P0SecurityAlert => {
                    p0_count += 1;
                    severity = TraySeverity::CriticalP0;
                    banner_text = Some(format!("[P0] {}", ev.title));
                }
                ControlPlaneEventKind::NeedsArbitration | ControlPlaneEventKind::Blocked => {
                    if severity < TraySeverity::Warning {
                        severity = TraySeverity::Warning;
                    }
                    if banner_text.is_none() {
                        banner_text = Some(format!("[{}] {}", ev.gate_id, ev.title));
                    }
                }
                ControlPlaneEventKind::PendingLegalSignoff
                | ControlPlaneEventKind::PendingGateSignoff => {
                    pending_signoffs += 1;
                    if severity < TraySeverity::Warning {
                        severity = TraySeverity::Warning;
                    }
                    if banner_text.is_none() {
                        banner_text = Some(format!("[SIGNOFF {}] {}", ev.gate_id, ev.title));
                    }
                }
                ControlPlaneEventKind::EnvelopeUpdated => {}
            }
        }

        let strong_reminder_active = severity != TraySeverity::Normal;
        TrayBadgeState {
            unread_count: self.pending_events.len(),
            p0_count,
            pending_signoffs,
            severity,
            strong_reminder_active,
            banner_text,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn submit_quick_approval(
        &mut self,
        event_id: &str,
        actor_device_id: &str,
        actor_role: RbacRole,
        decision: QuickApprovalDecision,
        snapshot_hash: &str,
        disclaimer_ack: bool,
        keypair: &Ed25519Keypair,
    ) -> Result<QuickApprovalRequest, ProtocolError> {
        authorize_quick_approval(actor_role)?;
        let ev = self
            .pending_events
            .iter()
            .find(|e| e.event_id == event_id)
            .cloned()
            .ok_or_else(|| ProtocolError::AlertNotFound(event_id.to_string()))?;

        let signing_payload = format!(
            "{}|{}|{}|{:?}|{}|{}",
            ev.event_id, ev.envelope_id, ev.gate_id, decision, snapshot_hash, disclaimer_ack
        );
        let sig = keypair.sign(signing_payload.as_bytes());
        self.pending_events.retain(|e| e.event_id != event_id);

        Ok(QuickApprovalRequest {
            event_id: ev.event_id,
            envelope_id: ev.envelope_id,
            gate_id: ev.gate_id,
            actor_device_id: actor_device_id.to_string(),
            actor_role,
            decision,
            disclaimer_ack,
            snapshot_hash: snapshot_hash.to_string(),
            signer_pubkey_b64: keypair.public_key_b64(),
            signature_ed25519_b64: b64_encode(&sig),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ed25519_rfc8032::{b64_decode, verify};

    fn sample_event(id: &str, kind: ControlPlaneEventKind, title: &str) -> ControlPlaneEvent {
        ControlPlaneEvent {
            event_id: id.into(),
            envelope_id: "env-001".into(),
            gate_id: "G1_SPEC_LOCK".into(),
            kind,
            title: title.into(),
            timestamp_utc: "2026-12-20T14:00:00Z".into(),
        }
    }

    #[test]
    fn tray_strong_reminder_transitions_and_quick_approval_rbac() {
        let mut notifier = TrayNotifier::new("http://127.0.0.1:8080");
        assert_eq!(notifier.ws_endpoint(), "ws://127.0.0.1:8080/api/v1/ws/events");
        assert!(!notifier.badge_state().strong_reminder_active);

        notifier.ingest_event(sample_event(
            "evt-legal-1",
            ControlPlaneEventKind::PendingLegalSignoff,
            "privacy-legal-bot signoff required",
        ));
        let st1 = notifier.badge_state();
        assert_eq!(st1.severity, TraySeverity::Warning);
        assert_eq!(st1.pending_signoffs, 1);
        assert!(st1.strong_reminder_active);

        notifier.ingest_event(sample_event(
            "evt-p0-1",
            ControlPlaneEventKind::P0SecurityAlert,
            "Unauthorized egress attempt blocked",
        ));
        let st2 = notifier.badge_state();
        assert_eq!(st2.severity, TraySeverity::CriticalP0);
        assert_eq!(st2.p0_count, 1);
        assert_eq!(st2.unread_count, 2);

        let kp = Ed25519Keypair::from_seed([7u8; 32]);
        assert_eq!(
            notifier.submit_quick_approval(
                "evt-legal-1",
                "dev-field-01",
                RbacRole::FieldOps,
                QuickApprovalDecision::Approve,
                "sha256:aaa",
                true,
                &kp,
            ),
            Err(ProtocolError::ForbiddenQuickApprovalRole(RbacRole::FieldOps))
        );
        assert_eq!(
            notifier.submit_quick_approval(
                "evt-legal-1",
                "dev-auditor-01",
                RbacRole::AuditorReadonly,
                QuickApprovalDecision::Approve,
                "sha256:aaa",
                true,
                &kp,
            ),
            Err(ProtocolError::ForbiddenQuickApprovalRole(
                RbacRole::AuditorReadonly
            ))
        );
        assert_eq!(notifier.badge_state().unread_count, 2);

        let req = notifier
            .submit_quick_approval(
                "evt-legal-1",
                "dev-ceo-01",
                RbacRole::ChairmanCeo,
                QuickApprovalDecision::Approve,
                "sha256:aaa",
                true,
                &kp,
            )
            .expect("CHAIRMAN_CEO quick approval should succeed");
        let sig_bytes: [u8; 64] = b64_decode(&req.signature_ed25519_b64)
            .unwrap()
            .try_into()
            .unwrap();
        let msg = format!(
            "{}|{}|{}|{:?}|{}|{}",
            req.event_id, req.envelope_id, req.gate_id, req.decision, req.snapshot_hash, req.disclaimer_ack
        );
        assert!(verify(&kp.public_key_bytes(), msg.as_bytes(), &sig_bytes));
        assert_eq!(notifier.badge_state().pending_signoffs, 0);

        let _ = notifier.acknowledge("evt-p0-1").unwrap();
        let st3 = notifier.badge_state();
        assert!(!st3.strong_reminder_active);
        assert_eq!(st3.severity, TraySeverity::Normal);
    }
}
