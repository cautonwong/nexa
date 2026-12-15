//! Domain-native GPUI view models & self-contained HTML5 interactive report exporter (v0.2.0).
//!
//! Provides:
//! - `MultiChannelOscilloscope`: multi-channel waveform overlay (e.g. Ua Voltage + Ia Current),
//!   time-window zoom `[t_start, t_end]`, and dual-cursor Δt / ΔV / frequency measurement.
//! - `HexDisasmLinkView`: 3-pane synchronized Section/Symbol <-> Hex+ASCII <-> Disassembly model.
//! - `export_shareable_html_report`: zero-dependency offline HTML5/Canvas diagnostic report
//!   bridging native GPUI sessions to instant browser sharing (and future GPUI-WASM webviews).

use serde::{Deserialize, Serialize};

use crate::live_data::LiveDataRow;
use crate::waveform::SamplePoint;

/// Single oscilloscope trace channel (e.g., Phase-A Voltage or Current).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OscilloscopeChannel {
    pub id: String,
    pub label: String,
    pub unit: String,
    pub color_hex: String,
    pub visible: bool,
    pub samples: Vec<SamplePoint>,
}

impl OscilloscopeChannel {
    /// Linearly interpolates the channel value at `t_ms` (clamping to endpoints).
    pub fn sample_at(&self, t_ms: f64) -> Option<f64> {
        if self.samples.is_empty() {
            return None;
        }
        if self.samples.len() == 1 || t_ms <= self.samples[0].t_ms {
            return Some(self.samples[0].value);
        }
        let last = self.samples.last()?;
        if t_ms >= last.t_ms {
            return Some(last.value);
        }
        for pair in self.samples.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if t_ms >= a.t_ms && t_ms <= b.t_ms {
                let span = b.t_ms - a.t_ms;
                if span.abs() < f64::EPSILON {
                    return Some(a.value);
                }
                let frac = (t_ms - a.t_ms) / span;
                return Some(a.value + frac * (b.value - a.value));
            }
        }
        Some(last.value)
    }

    /// Returns `(min, max)` across all samples in the channel.
    pub fn min_max(&self) -> Option<(f64, f64)> {
        if self.samples.is_empty() {
            return None;
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for s in &self.samples {
            if s.value < lo {
                lo = s.value;
            }
            if s.value > hi {
                hi = s.value;
            }
        }
        Some((lo, hi))
    }
}

/// Dual vertical time cursors (`t1_ms`, `t2_ms`) for Δt, ΔV, and frequency readout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OscilloscopeCursor {
    pub t1_ms: f64,
    pub t2_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelCursorDelta {
    pub channel_id: String,
    pub label: String,
    pub unit: String,
    pub v1: f64,
    pub v2: f64,
    pub delta_v: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CursorMeasurement {
    pub t1_ms: f64,
    pub t2_ms: f64,
    pub dt_ms: f64,
    pub freq_hz: Option<f64>,
    pub channels: Vec<ChannelCursorDelta>,
}

/// Multi-channel oscilloscope view model with zoom window and dual-cursor measurement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultiChannelOscilloscope {
    pub title: String,
    pub time_window_ms: (f64, f64),
    pub channels: Vec<OscilloscopeChannel>,
    pub cursor: Option<OscilloscopeCursor>,
}

impl MultiChannelOscilloscope {
    pub fn new(title: impl Into<String>, time_window_ms: (f64, f64)) -> Self {
        Self {
            title: title.into(),
            time_window_ms,
            channels: Vec::new(),
            cursor: None,
        }
    }

    pub fn add_channel(&mut self, channel: OscilloscopeChannel) {
        self.channels.push(channel);
    }

    pub fn set_cursor(&mut self, t1_ms: f64, t2_ms: f64) {
        self.cursor = Some(OscilloscopeCursor { t1_ms, t2_ms });
    }

