//! Blender-Style Non-Blocking Notification Center & Status-Bar Job Capsules.
//!
//! Eliminates disruptive modal popups for transient status, confirmations, and
//! background progress:
//! - Non-blocking toast queue with bounded visibility, TTL auto-expiration,
//!   sticky `Error` retention until explicitly dismissed, and first-class **Undo** actions.
//! - Status-bar job progress capsules (`StatusBarJobCapsule`) displaying live completion
//!   percentage, honest ETA, and one-click cancellation without locking the UI.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastSeverity {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToastNotification {
    pub id: u64,
    pub severity: ToastSeverity,
    pub message: String,
    pub undo_action_id: Option<String>,
    pub created_ms: u64,
    /// `None` means sticky until explicitly dismissed (default for `Error` severity).
    pub ttl_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusBarJobCapsule {
    pub job_id: String,
    pub label: String,
    pub progress_ratio: f64,
    pub eta_ms: Option<u64>,
    pub cancellable: bool,
}

/// Non-blocking desktop notification & status-bar job manager.
#[derive(Debug, Clone)]
pub struct NotificationCenter {
    max_visible_toasts: usize,
    next_id: u64,
    toasts: Vec<ToastNotification>,
    jobs: BTreeMap<String, StatusBarJobCapsule>,
}

impl Default for NotificationCenter {
    fn default() -> Self {
        Self::new(4)
    }
}

impl NotificationCenter {
    pub fn new(max_visible_toasts: usize) -> Self {
        Self {
            max_visible_toasts: max_visible_toasts.max(1),
            next_id: 1,
            toasts: Vec::new(),
            jobs: BTreeMap::new(),
        }
    }

    /// Enqueues a non-blocking toast. `Error` toasts default to sticky (`ttl_ms = None`);
    /// other severities default to `4_000ms` unless overridden.
    pub fn push_toast(
        &mut self,
        severity: ToastSeverity,
        message: impl Into<String>,
        undo_action_id: Option<String>,
        now_ms: u64,
        ttl_override_ms: Option<u64>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let ttl_ms = match ttl_override_ms {
            Some(v) => Some(v),
            None if severity == ToastSeverity::Error => None,
            None => Some(4_000),
        };
        self.toasts.push(ToastNotification {
            id,
            severity,
            message: message.into(),
            undo_action_id,
            created_ms: now_ms,
            ttl_ms,
        });
        id
    }

    /// Purges expired non-sticky toasts at `now_ms`.
    pub fn tick(&mut self, now_ms: u64) {
        self.toasts.retain(|t| match t.ttl_ms {
            None => true,
            Some(ttl) => now_ms.saturating_sub(t.created_ms) < ttl,
        });
    }

    /// Returns up to `max_visible_toasts` active toasts (most recent first).
    pub fn visible_toasts(&self) -> Vec<&ToastNotification> {
        self.toasts
            .iter()
            .rev()
            .take(self.max_visible_toasts)
            .collect()
    }

    pub fn dismiss_toast(&mut self, toast_id: u64) -> bool {
        let before = self.toasts.len();
        self.toasts.retain(|t| t.id != toast_id);
        self.toasts.len() < before
    }

    /// Triggers the Undo action bound to a toast and dismisses the toast atomically.
    pub fn trigger_undo(&mut self, toast_id: u64) -> Option<String> {
        let pos = self.toasts.iter().position(|t| t.id == toast_id)?;
        let action_id = self.toasts[pos].undo_action_id.clone()?;
        self.toasts.remove(pos);
        Some(action_id)
    }

    /// Inserts or updates a live non-blocking progress capsule in the bottom status bar.
    pub fn upsert_job_capsule(&mut self, capsule: StatusBarJobCapsule) {
        self.jobs.insert(capsule.job_id.clone(), capsule);
    }

    pub fn remove_job_capsule(&mut self, job_id: &str) -> bool {
        self.jobs.remove(job_id).is_some()
    }

    pub fn active_jobs(&self) -> Vec<&StatusBarJobCapsule> {
        self.jobs.values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manages_ttl_expiry_sticky_errors_undo_actions_and_status_bar_capsules() {
        let mut nc = NotificationCenter::new(3);
        let t_info = nc.push_toast(
            ToastSeverity::Success,
            "Closed panel 'Logs'",
            Some("undo-close-logs".into()),
            1_000,
            None,
        );
        let t_err = nc.push_toast(
            ToastSeverity::Error,
            "Serial port /dev/ttyUSB0 disconnected",
            None,
            1_000,
            None,
        );

        // Triggering Undo returns action ID and removes the toast.
        assert_eq!(nc.trigger_undo(t_info).as_deref(), Some("undo-close-logs"));
        assert_eq!(nc.visible_toasts().len(), 1);

        // Advance time well past 4s: Error toast remains sticky until explicitly dismissed.
        nc.tick(20_000);
        assert_eq!(nc.visible_toasts().len(), 1);
        assert_eq!(nc.visible_toasts()[0].id, t_err);
        assert!(nc.dismiss_toast(t_err));
        assert!(nc.visible_toasts().is_empty());

        // Status bar progress capsule lifecycle.
        nc.upsert_job_capsule(StatusBarJobCapsule {
            job_id: "scan-1".into(),
            label: "Polling 24 DLMS registers".into(),
            progress_ratio: 0.5,
            eta_ms: Some(1_200),
            cancellable: true,
        });
        assert_eq!(nc.active_jobs().len(), 1);
        assert!(nc.remove_job_capsule("scan-1"));
        assert!(nc.active_jobs().is_empty());
    }
}
