//! GPUI Standalone (2026-12) runtime guardrails for `zed-industries/gpui` desktop issues:
//!
//! - `gpui#274`: Editable text field accessibility value + UTF-8-safe selection range state.
//! - `gpui#270`: Nested scroll cross-axis delta isolation preventing outer-list scroll bleed.
//! - `gpui#261`: Cross-platform clipboard `ExternalPaths` / X11 `text/uri-list` RFC 2483 codec.
//! - `gpui#13`: Render-surface / texture-atlas memory watermark budget & trim policy.

use std::path::{Component, PathBuf};

use serde::{Deserialize, Serialize};

/// UTF-8 byte-offset selection range for editable accessibility text nodes (`gpui#274`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TextSelectionRange {
    pub anchor: usize,
    pub focus: usize,
}

/// Accessibility state exposed for editable text fields (`gpui#274`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditableTextA11yState {
    pub node_id: String,
    pub value: String,
    pub selection: TextSelectionRange,
    pub read_only: bool,
}

impl EditableTextA11yState {
    pub fn new(node_id: impl Into<String>, value: impl Into<String>, read_only: bool) -> Self {
        let value = value.into();
        let len = value.len();
        Self {
            node_id: node_id.into(),
            value,
            selection: TextSelectionRange {
                anchor: len,
                focus: len,
            },
            read_only,
        }
    }

    /// Updates the selection range, snapping both endpoints to valid UTF-8 character boundaries.
    pub fn set_selection(&mut self, anchor: usize, focus: usize) {
        self.selection = TextSelectionRange {
            anchor: snap_to_char_boundary(&self.value, anchor),
            focus: snap_to_char_boundary(&self.value, focus),
        };
    }

    /// Returns the currently selected UTF-8 slice, if non-empty.
    pub fn selected_text(&self) -> &str {
        let lo = self.selection.anchor.min(self.selection.focus);
        let hi = self.selection.anchor.max(self.selection.focus);
        self.value.get(lo..hi).unwrap_or("")
    }
}

fn snap_to_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// 2D scroll wheel / trackpad delta (`gpui#270`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScrollDelta {
    pub dx: f32,
    pub dy: f32,
}

/// Primary scroll orientation of a container (`gpui#270`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollAxis {
    Vertical,
    Horizontal,
}

/// Isolates nested scroll deltas (`gpui#270`): when an inner scrollable element already
/// consumed scroll motion, suppresses cross-axis leakage onto the outer list.
pub fn isolate_nested_scroll_delta(
    incoming: ScrollDelta,
    inner_consumed_axis: Option<ScrollAxis>,
    outer_axis: ScrollAxis,
) -> ScrollDelta {
    if inner_consumed_axis.is_some() {
        return ScrollDelta { dx: 0.0, dy: 0.0 };
    }
    match outer_axis {
        ScrollAxis::Vertical => ScrollDelta {
            dx: 0.0,
            dy: incoming.dy,
        },
        ScrollAxis::Horizontal => ScrollDelta {
            dx: incoming.dx,
            dy: 0.0,
        },
    }
}

/// Encodes local filesystem paths into RFC 2483 `text/uri-list` (`file://...`) for clipboard
/// interoperability across X11, Wayland, macOS, and Windows (`gpui#261`).
pub fn encode_clipboard_uri_list(paths: &[PathBuf]) -> String {
    let mut lines = Vec::with_capacity(paths.len());
    for p in paths {
        let raw = p.to_string_lossy().replace('\\', "/");
        let prefix = if raw.starts_with('/') {
            "file://"
        } else {
            "file:///"
        };
        let mut encoded = String::from(prefix);
        for b in raw.as_bytes() {
            match *b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                    encoded.push(*b as char);
                }
                other => {
                    use std::fmt::Write;
                    let _ = write!(&mut encoded, "%{other:02X}");
                }
            }
        }
        lines.push(encoded);
    }
    lines.join("\r\n")
}

