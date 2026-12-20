//! Bespoke Instrument UI for Nexa Meter & Serial Studio.
//!
//! Digital Multimeter large-readout deck + spacious dual-channel oscilloscope canvas
//! + live DL/T645 & Modbus protocol frame stream + probe/codec right dock.

extern crate gpui_kit as gpui;

use gpui_kit::component::chart::LineChart;
use gpui_kit::component::*;
use gpui_kit::*;

use crate::archetypes::{ActionTriggerCallback, RowSelectCallback};
use crate::live_data::{LiveChartPoint, LiveShellData};
use crate::views::{Palette, kv_row, pill, section_hdr};

pub fn render(
    data: &LiveShellData,
    p: Palette,
    show_inspector: bool,
    on_select_row: Option<RowSelectCallback>,
    on_trigger_action: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    // 1. Digital Multimeter Readout Deck (4 large instrument cards from live registers)
    let mut dmm_deck = h_flex().w_full().min_w_0().gap_3().flex_shrink_0();
    for (idx, row) in data.rows.iter().take(4).enumerate() {
        let is_sel = data.selected_row == Some(idx);
        let is_alarm = row.highlight
            || row
                .tag
                .as_deref()
                .is_some_and(|t| t.contains("ALARM") || t.contains("SPIKE") || t.contains("WARN"));
        let accent = if is_alarm {
            p.red
        } else if is_sel {
            p.amber
        } else {
            p.emerald
        };
        let cb = on_select_row.clone();
        let mut card = v_flex()
            .id(SharedString::from(format!("meter-dmm-{idx}")))
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_1()
            .rounded_md()
            .cursor_pointer()
            .border_1()
            .border_color(if is_sel { rgb(p.amber).into() } else { p.border })
            .bg(rgb(if is_sel { p.elevated } else { p.surface }))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(p.muted))
                            .child(row.label.clone()),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap(px(5.0))
                            .items_center()
                            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(rgb(accent)))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(accent))
                                    .child(row.tag.clone().unwrap_or_else(|| "OK".into())),
                            ),
                    ),
            )
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(p.fg))
                    .truncate()
                    .child(row.value.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(p.subtle))
                    .truncate()
                    .child(row.key.clone()),
            );
        if let Some(cb) = cb {
            card = card.on_click(move |_, w, cx| cb(idx, w, cx));
        }
        dmm_deck = dmm_deck.child(card);
    }

    // 2. Hero Dual-Channel Oscilloscope Canvas
    let mut main_col = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .p_4()
        .gap_3()
        .bg(rgb(p.canvas))
        .overflow_hidden()
        .child(dmm_deck);

    if let Some(ref scope) = data.oscilloscope {
        let (t0, t1) = scope.time_window_ms;
        let span_t = (t1 - t0).max(0.1);
        let mut legend = h_flex().gap_2().items_center().flex_shrink_0();
        let mut traces = v_flex()
            .flex_1()
            .min_h(px(190.0))
            .p_3()
            .gap_3()
            .rounded_md()
            .bg(rgb(p.inset))
            .border_1()
            .border_color(p.border);

        for ch in &scope.channels {
            let raw_col = crate::parse_hex_rgb(&ch.color_hex).unwrap_or(p.amber);
            let ch_col = if raw_col == 0x3b82f6 { p.amber } else { raw_col };
            let (vmin, vmax) = ch.min_max().unwrap_or((0.0, 0.0));
            legend = legend.child(
                h_flex()
                    .px_2()
                    .py(px(2.0))
                    .gap(px(6.0))
                    .items_center()
                    .rounded_sm()
                    .bg(rgb(p.elevated))
                    .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(ch_col)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.fg))
                            .child(format!("{} {:.1}–{:.1}{}", ch.id, vmin, vmax, ch.unit)),
                    ),
            );
            const SAMPLES: usize = 56;
            let pts: Vec<LiveChartPoint> = (0..SAMPLES)
                .map(|b| {
                    let t = t0 + (b as f64 / (SAMPLES - 1) as f64) * span_t;
                    let val = ch.sample_at(t).unwrap_or(0.0);
                    LiveChartPoint {
                        label: format!("{t:.1}ms"),
                        value: (val * 100.0).round() / 100.0,
                    }
                })
                .collect();
            let chart = LineChart::new(pts)
                .x(|pt: &LiveChartPoint| SharedString::from(pt.label.clone()))
                .y(|pt: &LiveChartPoint| pt.value)
                .stroke(rgb(ch_col))
                .tick_margin(8);
            traces = traces.child(
                h_flex()
                    .flex_1()
                    .min_h(px(84.0))
                    .gap_3()
                    .items_center()
                    .child(
                        v_flex()
                            .w(px(76.0))
                            .flex_shrink_0()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(ch_col))
                                    .child(format!("{} ({})", ch.id, ch.unit)),
                            )
                            .child(div().text_xs().text_color(rgb(p.muted)).child(ch.label.clone())),
                    )
                    .child(div().flex_1().h_full().overflow_hidden().child(chart)),
            );
        }

        // Cursor readouts + control buttons
        let mut footer = h_flex().w_full().min_w_0().flex_wrap().gap_2().items_center().justify_between();
        if let Some(m) = scope.measure_cursors() {
            let freq = m.freq_hz.map(|f| format!("{f:.2} Hz")).unwrap_or_else(|| "∞ Hz".into());
            let mut meas = h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(pill(format!("C1={:.1}ms · C2={:.1}ms", m.t1_ms, m.t2_ms), p.amber_bg, p.amber))
                .child(pill(format!("Δt={:.2}ms · {freq}", m.dt_ms), p.emerald_bg, p.emerald));
            for d in &m.channels {
                meas = meas.child(pill(
                    format!("{}: {:.1}→{:.1}{} ({:+.2})", d.channel_id, d.v1, d.v2, d.unit, d.delta_v),
                    p.elevated,
                    p.muted,
                ));
            }
            footer = footer.child(meas);
        }

        let mut ctrls = h_flex().flex_shrink_0().gap_1().items_center();
        let specs: &[(&str, &str, &str)] = &[
            ("m-zin", "放大", "scope-zoom-in"),
            ("m-zout", "缩小", "scope-zoom-out"),
            ("m-pl", "◀", "scope-pan-left"),
            ("m-pr", "▶", "scope-pan-right"),
            ("m-c1", "C1▶", "scope-c1-next"),
            ("m-c2l", "C2◀", "scope-c2-prev"),
            ("m-c2r", "C2▶", "scope-c2-next"),
            ("m-rst", "重置", "scope-reset"),
        ];
        for (id, label, act) in specs {
            let act_s = (*act).to_string();
            let cb = on_trigger_action.clone();
            let mut b = h_flex()
                .id(SharedString::from(*id))
                .px_2()
                .py(px(3.0))
                .rounded_sm()
                .cursor_pointer()
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.elevated))
                .text_xs()
                .text_color(rgb(p.fg))
                .child(*label);
            if let Some(cb) = cb {
                b = b.on_click(move |_, w, cx| cb(act_s.clone(), w, cx));
            }
            ctrls = ctrls.child(b);
        }
        footer = footer.child(ctrls);

        let scope_card = v_flex()
            .flex_1()
            .min_h_0()
            .p_3()
            .gap_2()
            .rounded_md()
            .border_1()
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
                        h_flex()
                            .gap_2()
                            .items_center()
                            .min_w_0()
                            .child(section_hdr(format!("{} · {:.1}–{:.1}ms", scope.title, t0, t1), p))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(pill(
                                        data.waveform_summary.clone().unwrap_or_else(|| "LIVE AC".into()),
                                        p.amber_bg,
                                        p.amber,
                                    )),
                            ),
                    )
                    .child(legend),
            )
            .child(traces)
            .child(footer);
        main_col = main_col.child(scope_card);
    }

    // 3. Bottom Protocol Frame Stream (compact instrument footer)
    let mut stream = v_flex()
        .flex_shrink_0()
        .p_3()
        .gap_1()
        .rounded_md()
        .border_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(section_hdr("协议帧流与解码日志", p))
                .child(pill(data.status_badge.clone(), p.emerald_bg, p.emerald)),
        );
    for line in data.bottom_log_lines.iter().take(3) {
        stream = stream.child(
            div()
                .text_xs()
                .text_color(rgb(p.muted))
                .truncate()
                .child(line.clone()),
        );
    }
    main_col = main_col.child(stream);

    if !show_inspector {
        return main_col.into_any_element();
    }

    // Right Instrument Probe & Codecs Dock
    let mut dock = v_flex()
        .w(px(288.0))
        .flex_shrink_0()
        .h_full()
        .p_4()
        .gap_3()
        .border_l_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .overflow_hidden();

    if let Some(ref model) = data.contextual_inspector {
        let mut hero = v_flex()
            .p_3()
            .gap_1()
            .rounded_md()
            .bg(rgb(p.elevated))
            .border_1()
            .border_color(p.border)
            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(rgb(p.fg)).child(model.title.clone()))
            .child(div().text_xs().text_color(rgb(p.muted)).child(model.subtitle.clone()));
        for sec in &model.sections {
            hero = hero.child(div().pt_2().child(section_hdr(sec.title.clone(), p)));
            for f in &sec.fields {
                hero = hero.child(kv_row(f.label.clone(), f.value.clone(), p));
            }
        }
        dock = dock.child(hero);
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
        dock = dock.child(box_el);
    }

    h_flex()
        .flex_1()
        .size_full()
        .overflow_hidden()
        .child(main_col)
        .child(dock)
        .into_any_element()
}
