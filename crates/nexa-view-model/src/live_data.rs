//! Real live application data binding & interactive action dispatch for GPUI desktop shells (v15.0).
//!
//! Connects real Rust domain engines (PCAP/ELF/HEX paging, SQLite queries,
//! DL/T645 & Modbus & DLMS polling, LTTB waveform decimation, MCP 2026-07-28 approvals)
//! bidirectionally to the GPUI 120 FPS interface with live row selection, contextual
//! inspector, status-bar job capsules, and non-blocking undo toasts.

use std::sync::Arc;

use nexa_core::InspectorCardData;
use serde::{Deserialize, Serialize};

use crate::domain_views::{HexDisasmLinkView, MultiChannelOscilloscope};
use crate::inspector::ContextualInspectorModel;
use crate::mail_suite::MailSuiteViewModel;
use crate::notifications::StatusBarJobCapsule;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveDataRow {
    pub key: String,
    pub label: String,
    pub value: String,
    pub tag: Option<String>,
    pub highlight: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveChartPoint {
    pub label: String,
    pub value: f64,
}

/// Interactive button exposed in the live workspace action bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveActionSpec {
    pub id: String,
    pub label: String,
    pub primary: bool,
}

/// Callback invoked when a user clicks an interactive button in the GPUI live view.
pub type LiveActionHandler =
    Arc<dyn Fn(&str, &mut LiveShellData) -> Result<String, String> + Send + Sync>;

/// Real-time domain data rendered by `NexaShellRoot` in place of static placeholders.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveShellData {
    pub header_subtitle: String,
    pub status_badge: String,
    pub tab_titles: Vec<String>,
    pub actions: Vec<LiveActionSpec>,
    pub filter_query: String,
    pub chart_title: Option<String>,
    pub chart_badge: Option<String>,
    #[serde(default)]
    pub waveform_summary: Option<String>,
    #[serde(default)]
    pub oscilloscope: Option<MultiChannelOscilloscope>,
    #[serde(default)]
    pub hex_disasm_link: Option<HexDisasmLinkView>,
    #[serde(default)]
    pub mail_suite: Option<MailSuiteViewModel>,
    pub chart_points: Vec<LiveChartPoint>,
    pub rows: Vec<LiveDataRow>,
    pub selected_row: Option<usize>,
    #[serde(default)]
    pub contextual_inspector: Option<ContextualInspectorModel>,
    #[serde(default)]
    pub active_job: Option<StatusBarJobCapsule>,
    #[serde(default)]
    pub undo_action_id: Option<String>,
    #[serde(default)]
    pub connection_target: String,
    #[serde(default)]
    pub auto_poll_action_id: Option<String>,
    #[serde(default)]
    pub pending_approval_prompt: Option<(String, String, String, u64)>,
    pub inspector_cards: Vec<InspectorCardData>,
    pub bottom_log_lines: Vec<String>,
}

impl LiveShellData {
    pub fn is_populated(&self) -> bool {
        !self.rows.is_empty() || !self.inspector_cards.is_empty() || !self.chart_points.is_empty() || self.mail_suite.is_some()
    }

