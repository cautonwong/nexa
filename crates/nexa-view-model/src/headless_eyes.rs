//! Headless Agent Eyes: live UI element tree (`--tree`), deterministic offscreen SVG
//! snapshot (`--snap`), and microsecond startup marks (`--launch-marks`).
//!
//! Inspired by `anomalyco/rune` and `opencode-rune`: any AI agent or CI job can inspect
//! the live UI hierarchy and render visual snapshots without a GPU, X11, or Chromium.

use crate::layout_guards::RetainedBytes;
use crate::mail_suite::{MailRenderedBlock, MailSuiteViewModel};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::time::Instant;

/// Structured UI node dumped by `--tree` for headless agent / QA inspection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiTreeNode {
    pub role: String,
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<UiTreeNode>,
}

impl UiTreeNode {
    pub fn new(id: impl Into<String>, role: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            id: id.into(),
            label: label.into(),
            action: None,
            state: None,
            children: Vec::new(),
        }
    }

    pub fn with_action(mut self, action: impl Into<String>) -> Self {
        self.action = Some(action.into());
        self
    }

    pub fn with_state(mut self, state: impl Into<String>) -> Self {
        self.state = Some(state.into());
        self
    }

    pub fn with_child(mut self, child: UiTreeNode) -> Self {
        self.children.push(child);
        self
    }
}

/// Microsecond-resolution startup milestone recorder (`--launch-marks`).
#[derive(Debug, Clone)]
pub struct LaunchMarks {
    origin: Instant,
    marks: Vec<(String, u128)>,
}

impl Default for LaunchMarks {
    fn default() -> Self {
        Self::start()
    }
}

impl LaunchMarks {
    pub fn start() -> Self {
        Self {
            origin: Instant::now(),
            marks: vec![("launch.main".into(), 0)],
        }
    }

    pub fn mark(&mut self, name: impl Into<String>) {
        let us = self.origin.elapsed().as_micros();
        self.marks.push((name.into(), us));
    }

    pub fn format_lines(&self) -> String {
        let mut out = String::new();
        for (name, us) in &self.marks {
            let _ = writeln!(out, "{name}={us}us");
        }
        out
    }

    pub fn entries(&self) -> &[(String, u128)] {
        &self.marks
    }
}

