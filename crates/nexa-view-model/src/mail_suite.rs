//! Pure zero-GPU ViewModel for Nexa Mail — faithful Flectar Mail UI & UX state machine.
//!
//! Models browser-style persistent tabs, 4-zone native desktop layout (App Rail +
//! Profile/Folder Sidebar + Conversation-Threaded Message List + Zero-WebView Native HTML
//! Reading Pane with Privacy Shield Banner), Calendar week grid, Contacts directory,
//! Composer with Undo-Send & OpenPGP toggles, and Settings.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MailSurface {
    #[default]
    Mail,
    Calendar,
    Contacts,
    Compose,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MailLayoutMode {
    #[default]
    Full,
    Minimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailTab {
    pub id: String,
    pub title: String,
    pub surface: MailSurface,
    pub message_id: Option<i64>,
    pub closable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailAccountView {
    pub id: String,
    pub label: String,
    pub profile_group: String,
    pub email: String,
    pub color_hex: String,
    pub imap_host: String,
    pub smtp_host: String,
    pub unread_count: usize,
    #[serde(default)]
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailFolderView {
    pub id: String,
    pub label: String,
    pub badge_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MailRenderedBlock {
    Heading { level: u8, text: String },
    Paragraph { text: String },
    Quote { text: String },
    ListItem { text: String },
    Link { text: String, href: String },
    BlockedImage {
        alt: String,
        src: String,
        is_tracker: bool,
    },
    CodeBlock { text: String },
    TableRow { cells: Vec<String>, is_header: bool },
    Divider,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailAttachmentView {
    pub filename: String,
    pub content_type: String,
    pub size_bytes: usize,
    pub sha256_short: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailMessageView {
    pub id: i64,
    pub thread_id: String,
    pub account_id: String,
    pub account_label: String,
    pub account_color: String,
    pub folder: String,
    pub sender_name: String,
    pub sender_email: String,
    pub avatar_initials: String,
    pub avatar_color: String,
    pub to: String,
    pub subject: String,
    pub date_short: String,
    pub date_full: String,
    pub preview: String,
    pub unread: bool,
    pub starred: bool,
    pub blocked_trackers: usize,
    pub stripped_scripts: usize,
    pub images_loaded_once: bool,
    pub openpgp_signed: bool,
    pub blocks: Vec<MailRenderedBlock>,
    pub attachments: Vec<MailAttachmentView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailCalendarEventView {
    pub uid: String,
    pub title: String,
    /// 0 = Mon .. 6 = Sun
    pub day_index: usize,
    pub date_label: String,
    pub time_range: String,
    pub location: String,
    pub account_id: String,
    pub account_color: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailContactView {
    pub full_name: String,
    pub initials: String,
    pub avatar_color: String,
    pub email: String,
    pub phone: String,
    pub org: String,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailComposerDraft {
    pub from_account_id: String,
    pub to: String,
    pub subject: String,
    pub body: String,
    pub reply_to_id: Option<i64>,
    pub undo_send_delay_secs: u8,
    pub openpgp_sign: bool,
    pub plain_text_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MailMemoryStatus {
    pub cache_cap_kib: u32,
    pub tray_trimmed: bool,
    pub wal_checkpoint_busy: i64,
    pub total_messages: usize,
    pub total_accounts: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MailSuiteViewModel {
    pub active_surface: MailSurface,
    pub open_tabs: Vec<MailTab>,
    pub active_tab_id: String,
    pub layout_mode: MailLayoutMode,
    pub thread_mode: bool,
    pub reader_mode: bool,
    pub unread_only: bool,
    pub selected_folder: String,
    pub selected_account_id: Option<String>,
    pub accounts: Vec<MailAccountView>,
    pub folders: Vec<MailFolderView>,
    pub messages: Vec<MailMessageView>,
    pub selected_message_id: Option<i64>,
    pub calendar_events: Vec<MailCalendarEventView>,
    pub selected_event_uid: Option<String>,
    pub contacts: Vec<MailContactView>,
    pub selected_contact_email: Option<String>,
    pub composer: Option<MailComposerDraft>,
    pub trusted_senders: BTreeSet<String>,
    pub memory_status: MailMemoryStatus,
    pub last_toast: Option<String>,
    #[serde(default)]
    pub corners_rounded: bool,
    #[serde(default)]
    pub gpg_status: String,
    #[serde(default)]
    pub db_backup_info: Option<String>,
    #[serde(default)]
    pub oauth2_status: String,
}

impl MailSuiteViewModel {
    /// Returns visible messages for the current folder, account filter, unread filter,
    /// search query, and conversation-threading mode.
    pub fn visible_messages(&self, filter_query: &str) -> Vec<&MailMessageView> {
        let q = filter_query.trim().to_ascii_lowercase();
        let mut out: Vec<&MailMessageView> = Vec::new();
        let mut seen_threads: BTreeSet<&str> = BTreeSet::new();

        for msg in &self.messages {
            let folder_match = match self.selected_folder.as_str() {
                "STARRED" => msg.starred && msg.folder != "TRASH",
                "ALL" => msg.folder != "TRASH",
                f => msg.folder.eq_ignore_ascii_case(f),
            };
            if !folder_match {
                continue;
            }
            if let Some(ref acct) = self.selected_account_id {
                if &msg.account_id != acct {
                    continue;
                }
            }
            if self.unread_only && !msg.unread {
                continue;
            }
            if !q.is_empty() {
                let hay = format!(
                    "{} {} {} {} {}",
                    msg.sender_name, msg.sender_email, msg.subject, msg.preview, msg.account_label
                )
                .to_ascii_lowercase();
                if !hay.contains(&q) {
                    continue;
                }
            }
            if self.thread_mode && !seen_threads.insert(msg.thread_id.as_str()) {
                continue;
            }
            out.push(msg);
        }
        out
    }

    pub fn thread_count(&self, thread_id: &str) -> usize {
        self.messages
            .iter()
            .filter(|m| m.thread_id == thread_id && m.folder != "TRASH")
            .count()
    }

    pub fn thread_messages(&self, thread_id: &str) -> Vec<&MailMessageView> {
        self.messages
            .iter()
            .filter(|m| m.thread_id == thread_id && m.folder != "TRASH")
            .collect()
    }

    pub fn selected_message(&self) -> Option<&MailMessageView> {
        if let Some(id) = self.selected_message_id {
            if let Some(m) = self.messages.iter().find(|m| m.id == id) {
                return Some(m);
            }
        }
        self.visible_messages("").into_iter().next()
    }

    pub fn is_sender_trusted(&self, sender_email: &str) -> bool {
        self.trusted_senders
            .contains(&sender_email.to_ascii_lowercase())
    }

    pub fn recompute_counts(&mut self) {
        for acct in &mut self.accounts {
            acct.unread_count = self
                .messages
                .iter()
                .filter(|m| m.account_id == acct.id && m.unread && m.folder == "INBOX")
                .count();
        }
        for folder in &mut self.folders {
            folder.badge_count = match folder.id.as_str() {
                "INBOX" => self
                    .messages
                    .iter()
                    .filter(|m| m.folder == "INBOX" && m.unread)
                    .count(),
                "STARRED" => self
                    .messages
                    .iter()
                    .filter(|m| m.starred && m.folder != "TRASH")
                    .count(),
                id => self
                    .messages
                    .iter()
                    .filter(|m| m.folder.eq_ignore_ascii_case(id))
                    .count(),
            };
        }
        self.memory_status.total_messages = self.messages.len();
        self.memory_status.total_accounts = self.accounts.len();
    }

    /// Applies an interactive UI action ID (`mail:...`) and returns a status toast.
    pub fn apply_action(&mut self, action_id: &str) -> Result<String, String> {
        let toast = match action_id {
            "mail:surface:mail" => {
                self.active_surface = MailSurface::Mail;
                self.active_tab_id = "tab-inbox".into();
                "Switched to Mail".into()
            }
            "mail:surface:calendar" => {
                self.active_surface = MailSurface::Calendar;
                self.ensure_tab("tab-calendar", "Calendar", MailSurface::Calendar, None, true);
                "Switched to Calendar".into()
            }
            "mail:surface:contacts" => {
                self.active_surface = MailSurface::Contacts;
                self.ensure_tab("tab-contacts", "Contacts", MailSurface::Contacts, None, true);
                "Switched to Contacts".into()
            }
            "mail:surface:settings" => {
                self.active_surface = MailSurface::Settings;
                self.ensure_tab("tab-settings", "Settings", MailSurface::Settings, None, true);
                "Opened Settings".into()
            }
            "mail:toggle-layout" => {
                self.layout_mode = match self.layout_mode {
                    MailLayoutMode::Full => MailLayoutMode::Minimal,
                    MailLayoutMode::Minimal => MailLayoutMode::Full,
                };
                format!("Layout set to {:?}", self.layout_mode)
            }
            "mail:toggle-threads" => {
                self.thread_mode = !self.thread_mode;
                if self.thread_mode {
                    "Conversation threading enabled".into()
                } else {
                    "Showing individual messages".into()
                }
            }
            "mail:toggle-unread" => {
                self.unread_only = !self.unread_only;
                if self.unread_only {
                    "Filtered to unread messages".into()
                } else {
                    "Showing all messages".into()
                }
            }
            "mail:toggle-reader" => {
                self.reader_mode = !self.reader_mode;
                if self.reader_mode {
                    "Reader mode enabled (clean typography)".into()
                } else {
                    "Standard native HTML view enabled".into()
                }
            }
            "mail:account:all" => {
                self.selected_account_id = None;
                self.active_surface = MailSurface::Mail;
                "Showing Unified Inbox (all accounts)".into()
            }
            "mail:compose" => {
                let default_acct = self
                    .selected_account_id
                    .clone()
                    .or_else(|| self.accounts.first().map(|a| a.id.clone()))
                    .unwrap_or_else(|| "work".into());
                self.composer = Some(MailComposerDraft {
                    from_account_id: default_acct,
                    to: String::new(),
                    subject: String::new(),
                    body: String::new(),
                    reply_to_id: None,
                    undo_send_delay_secs: 5,
                    openpgp_sign: true,
                    plain_text_only: false,
                });
                self.active_surface = MailSurface::Compose;
                self.ensure_tab("tab-compose", "New Message", MailSurface::Compose, None, true);
                "Opened native composer (5s Undo Send · OpenPGP ready)".into()
            }
            "mail:reply" => {
                if let Some(m) = self.selected_message().cloned() {
                    let subj = if m.subject.starts_with("Re:") {
                        m.subject.clone()
                    } else {
                        format!("Re: {}", m.subject)
                    };
                    self.composer = Some(MailComposerDraft {
                        from_account_id: m.account_id.clone(),
                        to: m.sender_email.clone(),
                        subject: subj.clone(),
                        body: format!("\n\n> On {}, {} wrote:\n> {}", m.date_short, m.sender_name, m.preview),
                        reply_to_id: Some(m.id),
                        undo_send_delay_secs: 5,
                        openpgp_sign: true,
                        plain_text_only: false,
                    });
                    self.active_surface = MailSurface::Compose;
                    self.ensure_tab("tab-compose", &subj, MailSurface::Compose, Some(m.id), true);
                    format!("Replying to {}", m.sender_name)
                } else {
                    return Err("No message selected to reply".into());
                }
            }
            "mail:reply-all" => {
                if let Some(m) = self.selected_message().cloned() {
                    let subj = if m.subject.starts_with("Re:") {
                        m.subject.clone()
                    } else {
                        format!("Re: {}", m.subject)
                    };
                    let sig = self
                        .accounts
                        .iter()
                        .find(|a| a.id == m.account_id)
                        .map(|a| a.signature.clone())
                        .unwrap_or_default();
                    let body = if sig.is_empty() {
                        format!("\n\n> On {}, {} wrote:
> {}", m.date_short, m.sender_name, m.preview)
                    } else {
                        format!("\n\n-- 
{sig}

> On {}, {} wrote:
> {}", m.date_short, m.sender_name, m.preview)
                    };
                    self.composer = Some(MailComposerDraft {
                        from_account_id: m.account_id.clone(),
                        to: format!("{}, {}", m.sender_email, m.to),
                        subject: subj.clone(),
                        body,
                        reply_to_id: Some(m.id),
                        undo_send_delay_secs: 5,
                        openpgp_sign: true,
                        plain_text_only: false,
                    });
                    self.active_surface = MailSurface::Compose;
                    self.ensure_tab("tab-compose", &subj, MailSurface::Compose, Some(m.id), true);
                    format!("Replying all to {}", m.sender_name)
                } else {
                    return Err("No message selected".into());
                }
            }
            "mail:forward" => {
                if let Some(m) = self.selected_message().cloned() {
                    let subj = if m.subject.starts_with("Fwd:") {
                        m.subject.clone()
                    } else {
                        format!("Fwd: {}", m.subject)
                    };
                    let sig = self
                        .accounts
                        .iter()
                        .find(|a| a.id == m.account_id)
                        .map(|a| a.signature.clone())
                        .unwrap_or_default();
                    let body = format!(
                        "

-- 
{sig}

---------- Forwarded message ----------
From: {} <{}>
Date: {}
Subject: {}

{}",
                        m.sender_name, m.sender_email, m.date_full, m.subject, m.preview
                    );
                    self.composer = Some(MailComposerDraft {
                        from_account_id: m.account_id.clone(),
                        to: String::new(),
                        subject: subj.clone(),
                        body,
                        reply_to_id: Some(m.id),
                        undo_send_delay_secs: 5,
                        openpgp_sign: true,
                        plain_text_only: false,
                    });
                    self.active_surface = MailSurface::Compose;
                    self.ensure_tab("tab-compose", &subj, MailSurface::Compose, Some(m.id), true);
                    format!("Forwarding '{}'", m.subject)
                } else {
                    return Err("No message selected".into());
                }
            }
            "mail:toggle-read-selected" => {
                if let Some(id) = self.selected_message().map(|m| m.id) {
                    return self.apply_action(&format!("mail:toggle-read:{id}"));
                }
                return Err("No message selected".into());
            }
            "mail:toggle-corners" => {
                self.corners_rounded = !self.corners_rounded;
                format!(
                    "UI corners set to {}",
                    if self.corners_rounded { "Rounded" } else { "Compact Square" }
                )
            }
            "mail:backup-db" => {
                self.db_backup_info = Some("Verified SQLite snapshot saved".into());
                "Saved verified offline SQLite backup snapshot".into()
            }
            "mail:oauth2:gmail" => {
                self.oauth2_status = "Gmail PKCE S256 loopback listener armed".into();
                "Armed Gmail OAuth2 PKCE loopback flow".into()
            }
            "mail:oauth2:outlook" => {
                self.oauth2_status = "Outlook PKCE S256 loopback listener armed".into();
                "Armed Outlook OAuth2 PKCE loopback flow".into()
            }
            "mail:compose:toggle-pgp" => {
                if let Some(ref mut draft) = self.composer {
                    draft.openpgp_sign = !draft.openpgp_sign;
                    format!(
                        "OpenPGP/MIME signing {}",
                        if draft.openpgp_sign { "ON" } else { "OFF" }
                    )
                } else {
                    return Err("Composer not open".into());
                }
            }
            "mail:compose:toggle-plain" => {
                if let Some(ref mut draft) = self.composer {
                    draft.plain_text_only = !draft.plain_text_only;
                    format!(
                        "Composer mode: {}",
                        if draft.plain_text_only {
                            "Plain Text"
                        } else {
                            "Rich Native"
                        }
                    )
                } else {
                    return Err("Composer not open".into());
                }
            }
            "mail:compose:cycle-undo" => {
                if let Some(ref mut draft) = self.composer {
                    draft.undo_send_delay_secs = match draft.undo_send_delay_secs {
                        0 => 5,
                        5 => 10,
                        10 => 30,
                        _ => 0,
                    };
                    format!("Undo Send delay set to {}s", draft.undo_send_delay_secs)
                } else {
                    return Err("Composer not open".into());
                }
            }
            "mail:compose:send" => {
                if let Some(draft) = self.composer.take() {
                    let next_id = self.messages.iter().map(|m| m.id).max().unwrap_or(0) + 1;
                    let acct = self
                        .accounts
                        .iter()
                        .find(|a| a.id == draft.from_account_id)
                        .cloned();
                    let (acct_label, acct_color, acct_email) = acct
                        .map(|a| (a.label, a.color_hex, a.email))
                        .unwrap_or_else(|| ("Work".into(), "#2563EB".into(), "me@nexa.local".into()));
                    let subj = if draft.subject.trim().is_empty() {
                        "(No Subject)".into()
                    } else {
                        draft.subject.clone()
                    };
                    let body_text = if draft.body.trim().is_empty() {
                        "Sent via Nexa Mail native Rust composer.".into()
                    } else {
                        draft.body.clone()
                    };
                    self.messages.insert(
                        0,
                        MailMessageView {
                            id: next_id,
                            thread_id: format!("thread-sent-{next_id}"),
                            account_id: draft.from_account_id,
                            account_label: acct_label,
                            account_color: acct_color.clone(),
                            folder: "SENT".into(),
                            sender_name: "Me".into(),
                            sender_email: acct_email,
                            avatar_initials: "ME".into(),
                            avatar_color: acct_color,
                            to: if draft.to.is_empty() {
                                "recipient@example.com".into()
                            } else {
                                draft.to
                            },
                            subject: subj.clone(),
                            date_short: "Just now".into(),
                            date_full: "Just now · Queued with Undo Send".into(),
                            preview: body_text.chars().take(90).collect(),
                            unread: false,
                            starred: false,
                            blocked_trackers: 0,
                            stripped_scripts: 0,
                            images_loaded_once: false,
                            openpgp_signed: draft.openpgp_sign,
                            blocks: vec![MailRenderedBlock::Paragraph { text: body_text }],
                            attachments: Vec::new(),
                        },
                    );
                    self.close_tab("tab-compose");
                    self.active_surface = MailSurface::Mail;
                    self.recompute_counts();
                    format!(
                        "Queued \"{}\" (Undo Send {}s window)",
                        subj, draft.undo_send_delay_secs
                    )
                } else {
                    return Err("No active draft to send".into());
                }
            }
            "mail:compose:discard" => {
                self.composer = None;
                self.close_tab("tab-compose");
                self.active_surface = MailSurface::Mail;
                "Draft discarded".into()
            }
            "mail:nav:next" | "mail:nav:prev" | "mail:nav:first" | "mail:nav:last" => {
                let ids: Vec<i64> = self.visible_messages("").iter().map(|m| m.id).collect();
                if ids.is_empty() {
                    "No messages to navigate".into()
                } else {
                    let cur = self
                        .selected_message_id
                        .and_then(|id| ids.iter().position(|&x| x == id))
                        .unwrap_or(0);
                    let next_idx = match action_id {
                        "mail:nav:next" => (cur + 1).min(ids.len() - 1),
                        "mail:nav:prev" => cur.saturating_sub(1),
                        "mail:nav:first" => 0,
                        _ => ids.len() - 1,
                    };
                    let target_id = ids[next_idx];
                    self.selected_message_id = Some(target_id);
                    self.active_surface = MailSurface::Mail;
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == target_id) {
                        m.unread = false;
                    }
                    self.recompute_counts();
                    format!("Selected message #{target_id}")
                }
            }
            "mail:star-selected" => {
                if let Some(id) = self.selected_message().map(|m| m.id) {
                    return self.apply_action(&format!("mail:star:{id}"));
                }
                return Err("No message selected".into());
            }
            "mail:archive-selected" => {
                if let Some(id) = self.selected_message().map(|m| m.id) {
                    return self.apply_action(&format!("mail:archive:{id}"));
                }
                return Err("No message selected".into());
            }
            "mail:delete-selected" => {
                if let Some(id) = self.selected_message().map(|m| m.id) {
                    return self.apply_action(&format!("mail:delete:{id}"));
                }
                return Err("No message selected".into());
            }
            "mail:cal:quick-add" => {
                let n = self.calendar_events.len() + 1;
                let uid = format!("nexa-ev-quick-{n}");
                self.calendar_events.push(MailCalendarEventView {
                    uid: uid.clone(),
                    title: format!("Quick Sync #{n}"),
                    day_index: (n - 1) % 7,
                    date_label: "20261216".into(),
                    time_range: "14:00 – 14:30".into(),
                    location: "Local Calendar".into(),
                    account_id: "work".into(),
                    account_color: "#2563EB".into(),
                    description: "Created inline in Nexa Mail Calendar (stored offline).".into(),
                });
                self.selected_event_uid = Some(uid);
                "Added new offline calendar event".into()
            }
            "mail:contact:quick-add" => {
                let n = self.contacts.len() + 1;
                let email = format!("contact{n}@nexa-systems.io");
                self.contacts.push(MailContactView {
                    full_name: format!("New Contact #{n}"),
                    initials: format!("C{n}"),
                    avatar_color: "#8B5CF6".into(),
                    email: email.clone(),
                    phone: "+1-555-0100".into(),
                    org: "Nexa Directory".into(),
                    notes: "Added inline via Nexa Mail Contacts.".into(),
                });
                self.selected_contact_email = Some(email);
                "Added new local vCard contact".into()
            }
            "mail:tray-trim" => {
                self.memory_status.tray_trimmed = true;
                "Tray RAM trim executed (PRAGMA shrink_memory · 1024 KiB cap)".into()
            }
            _ => {
                if let Some(folder) = action_id.strip_prefix("mail:folder:") {
                    self.selected_folder = folder.to_ascii_uppercase();
                    self.active_surface = MailSurface::Mail;
                    self.active_tab_id = "tab-inbox".into();
                    let first_id = self.visible_messages("").first().map(|m| m.id);
                    self.selected_message_id = first_id;
                    format!("Opened folder {}", self.selected_folder)
                } else if let Some(acct_id) = action_id.strip_prefix("mail:account:") {
                    self.selected_account_id = Some(acct_id.to_string());
                    self.active_surface = MailSurface::Mail;
                    let first_id = self.visible_messages("").first().map(|m| m.id);
                    self.selected_message_id = first_id;
                    format!("Filtered to account {acct_id}")
                } else if let Some(id_str) = action_id.strip_prefix("mail:select:") {
                    let id: i64 = id_str.parse().map_err(|_| "Invalid message id".to_string())?;
                    self.selected_message_id = Some(id);
                    self.active_surface = MailSurface::Mail;
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == id) {
                        m.unread = false;
                    }
                    self.recompute_counts();
                    format!("Opened message #{id}")
                } else if let Some(id_str) = action_id.strip_prefix("mail:star:") {
                    let id: i64 = id_str.parse().map_err(|_| "Invalid message id".to_string())?;
                    let starred = if let Some(m) = self.messages.iter_mut().find(|m| m.id == id) {
                        m.starred = !m.starred;
                        m.starred
                    } else {
                        return Err("Message not found".into());
                    };
                    self.recompute_counts();
                    if starred {
                        format!("Starred message #{id}")
                    } else {
                        format!("Unstarred message #{id}")
                    }
                } else if let Some(id_str) = action_id.strip_prefix("mail:archive:") {
                    let id: i64 = id_str.parse().map_err(|_| "Invalid message id".to_string())?;
                    self.move_message_to_folder(id, "ARCHIVE");
                    format!("Archived message #{id}")
                } else if let Some(id_str) = action_id.strip_prefix("mail:toggle-read:") {
                    let id: i64 = id_str.parse().map_err(|_| "Invalid message id".to_string())?;
                    let now_unread = if let Some(m) = self.messages.iter_mut().find(|m| m.id == id) {
                        m.unread = !m.unread;
                        m.unread
                    } else {
                        return Err("Message not found".into());
                    };
                    self.recompute_counts();
                    if now_unread {
                        format!("Marked message #{id} as unread")
                    } else {
                        format!("Marked message #{id} as read")
                    }
                } else if let Some(id_str) = action_id.strip_prefix("mail:snooze:") {
                    let id: i64 = id_str.parse().map_err(|_| "Invalid message id".to_string())?;
                    self.move_message_to_folder(id, "SNOOZED");
                    format!("Snoozed message #{id} until tomorrow 09:00")
                } else if let Some(id_str) = action_id.strip_prefix("mail:delete:") {
                    let id: i64 = id_str.parse().map_err(|_| "Invalid message id".to_string())?;
                    self.move_message_to_folder(id, "TRASH");
                    format!("Moved message #{id} to Trash")
                } else if let Some(id_str) = action_id.strip_prefix("mail:load-images:") {
                    let id: i64 = id_str.parse().map_err(|_| "Invalid message id".to_string())?;
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == id) {
                        m.images_loaded_once = true;
                    }
                    format!("Allowed remote images once for message #{id}")
                } else if let Some(sender) = action_id.strip_prefix("mail:trust-sender:") {
                    self.trusted_senders.insert(sender.to_ascii_lowercase());
                    format!("Trusted sender {sender} for remote images")
                } else if let Some(id_str) = action_id.strip_prefix("mail:tab-open:") {
                    let id: i64 = id_str.parse().map_err(|_| "Invalid message id".to_string())?;
                    if let Some(m) = self.messages.iter().find(|m| m.id == id).cloned() {
                        let tab_id = format!("tab-msg-{id}");
                        let short: String = m.subject.chars().take(22).collect();
                        self.ensure_tab(&tab_id, &short, MailSurface::Mail, Some(id), true);
                        self.selected_message_id = Some(id);
                        self.active_surface = MailSurface::Mail;
                        format!("Opened \"{short}\" in tab")
                    } else {
                        return Err("Message not found".into());
                    }
                } else if let Some(tab_id) = action_id.strip_prefix("mail:tab-switch:") {
                    if let Some(tab) = self.open_tabs.iter().find(|t| t.id == tab_id).cloned() {
                        self.active_tab_id = tab.id;
                        self.active_surface = tab.surface;
                        if let Some(mid) = tab.message_id {
                            self.selected_message_id = Some(mid);
                        }
                        format!("Switched to tab {}", tab.title)
                    } else {
                        return Err("Tab not found".into());
                    }
                } else if let Some(tab_id) = action_id.strip_prefix("mail:tab-close:") {
                    self.close_tab(tab_id);
                    format!("Closed tab {tab_id}")
                } else if let Some(uid) = action_id.strip_prefix("mail:cal-select:") {
                    self.selected_event_uid = Some(uid.to_string());
                    self.active_surface = MailSurface::Calendar;
                    format!("Selected event {uid}")
                } else if let Some(email) = action_id.strip_prefix("mail:contact-select:") {
                    self.selected_contact_email = Some(email.to_string());
                    self.active_surface = MailSurface::Contacts;
                    format!("Selected contact {email}")
                } else if let Some(email) = action_id.strip_prefix("mail:contact-mail:") {
                    let default_acct = self
                        .accounts
                        .first()
                        .map(|a| a.id.clone())
                        .unwrap_or_else(|| "work".into());
                    self.composer = Some(MailComposerDraft {
                        from_account_id: default_acct,
                        to: email.to_string(),
                        subject: String::new(),
                        body: String::new(),
                        reply_to_id: None,
                        undo_send_delay_secs: 5,
                        openpgp_sign: true,
                        plain_text_only: false,
                    });
                    self.active_surface = MailSurface::Compose;
                    self.ensure_tab("tab-compose", &format!("To: {email}"), MailSurface::Compose, None, true);
                    format!("Composing email to {email}")
                } else {
                    return Err(format!("Unknown mail action: {action_id}"));
                }
            }
        };
        self.last_toast = Some(toast.clone());
        Ok(toast)
    }

    fn ensure_tab(
        &mut self,
        id: &str,
        title: &str,
        surface: MailSurface,
        message_id: Option<i64>,
        closable: bool,
    ) {
        if !self.open_tabs.iter().any(|t| t.id == id) {
            self.open_tabs.push(MailTab {
                id: id.to_string(),
                title: title.to_string(),
                surface,
                message_id,
                closable,
            });
        }
        self.active_tab_id = id.to_string();
    }

    fn move_message_to_folder(&mut self, id: i64, target_folder: &str) {
        let was_selected = self.selected_message_id == Some(id);
        let prev_pos = if was_selected {
            self.visible_messages("")
                .iter()
                .position(|m| m.id == id)
        } else {
            None
        };
        if let Some(m) = self.messages.iter_mut().find(|m| m.id == id) {
            m.folder = target_folder.into();
            m.unread = false;
        }
        if was_selected {
            let visible_after: Vec<i64> = self.visible_messages("").iter().map(|m| m.id).collect();
            self.selected_message_id = if visible_after.is_empty() {
                None
            } else if let Some(pos) = prev_pos {
                visible_after.get(pos).or_else(|| visible_after.last()).copied()
            } else {
                visible_after.first().copied()
            };
        }
        self.recompute_counts();
    }

    fn close_tab(&mut self, tab_id: &str) {
        if let Some(pos) = self
            .open_tabs
            .iter()
            .position(|t| t.id == tab_id && t.closable)
        {
            self.open_tabs.remove(pos);
            if self.active_tab_id == tab_id {
                if let Some(fallback) = self.open_tabs.first() {
                    self.active_tab_id = fallback.id.clone();
                    self.active_surface = fallback.surface;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_vm() -> MailSuiteViewModel {
        let mut vm = MailSuiteViewModel {
            active_surface: MailSurface::Mail,
            open_tabs: vec![MailTab {
                id: "tab-inbox".into(),
                title: "Unified Inbox".into(),
                surface: MailSurface::Mail,
                message_id: None,
                closable: false,
            }],
            active_tab_id: "tab-inbox".into(),
            layout_mode: MailLayoutMode::Full,
            thread_mode: true,
            reader_mode: false,
            unread_only: false,
            selected_folder: "INBOX".into(),
            selected_account_id: None,
            accounts: vec![MailAccountView {
                id: "work".into(),
                label: "Work".into(),
                profile_group: "Work".into(),
                email: "lead@nexa.io".into(),
                color_hex: "#2563EB".into(),
                imap_host: "imap.gmail.com:993".into(),
                smtp_host: "smtp.gmail.com:465".into(),
                unread_count: 2,
                signature: "Sent from Nexa Mail".into(),
            }],
            folders: vec![
                MailFolderView { id: "INBOX".into(), label: "Unified Inbox".into(), badge_count: 2 },
                MailFolderView { id: "STARRED".into(), label: "Starred".into(), badge_count: 0 },
                MailFolderView { id: "ARCHIVE".into(), label: "Archive".into(), badge_count: 0 },
            ],
            messages: vec![
                MailMessageView {
                    id: 1,
                    thread_id: "t1".into(),
                    account_id: "work".into(),
                    account_label: "Work".into(),
                    account_color: "#2563EB".into(),
                    folder: "INBOX".into(),
                    sender_name: "Alice".into(),
                    sender_email: "alice@nexa.io".into(),
                    avatar_initials: "AC".into(),
                    avatar_color: "#2563EB".into(),
                    to: "lead@nexa.io".into(),
                    subject: "Release CI Green".into(),
                    date_short: "17:10".into(),
                    date_full: "Sun, 13 Dec 2026".into(),
                    preview: "All targets passed".into(),
                    unread: true,
                    starred: false,
                    blocked_trackers: 1,
                    stripped_scripts: 1,
                    images_loaded_once: false,
                    openpgp_signed: true,
                    blocks: vec![MailRenderedBlock::Paragraph { text: "Body".into() }],
                    attachments: Vec::new(),
                },
                MailMessageView {
                    id: 2,
                    thread_id: "t1".into(),
                    account_id: "work".into(),
                    account_label: "Work".into(),
                    account_color: "#2563EB".into(),
                    folder: "INBOX".into(),
                    sender_name: "Bob".into(),
                    sender_email: "bob@nexa.io".into(),
                    avatar_initials: "BK".into(),
                    avatar_color: "#10B981".into(),
                    to: "lead@nexa.io".into(),
                    subject: "Re: Release CI Green".into(),
                    date_short: "17:15".into(),
                    date_full: "Sun, 13 Dec 2026".into(),
                    preview: "Verified Windows build".into(),
                    unread: true,
                    starred: false,
                    blocked_trackers: 0,
                    stripped_scripts: 0,
                    images_loaded_once: false,
                    openpgp_signed: false,
                    blocks: vec![MailRenderedBlock::Paragraph { text: "Reply".into() }],
                    attachments: Vec::new(),
                },
            ],
            selected_message_id: Some(1),
            ..Default::default()
        };
        vm.recompute_counts();
        vm
    }

    #[test]
    fn threading_privacy_tabs_and_composer_transitions_work_cleanly() {
        let mut vm = sample_vm();
        assert_eq!(vm.visible_messages("").len(), 1);
        assert_eq!(vm.thread_count("t1"), 2);

        assert!(vm.apply_action("mail:toggle-threads").is_ok());
        assert_eq!(vm.visible_messages("").len(), 2);

        assert!(vm.apply_action("mail:star:1").is_ok());
        assert!(vm.apply_action("mail:trust-sender:alice@nexa.io").is_ok());
        assert!(vm.is_sender_trusted("ALICE@NEXA.IO"));

        assert!(vm.apply_action("mail:tab-open:1").is_ok());
        assert_eq!(vm.open_tabs.len(), 2);

        assert!(vm.apply_action("mail:compose").is_ok());
        assert_eq!(vm.active_surface, MailSurface::Compose);
        assert!(vm.apply_action("mail:compose:send").is_ok());
        assert_eq!(vm.active_surface, MailSurface::Mail);
        assert_eq!(vm.messages.len(), 3);

        assert!(vm.apply_action("mail:nav:next").is_ok());
        assert!(vm.apply_action("mail:nav:first").is_ok());
        assert!(vm.apply_action("mail:cal:quick-add").is_ok());
        assert_eq!(vm.calendar_events.len(), 1);
        assert!(vm.apply_action("mail:contact:quick-add").is_ok());
        assert_eq!(vm.contacts.len(), 1);
    }
}
