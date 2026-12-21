//! Bespoke ImHex-style Binary & Packet Inspector UI.
//!
//! Compact Shannon Entropy ribbon at top + full-height 3-pane workbench:
//!   Left   : Section & Symbol Navigator
//!   Center : True 16-byte Monospace Colorized Hex + ASCII Matrix (zero truncation)
//!   Right  : Live Data Inspector (u8/u16/u32/u64/f32/ASCII) + Multi-line Disassembly + PE/ELF Metadata

extern crate gpui_kit as gpui;

use gpui_kit::component::chart::LineChart;
use gpui_kit::component::*;
use gpui_kit::*;

use crate::archetypes::{ActionTriggerCallback, RowSelectCallback};
use crate::live_data::{LiveChartPoint, LiveShellData};
use crate::views::{Palette, kv_row, pill, progress_track, section_hdr};

fn parse_hex_bytes(hex_str: &str) -> Vec<u8> {
    hex_str
        .split_whitespace()
        .filter_map(|tok| {
            if tok.len() == 2 {
                u8::from_str_radix(tok, 16).ok()
            } else {
                None
            }
        })
        .take(16)
        .collect()
}

fn parse_hex_offset(off_str: &str) -> u64 {
    let clean = off_str.trim().trim_start_matches("0x").trim_start_matches("0X");
    u64::from_str_radix(clean, 16).unwrap_or(0)
}

