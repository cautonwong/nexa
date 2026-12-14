//! Compile-time `size_of` memory locks, standardized `DialogSize` presets, and `RetainedBytes`.
//!
//! Inspired by `opencode-rune`'s `docs/memory-and-performance.md` and `scripts/dialog-size.sh`:
//! - Every modal dialog picks one of three canonical presets (`Normal`, `Large`, `XLarge`)
//!   instead of ad-hoc pixel dimensions.
//! - Hot view-model row structs carry 64-bit compile-time `size_of` ceilings so future PRs
//!   cannot silently bloat per-row RAM.
//! - [`RetainedBytes`] accounts for live heap footprint inside Settings and headless telemetry.

use crate::mail_suite::{
    MailAccountView, MailAttachmentView, MailCalendarEventView, MailContactView, MailFolderView,
    MailMemoryStatus, MailMessageView, MailRenderedBlock, MailSuiteViewModel, MailTab,
};
use serde::{Deserialize, Serialize};

/// Canonical dialog size presets (never hardcode ad-hoc modal widths/heights).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DialogSize {
    /// Standard confirmation, rename, or quick input dialog (480 x 368 px).
    Normal,
    /// Settings, connect, or multi-field composer modal (680 x 600 px).
    Large,
    /// Rich inspector, diff, or import/export wizard (880 x 680 px).
    XLarge,
}

impl DialogSize {
    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Normal => (480, 368),
            Self::Large => (680, 600),
            Self::XLarge => (880, 680),
        }
    }

    pub const fn width_px(self) -> u32 {
        self.dimensions().0
    }

    pub const fn height_px(self) -> u32 {
        self.dimensions().1
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal (480×368)",
            Self::Large => "Large (680×600)",
            Self::XLarge => "XLarge (880×680)",
        }
    }
}

// 64-bit compile-time `size_of` locks for hot Mail / Calendar / Contacts view-model structs.
#[cfg(target_pointer_width = "64")]
const _: () = {
    use std::mem::size_of;
    assert!(size_of::<DialogSize>() == 1);
    assert!(size_of::<MailMemoryStatus>() <= 40);
    assert!(size_of::<MailFolderView>() <= 64);
    assert!(size_of::<MailTab>() <= 80);
    assert!(size_of::<MailAttachmentView>() <= 96);
    assert!(size_of::<MailRenderedBlock>() <= 64);
    assert!(size_of::<MailContactView>() <= 192);
    assert!(size_of::<MailAccountView>() <= 224);
    assert!(size_of::<MailCalendarEventView>() <= 224);
    assert!(size_of::<MailMessageView>() <= 480);
};

/// Accounts for approximate heap bytes retained by a live ViewModel structure.
pub trait RetainedBytes {
    fn retained_bytes(&self) -> usize;
}

impl RetainedBytes for String {
    fn retained_bytes(&self) -> usize {
        self.capacity()
    }
}

impl RetainedBytes for MailAttachmentView {
    fn retained_bytes(&self) -> usize {
        self.filename.capacity() + self.content_type.capacity() + self.sha256_short.capacity()
    }
}

impl RetainedBytes for MailRenderedBlock {
    fn retained_bytes(&self) -> usize {
        match self {
            Self::Heading { text, .. }
            | Self::Paragraph { text }
            | Self::Quote { text }
            | Self::ListItem { text }
            | Self::CodeBlock { text } => text.capacity(),
            Self::TableRow { cells, .. } => {
                cells.capacity() * std::mem::size_of::<String>()
                    + cells.iter().map(|c| c.capacity()).sum::<usize>()
            }
            Self::Divider => 0,
            Self::Link { text, href } => text.capacity() + href.capacity(),
            Self::BlockedImage { alt, src, .. } => alt.capacity() + src.capacity(),
        }
    }
}

impl RetainedBytes for MailMessageView {
    fn retained_bytes(&self) -> usize {
        self.thread_id.capacity()
            + self.account_id.capacity()
            + self.account_label.capacity()
            + self.account_color.capacity()
            + self.folder.capacity()
            + self.sender_name.capacity()
            + self.sender_email.capacity()
            + self.avatar_initials.capacity()
            + self.avatar_color.capacity()
            + self.to.capacity()
            + self.subject.capacity()
            + self.date_short.capacity()
            + self.date_full.capacity()
            + self.preview.capacity()
            + self.blocks.capacity() * std::mem::size_of::<MailRenderedBlock>()
            + self.blocks.iter().map(RetainedBytes::retained_bytes).sum::<usize>()
            + self.attachments.capacity() * std::mem::size_of::<MailAttachmentView>()
            + self
                .attachments
                .iter()
                .map(RetainedBytes::retained_bytes)
                .sum::<usize>()
    }
}

impl RetainedBytes for MailSuiteViewModel {
    fn retained_bytes(&self) -> usize {
        let mut total = std::mem::size_of::<Self>();
        total += self.messages.capacity() * std::mem::size_of::<MailMessageView>();
        total += self
            .messages
            .iter()
            .map(RetainedBytes::retained_bytes)
            .sum::<usize>();
        total += self.calendar_events.capacity() * std::mem::size_of::<MailCalendarEventView>();
        total += self.contacts.capacity() * std::mem::size_of::<MailContactView>();
        total += self.accounts.capacity() * std::mem::size_of::<MailAccountView>();
        total += self.folders.capacity() * std::mem::size_of::<MailFolderView>();
        total += self.open_tabs.capacity() * std::mem::size_of::<MailTab>();
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_size_presets_match_canonical_dimensions() {
        assert_eq!(DialogSize::Normal.dimensions(), (480, 368));
        assert_eq!(DialogSize::Large.dimensions(), (680, 600));
        assert_eq!(DialogSize::XLarge.dimensions(), (880, 680));
    }

    #[test]
    fn retained_bytes_reports_nonzero_mail_suite_footprint() {
        let vm = MailSuiteViewModel::default();
        assert!(vm.retained_bytes() >= std::mem::size_of::<MailSuiteViewModel>());
    }
}
