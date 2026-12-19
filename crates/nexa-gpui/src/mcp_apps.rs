//! MCP Apps (2026) declarative UI resource descriptors (`ui://nexa/...`).
//!
//! Enables MCP 2026-07-28 clients that support MCP Apps UI extensions to fetch and render
//! Nexa's interactive HTML5+Canvas oscilloscope and 3-pane binary inspector views inline.

use serde::{Deserialize, Serialize};

use crate::domain_views::{
    HexDisasmLinkView, MultiChannelOscilloscope, export_shareable_html_report,
};
use crate::live_data::LiveDataRow;

pub const MCP_APP_UI_MIME: &str = "text/html+mcp-app";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpAppUiResource {
    pub uri: String,
    pub name: String,
    pub description: String,
    pub mime_type: String,
    pub html: String,
}

/// Builds an MCP Apps `ui://nexa/meter-oscilloscope` interactive HTML5 resource.
pub fn build_oscilloscope_mcp_app(
    subtitle: &str,
    scope: &MultiChannelOscilloscope,
    rows: &[LiveDataRow],
) -> McpAppUiResource {
    McpAppUiResource {
        uri: "ui://nexa/meter-oscilloscope".into(),
        name: "Nexa Multi-Channel Oscilloscope".into(),
        description: "Interactive HTML5+Canvas oscilloscope with channel toggles, live crosshair, and clickable C1/C2 dual-cursor Δt/Hz/ΔV measurement".into(),
        mime_type: MCP_APP_UI_MIME.into(),
        html: export_shareable_html_report(
            "Nexa Meter Studio — MCP App Oscilloscope",
            subtitle,
            Some(scope),
            None,
            rows,
        ),
    }
}

/// Builds an MCP Apps `ui://nexa/binary-3pane` interactive HTML5 resource.
pub fn build_binary_3pane_mcp_app(
    subtitle: &str,
    link: &HexDisasmLinkView,
    rows: &[LiveDataRow],
) -> McpAppUiResource {
    McpAppUiResource {
        uri: "ui://nexa/binary-3pane".into(),
        name: "Nexa 3-Pane Binary Inspector".into(),
        description: "Synchronized Section/Symbol, 16-byte Hex+ASCII, Disassembly & Shannon Entropy view".into(),
        mime_type: MCP_APP_UI_MIME.into(),
        html: export_shareable_html_report(
            "Nexa Binary Inspector — MCP App 3-Pane View",
            subtitle,
            None,
            Some(link),
            rows,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain_views::OscilloscopeChannel;
    use crate::waveform::SamplePoint;

    #[test]
    fn builds_mcp_app_oscilloscope_ui_resource() {
        let mut scope = MultiChannelOscilloscope::new("Feeder Scope", (0.0, 20.0));
        scope.add_channel(OscilloscopeChannel {
            id: "Ua".into(),
            label: "Voltage".into(),
            unit: "V".into(),
            color_hex: "#d97706".into(),
            visible: true,
            samples: vec![
                SamplePoint { t_ms: 0.0, value: 220.0 },
                SamplePoint { t_ms: 20.0, value: 221.0 },
            ],
        });
        let res = build_oscilloscope_mcp_app("50Hz live", &scope, &[]);
        assert_eq!(res.uri, "ui://nexa/meter-oscilloscope");
        assert_eq!(res.mime_type, MCP_APP_UI_MIME);
        assert!(res.html.contains("scopeCanvas"));
    }
}