pub fn render(
    data: &LiveShellData,
    p: Palette,
    show_inspector: bool,
    on_select_row: Option<RowSelectCallback>,
    on_trigger_action: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let mut root = v_flex()
        .flex_1()
        .size_full()
        .bg(rgb(p.canvas))
        .overflow_hidden();

    // 1. Slim Top Shannon Entropy Ribbon
    if data.chart_points.len() >= 8 {
        let chart = LineChart::new(data.chart_points.clone())
            .x(|pt: &LiveChartPoint| SharedString::from(pt.label.clone()))
            .y(|pt: &LiveChartPoint| pt.value)
            .stroke(rgb(p.amber))
            .tick_margin(10);
        root = root.child(
            v_flex()
                .flex_shrink_0()
                .px_4()
                .py_2()
                .gap_1()
                .border_b_1()
                .border_color(p.border)
                .bg(rgb(p.surface))
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .font_family("Consolas")
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.fg))
                                .child(data.header_subtitle.clone()),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_2()
                                .items_center()
                                .child(pill(
                                    data.chart_badge.clone().unwrap_or_else(|| "64 BLOCKS".into()),
                                    p.elevated,
                                    p.muted,
                                ))
                                .child(pill(data.status_badge.clone(), p.emerald_bg, p.emerald)),
                        ),
                )
                .child(div().w_full().h(px(52.0)).overflow_hidden().child(chart)),
        );
    }

    // 2. Full-Height 3-Pane Binary Workbench
    let mut body = h_flex().flex_1().min_h_0().w_full().overflow_hidden();

    // Pane 1: Sections & Symbols Navigator
    if let Some(ref link) = data.hex_disasm_link {
        let active = link.active_entry();
        let mut sec_pane = v_flex()
            .w(px(228.0))
            .flex_shrink_0()
            .h_full()
            .p_3()
            .gap_1()
            .border_r_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .overflow_hidden()
            .child(
                h_flex()
                    .pb_2()
                    .justify_between()
                    .items_center()
                    .child(section_hdr("段与符号 / BLOCKS", p))
                    .child(pill(format!("{}", link.entries.len()), p.elevated, p.muted)),
            );
        for (i, entry) in link.entries.iter().take(24).enumerate() {
            let is_act = active.is_some_and(|a| a.file_offset == entry.file_offset);
            let off = entry.file_offset;
            let cb = on_trigger_action.clone();
            let ent_dot = if entry.entropy >= 7.2 {
                p.red
            } else if entry.entropy >= 5.5 {
                p.amber
            } else {
                p.emerald
            };
            let mut item = h_flex()
                .id(SharedString::from(format!("bin-sec-{i}")))
                .w_full()
                .min_w_0()
                .px_2()
                .py(px(5.0))
                .gap_2()
                .items_center()
                .justify_between()
                .rounded_sm()
                .cursor_pointer()
                .bg(rgb(if is_act { p.active } else { p.surface }))
                .child(
                    div()
                        .w(px(2.0))
                        .h(px(14.0))
                        .flex_shrink_0()
                        .rounded_xs()
                        .bg(rgb(if is_act { p.amber } else { p.surface })),
                )
                .child(div().w(px(6.0)).h(px(6.0)).flex_shrink_0().rounded_full().bg(rgb(ent_dot)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family("Consolas")
                        .text_xs()
                        .font_weight(if is_act { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                        .text_color(rgb(if is_act { p.fg } else { p.muted }))
                        .child(entry.symbol_name.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family("Consolas")
                        .text_xs()
                        .text_color(rgb(p.subtle))
                        .child(format!("0x{:06X}", entry.file_offset)),
                );
            if let Some(cb) = cb {
                item = item.on_click(move |_, w, cx| cb(format!("jump-offset:{off}"), w, cx));
            }
            sec_pane = sec_pane.child(item);
        }
        body = body.child(sec_pane);
    }

    // Pane 2: True 16-Byte Monospace Colorized Hex + ASCII Matrix
    let filtered: Vec<(usize, crate::live_data::LiveDataRow)> = data
        .filtered_rows()
        .into_iter()
        .map(|(i, r)| (i, r.clone()))
        .collect();
    let row_count = filtered.len();
    let selected = data.selected_row;
    let selected_row_bytes: Vec<u8> = selected
        .and_then(|idx| data.rows.get(idx))
        .or_else(|| data.rows.first())
        .map(|r| parse_hex_bytes(&r.label))
        .unwrap_or_default();
    let selected_row_off: u64 = selected
        .and_then(|idx| data.rows.get(idx))
        .or_else(|| data.rows.first())
        .map(|r| parse_hex_offset(&r.key))
        .unwrap_or(0);

    let on_sel = on_select_row.clone();

    let mut hdr_lo = h_flex().gap(px(6.0)).items_center();
    for b in 0..8 {
        hdr_lo = hdr_lo.child(
            div()
                .w(px(20.0))
                .font_family("Consolas")
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.muted))
                .child(format!("{b:02X}")),
        );
    }
    let mut hdr_hi = h_flex().gap(px(6.0)).items_center();
    for b in 8..16 {
        hdr_hi = hdr_hi.child(
            div()
                .w(px(20.0))
                .font_family("Consolas")
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.muted))
                .child(format!("{b:02X}")),
        );
    }

    let hex_hdr = h_flex()
        .w_full()
        .h(px(30.0))
        .px_4()
        .gap_4()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(
            div()
                .w(px(92.0))
                .flex_shrink_0()
                .font_family("Consolas")
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.amber))
                .child("OFFSET"),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .gap_3()
                .items_center()
                .child(hdr_lo)
                .child(div().w(px(1.0)).h(px(12.0)).bg(p.border))
                .child(hdr_hi),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(150.0))
                .font_family("Consolas")
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.muted))
                .child("ASCII (16B)"),
        );

    let hex_list = uniform_list(
        "binary-hex-matrix",
        row_count,
        move |range, _w, _cx| {
            range
                .map(|pos| {
                    let (idx, ref row) = filtered[pos];
                    let is_sel = selected == Some(idx);
                    let cb = on_sel.clone();
                    let bg = if is_sel {
                        p.active
                    } else if pos % 2 == 1 {
                        p.surface
                    } else {
                        p.canvas
                    };
                    let bytes = parse_hex_bytes(&row.label);

                    let mut lo_cells = h_flex().gap(px(6.0)).items_center();
                    let mut hi_cells = h_flex().gap(px(6.0)).items_center();
                    for i in 0..16 {
                        let (txt, col) = if let Some(&b) = bytes.get(i) {
                            let c = if b == 0x00 {
                                p.subtle
                            } else if b == 0xFF {
                                p.red
                            } else if (0x20..=0x7E).contains(&b) {
                                p.fg
                            } else {
                                p.amber
                            };
                            (format!("{b:02X}"), c)
                        } else {
                            ("  ".to_string(), p.subtle)
                        };
                        let cell = div()
                            .w(px(20.0))
                            .font_family("Consolas")
                            .text_xs()
                            .font_weight(if is_sel && bytes.get(i).copied().unwrap_or(0) != 0 {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgb(col))
                            .child(txt);
                        if i < 8 {
                            lo_cells = lo_cells.child(cell);
                        } else {
                            hi_cells = hi_cells.child(cell);
                        }
                    }

                    let ascii_clean: String = if bytes.is_empty() {
                        row.value.clone()
                    } else {
                        bytes
                            .iter()
                            .map(|&b| if (0x20..=0x7E).contains(&b) { b as char } else { '.' })
                            .collect()
                    };

                    let mut el = h_flex()
                        .id(SharedString::from(format!("hex-row-{idx}")))
                        .w_full()
                        .h(px(26.0))
                        .px_4()
                        .gap_4()
                        .items_center()
                        .cursor_pointer()
                        .bg(rgb(bg))
                        .child(
                            div()
                                .w(px(92.0))
                                .flex_shrink_0()
                                .font_family("Consolas")
                                .text_xs()
                                .font_weight(if is_sel { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(rgb(if is_sel { p.amber } else { p.subtle }))
                                .child(row.key.clone()),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_3()
                                .items_center()
                                .child(lo_cells)
                                .child(div().w(px(1.0)).h(px(12.0)).bg(p.border))
                                .child(hi_cells),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(150.0))
                                .px_2()
                                .py(px(1.0))
                                .rounded_xs()
                                .bg(rgb(if is_sel { p.inset } else { bg }))
                                .font_family("Consolas")
                                .text_xs()
                                .text_color(rgb(if is_sel { p.emerald } else { p.muted }))
                                .child(ascii_clean),
                        );
                    if let Some(cb) = cb {
                        el = el.on_click(move |_, w, cx| cb(idx, w, cx));
                    }
                    el
                })
                .collect()
        },
    )
    .flex_1()
    .size_full();

    let hex_pane = v_flex()
        .flex_1()
        .min_w(px(520.0))
        .h_full()
        .bg(rgb(p.canvas))
        .overflow_hidden()
        .child(hex_hdr)
        .child(div().flex_1().min_h_0().flex().flex_col().child(hex_list));
    body = body.child(hex_pane);

    // Pane 3: Live ImHex Data Inspector + Multi-Line Disassembly + PE/ELF Metadata
    if show_inspector {
        let mut right = v_flex()
            .id("binary-right-inspector")
            .w(px(340.0))
            .flex_shrink_0()
            .h_full()
            .p_3()
            .gap_2()
            .border_l_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .overflow_y_scroll();

        // 3a. Live Data Inspector decoded from selected row bytes
        let b0 = selected_row_bytes.first().copied().unwrap_or(0);
        let u16_le = if selected_row_bytes.len() >= 2 {
            u16::from_le_bytes([selected_row_bytes[0], selected_row_bytes[1]])
        } else {
            b0 as u16
        };
        let u32_le = if selected_row_bytes.len() >= 4 {
            u32::from_le_bytes([
                selected_row_bytes[0],
                selected_row_bytes[1],
                selected_row_bytes[2],
                selected_row_bytes[3],
            ])
        } else {
            u16_le as u32
        };
        let u64_le = if selected_row_bytes.len() >= 8 {
            u64::from_le_bytes([
                selected_row_bytes[0],
                selected_row_bytes[1],
                selected_row_bytes[2],
                selected_row_bytes[3],
                selected_row_bytes[4],
                selected_row_bytes[5],
                selected_row_bytes[6],
                selected_row_bytes[7],
            ])
        } else {
            u32_le as u64
        };
        let f32_le = f32::from_bits(u32_le);
        let ascii_str: String = selected_row_bytes
            .iter()
            .take(12)
            .map(|&b| if (0x20..=0x7E).contains(&b) { b as char } else { '.' })
            .collect();

        right = right.child(
            v_flex()
                .p_3()
                .gap(px(5.0))
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.elevated))
                .child(
                    h_flex()
                        .pb_1()
                        .justify_between()
                        .items_center()
                        .child(section_hdr("DATA INSPECTOR (LE)", p))
                        .child(pill(format!("0x{selected_row_off:08X}"), p.amber_bg, p.amber)),
                )
                .child(kv_row("uint8 / int8", format!("{b0} / {} (0b{b0:08b})", b0 as i8), p))
                .child(kv_row("uint16 (LE)", format!("{u16_le} (0x{u16_le:04X})"), p))
                .child(kv_row("uint32 (LE)", format!("{u32_le} (0x{u32_le:08X})"), p))
                .child(kv_row("uint64 (LE)", format!("0x{u64_le:016X}"), p))
                .child(kv_row("float32 (LE)", format!("{f32_le:.6e}"), p))
                .child(kv_row("ASCII (12B)", format!("\"{ascii_str}\""), p)),
        );

        // 3b. Multi-Line Disassembly + Entropy Gauge
        if let Some(ref link) = data.hex_disasm_link {
            if let Some(e) = link.active_entry() {
                let (ebg, efg, etag) = if e.entropy >= 7.2 {
                    (p.red_bg, p.red, "PACKED/ENC")
                } else if e.entropy >= 5.5 {
                    (p.amber_bg, p.amber, "CODE")
                } else {
                    (p.emerald_bg, p.emerald, "DATA")
                };
                let pct = ((e.entropy / 8.0) * 100.0) as f32;
                let insns: Vec<&str> = e
                    .disasm_preview
                    .split(';')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                let mut disasm_box = v_flex()
                    .p_2()
                    .gap(px(3.0))
                    .rounded_sm()
                    .border_1()
                    .border_color(p.border)
                    .bg(rgb(p.inset));
                for (idx_i, insn) in insns.iter().enumerate() {
                    let addr = e.vaddr + (idx_i as u64 * 2);
                    disasm_box = disasm_box.child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_xs()
                                    .text_color(rgb(p.subtle))
                                    .child(format!("0x{addr:08X}")),
                            )
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_xs()
                                    .font_weight(if idx_i == 0 { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                    .text_color(rgb(if idx_i == 0 { p.amber } else { p.fg }))
                                    .child((*insn).to_string()),
                            ),
                    );
                }
                right = right.child(
                    v_flex()
                        .px_3()
                        .py_2()
                        .gap(px(5.0))
                        .rounded_md()
                        .border_1()
                        .border_color(p.border)
                        .bg(rgb(p.elevated))
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(section_hdr("同步反汇编与信息熵", p))
                                .child(pill(format!("H={:.2} · {etag}", e.entropy), ebg, efg)),
                        )
                        .child(disasm_box)
                        .child(progress_track(pct, efg, p))
                        .child(kv_row("Virtual Addr", format!("0x{:08X}", e.vaddr), p))
                        .child(kv_row("File Offset", format!("0x{:08X}", e.file_offset), p)),
                );
            }
        }

        // 3c. PE/ELF Header Metadata
        for card in data.inspector_cards.iter().take(2) {
            let mut c = v_flex()
                .pt_2()
                .gap(px(5.0))
                .border_t_1()
                .border_color(p.border)
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(section_hdr(card.title.clone(), p))
                        .child(pill(card.badge.clone(), p.elevated, p.muted)),
                );
            for (k, v) in card.rows.iter().take(5) {
                c = c.child(kv_row(k.clone(), v.clone(), p));
            }
            right = right.child(c);
        }
        body = body.child(right);
    }

    root.child(body)
}
