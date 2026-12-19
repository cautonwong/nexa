#![forbid(unsafe_code)]
//! Tier-2 Embeddable Mail Stream & Triage Feature Crate (`features/nexa-feature-mail-view`).
//!
//! Follows Nexa's 4-tier architecture (`plugins/*` -> `features/*` -> `crates/*` -> `apps/*`):
//! - Zero cross-feature dependencies (depends strictly on `nexa-core` and `nexa-view-model`).
//! - Embeddable in `nexa-mail` or any sibling Nexa desktop application (e.g. Mission Control
//!   or Data Studio) to render a virtualized inbox/triage strip without coupling to `apps/*`.

use nexa_view_model::{MailMessageView, MailSuiteViewModel, VirtualList, VirtualViewport};
use serde::{Deserialize, Serialize};

/// Compact summary badge for embedding a mail triage widget inside any Nexa shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailTriageSummary {
    pub total_visible: usize,
    pub unread_count: usize,
    pub starred_count: usize,
    pub trackers_blocked_total: usize,
    pub selected_index: Option<usize>,
}

/// Snapshot of a single virtualized mail stream viewport window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualMailWindow {
    pub viewport: VirtualViewport,
    pub visible_message_ids: Vec<i64>,
    pub summary: MailTriageSummary,
}

/// Reusable, virtualized mail stream controller backed by [`VirtualList`].
#[derive(Debug, Clone)]
pub struct EmbeddableMailStream {
    row_height_px: f32,
    overscan: usize,
    scroll_offset_px: f32,
    selected_index: Option<usize>,
}

impl Default for EmbeddableMailStream {
    fn default() -> Self {
        Self::new(64.0, 4)
    }
}

impl EmbeddableMailStream {
    pub fn new(row_height_px: f32, overscan: usize) -> Self {
        Self {
            row_height_px: if row_height_px.is_finite() && row_height_px > 0.0 {
                row_height_px
            } else {
                64.0
            },
            overscan,
            scroll_offset_px: 0.0,
            selected_index: None,
        }
    }

    pub fn scroll_offset_px(&self) -> f32 {
        self.scroll_offset_px
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected_index
    }

    pub fn set_scroll_offset(&mut self, offset_px: f32, total_items: usize, viewport_height_px: f32) {
        let vl = VirtualList::fixed(total_items, self.row_height_px, self.overscan);
        self.scroll_offset_px = vl.clamp_scroll(offset_px, viewport_height_px);
    }

    /// Moves keyboard selection forward by one row and reveals it in the viewport.
    pub fn select_next(&mut self, total_items: usize, viewport_height_px: f32) -> Option<usize> {
        if total_items == 0 {
            self.selected_index = None;
            return None;
        }
        let next = match self.selected_index {
            Some(idx) => (idx + 1).min(total_items - 1),
            None => 0,
        };
        self.selected_index = Some(next);
        let vl = VirtualList::fixed(total_items, self.row_height_px, self.overscan);
        self.scroll_offset_px =
            vl.scroll_offset_to_reveal(next, self.scroll_offset_px, viewport_height_px);
        Some(next)
    }

    /// Moves keyboard selection backward by one row and reveals it in the viewport.
    pub fn select_prev(&mut self, total_items: usize, viewport_height_px: f32) -> Option<usize> {
        if total_items == 0 {
            self.selected_index = None;
            return None;
        }
        let prev = match self.selected_index {
            Some(idx) => idx.saturating_sub(1).min(total_items - 1),
            None => 0,
        };
        self.selected_index = Some(prev);
        let vl = VirtualList::fixed(total_items, self.row_height_px, self.overscan);
        self.scroll_offset_px =
            vl.scroll_offset_to_reveal(prev, self.scroll_offset_px, viewport_height_px);
        Some(prev)
    }

    /// Computes the virtualized viewport window and triage summary for a live [`MailSuiteViewModel`].
    pub fn window_for_suite(
        &self,
        suite: &MailSuiteViewModel,
        filter_query: &str,
        viewport_height_px: f32,
    ) -> VirtualMailWindow {
        let visible: Vec<&MailMessageView> = suite.visible_messages(filter_query);
        let vl = VirtualList::fixed(visible.len(), self.row_height_px, self.overscan);
        let viewport = vl.visible_range(self.scroll_offset_px, viewport_height_px);
        let visible_message_ids = visible[viewport.start_index..viewport.end_index]
            .iter()
            .map(|m| m.id)
            .collect();

        let mut unread_count = 0usize;
        let mut starred_count = 0usize;
        let mut trackers_blocked_total = 0usize;
        for m in &visible {
            if m.unread {
                unread_count += 1;
            }
            if m.starred {
                starred_count += 1;
            }
            trackers_blocked_total = trackers_blocked_total.saturating_add(m.blocked_trackers);
        }

        VirtualMailWindow {
            viewport,
            visible_message_ids,
            summary: MailTriageSummary {
                total_visible: visible.len(),
                unread_count,
                starred_count,
                trackers_blocked_total,
                selected_index: self.selected_index.filter(|&i| i < visible.len()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_view_model::MailSuiteViewModel;

    fn sample_msg(id: i64, unread: bool, starred: bool, trackers: usize) -> MailMessageView {
        MailMessageView {
            id,
            thread_id: format!("thr-{id}"),
            account_id: "work".into(),
            account_label: "Work".into(),
            account_color: "#B45309".into(),
            folder: "INBOX".into(),
            sender_name: format!("Sender {id}"),
            sender_email: format!("s{id}@example.com"),
            avatar_initials: "SX".into(),
            avatar_color: "#B45309".into(),
            to: "me@example.com".into(),
            subject: format!("Message #{id}"),
            date_short: "12:00".into(),
            date_full: "2026-12-13 12:00".into(),
            preview: "Snippet".into(),
            unread,
            starred,
            blocked_trackers: trackers,
            stripped_scripts: 0,
            images_loaded_once: false,
            openpgp_signed: false,
            blocks: Vec::new(),
            attachments: Vec::new(),
        }
    }

    #[test]
    fn embeddable_mail_stream_virtualizes_large_inbox_and_tracks_selection() {
        let mut suite = MailSuiteViewModel::default();
        suite.thread_mode = false;
        suite.selected_folder = "INBOX".into();
        for i in 1..=2_000 {
            suite
                .messages
                .push(sample_msg(i, i % 2 == 0, i % 10 == 0, if i % 5 == 0 { 1 } else { 0 }));
        }

        let mut stream = EmbeddableMailStream::new(64.0, 2);
        let win = stream.window_for_suite(&suite, "", 320.0);
        assert_eq!(win.summary.total_visible, 2_000);
        assert_eq!(win.summary.unread_count, 1_000);
        assert_eq!(win.summary.starred_count, 200);
        assert_eq!(win.summary.trackers_blocked_total, 400);
        // 320 / 64 = 5 visible rows + 2 overscan = 7 rendered rows out of 2,000.
        assert_eq!(win.viewport.start_index, 0);
        assert_eq!(win.viewport.end_index, 7);
        assert_eq!(win.visible_message_ids, vec![1, 2, 3, 4, 5, 6, 7]);

        for _ in 0..10 {
            stream.select_next(2_000, 320.0);
        }
        assert_eq!(stream.selected_index(), Some(9));
        assert!(stream.scroll_offset_px() >= 320.0);
        let win2 = stream.window_for_suite(&suite, "", 320.0);
        assert!(win2.visible_message_ids.contains(&10));
    }
}