    /// Restricts the active viewport time window `[t_start, t_end]`.
    pub fn zoom_window(&mut self, t_start_ms: f64, t_end_ms: f64) {
        let lo = t_start_ms.min(t_end_ms);
        let hi = t_start_ms.max(t_end_ms);
        if (hi - lo).abs() > f64::EPSILON {
            self.time_window_ms = (lo, hi);
        }
    }

    /// Computes Δt, frequency `1000 / |Δt|` (Hz), and per-channel ΔV between the two cursors.
    pub fn measure_cursors(&self) -> Option<CursorMeasurement> {
        let c = self.cursor?;
        let dt_ms = (c.t2_ms - c.t1_ms).abs();
        let freq_hz = if dt_ms > 1e-6 {
            Some(1000.0 / dt_ms)
        } else {
            None
        };
        let mut deltas = Vec::new();
        for ch in self.channels.iter().filter(|ch| ch.visible) {
            if let (Some(v1), Some(v2)) = (ch.sample_at(c.t1_ms), ch.sample_at(c.t2_ms)) {
                deltas.push(ChannelCursorDelta {
                    channel_id: ch.id.clone(),
                    label: ch.label.clone(),
                    unit: ch.unit.clone(),
                    v1,
                    v2,
                    delta_v: v2 - v1,
                });
            }
        }
        Some(CursorMeasurement {
            t1_ms: c.t1_ms,
            t2_ms: c.t2_ms,
            dt_ms,
            freq_hz,
            channels: deltas,
        })
    }

    /// Compact single-line HUD summary suitable for GPUI status/header strips.
    pub fn summary_line(&self) -> String {
        let visible_count = self.channels.iter().filter(|c| c.visible).count();
        let base = format!(
            "{} CH · Window {:.1}–{:.1}ms",
            visible_count, self.time_window_ms.0, self.time_window_ms.1
        );
        if let Some(m) = self.measure_cursors() {
            let freq_part = m
                .freq_hz
                .map(|f| format!(" ({f:.2} Hz)"))
                .unwrap_or_default();
            let ch_part = m
                .channels
                .first()
                .map(|d| format!(" · Δ{}={:+.2}{}", d.channel_id, d.delta_v, d.unit))
                .unwrap_or_default();
            format!("{base} · Δt={:.2}ms{freq_part}{ch_part}", m.dt_ms)
        } else {
            base
        }
    }
}

/// Synchronized row linking Section/Symbol <-> File Offset Hex <-> Disassembly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkedSectionEntry {
    pub section_name: String,
    pub symbol_name: String,
    pub file_offset: u64,
    pub vaddr: u64,
    pub hex_preview: String,
    pub disasm_preview: String,
    pub entropy: f64,
}

/// 3-pane synchronized binary inspector model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HexDisasmLinkView {
    pub file_label: String,
    pub active_offset: u64,
    pub entries: Vec<LinkedSectionEntry>,
}

impl HexDisasmLinkView {
    pub fn new(file_label: impl Into<String>, entries: Vec<LinkedSectionEntry>) -> Self {
        let active_offset = entries.first().map(|e| e.file_offset).unwrap_or(0);
        Self {
            file_label: file_label.into(),
            active_offset,
            entries,
        }
    }

    /// Synchronizes all 3 panes to the entry closest to `offset`.
    pub fn select_offset(&mut self, offset: u64) -> Option<&LinkedSectionEntry> {
        self.active_offset = offset;
        self.active_entry()
    }

    pub fn active_entry(&self) -> Option<&LinkedSectionEntry> {
        self.entries
            .iter()
            .min_by_key(|e| e.file_offset.abs_diff(self.active_offset))
    }