/// Decodes an RFC 2483 `text/uri-list` clipboard payload into sanitized local [`PathBuf`]s,
/// ignoring comment lines (`#`), non-`file://` schemes, and any `..` traversal segments (`gpui#261`).
pub fn decode_clipboard_uri_list(uri_list: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in uri_list.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("file://") else {
            continue;
        };
        let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
        let decoded = percent_decode(path_part);
        // Strip leading `/` before Windows drive letters like `/C:/foo`.
        let normalized = if decoded.len() >= 3
            && decoded.as_bytes()[0] == b'/'
            && decoded.as_bytes()[1].is_ascii_alphabetic()
            && decoded.as_bytes()[2] == b':'
        {
            &decoded[1..]
        } else {
            decoded.as_str()
        };
        let candidate = PathBuf::from(normalized);
        if candidate
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            continue;
        }
        if !normalized.is_empty() {
            out.push(candidate);
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Texture-atlas / GPU render-surface memory budget (`gpui#13`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtlasMemoryBudget {
    pub soft_limit_mb: u64,
    pub hard_limit_mb: u64,
}

impl Default for AtlasMemoryBudget {
    fn default() -> Self {
        Self {
            soft_limit_mb: 64,
            hard_limit_mb: 128,
        }
    }
}

/// Action recommended by the render-surface memory watermark guard (`gpui#13`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtlasMemoryAction {
    Keep,
    EvictUnusedGlyphs,
    RebuildCompactAtlas,
}

/// Evaluates current GPU texture-atlas memory against configured soft/hard watermarks (`gpui#13`).
pub fn evaluate_atlas_memory_budget(
    current_mb: u64,
    budget: &AtlasMemoryBudget,
) -> AtlasMemoryAction {
    if current_mb >= budget.hard_limit_mb {
        AtlasMemoryAction::RebuildCompactAtlas
    } else if current_mb >= budget.soft_limit_mb {
        AtlasMemoryAction::EvictUnusedGlyphs
    } else {
        AtlasMemoryAction::Keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpui_274_a11y_editable_text_selection_snaps_utf8_boundaries() {
        let mut st = EditableTextA11yState::new("mail-search", "表计220V告警", false);
        // Byte index 1 falls mid-character inside '表' (3 bytes) -> snaps down to 0.
        st.set_selection(1, 6);
        assert_eq!(st.selection.anchor, 0);
        assert_eq!(st.selected_text(), "表计");
    }

    #[test]
    fn gpui_270_nested_scroll_blocks_cross_axis_bleed() {
        let raw = ScrollDelta { dx: 12.0, dy: -40.0 };
        let blocked = isolate_nested_scroll_delta(raw, Some(ScrollAxis::Horizontal), ScrollAxis::Vertical);
        assert_eq!(blocked, ScrollDelta { dx: 0.0, dy: 0.0 });
        let outer = isolate_nested_scroll_delta(raw, None, ScrollAxis::Vertical);
        assert_eq!(outer, ScrollDelta { dx: 0.0, dy: -40.0 });
    }

    #[test]
    fn gpui_261_clipboard_uri_list_roundtrip_and_traversal_rejection() {
        let encoded = encode_clipboard_uri_list(&[PathBuf::from("/tmp/my meter.pcapng")]);
        assert_eq!(encoded, "file:///tmp/my%20meter.pcapng");
        let decoded = decode_clipboard_uri_list(&format!(
            "# comment\r\n{encoded}\r\nfile:///tmp/../etc/passwd\r\nhttps://evil.example/a\r\n"
        ));
        assert_eq!(decoded, vec![PathBuf::from("/tmp/my meter.pcapng")]);
    }

    #[test]
    fn gpui_13_atlas_memory_budget_escalates_cleanly() {
        let budget = AtlasMemoryBudget::default();
        assert_eq!(evaluate_atlas_memory_budget(32, &budget), AtlasMemoryAction::Keep);
        assert_eq!(evaluate_atlas_memory_budget(72, &budget), AtlasMemoryAction::EvictUnusedGlyphs);
        assert_eq!(evaluate_atlas_memory_budget(140, &budget), AtlasMemoryAction::RebuildCompactAtlas);
    }
}