/// Dumps the live [`MailSuiteViewModel`] into a deterministic, inspectable [`UiTreeNode`] tree.
pub fn dump_mail_tree(vm: &MailSuiteViewModel) -> UiTreeNode {
    let tab_nodes: Vec<UiTreeNode> = vm
        .open_tabs
        .iter()
        .map(|t| UiTreeNode {
            role: "tab".into(),
            id: format!("tab:{}", t.id),
            label: t.title.clone(),
            action: Some(format!("mail:tab:{}", t.id)),
            state: Some(if t.id == vm.active_tab_id {
                "active".into()
            } else {
                "idle".into()
            }),
            children: vec![],
        })
        .collect();

    let folder_nodes: Vec<UiTreeNode> = vm
        .folders
        .iter()
        .map(|f| UiTreeNode {
            role: "folder".into(),
            id: format!("folder:{}", f.id),
            label: format!("{} ({})", f.label, f.badge_count),
            action: Some(format!("mail:folder:{}", f.id)),
            state: Some(if f.id == vm.selected_folder {
                "selected".into()
            } else {
                "idle".into()
            }),
            children: vec![],
        })
        .collect();

    let visible = vm.visible_messages("");
    let message_nodes: Vec<UiTreeNode> = visible
        .iter()
        .map(|m| UiTreeNode {
            role: "message-row".into(),
            id: format!("msg:{}", m.id),
            label: format!("{} — {}", m.sender_name, m.subject),
            action: Some(format!("mail:select:{}", m.id)),
            state: Some(format!(
                "{}|{}",
                if Some(m.id) == vm.selected_message_id {
                    "selected"
                } else {
                    "idle"
                },
                if m.unread { "unread" } else { "read" }
            )),
            children: vec![],
        })
        .collect();

    let selected = vm.selected_message();
    let block_nodes: Vec<UiTreeNode> = selected
        .map(|msg| {
            msg.blocks
                .iter()
                .enumerate()
                .map(|(idx, b)| {
                    let (role, label) = match b {
                        MailRenderedBlock::Heading { text, .. } => ("heading", text.clone()),
                        MailRenderedBlock::Paragraph { text } => ("paragraph", text.clone()),
                        MailRenderedBlock::Quote { text } => ("blockquote", text.clone()),
                        MailRenderedBlock::ListItem { text } => ("list-item", text.clone()),
                        MailRenderedBlock::CodeBlock { text } => ("code-block", text.clone()),
                        MailRenderedBlock::TableRow { cells, is_header } => (
                            if *is_header {
                                "table-header"
                            } else {
                                "table-row"
                            },
                            cells.join(" | "),
                        ),
                        MailRenderedBlock::Divider => ("hr", "---".into()),
                        MailRenderedBlock::Link { text, href } => {
                            ("link", format!("{text} ({href})"))
                        }
                        MailRenderedBlock::BlockedImage { alt, src, .. } => {
                            ("blocked-image", format!("{alt} [{src}]"))
                        }
                    };
                    UiTreeNode {
                        role: role.into(),
                        id: format!("block:{idx}"),
                        label,
                        action: None,
                        state: None,
                        children: vec![],
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let selected_id_str = vm
        .selected_message_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| "0".into());

    let toolbar = UiTreeNode {
        role: "toolbar".into(),
        id: "reading-toolbar".into(),
        label: "Reading Pane Actions".into(),
        action: None,
        state: None,
        children: vec![
            UiTreeNode {
                role: "button".into(),
                id: "btn:reply".into(),
                label: "Reply".into(),
                action: Some("mail:reply".into()),
                state: None,
                children: vec![],
            },
            UiTreeNode {
                role: "button".into(),
                id: "btn:reply-all".into(),
                label: "Reply All".into(),
                action: Some("mail:reply-all".into()),
                state: None,
                children: vec![],
            },
            UiTreeNode {
                role: "button".into(),
                id: "btn:forward".into(),
                label: "Forward".into(),
                action: Some("mail:forward".into()),
                state: None,
                children: vec![],
            },
            UiTreeNode {
                role: "button".into(),
                id: "btn:toggle-read".into(),
                label: "Mark Read / Unread".into(),
                action: Some("mail:toggle-read-selected".into()),
                state: None,
                children: vec![],
            },
            UiTreeNode {
                role: "button".into(),
                id: "btn:snooze".into(),
                label: "Snooze".into(),
                action: Some(format!("mail:snooze:{selected_id_str}")),
                state: None,
                children: vec![],
            },
            UiTreeNode {
                role: "button".into(),
                id: "btn:tray-trim".into(),
                label: "Trim to Tray".into(),
                action: Some("mail:tray-trim".into()),
                state: None,
                children: vec![],
            },
        ],
    };

    UiTreeNode {
        role: "window".into(),
        id: "nexa-mail".into(),
        label: format!(
            "Nexa Mail ({:?} · retained={}B)",
            vm.active_surface,
            vm.retained_bytes()
        ),
        action: None,
        state: Some(format!(
            "layout={:?}|corners={}",
            vm.layout_mode,
            if vm.corners_rounded {
                "rounded"
            } else {
                "square"
            }
        )),
        children: vec![
            UiTreeNode {
                role: "tab-bar".into(),
                id: "tabs".into(),
                label: "Persistent Tabs".into(),
                action: None,
                state: None,
                children: tab_nodes,
            },
            UiTreeNode {
                role: "sidebar".into(),
                id: "folders".into(),
                label: "Mail Folders".into(),
                action: None,
                state: None,
                children: folder_nodes,
            },
            UiTreeNode {
                role: "message-list".into(),
                id: "messages".into(),
                label: format!("Messages ({})", message_nodes.len()),
                action: None,
                state: None,
                children: message_nodes,
            },
            UiTreeNode {
                role: "reading-pane".into(),
                id: "reading".into(),
                label: selected
                    .map(|m| m.subject.clone())
                    .unwrap_or_else(|| "(No message selected)".into()),
                action: None,
                state: Some(format!(
                    "blocked_trackers={}",
                    selected.map(|m| m.blocked_trackers).unwrap_or(0)
                )),
                children: vec![
                    toolbar,
                    UiTreeNode {
                        role: "html-content".into(),
                        id: "rendered-blocks".into(),
                        label: format!("Native Blocks ({})", block_nodes.len()),
                        action: None,
                        state: None,
                        children: block_nodes,
                    },
                ],
            },
        ],
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}

/// Renders a deterministic 1280x800 offscreen vector SVG snapshot of [`MailSuiteViewModel`].
pub fn render_mail_svg_snapshot(vm: &MailSuiteViewModel) -> String {
    let r = if vm.corners_rounded { 8 } else { 0 };
    let mut svg = String::with_capacity(4096);
    svg.push_str(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="800" viewBox="0 0 1280 800">
<rect width="1280" height="800" fill="#0f1117"/>
<rect x="0" y="0" width="1280" height="36" fill="#161922"/>
<rect x="0" y="36" width="56" height="736" fill="#131620"/>
<rect x="56" y="36" width="204" height="736" fill="#171b26"/>
<rect x="260" y="36" width="340" height="736" fill="#12151e"/>
<rect x="600" y="36" width="680" height="736" fill="#0f1117"/>
<rect x="0" y="772" width="1280" height="28" fill="#161922"/>
"##,
    );

    for (i, tab) in vm.open_tabs.iter().take(6).enumerate() {
        let x = 16 + i * 168;
        let fill = if tab.id == vm.active_tab_id {
            "#252c3d"
        } else {
            "#1a1f2c"
        };
        let _ = writeln!(
            svg,
            r##"<rect x="{x}" y="6" width="156" height="24" rx="{r}" fill="{fill}"/>
<text x="{}" y="22" fill="#e6edf3" font-family="sans-serif" font-size="12">{}</text>"##,
            x + 10,
            xml_escape(&truncate_chars(&tab.title, 18))
        );
    }

    for (i, f) in vm.folders.iter().take(12).enumerate() {
        let y = 58 + i * 32;
        if f.id == vm.selected_folder {
            let _ = writeln!(
                svg,
                r##"<rect x="64" y="{}" width="188" height="26" rx="{r}" fill="#23304a"/>"##,
                y - 16
            );
        }
        let _ = writeln!(
            svg,
            r##"<text x="76" y="{y}" fill="#cdd6f4" font-family="sans-serif" font-size="12">{}</text>
<text x="236" y="{y}" text-anchor="end" fill="#89b4fa" font-family="monospace" font-size="11">{}</text>"##,
            xml_escape(&f.label),
            f.badge_count
        );
    }

    let visible = vm.visible_messages("");
    for (i, m) in visible.iter().take(10).enumerate() {
        let y = 52 + i * 68;
        let fill = if Some(m.id) == vm.selected_message_id {
            "#1f293d"
        } else {
            "#161a24"
        };
        let _ = writeln!(
            svg,
            r##"<rect x="268" y="{y}" width="324" height="60" rx="{r}" fill="{fill}"/>
<text x="282" y="{}" fill="#ffffff" font-family="sans-serif" font-size="12" font-weight="{}">{}</text>
<text x="282" y="{}" fill="#a6adc8" font-family="sans-serif" font-size="11">{}</text>"##,
            y + 22,
            if m.unread { "bold" } else { "normal" },
            xml_escape(&truncate_chars(&m.sender_name, 26)),
            y + 42,
            xml_escape(&truncate_chars(&m.subject, 36)),
        );
    }

    if let Some(msg) = vm.selected_message() {
        let _ = writeln!(
            svg,
            r##"<text x="624" y="72" fill="#ffffff" font-family="sans-serif" font-size="18" font-weight="bold">{}</text>
<text x="624" y="96" fill="#9399b2" font-family="sans-serif" font-size="12">{} &lt;{}&gt;</text>"##,
            xml_escape(&truncate_chars(&msg.subject, 58)),
            xml_escape(&truncate_chars(&msg.sender_name, 28)),
            xml_escape(&truncate_chars(&msg.sender_email, 36)),
        );

        let mut cursor_y = 116;
        let trusted = vm.is_sender_trusted(&msg.sender_email);
        if msg.blocked_trackers > 0 && !msg.images_loaded_once && !trusted {
            let _ = writeln!(
                svg,
                r##"<rect x="624" y="{cursor_y}" width="632" height="32" rx="{r}" fill="#3b2f13" stroke="#f9e2af"/>
<text x="638" y="{}" fill="#f9e2af" font-family="sans-serif" font-size="12">Privacy Shield: blocked {} remote tracking image(s) · Load Once · Trust Sender</text>"##,
                cursor_y + 20,
                msg.blocked_trackers
            );
            cursor_y += 46;
        }

        for block in msg.blocks.iter().take(18) {
            if cursor_y > 740 {
                break;
            }
            match block {
                MailRenderedBlock::Heading { text, .. } => {
                    let _ = writeln!(
                        svg,
                        r##"<text x="624" y="{cursor_y}" fill="#89b4fa" font-family="sans-serif" font-size="14" font-weight="bold">{}</text>"##,
                        xml_escape(&truncate_chars(text, 72))
                    );
                    cursor_y += 24;
                }
                MailRenderedBlock::TableRow { cells, is_header } => {
                    let bg = if *is_header { "#232a3b" } else { "#181d29" };
                    let _ = writeln!(
                        svg,
                        r##"<rect x="624" y="{}" width="632" height="24" fill="{bg}"/>
<text x="634" y="{}" fill="#e6edf3" font-family="monospace" font-size="11">{}</text>"##,
                        cursor_y - 14,
                        cursor_y + 2,
                        xml_escape(&truncate_chars(&cells.join("   |   "), 76))
                    );
                    cursor_y += 26;
                }
                MailRenderedBlock::CodeBlock { text } => {
                    let _ = writeln!(
                        svg,
                        r##"<rect x="624" y="{}" width="632" height="28" rx="{r}" fill="#11141c" stroke="#313244"/>
<text x="634" y="{}" fill="#a6e3a1" font-family="monospace" font-size="11">{}</text>"##,
                        cursor_y - 14,
                        cursor_y + 4,
                        xml_escape(&truncate_chars(text, 76))
                    );
                    cursor_y += 34;
                }
                MailRenderedBlock::Divider => {
                    let _ = writeln!(
                        svg,
                        r##"<line x1="624" y1="{cursor_y}" x2="1256" y2="{cursor_y}" stroke="#313244" stroke-width="1"/>"##
                    );
                    cursor_y += 16;
                }
                MailRenderedBlock::Paragraph { text }
                | MailRenderedBlock::Quote { text }
                | MailRenderedBlock::ListItem { text } => {
                    let _ = writeln!(
                        svg,
                        r##"<text x="624" y="{cursor_y}" fill="#cdd6f4" font-family="sans-serif" font-size="12">{}</text>"##,
                        xml_escape(&truncate_chars(text, 84))
                    );
                    cursor_y += 22;
                }
                MailRenderedBlock::Link { text, .. } => {
                    let _ = writeln!(
                        svg,
                        r##"<text x="624" y="{cursor_y}" fill="#89dceb" font-family="sans-serif" font-size="12">{}</text>"##,
                        xml_escape(&truncate_chars(text, 72))
                    );
                    cursor_y += 22;
                }
                MailRenderedBlock::BlockedImage { alt, src, .. } => {
                    let _ = writeln!(
                        svg,
                        r##"<text x="624" y="{cursor_y}" fill="#f9e2af" font-family="monospace" font-size="11">[Blocked image: {} @ {}]</text>"##,
                        xml_escape(&truncate_chars(alt, 40)),
                        xml_escape(&truncate_chars(src, 28))
                    );
                    cursor_y += 22;
                }
            }
        }
    }

    let toast = vm.last_toast.as_deref().unwrap_or("Ready");
    let _ = writeln!(
        svg,
        r##"<text x="16" y="790" fill="#a6adc8" font-family="monospace" font-size="11">Nexa Mail Headless Snapshot · surface={:?} · retained={} B · {}</text>
</svg>"##,
        vm.active_surface,
        vm.retained_bytes(),
        xml_escape(&truncate_chars(toast, 64))
    );
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_eyes_dumps_tree_svg_and_launch_marks() {
        let mut marks = LaunchMarks::start();
        let vm = MailSuiteViewModel::default();
        marks.mark("launch.state_ready");
        let tree = dump_mail_tree(&vm);
        assert_eq!(tree.id, "nexa-mail");
        assert!(tree.children.len() >= 4);

        let svg = render_mail_svg_snapshot(&vm);
        assert!(svg.starts_with("<svg "));
        assert!(svg.contains("</svg>"));
        assert!(marks.format_lines().contains("launch.state_ready="));
    }
}
