//! Real live application data binding for GPUI desktop shells (v3.1).
//!
//! Replaces static archetype placeholders with real parsed records (PCAP packets,
//! ELF64/HEX dumps, SQLite query rows, DL/T645 & Modbus frames, MCP audit trails)
//! and pluggable `InspectorCardData` panels.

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

/// Real-time domain data rendered by `NexaShellRoot` in place of static placeholders.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveShellData {
    pub header_subtitle: String,
    pub status_badge: String,
    pub tab_titles: Vec<String>,
    pub chart_title: Option<String>,
    pub chart_badge: Option<String>,
    pub chart_points: Vec<LiveChartPoint>,
    pub rows: Vec<LiveDataRow>,
    pub inspector_cards: Vec<InspectorCardData>,
    pub bottom_log_lines: Vec<String>,
}

impl LiveShellData {
    pub fn is_populated(&self) -> bool {
        !self.rows.is_empty() || !self.inspector_cards.is_empty() || !self.chart_points.is_empty()
    }
}
