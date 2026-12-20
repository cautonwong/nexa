//! Bespoke ImHex-style Binary & Packet Inspector UI.
//!
//! Compact Shannon Entropy ribbon at top + full-height 3-pane workbench:
//!   Left   : Section & Symbol Navigator
//!   Center : True 16-byte aligned Hex + ASCII Matrix
//!   Right  : Live Disassembly, Entropy Gauge & PE/ELF Metadata

extern crate gpui_kit as gpui;

use gpui_kit::component::chart::LineChart;
use gpui_kit::component::*;
use gpui_kit::*;

use crate::archetypes::{ActionTriggerCallback, RowSelectCallback};
use crate::live_data::{LiveChartPoint, LiveShellData};
use crate::views::{Palette, kv_row, pill, progress_track, section_hdr};

pub fn render(
    data: &LiveShellData,
    p: Palette,
    show_inspector: bool,
    on_select_row: Option<RowSelectCallback>,
    on_trigger_action: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    // 1. Slim Top Shannon Entropy Ribbon
    let mut root = v_flex()
        .flex_1()
        .size_full()
        .bg(rgb(p.canvas))
        .overflow_hidden();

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
                        .child(section_hdr(data.header_subtitle.clone(), p))
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_2()
                                .items_center()
                                .child(pill(data.chart_badge.clone().unwrap_or_else(|| "64 BLOCKS".into()), p.elevated, p.muted))
                                .child(pill(data.status_badge.clone(), p.emerald_bg, p.emerald)),
                        ),
                )
                .child(div().w_full().h(px(62.0)).overflow_hidden().child(chart)),
        );
    }

    // 2. Full-Height 3-Pane Binary Workbench
    let mut body = h_flex().flex_1().min_h_0().w_full().overflow_hidden();

    // Pane 1: Sections & Symbols Navigator
    if let Some(ref link) = data.hex_disasm_link {
        let active = link.active_entry();
        let mut sec_pane = v_flex()
            .w(px(236.0))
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
                    .child(section_hdr("段与符号", p))
                    .child(pill(format!("{}", link.entries.len()), p.elevated, p.muted)),
            );
        for (i, entry) in link.entries.iter().take(18).enumerate() {
            let is_act = active.is_some_and(|a| a.file_offset == entry.file_offset);
            let off = entry.file_offset;
            let cb = on_trigger_action.clone();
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(if is_act { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                        .text_color(rgb(if is_act { p.fg } else { p.muted }))
                        .child(entry.symbol_name.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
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

    // Pane 2: True 16-Byte Aligned Hex + ASCII Matrix
    let filtered: Vec<(usize, crate::live_data::LiveDataRow)> = data
        .filtered_rows()
        .into_iter()
        .map(|(i, r)| (i, r.clone()))
        .collect();
    let row_count = filtered.len();
    let selected = data.selected_row;
    let on_sel = on_select_row.clone();

    let hex_hdr = h_flex()
        .w_full()
        .h(px(30.0))
        .px_3()
        .gap_3()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(div().w(px(86.0)).flex_shrink_0().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.amber)).child("OFFSET"))
        .child(div().flex_1().min_w_0().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.muted)).child("00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F"))
        .child(div().w(px(138.0)).flex_shrink_0().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.muted)).child("ASCII"));

    let hex_list = uniform_list(
        "binary-hex-matrix",
        row_count,
        move |range, _w, _cx| {
            range
                .map(|pos| {
                    let (idx, ref row) = filtered[pos];
                    let is_sel = selected == Some(idx);
                    let cb = on_sel.clone();
                    let bg = if is_sel { p.active } else if pos % 2 == 1 { p.surface } else { p.canvas };
                    let mut el = h_flex()
                        .id(SharedString::from(format!("hex-row-{idx}")))
                        .w_full()
                        .h(px(28.0))
                        .px_3()
                        .gap_3()
                        .items_center()
                        .cursor_pointer()
                        .bg(rgb(bg))
                        .child(
                            div()
                                .w(px(86.0))
                                .flex_shrink_0()
                                .text_xs()
                                .font_weight(if is_sel { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(rgb(if is_sel { p.amber } else { p.subtle }))
                                .truncate()
                                .child(row.key.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_weight(if is_sel { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(rgb(p.fg))
                                .child(row.label.clone()),
                        )
                        .child(
                            div()
                                .w(px(138.0))
                                .flex_shrink_0()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(if is_sel { p.emerald } else { p.muted }))
                                .child(row.value.clone()),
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
        .min_w_0()
        .h_full()
        .bg(rgb(p.canvas))
        .overflow_hidden()
        .child(hex_hdr)
        .child(div().flex_1().min_h_0().flex().flex_col().child(hex_list));
    body = body.child(hex_pane);

    // Pane 3: Disassembly + Entropy Gauge + PE/ELF Metadata
    if show_inspector {
        let mut right = v_flex()
            .w(px(300.0))
            .flex_shrink_0()
            .h_full()
            .p_4()
            .gap_3()
            .border_l_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .overflow_hidden();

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
                right = right.child(
                    v_flex()
                        .p_3()
                        .gap_2()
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
                        .child(
                            div()
                                .p_2()
                                .rounded_sm()
                                .bg(rgb(p.inset))
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.fg))
                                .child(e.disasm_preview.clone()),
                        )
                        .child(progress_track(pct, efg, p))
                        .child(kv_row("Virtual Addr", format!("0x{:08X}", e.vaddr), p))
                        .child(kv_row("File Offset", format!("0x{:08X}", e.file_offset), p)),
                );
            }
        }

        for card in &data.inspector_cards {
            let mut box_el = v_flex()
                .pt_2()
                .gap_1()
                .border_t_1()
                .border_color(p.border)
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(section_hdr(card.title.clone(), p))
                        .child(pill(card.badge.clone(), p.elevated, p.muted)),
                );
            for (k, v) in &card.rows {
                box_el = box_el.child(kv_row(k.clone(), v.clone(), p));
            }
            right = right.child(box_el);
        }
        body = body.child(right);
    }

    root.child(body)
}
