//! Real live application data binding & interactive action dispatch for GPUI desktop shells (v3.3).
//!
//! Connects real Rust domain engines (PCAP/ELF/HEX paging, SQLite queries,
//! DL/T645 & Modbus polling, MCP 2026-07-28 approvals & SHA-256 audit chains)
//! bidirectionally to the GPUI 120 FPS interface with live row filtering & selection.

use std::sync::Arc;

use nexa_core::InspectorCardData;
use serde::{Deserialize, Serialize};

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
    pub chart_points: Vec<LiveChartPoint>,
    pub rows: Vec<LiveDataRow>,
    pub selected_row: Option<usize>,
    pub inspector_cards: Vec<InspectorCardData>,
    pub bottom_log_lines: Vec<String>,
}

impl LiveShellData {
    pub fn is_populated(&self) -> bool {
        !self.rows.is_empty() || !self.inspector_cards.is_empty() || !self.chart_points.is_empty()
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
}