    pub fn summary_line(&self) -> String {
        match self.active_entry() {
            Some(e) => format!(
                "3-Pane Sync · {} · {} @ 0x{:08X} · {} · H={:.2}",
                e.section_name, e.symbol_name, e.file_offset, e.disasm_preview, e.entropy
            ),
            None => format!("3-Pane Sync · {} · 0 entries", self.file_label),
        }
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Generates a zero-dependency, self-contained HTML5 + Canvas interactive diagnostic report.
pub fn export_shareable_html_report(
    title: &str,
    subtitle: &str,
    oscilloscope: Option<&MultiChannelOscilloscope>,
    hex_link: Option<&HexDisasmLinkView>,
    rows: &[LiveDataRow],
) -> String {
    let scope_json = oscilloscope
        .and_then(|s| serde_json::to_string(s).ok())
        .map(|s| s.replace('<', "\\u003c"))
        .unwrap_or_else(|| "null".into());
    let cursor_summary = oscilloscope
        .map(|s| escape_html(&s.summary_line()))
        .unwrap_or_default();

    let mut link_html = String::new();
    if let Some(link) = hex_link {
        link_html.push_str("<section class=\"card\"><h2>3-Pane Section / Hex / Disassembly Link</h2>");
        link_html.push_str(&format!("<p class=\"meta\">{}</p>", escape_html(&link.summary_line())));
        link_html.push_str("<table><thead><tr><th>Section</th><th>Symbol</th><th>Offset</th><th>Hex Preview</th><th>Disassembly</th><th>Entropy</th></tr></thead><tbody>");
        for e in &link.entries {
            link_html.push_str(&format!(
                "<tr><td><code>{}</code></td><td><code>{}</code></td><td><code>0x{:08X}</code></td><td><code>{}</code></td><td><code>{}</code></td><td>{:.2}</td></tr>",
                escape_html(&e.section_name),
                escape_html(&e.symbol_name),
                e.file_offset,
                escape_html(&e.hex_preview),
                escape_html(&e.disasm_preview),
                e.entropy,
            ));
        }
        link_html.push_str("</tbody></table></section>");
    }

    let mut rows_html = String::new();
    for r in rows.iter().take(200) {
        let tag = r.tag.as_deref().unwrap_or("");
        rows_html.push_str(&format!(
            "<tr><td><code>{}</code></td><td>{}</td><td><code>{}</code></td><td><span class=\"badge\">{}</span></td></tr>",
            escape_html(&r.key),
            escape_html(&r.label),
            escape_html(&r.value),
            escape_html(tag),
        ));
    }

    let scope_section = if oscilloscope.is_some() {
        format!(
            "<section class=\"card\"><h2>Multi-Channel Interactive Oscilloscope</h2>\
             <p class=\"meta\" id=\"cursorMeta\">{cursor_summary}</p>\
             <div id=\"chControls\" style=\"display:flex;gap:12px;margin-bottom:8px;flex-wrap:wrap;font-size:12px;\"></div>\
             <canvas id=\"scopeCanvas\" width=\"960\" height=\"300\" style=\"cursor:crosshair;\"></canvas>\
             <p class=\"meta\" id=\"hoverReadout\" style=\"margin-top:8px;\">Hover canvas for live crosshair readout · Click to place C1 / C2 cursors</p></section>"
        )
    } else {
        String::new()
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>{title}</title>
<style>
  body {{ background:#0d1117; color:#e6edf3; font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,monospace; margin:0; padding:24px; }}
  h1 {{ margin:0 0 4px 0; font-size:22px; }}
  h2 {{ margin:0 0 10px 0; font-size:15px; color:#58a6ff; }}
  .meta {{ color:#8b949e; font-size:13px; margin:0 0 12px 0; }}
  .card {{ background:#161b22; border:1px solid #30363d; border-radius:10px; padding:16px; margin-top:16px; }}
  canvas {{ width:100%; max-width:960px; height:auto; background:#090d12; border:1px solid #21262d; border-radius:6px; }}
  table {{ width:100%; border-collapse:collapse; font-size:12px; }}
  th, td {{ text-align:left; padding:6px 8px; border-bottom:1px solid #21262d; }}
  th {{ color:#8b949e; }}
  .badge {{ background:#1f6feb33; color:#79c0ff; padding:2px 6px; border-radius:4px; font-size:11px; }}
  input#q {{ background:#0d1117; color:#e6edf3; border:1px solid #30363d; border-radius:6px; padding:6px 10px; width:280px; margin-bottom:10px; }}
</style>
</head>
<body>
  <header>
    <h1>{title}</h1>
    <p class="meta">{subtitle} · Exported by Nexa v0.2.0</p>
  </header>
  {scope_section}
  {link_html}
  <section class="card">
    <h2>Live Telemetry &amp; Records ({row_count})</h2>
    <input id="q" type="text" placeholder="Filter records..." oninput="filterRows()"/>
    <table id="records"><thead><tr><th>Key</th><th>Label</th><th>Value</th><th>Tag</th></tr></thead><tbody>{rows_html}</tbody></table>
  </section>
<script>
const SCOPE = {scope_json};
if (SCOPE && document.getElementById('scopeCanvas')) {{
  const c = document.getElementById('scopeCanvas');
  const ctx = c.getContext('2d');
  const pad = 42, W = c.width, H = c.height;
  const ctrl = document.getElementById('chControls');
  const metaEl = document.getElementById('cursorMeta');
  const hoverEl = document.getElementById('hoverReadout');
  let nextCursor = 1;
  let hoverT = null;

  function sampleAt(ch, t) {{
    const s = ch.samples || [];
    if (!s.length) return 0;
    if (t <= s[0].t_ms) return s[0].value;
    if (t >= s[s.length - 1].t_ms) return s[s.length - 1].value;
    for (let i = 0; i < s.length - 1; i++) {{
      if (t >= s[i].t_ms && t <= s[i+1].t_ms) {{
        const span = Math.max(1e-6, s[i+1].t_ms - s[i].t_ms);
        return s[i].value + ((t - s[i].t_ms) / span) * (s[i+1].value - s[i].value);
      }}
    }}
    return s[s.length - 1].value;
  }}

  (SCOPE.channels || []).forEach((ch, idx) => {{
    const lbl = document.createElement('label');
    lbl.style.display = 'inline-flex'; lbl.style.alignItems = 'center'; lbl.style.gap = '6px'; lbl.style.cursor = 'pointer';
    const cb = document.createElement('input');
    cb.type = 'checkbox'; cb.checked = !!ch.visible;
    cb.onchange = () => {{ ch.visible = cb.checked; draw(); }};
    const dot = document.createElement('span');
    dot.style.width = '10px'; dot.style.height = '10px'; dot.style.borderRadius = '2px';
    dot.style.background = ch.color_hex || '#58a6ff';
    lbl.appendChild(cb); lbl.appendChild(dot);
    lbl.appendChild(document.createTextNode(`${{ch.id}} (${{ch.label}}, ${{ch.unit}})`));
    ctrl.appendChild(lbl);
  }});

  function draw() {{
    ctx.clearRect(0, 0, W, H);
    ctx.strokeStyle = '#21262d'; ctx.lineWidth = 1;
    for (let i = 0; i <= 4; i++) {{
      const y = pad + (H - 2*pad) * (i/4);
      ctx.beginPath(); ctx.moveTo(pad, y); ctx.lineTo(W - pad, y); ctx.stroke();
    }}
    const [t0, t1] = SCOPE.time_window_ms;
    const spanT = Math.max(1e-6, t1 - t0);
    (SCOPE.channels || []).filter(ch => ch.visible && ch.samples.length > 1).forEach(ch => {{
      let lo = Infinity, hi = -Infinity;
      ch.samples.forEach(s => {{ if (s.value < lo) lo = s.value; if (s.value > hi) hi = s.value; }});
      const spanV = Math.max(1e-6, hi - lo);
      ctx.strokeStyle = ch.color_hex || '#58a6ff';
      ctx.lineWidth = 2;
      ctx.beginPath();
      ch.samples.forEach((s, idx) => {{
        const x = pad + ((s.t_ms - t0) / spanT) * (W - 2*pad);
        const y = (H - pad) - ((s.value - lo) / spanV) * (H - 2*pad);
        if (idx === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
      }});
      ctx.stroke();
    }});
    if (SCOPE.cursor) {{
      const {{ t1_ms, t2_ms }} = SCOPE.cursor;
      [ ['C1', t1_ms, '#f0883e'], ['C2', t2_ms, '#d2a8ff'] ].forEach(([tag, t, col]) => {{
        const x = pad + ((t - t0) / spanT) * (W - 2*pad);
        ctx.strokeStyle = col; ctx.setLineDash([4,4]);
        ctx.beginPath(); ctx.moveTo(x, pad); ctx.lineTo(x, H - pad); ctx.stroke();
        ctx.setLineDash([]);
        ctx.fillStyle = col; ctx.font = '11px monospace'; ctx.fillText(`${{tag}}=${{t.toFixed(1)}}ms`, x + 4, pad + 12);
      }});
      const dt = Math.abs(t2_ms - t1_ms);
      const hz = dt > 1e-6 ? `${{(1000/dt).toFixed(2)}} Hz` : '∞ Hz';
      const deltas = (SCOPE.channels || []).filter(c => c.visible).map(ch => {{
        const v1 = sampleAt(ch, t1_ms), v2 = sampleAt(ch, t2_ms);
        return `Δ${{ch.id}}=${{(v2 - v1 >= 0 ? '+' : '') + (v2 - v1).toFixed(2)}}${{ch.unit}}`;
      }}).join(' · ');
      metaEl.textContent = `C1=${{t1_ms.toFixed(2)}}ms · C2=${{t2_ms.toFixed(2)}}ms · Δt=${{dt.toFixed(2)}}ms (${{hz}}) · ${{deltas}}`;
    }}
    if (hoverT !== null) {{
      const x = pad + ((hoverT - t0) / spanT) * (W - 2*pad);
      ctx.strokeStyle = '#8b949e'; ctx.lineWidth = 1;
      ctx.beginPath(); ctx.moveTo(x, pad); ctx.lineTo(x, H - pad); ctx.stroke();
    }}
  }}

  function eventToTime(ev) {{
    const rect = c.getBoundingClientRect();
    const x = (ev.clientX - rect.left) * (W / rect.width);
    const [t0, t1] = SCOPE.time_window_ms;
    const frac = Math.max(0, Math.min(1, (x - pad) / (W - 2*pad)));
    return t0 + frac * (t1 - t0);
  }}

  c.addEventListener('mousemove', ev => {{
    hoverT = eventToTime(ev);
    const vals = (SCOPE.channels || []).filter(ch => ch.visible).map(ch => `${{ch.id}}=${{sampleAt(ch, hoverT).toFixed(2)}}${{ch.unit}}`).join(' · ');
    hoverEl.textContent = `Crosshair t=${{hoverT.toFixed(2)}}ms · ${{vals}} (click to place C${{nextCursor}})`;
    draw();
  }});
  c.addEventListener('mouseleave', () => {{ hoverT = null; draw(); }});
  c.addEventListener('click', ev => {{
    const t = eventToTime(ev);
    if (!SCOPE.cursor) SCOPE.cursor = {{ t1_ms: t, t2_ms: t }};
    if (nextCursor === 1) {{ SCOPE.cursor.t1_ms = t; nextCursor = 2; }}
    else {{ SCOPE.cursor.t2_ms = t; nextCursor = 1; }}
    draw();
  }});
  draw();
}}
function filterRows() {{
  const q = document.getElementById('q').value.toLowerCase();
  document.querySelectorAll('#records tbody tr').forEach(tr => {{
    tr.style.display = tr.textContent.toLowerCase().includes(q) ? '' : 'none';
  }});
}}
</script>
</body>
</html>"#,
        title = escape_html(title),
        subtitle = escape_html(subtitle),
        scope_section = scope_section,
        link_html = link_html,
        row_count = rows.len(),
        rows_html = rows_html,
        scope_json = scope_json,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_channel_oscilloscope_computes_dual_cursor_dt_freq_and_delta_v() {
        let mut scope = MultiChannelOscilloscope::new("3-Phase Feeder Scope", (0.0, 40.0));
        scope.add_channel(OscilloscopeChannel {
            id: "Ua".into(),
            label: "Phase A Voltage".into(),
            unit: "V".into(),
            color_hex: "#3b82f6".into(),
            visible: true,
            samples: vec![
                SamplePoint { t_ms: 0.0, value: 220.0 },
                SamplePoint { t_ms: 10.0, value: 230.0 },
                SamplePoint { t_ms: 20.0, value: 220.0 },
            ],
        });
        scope.add_channel(OscilloscopeChannel {
            id: "Ia".into(),
            label: "Phase A Current".into(),
            unit: "A".into(),
            color_hex: "#10b981".into(),
            visible: true,
            samples: vec![
                SamplePoint { t_ms: 0.0, value: 12.0 },
                SamplePoint { t_ms: 20.0, value: 14.0 },
            ],
        });
        scope.set_cursor(0.0, 20.0);

        let m = scope.measure_cursors().expect("cursor measurement");
        assert!((m.dt_ms - 20.0).abs() < 1e-6);
        assert!((m.freq_hz.unwrap() - 50.0).abs() < 1e-6);
        assert_eq!(m.channels.len(), 2);
        assert!((m.channels[0].delta_v - 0.0).abs() < 1e-6);
        assert!((m.channels[1].delta_v - 2.0).abs() < 1e-6);
        assert!(scope.summary_line().contains("50.00 Hz"));

        scope.zoom_window(5.0, 15.0);
        assert_eq!(scope.time_window_ms, (5.0, 15.0));
    }

    #[test]
    fn hex_disasm_link_view_synchronizes_closest_entry_and_exports_html() {
        let mut link = HexDisasmLinkView::new(
            "firmware.elf",
            vec![
                LinkedSectionEntry {
                    section_name: ".text".into(),
                    symbol_name: "Reset_Handler".into(),
                    file_offset: 0x0100,
                    vaddr: 0x0800_0100,
                    hex_preview: "48 89 E5 48 83 EC 10".into(),
                    disasm_preview: "mov rbp, rsp; sub rsp, 0x10".into(),
                    entropy: 5.82,
                },
                LinkedSectionEntry {
                    section_name: ".rodata".into(),
                    symbol_name: "DLT645_TABLE".into(),
                    file_offset: 0x2000,
                    vaddr: 0x0800_2000,
                    hex_preview: "68 AA AA AA AA AA AA 68".into(),
                    disasm_preview: "(data section)".into(),
                    entropy: 4.10,
                },
            ],
        );

        let entry = link.select_offset(0x1F80).unwrap();
        assert_eq!(entry.symbol_name, "DLT645_TABLE");
        assert!(link.summary_line().contains("DLT645_TABLE"));

        let html = export_shareable_html_report(
            "Nexa Diagnostic Report",
            "firmware.elf",
            None,
            Some(&link),
            &[LiveDataRow {
                key: "0x0100".into(),
                label: "Reset_Handler".into(),
                value: "OK".into(),
                tag: Some("ELF64".into()),
                highlight: false,
            }],
        );
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("DLT645_TABLE"));
        assert!(html.contains("Reset_Handler"));
    }

    #[test]
    fn export_shareable_html_report_escapes_script_closing_tag_in_scope_json() {
        let scope = MultiChannelOscilloscope::new("</script><script>alert(1)</script>", (0.0, 10.0));
        let html = export_shareable_html_report("Report", "Sub", Some(&scope), None, &[]);
        assert!(!html.contains("</script><script>"));
        assert!(html.contains("\\u003c/script>"));
    }
}
