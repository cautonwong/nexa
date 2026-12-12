//! Real live application data binding & interactive action dispatch for GPUI desktop shells (v3.2).
//!
//! Connects real Rust domain engines (PCAP/ELF/HEX paging, SQLite queries,
//! DL/T645 & Modbus polling, MCP 2026-07-28 approvals & SHA-256 audit chains)
//! bidirectionally to the GPUI 120 FPS interface.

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
}