    /// Case-insensitive live row filter across `key`, `label`, `value`, and `tag`.
    pub fn filtered_rows(&self) -> Vec<(usize, &LiveDataRow)> {
        let q = self.filter_query.trim().to_ascii_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                if q.is_empty() {
                    return true;
                }
                r.key.to_ascii_lowercase().contains(&q)
                    || r.label.to_ascii_lowercase().contains(&q)
                    || r.value.to_ascii_lowercase().contains(&q)
                    || r.tag
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
            })
            .collect()
    }

    /// Sorts `self.rows` by key, label, or natural numeric-first value ordering (e.g. `220.4 V` < `1280.0 V`).
    pub fn sort_rows_by(&mut self, field: LiveSortField, ascending: bool) {
        let selected_key = self
            .selected_row
            .and_then(|idx| self.rows.get(idx))
            .map(|r| (r.key.clone(), r.label.clone(), r.value.clone()));
        self.rows.sort_by(|a, b| {
            let ord = match field {
                LiveSortField::Key => a.key.cmp(&b.key),
                LiveSortField::Label => a
                    .label
                    .to_ascii_lowercase()
                    .cmp(&b.label.to_ascii_lowercase()),
                LiveSortField::ValueNumericOrText => {
                    match (leading_number(&a.value), leading_number(&b.value)) {
                        (Some(na), Some(nb)) => na.total_cmp(&nb),
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        (None, None) => a.value.cmp(&b.value),
                    }
                }
            };
            if ascending { ord } else { ord.reverse() }
        });
        if self.selected_row.is_some() {
            self.selected_row = selected_key.and_then(|(k, l, v)| {
                self.rows
                    .iter()
                    .position(|r| r.key == k && r.label == l && r.value == v)
            });
        }
    }

    /// Case-insensitive fuzzy lookup of a toolbar action by ID or label for command-palette routing.
    pub fn find_action_by_query(&self, query: &str) -> Option<&LiveActionSpec> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return None;
        }
        self.actions.iter().find(|a| {
            a.id.to_ascii_lowercase().contains(&q) || a.label.to_ascii_lowercase().contains(&q)
        })
    }

    /// Computes an O(1) virtualized viewport slice (plus overscan) when unfiltered, or exact filtered window when a query is active.
    pub fn virtual_window(
        &self,
        scroll_row: usize,
        viewport_rows: usize,
        overscan: usize,
    ) -> VirtualWindowSlice<'_> {
        let q = self.filter_query.trim();
        if q.is_empty() {
            let total = self.rows.len();
            if total == 0 || viewport_rows == 0 {
                return VirtualWindowSlice {
                    total_filtered: total,
                    start_idx: 0,
                    end_idx: 0,
                    rows: Vec::new(),
                };
            }
            let clamped_scroll = scroll_row.min(total.saturating_sub(1));
            let start = clamped_scroll.saturating_sub(overscan);
            let end = clamped_scroll
                .saturating_add(viewport_rows)
                .saturating_add(overscan)
                .min(total);
            let rows = self.rows[start..end]
                .iter()
                .enumerate()
                .map(|(offset, r)| (start + offset, r))
                .collect();
            VirtualWindowSlice {
                total_filtered: total,
                start_idx: start,
                end_idx: end,
                rows,
            }
        } else {
            let filtered = self.filtered_rows();
            let total = filtered.len();
            if total == 0 || viewport_rows == 0 {
                return VirtualWindowSlice {
                    total_filtered: total,
                    start_idx: 0,
                    end_idx: 0,
                    rows: Vec::new(),
                };
            }
            let clamped_scroll = scroll_row.min(total.saturating_sub(1));
            let start = clamped_scroll.saturating_sub(overscan);
            let end = clamped_scroll
                .saturating_add(viewport_rows)
                .saturating_add(overscan)
                .min(total);
            VirtualWindowSlice {
                total_filtered: total,
                start_idx: start,
                end_idx: end,
                rows: filtered[start..end].to_vec(),
            }
        }
    }

    /// Returns a structured Inspector card summarizing the currently selected row.
    pub fn selected_row_card(&self) -> Option<InspectorCardData> {
        let idx = self.selected_row?;
        let row = self.rows.get(idx)?;
        Some(InspectorCardData {
            id: "selected-row".into(),
            title: "SELECTED RECORD".into(),
            badge: row.tag.clone().unwrap_or_else(|| format!("#{idx}")),
            priority: 1000,
            rows: vec![
                ("Key".into(), row.key.clone()),
                ("Label".into(), row.label.clone()),
                ("Value".into(), row.value.clone()),
            ],
        })
    }
}

/// Virtualized visible viewport slice for large GPUI tables (100k+ rows without O(N) UI allocation).
#[derive(Debug, Clone)]
pub struct VirtualWindowSlice<'a> {
    pub total_filtered: usize,
    pub start_idx: usize,
    pub end_idx: usize,
    pub rows: Vec<(usize, &'a LiveDataRow)>,
}

/// Column selector for sorting live data rows in GPUI tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveSortField {
    Key,
    Label,
    ValueNumericOrText,
}

