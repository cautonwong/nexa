//! Bespoke TablePlus-style Data & SQLite Studio UI.
//!
//! Left Schema Explorer + Query History | Right-Top SQL Editor & EXPLAIN bar
//! | Right-Bottom true dynamic multi-column spreadsheet grid.

extern crate gpui_kit as gpui;

use gpui_kit::component::*;
use gpui_kit::*;

use crate::archetypes::{ActionTriggerCallback, RowSelectCallback};
use crate::live_data::LiveShellData;
use crate::views::{Palette, kv_row, pill, section_hdr};

fn parse_kv_columns(value: &str) -> Vec<(String, String)> {
    value
        .split('·')
        .filter_map(|part| {
            let trimmed = part.trim();
            let (k, v) = trimmed.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

pub fn render(
    data: &LiveShellData,
    p: Palette,
    show_inspector: bool,
    on_select_row: Option<RowSelectCallback>,
    _on_trigger_action: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    // Extract active SQL query & EXPLAIN info from inspector_cards / bottom_log_lines
    let active_sql = data
        .bottom_log_lines
        .iter()
        .find_map(|l| l.split_once("SQL:").map(|(_, s)| s.trim().to_string()))
        .or_else(|| {
            data.inspector_cards
                .iter()
                .find(|c| c.title.contains("QUERY HISTORY"))
                .and_then(|c| c.rows.first().map(|(_, v)| v.clone()))
        })
        .unwrap_or_else(|| "SELECT * FROM calibration_audit LIMIT 200;".into());

    let explain_card = data
        .inspector_cards
        .iter()
        .find(|c| c.title.contains("EXPLAIN"));
    let schema_card = data
        .inspector_cards
        .iter()
        .find(|c| c.title.contains("SCHEMA"));
    let history_card = data
        .inspector_cards
        .iter()
        .find(|c| c.title.contains("QUERY HISTORY"));

    // 1. Left Schema Explorer + Query History Pane
    let mut schema_pane = v_flex()
        .w(px(236.0))
        .flex_shrink_0()
        .h_full()
        .p_3()
        .gap_3()
        .border_r_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .overflow_hidden();

    let mut tables_box = v_flex().gap_1().child(
        h_flex()
            .pb_1()
            .justify_between()
            .items_center()
            .child(section_hdr("数据表 SCHEMA", p))
            .child(pill(
                schema_card.map(|c| c.badge.clone()).unwrap_or_else(|| "SQLITE".into()),
                p.elevated,
                p.muted,
            )),
    );
    if let Some(sc) = schema_card {
        for (i, (tbl, meta)) in sc.rows.iter().enumerate() {
            let is_active = tbl.starts_with('▶') || i == 0;
            let clean_name = tbl.trim_start_matches('▶').trim().to_string();
            let row_badge = meta.split('·').next().unwrap_or("").trim().to_string();
            tables_box = tables_box.child(
                v_flex()
                    .px_2()
                    .py(px(6.0))
                    .gap(px(2.0))
                    .rounded_sm()
                    .bg(rgb(if is_active { p.active } else { p.surface }))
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
                                    .font_weight(if is_active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                    .text_color(rgb(if is_active { p.amber } else { p.fg }))
                                    .child(clean_name),
                            )
                            .child(pill(row_badge, p.elevated, p.muted)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.subtle))
                            .truncate()
                            .child(meta.clone()),
                    ),
            );
        }
    }
    schema_pane = schema_pane.child(tables_box);

    if let Some(hc) = history_card {
        let mut hist_box = v_flex()
            .pt_3()
            .gap_1()
            .border_t_1()
            .border_color(p.border)
            .child(section_hdr("执行历史", p));
        for (k, v) in hc.rows.iter().take(6) {
            hist_box = hist_box.child(
                v_flex()
                    .p_2()
                    .gap(px(2.0))
                    .rounded_sm()
                    .bg(rgb(p.inset))
                    .child(div().text_xs().text_color(rgb(p.emerald)).child(k.clone()))
                    .child(div().text_xs().text_color(rgb(p.muted)).truncate().child(v.clone())),
            );
        }
        schema_pane = schema_pane.child(hist_box);
    }

    // 2. Right-Top SQL Editor Pane + EXPLAIN Bar
    let explain_line = explain_card
        .and_then(|c| c.rows.last().map(|(k, v)| format!("{k}: {v}")))
        .unwrap_or_else(|| "EXPLAIN QUERY PLAN ready".into());

    let sql_editor = v_flex()
        .flex_shrink_0()
        .p_3()
        .gap_2()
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
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(section_hdr("SQL 查询工作台", p))
                        .child(pill(data.status_badge.clone(), p.emerald_bg, p.emerald)),
                )
                .child(div().min_w_0().truncate().text_xs().text_color(rgb(p.muted)).child(data.header_subtitle.clone())),
        )
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .p_3()
                .gap_3()
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.inset))
                .items_start()
                .child(div().text_xs().text_color(rgb(p.subtle)).child("01"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.fg))
                        .child(active_sql),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(pill("EXPLAIN", p.amber_bg, p.amber))
                .child(div().min_w_0().truncate().text_xs().text_color(rgb(p.muted)).child(explain_line)),
        );

    // 3. Right-Bottom Dynamic Multi-Column Spreadsheet Grid
    let filtered = data.filtered_rows();
    let parsed_rows: Vec<(usize, String, String, Vec<(String, String)>)> = filtered
        .iter()
        .map(|(idx, r)| (*idx, r.key.clone(), r.label.clone(), parse_kv_columns(&r.value)))
        .collect();

    let mut col_names: Vec<String> = Vec::new();
    if let Some((_, _, _, first_kvs)) = parsed_rows.first() {
        for (k, _) in first_kvs {
            col_names.push(k.clone());
        }
    }
    let has_dynamic_cols = !col_names.is_empty();

    let mut grid_hdr = h_flex()
        .w_full()
        .h(px(34.0))
        .px_3()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(
            div()
                .w(px(64.0))
                .flex_shrink_0()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.subtle))
                .child("#"),
        )
        .child(
            div()
                .w(px(128.0))
                .flex_shrink_0()
                .pr_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.amber))
                .child("PRIMARY KEY"),
        );
    if has_dynamic_cols {
        for c in &col_names {
            grid_hdr = grid_hdr.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .border_l_1()
                    .border_color(p.border)
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.muted))
                    .truncate()
                    .child(c.clone()),
            );
        }
    } else {
        grid_hdr = grid_hdr.child(
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.muted))
                .child("VALUES"),
        );
    }

    let mut grid_body = v_flex().flex_1().min_h_0().w_full().bg(rgb(p.canvas)).overflow_hidden();
    for (pos, (idx, key, label, kvs)) in parsed_rows.iter().enumerate() {
        let is_sel = data.selected_row == Some(*idx);
        let bg = if is_sel { p.active } else if pos % 2 == 1 { p.surface } else { p.canvas };
        let cb = on_select_row.clone();
        let row_idx = *idx;
        let mut r_el = h_flex()
            .id(SharedString::from(format!("sql-grid-row-{row_idx}")))
            .w_full()
            .h(px(36.0))
            .px_3()
            .items_center()
            .cursor_pointer()
            .border_b_1()
            .border_color(p.border)
            .bg(rgb(bg))
            .child(div().w(px(64.0)).flex_shrink_0().text_xs().text_color(rgb(p.subtle)).child(key.clone()))
            .child(
                div()
                    .w(px(128.0))
                    .flex_shrink_0()
                    .pr_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.fg))
                    .truncate()
                    .child(label.clone()),
            );
        if has_dynamic_cols {
            for c in &col_names {
                let val = kvs
                    .iter()
                    .find(|(k, _)| k == c)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| "NULL".into());
                r_el = r_el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px_2()
                        .border_l_1()
                        .border_color(p.border)
                        .text_xs()
                        .text_color(rgb(p.fg))
                        .truncate()
                        .child(val),
                );
            }
        } else {
            let raw_val = filtered.get(pos).map(|(_, r)| r.value.clone()).unwrap_or_default();
            r_el = r_el.child(div().flex_1().min_w_0().px_2().text_xs().text_color(rgb(p.fg)).truncate().child(raw_val));
        }
        if let Some(cb) = cb {
            r_el = r_el.on_click(move |_, w, cx| cb(row_idx, w, cx));
        }
        grid_body = grid_body.child(r_el);
    }

    let right_main = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .child(sql_editor)
        .child(grid_hdr)
        .child(grid_body);

    let mut out = h_flex()
        .flex_1()
        .size_full()
        .overflow_hidden()
        .child(schema_pane)
        .child(right_main);

    if show_inspector {
        if let Some(ref model) = data.contextual_inspector {
            let mut insp = v_flex()
                .w(px(268.0))
                .flex_shrink_0()
                .h_full()
                .p_4()
                .gap_3()
                .border_l_1()
                .border_color(p.border)
                .bg(rgb(p.surface))
                .overflow_hidden()
                .child(
                    v_flex()
                        .p_3()
                        .gap_1()
                        .rounded_md()
                        .border_1()
                        .border_color(p.border)
                        .bg(rgb(p.elevated))
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(rgb(p.fg)).child(model.title.clone()))
                        .child(div().text_xs().text_color(rgb(p.muted)).child(model.subtitle.clone())),
                );
            for sec in &model.sections {
                let mut sb = v_flex().gap_1().child(section_hdr(sec.title.clone(), p));
                for f in &sec.fields {
                    sb = sb.child(kv_row(f.label.clone(), f.value.clone(), p));
                }
                insp = insp.child(sb);
            }
            out = out.child(insp);
        }
    }

    out
}
