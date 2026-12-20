//! Bespoke Sourcegraph/Cursor-style Codebase Architecture Explorer for Nexa How & Why.
//!
//! Top Repo & Zero-Token Savings Banner | Left Code Symbols & Anchors Navigator
//! | Right Code Signature Preview + Architecture Overview + 2-Column Token/AI Telemetry.

extern crate gpui_kit as gpui;

use gpui_kit::component::*;
use gpui_kit::*;

use crate::archetypes::RowSelectCallback;
use crate::live_data::LiveShellData;
use crate::views::{Palette, kv_row, pill, progress_track, section_hdr};

pub fn render(
    data: &LiveShellData,
    p: Palette,
    on_select_row: Option<RowSelectCallback>,
) -> impl IntoElement {
    // 1. Top Repo & Zero-Token Telemetry Bar
    let top_bar = h_flex()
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
            div()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.fg))
                .child(data.header_subtitle.clone()),
        )
        .child(pill(data.status_badge.clone(), p.emerald_bg, p.emerald));

    // 2. Left Code Anchors & Symbols Navigator
    let filtered: Vec<(usize, crate::live_data::LiveDataRow)> = data
        .filtered_rows()
        .into_iter()
        .map(|(i, r)| (i, r.clone()))
        .collect();
    let total_anchors = filtered.len();
    let selected_idx = data.selected_row.unwrap_or(0);
    let selected_row = data.rows.get(selected_idx).or_else(|| data.rows.first());
    let on_sel = on_select_row.clone();

    let sym_list = uniform_list(
        "how-why-symbol-nav",
        total_anchors,
        move |range, _w, _cx| {
            range
                .map(|pos| {
                    let (idx, ref row) = filtered[pos];
                    let is_sel = selected_idx == idx;
                    let cb = on_sel.clone();
                    let mut el = h_flex()
                        .id(SharedString::from(format!("hw-sym-{idx}")))
                        .w_full()
                        .h(px(40.0))
                        .px_3()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .border_b_1()
                        .border_color(p.border)
                        .bg(rgb(if is_sel { p.active } else { p.surface }))
                        .child(
                            div()
                                .w(px(2.0))
                                .h(px(18.0))
                                .flex_shrink_0()
                                .rounded_xs()
                                .bg(rgb(if is_sel { p.amber } else { p.surface })),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(if is_sel { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                        .text_color(rgb(p.fg))
                                        .child(row.label.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(p.subtle))
                                        .child(row.key.clone()),
                                ),
                        )
                        .child(pill(
                            row.tag.clone().unwrap_or_else(|| "root".into()),
                            p.inset,
                            p.muted,
                        ));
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

    let left_nav = v_flex()
        .w(px(300.0))
        .flex_shrink_0()
        .h_full()
        .border_r_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .overflow_hidden()
        .child(
            h_flex()
                .px_3()
                .py_2()
                .justify_between()
                .items_center()
                .border_b_1()
                .border_color(p.border)
                .child(section_hdr("代码锚点与符号索引", p))
                .child(pill(format!("{total_anchors} 项"), p.elevated, p.muted)),
        )
        .child(div().flex_1().min_h_0().flex().flex_col().child(sym_list));

    // 3. Right Code Signature Preview + Architecture Overview + 2-Column Telemetry
    let mut right = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .p_4()
        .gap_3()
        .bg(rgb(p.canvas))
        .overflow_hidden();

    if let Some(row) = selected_row {
        right = right.child(
            v_flex()
                .flex_shrink_0()
                .p_4()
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
                                .child(pill(row.key.clone(), p.amber_bg, p.amber))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_base()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(p.fg))
                                        .child(row.label.clone()),
                                ),
                        )
                        .child(pill(row.tag.clone().unwrap_or_else(|| "root".into()), p.elevated, p.muted)),
                )
                .child(
                    h_flex()
                        .w_full()
                        .p_3()
                        .gap_3()
                        .rounded_sm()
                        .border_1()
                        .border_color(p.border)
                        .bg(rgb(p.inset))
                        .child(div().text_xs().text_color(rgb(p.subtle)).child("01"))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.emerald))
                                .truncate()
                                .child(row.value.clone()),
                        ),
                ),
        );
    }

    // Architecture Overview / Evidence / Arch Summary Card
    if let Some(ov) = data
        .inspector_cards
        .iter()
        .find(|c| c.id != "token-meter" && c.id != "ai-repo-config")
    {
        let mut ov_box = v_flex()
            .flex_1()
            .min_h_0()
            .p_4()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .overflow_hidden()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(section_hdr(ov.title.clone(), p))
                    .child(pill(ov.badge.clone(), p.elevated, p.muted)),
            );
        for (k, v) in ov.rows.iter().take(5) {
            ov_box = ov_box.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .items_start()
                    .py(px(3.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(div().w(px(92.0)).flex_shrink_0().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.amber)).child(k.clone()))
                    .child(div().flex_1().min_w_0().text_xs().text_color(rgb(p.fg)).truncate().child(v.clone())),
            );
        }
        right = right.child(ov_box);
    }

    // Bottom 2-Column Telemetry Strip: Token Meter + AI Connection & Repo
    let mut bottom_cards = h_flex().flex_shrink_0().w_full().min_w_0().gap_3();
    if let Some(tm) = data.inspector_cards.iter().find(|c| c.id == "token-meter") {
        let mut tm_box = v_flex()
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .child(
                h_flex()
                    .pb_1()
                    .justify_between()
                    .items_center()
                    .child(section_hdr("TOKEN 节省仪表", p))
                    .child(pill(tm.badge.clone(), p.emerald_bg, p.emerald)),
            )
            .child(div().pb_1().child(progress_track(100.0, p.emerald, p)));
        for (k, v) in tm.rows.iter().take(4) {
            tm_box = tm_box.child(kv_row(k.clone(), v.clone(), p));
        }
        bottom_cards = bottom_cards.child(tm_box);
    }
    if let Some(ai) = data.inspector_cards.iter().find(|c| c.id == "ai-repo-config") {
        let mut ai_box = v_flex()
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .child(
                h_flex()
                    .pb_1()
                    .justify_between()
                    .items_center()
                    .child(section_hdr("代码库与模型连接", p))
                    .child(pill(ai.badge.clone(), p.elevated, p.muted)),
            );
        for (k, v) in ai.rows.iter().take(5) {
            ai_box = ai_box.child(kv_row(k.clone(), v.clone(), p));
        }
        bottom_cards = bottom_cards.child(ai_box);
    }
    right = right.child(bottom_cards);

    v_flex()
        .flex_1()
        .size_full()
        .overflow_hidden()
        .child(top_bar)
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(left_nav)
                .child(right),
        )
}