fn leading_number(s: &str) -> Option<f64> {
    let token = s.split_whitespace().next()?;
    token.parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_shell_data_filters_rows_and_builds_selected_row_inspector_card() {
        let mut data = LiveShellData {
            rows: vec![
                LiveDataRow {
                    key: "0x0004".into(),
                    label: "CFG_MODE".into(),
                    value: "0x00FF".into(),
                    tag: Some("MODIFIED".into()),
                    highlight: true,
                },
                LiveDataRow {
                    key: "0x0201".into(),
                    label: "DI_VOLT_A".into(),
                    value: "220.4 V".into(),
                    tag: Some("DLT645".into()),
                    highlight: false,
                },
            ],
            selected_row: Some(1),
            ..Default::default()
        };

        assert_eq!(data.filtered_rows().len(), 2);
        data.filter_query = "volt".into();
        let filtered = data.filtered_rows();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].0, 1);

        let card = data.selected_row_card().unwrap();
        assert_eq!(card.badge, "DLT645");
        assert_eq!(card.rows[0].1, "0x0201");
    }

    #[test]
    fn sorts_rows_with_numeric_first_ordering_and_matches_toolbar_actions() {
        let mut data = LiveShellData {
            rows: vec![
                LiveDataRow {
                    key: "B".into(),
                    label: "High".into(),
                    value: "1000.5 V".into(),
                    tag: None,
                    highlight: false,
                },
                LiveDataRow {
                    key: "A".into(),
                    label: "Low".into(),
                    value: "220.4 V".into(),
                    tag: None,
                    highlight: false,
                },
                LiveDataRow {
                    key: "C".into(),
                    label: "Mid".into(),
                    value: "480.0 V".into(),
                    tag: None,
                    highlight: false,
                },
            ],
            actions: vec![
                LiveActionSpec {
                    id: "export-csv".into(),
                    label: "Export RFC-4180 CSV".into(),
                    primary: true,
                },
                LiveActionSpec {
                    id: "vacuum-backup".into(),
                    label: "Online SQLite Backup".into(),
                    primary: false,
                },
            ],
            ..Default::default()
        };

        data.sort_rows_by(LiveSortField::ValueNumericOrText, true);
        assert_eq!(data.rows[0].key, "A");
        assert_eq!(data.rows[1].key, "C");
        assert_eq!(data.rows[2].key, "B");

        data.sort_rows_by(LiveSortField::ValueNumericOrText, false);
        assert_eq!(data.rows[0].key, "B");

        let act = data.find_action_by_query("backup").unwrap();
        assert_eq!(act.id, "vacuum-backup");
        assert!(data.find_action_by_query("nonexistent").is_none());
    }

    #[test]
    fn virtual_window_slices_100k_rows_in_constant_viewport_bounds() {
        let rows: Vec<LiveDataRow> = (0..100_000usize)
            .map(|i| LiveDataRow {
                key: format!("0x{i:06X}"),
                label: "SAMPLE".into(),
                value: format!("{i}"),
                tag: None,
                highlight: false,
            })
            .collect();
        let data = LiveShellData {
            rows,
            ..Default::default()
        };
        let win = data.virtual_window(50_000, 30, 5);
        assert_eq!(win.total_filtered, 100_000);
        assert_eq!(win.start_idx, 49_995);
        assert_eq!(win.end_idx, 50_035);
        assert_eq!(win.rows.len(), 40);
        assert_eq!(win.rows[0].0, 49_995);
        assert_eq!(win.rows[0].1.key, "0x00C34B");
    }

    #[test]
    fn sort_rows_by_mixed_numeric_and_text_is_strict_weak_order_and_remaps_selection() {
        let mut data = LiveShellData {
            rows: vec![
                LiveDataRow {
                    key: "k15".into(),
                    label: "NonNumeric".into(),
                    value: "15x".into(),
                    tag: None,
                    highlight: false,
                },
                LiveDataRow {
                    key: "k10".into(),
                    label: "Ten".into(),
                    value: "10".into(),
                    tag: None,
                    highlight: false,
                },
                LiveDataRow {
                    key: "k2".into(),
                    label: "Two".into(),
                    value: "2".into(),
                    tag: None,
                    highlight: false,
                },
            ],
            selected_row: Some(0),
            ..Default::default()
        };
        data.sort_rows_by(LiveSortField::ValueNumericOrText, true);
        let values: Vec<&str> = data.rows.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(values, vec!["2", "10", "15x"]);
        assert_eq!(data.selected_row, Some(2));

        let win = data.virtual_window(0, usize::MAX, usize::MAX);
        assert_eq!(win.end_idx, 3);
    }
}
