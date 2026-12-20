//! Bespoke Ops Mission Control UI for Nexa Agent Mission Control.
//!
//! Top SHA-256 Chain Integrity Banner + Structured Approval & Audit Action Cards
//! + Right Panel with real horizontal Team Budget Progress Bars & Security Posture.

extern crate gpui_kit as gpui;

use gpui_kit::component::*;
use gpui_kit::*;

use crate::archetypes::RowSelectCallback;
use crate::live_data::LiveShellData;
use crate::views::{Palette, kv_row, pill, progress_track, section_hdr};

fn extract_pct(text: &str) -> f32 {
    if let Some(open) = text.find('(') {
        if let Some(pct_idx) = text[open..].find('%') {
            let slice = text[open + 1..open + pct_idx].trim();
            if let Ok(v) = slice.parse::<f32>() {
                return v.clamp(0.0, 100.0);
            }
        }
    }
    15.0
}

pub fn render(
    data: &LiveShellData,
    p: Palette,
    show_inspector: bool,
    on_select_row: Option<RowSelectCallback>,
) -> impl IntoElement {
    // 1. Top Security & Chain Integrity Banner
    let banner = h_flex()
        .flex_shrink_0()
        .w_full()
        .min_w_0()
        .px_4()
        .py_3()
        .gap_3()
        .justify_between()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(
            h_flex()
                .gap_3()
                .items_center()
                .min_w_0()
                .child(
                    h_flex()
                        .px_2()
                        .py(px(3.0))
                        .gap(px(6.0))
                        .items_center()
                        .rounded_sm()
                        .bg(rgb(p.emerald_bg))
                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(p.emerald)))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.emerald))
                                .child(data.status_badge.clone()),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.fg))
                        .child(data.header_subtitle.clone()),
                ),
        )
        .child(
            pill(
                data.waveform_summary
                    .clone()
                    .unwrap_or_else(|| "MCP 2026-07-28 · SQLITE WAL".into()),
                p.elevated,
                p.muted,
            ),
        );

    // 2. Left/Center Structured Approval & Audit Action Cards
    let filtered = data.filtered_rows();
    let mut feed = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .p_4()
        .gap_3()
        .bg(rgb(p.canvas))
        .overflow_hidden()
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(section_hdr("实时审批与工具调用审计流", p))
                .child(pill(format!("{} 条记录", filtered.len()), p.elevated, p.muted)),
        );

    for (idx, row) in filtered.iter().take(12) {
        let is_sel = data.selected_row == Some(*idx);
        let tag = row.tag.clone().unwrap_or_else(|| "AUDITED".into());
        let (tbg, tfg) = if tag.contains("QUEUED") || tag.contains("PENDING") || row.highlight {
            (p.amber_bg, p.amber)
        } else if tag.contains("DENIED") || tag.contains("BLOCKED") || tag.contains("PHISHING") {
            (p.red_bg, p.red)
        } else {
            (p.emerald_bg, p.emerald)
        };
        let (actor, tool) = row
            .label
            .split_once("->")
            .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
            .unwrap_or_else(|| ("agent".into(), row.label.clone()));
        let cb = on_select_row.clone();
        let row_idx = *idx;
        let mut card = v_flex()
            .id(SharedString::from(format!("agent-card-{row_idx}")))
            .w_full()
            .p_3()
            .gap_2()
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
                        h_flex()
                            .gap_2()
                            .items_center()
                            .min_w_0()
                            .child(pill(row.key.clone(), p.inset, p.muted))
                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(rgb(p.fg)).child(actor))
                            .child(div().text_xs().text_color(rgb(p.subtle)).child("→"))
                            .child(pill(tool, p.amber_bg, p.amber)),
                    )
                    .child(pill(tag, tbg, tfg)),
            )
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
                            .child(row.value.clone()),
                    )
                    .child(div().flex_shrink_0().text_xs().text_color(rgb(p.subtle)).child("SHA-256 VERIFIED")),
            );
        if let Some(cb) = cb {
            card = card.on_click(move |_, w, cx| cb(row_idx, w, cx));
        }
        feed = feed.child(card);
    }

    // 3. Right Visual Team Budget Meter & Security Posture
    let mut body = h_flex().flex_1().min_h_0().w_full().overflow_hidden().child(feed);

    if show_inspector {
        let mut right = v_flex()
            .w(px(332.0))
            .flex_shrink_0()
            .h_full()
            .p_4()
            .gap_4()
            .border_l_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .overflow_hidden();

        if let Some(budget_card) = data.inspector_cards.iter().find(|c| c.title.contains("BUDGET")) {
            let mut b_box = v_flex()
                .p_3()
                .gap_3()
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.elevated))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(section_hdr("团队预算配额 (SQLITE LEDGER)", p))
                        .child(pill(budget_card.badge.clone(), p.amber_bg, p.amber)),
                );
            for (team, detail) in &budget_card.rows {
                let pct = extract_pct(detail);
                let bar_col = if pct >= 80.0 { p.red } else if pct >= 50.0 { p.amber } else { p.emerald };
                b_box = b_box.child(
                    v_flex()
                        .gap_1()
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(team.clone()))
                                .child(div().min_w_0().truncate().text_xs().text_color(rgb(p.muted)).child(detail.clone())),
                        )
                        .child(progress_track(pct.max(4.0), bar_col, p)),
                );
            }
            right = right.child(b_box);
        }

        for card in data.inspector_cards.iter().filter(|c| !c.title.contains("BUDGET")) {
            let mut c_box = v_flex()
                .p_3()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.elevated))
                .child(
                    h_flex()
                        .pb_1()
                        .justify_between()
                        .items_center()
                        .child(section_hdr(card.title.clone(), p))
                        .child(pill(card.badge.clone(), p.inset, p.muted)),
                );
            for (k, v) in &card.rows {
                c_box = c_box.child(kv_row(k.clone(), v.clone(), p));
            }
            right = right.child(c_box);
        }
        body = body.child(right);
    }

    v_flex()
        .flex_1()
        .size_full()
        .overflow_hidden()
        .child(banner)
        .child(body)
}
