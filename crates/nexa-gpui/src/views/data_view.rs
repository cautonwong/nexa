//! Bespoke TablePlus-style SQLite & Data Studio UI.
//!
//! Left  : Schema Explorer (tables, row counts, column lists) + Query History
//! Center: Top Consolas SQL Query Workbench with EXPLAIN strip + Bottom Full-Bleed Bordered Spreadsheet Grid
//! Right : Selected Row Field Inspector + Table Structure & Indexing

extern crate gpui_kit as gpui;

use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::archetypes::{ActionTriggerCallback, RowSelectCallback};
use crate::live_data::LiveShellData;
use crate::views::{Palette, kv_row, pill, section_hdr};

fn parse_kv_pairs(s: &str) -> Vec<(String, String)> {
    s.split("  ·  ")
        .filter_map(|seg| {
            let (k, v) = seg.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

pub fn render(
    data: &LiveShellData,
    p: Palette,
    show_inspector: bool,
    on_select_row: Option<RowSelectCallback>,
    on_trigger_action: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let schema_card = data.inspector_cards.iter().find(|c| c.id == "schema-tree" || c.title.contains("SCHEMA"));
    let hist_card = data.inspector_cards.iter().find(|c| c.id == "query-history" || c.title.contains("HISTORY"));
    let explain_card = data.inspector_cards.iter().find(|c| c.id == "query-advisor" || c.id == "explain-advisor" || c.title.contains("EXPLAIN"));

    let active_sql = hist_card
        .and_then(|c| c.rows.first())
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| "SELECT * FROM \"calibration_audit\" LIMIT 200".into());

    // 1. Left Schema Explorer + Query History
    let mut left = v_flex()
        .w(px(260.0))
        .flex_shrink_0()
        .h_full()
        .p_3()
        .gap_3()
        .border_r_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .overflow_hidden();

    if let Some(sc) = schema_card {
        let mut tbl_list = v_flex().gap(px(5.0)).child(
            h_flex()
                .justify_between()
                .items_center()
                .child(section_hdr("数据表 SCHEMA", p))
                .child(pill(sc.badge.clone(), p.elevated, p.muted)),
        );
        for (i, (tbl_name, meta)) in sc.rows.iter().enumerate() {
            let is_act = active_sql.contains(tbl_name);
            let cb = on_trigger_action.clone();
            let row_badge = meta.split('·').next().unwrap_or(meta).trim().to_string();
            let cols_meta = meta.split('·').nth(1).unwrap_or("").trim().to_string();
            let mut item = v_flex()
                .id(SharedString::from(format!("sql-tbl-{i}")))
                .p_2()
                .gap(px(3.0))
                .rounded_sm()
                .cursor_pointer()
                .border_1()
                .border_color(if is_act { rgb(p.amber).into() } else { p.border })
                .bg(rgb(if is_act { p.active } else { p.elevated }))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .font_family("Consolas")
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(if is_act { p.amber } else { p.fg }))
                                .truncate()
                                .child(tbl_name.clone()),
                        )
                        .child(pill(row_badge, p.inset, p.muted)),
                )
                .child(
                    div()
                        .font_family("Consolas")
                        .text_xs()
                        .text_color(rgb(p.subtle))
                        .truncate()
                        .child(cols_meta),
                );
            let clean_tbl = tbl_name.trim().trim_start_matches('▶').trim().to_string();
            if let Some(cb) = cb {
                item = item.on_click(move |_, w, cx| {
                    cb(format!("select-table:{clean_tbl}"), w, cx)
                });
            }
            tbl_list = tbl_list.child(item);
        }
        left = left.child(tbl_list);
    }

    if let Some(hc) = hist_card {
        let mut hist = v_flex().pt_2().gap(px(5.0)).border_t_1().border_color(p.border).child(section_hdr("执行历史", p));
        for (k, v) in hc.rows.iter().take(6) {
            hist = hist.child(
                v_flex()
                    .p_2()
                    .gap(px(2.0))
                    .rounded_sm()
                    .bg(rgb(p.inset))
                    .child(div().font_family("Consolas").text_xs().text_color(rgb(p.emerald)).child(k.clone()))
                    .child(div().font_family("Consolas").text_xs().text_color(rgb(p.muted)).truncate().child(v.clone())),
            );
        }
        left = left.child(hist);
    }

    // 2. Center: Monospace SQL Query Workbench + Full-Bleed Bordered Spreadsheet Grid
    let mut sql_pane = v_flex()
        .flex_shrink_0()
        .p_3()
        .gap_2()
        .border_b_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(
            h_flex()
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
                .child(
                    div()
                        .font_family("Consolas")
                        .text_xs()
                        .text_color(rgb(p.subtle))
                        .truncate()
                        .child(data.header_subtitle.clone()),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .p_3()
                .gap_3()
                .items_center()
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.inset))
                .child(div().font_family("Consolas").text_xs().text_color(rgb(p.subtle)).child("01"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family("Consolas")
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.fg))
                        .child(active_sql.clone()),
                )
                .child(pill("SQLite WAL", p.elevated, p.amber)),
        );

    if let Some(ec) = explain_card {
        if let Some((ek, ev)) = ec.rows.first() {
            sql_pane = sql_pane.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(pill("EXPLAIN", p.amber_bg, p.amber))
                    .child(div().text_xs().text_color(rgb(p.muted)).child(format!("{ek}: {ev}"))),
            );
        }
    }

    // Dynamic multi-column grid parsed from key=value pairs
    let filtered: Vec<(usize, crate::live_data::LiveDataRow)> = data
        .filtered_rows()
        .into_iter()
        .map(|(i, r)| (i, r.clone()))
        .collect();
    let dynamic_cols: Vec<String> = filtered
        .first()
        .map(|(_, r)| parse_kv_pairs(&r.value).into_iter().map(|(k, _)| k).collect())
        .unwrap_or_default();
    let row_count = filtered.len();
    let selected = data.selected_row;
    let on_sel = on_select_row.clone();

    let mut grid_hdr = h_flex()
        .w_full()
        .h(px(32.0))
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(
            div()
                .w(px(58.0))
                .h_full()
                .flex()
                .items_center()
                .px_3()
                .flex_shrink_0()
                .border_r_1()
                .border_color(p.border)
                .font_family("Consolas")
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.subtle))
                .child("#"),
        )
        .child(
            div()
                .w(px(120.0))
                .h_full()
                .flex()
                .items_center()
                .px_3()
                .flex_shrink_0()
                .border_r_1()
                .border_color(p.border)
                .font_family("Consolas")
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.amber))
                .child("PRIMARY KEY"),
        );
    for col_name in &dynamic_cols {
        grid_hdr = grid_hdr.child(
            div()
                .flex_1()
                .min_w(px(90.0))
                .h_full()
                .flex()
                .items_center()
                .px_3()
                .border_r_1()
                .border_color(p.border)
                .font_family("Consolas")
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.muted))
                .truncate()
                .child(col_name.clone()),
        );
    }
    if dynamic_cols.is_empty() {
        grid_hdr = grid_hdr.child(div().flex_1().px_3().text_xs().text_color(rgb(p.muted)).child("VALUES"));
    }

    let col_count_dyn = dynamic_cols.len();
    let grid_list = uniform_list(
        "sql-result-grid",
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
                    let pairs = parse_kv_pairs(&row.value);
                    let mut r_el = h_flex()
                        .id(SharedString::from(format!("sql-row-{idx}")))
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .h(px(32.0))
                        .items_center()
                        .cursor_pointer()
                        .border_b_1()
                        .border_color(p.border)
                        .bg(rgb(bg))
                        .child(
                            div()
                                .w(px(58.0))
                                .h_full()
                                .flex()
                                .items_center()
                                .px_3()
                                .flex_shrink_0()
                                .border_r_1()
                                .border_color(p.border)
                                .font_family("Consolas")
                                .text_xs()
                                .text_color(rgb(p.subtle))
                                .child(row.key.clone()),
                        )
                        .child(
                            div()
                                .w(px(120.0))
                                .h_full()
                                .flex()
                                .items_center()
                                .px_3()
                                .flex_shrink_0()
                                .border_r_1()
                                .border_color(p.border)
                                .font_family("Consolas")
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.fg))
                                .truncate()
                                .child(row.label.clone()),
                        );
                    if col_count_dyn > 0 {
                        for ci in 0..col_count_dyn {
                            let val = pairs.get(ci).map(|(_, v)| v.clone()).unwrap_or_else(|| "NULL".into());
                            let cell_col = match val.as_str() {
                                "PASS" | "SYNCED" | "OK" => p.emerald,
                                "WARN" | "RECAL" | "DRIFT_WARN" | "CALIB_PENDING" => p.amber,
                                "FAIL" | "CRITICAL" | "ALARM_OV" => p.red,
                                _ => p.fg,
                            };
                            let is_last = ci + 1 == col_count_dyn;
                            r_el = r_el.child(
                                div()
                                    .when(is_last, |d| d.flex_grow(2.0).flex_basis(px(180.0)))
                                    .when(!is_last, |d| d.flex_1())
                                    .min_w_0()
                                    .overflow_hidden()
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .px_2()
                                    .border_r_1()
                                    .border_color(p.border)
                                    .font_family("Consolas")
                                    .text_xs()
                                    .font_weight(if cell_col != p.fg { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                    .text_color(rgb(cell_col))
                                    .child(div().min_w_0().w_full().truncate().child(val)),
                            );
                        }
                    } else {
                        r_el = r_el.child(
                            div()
                                .flex_1()
                                .px_3()
                                .font_family("Consolas")
                                .text_xs()
                                .text_color(rgb(p.fg))
                                .truncate()
                                .child(row.value.clone()),
                        );
                    }
                    if let Some(cb) = cb {
                        r_el = r_el.on_click(move |_, w, cx| cb(idx, w, cx));
                    }
                    r_el
                })
                .collect()
        },
    )
    .flex_1()
    .size_full();

    let center = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(rgb(p.canvas))
        .overflow_hidden()
        .child(sql_pane)
        .child(grid_hdr)
        .child(div().flex_1().min_h_0().flex().flex_col().child(grid_list));

    let mut root = h_flex()
        .flex_1()
        .size_full()
        .overflow_hidden()
        .child(left)
        .child(center);

    // 3. Right Inspector: Selected Row Fields + Table Structure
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

        if let Some((_, sel_row)) = selected.and_then(|s| data.rows.get(s).map(|r| (s, r))).or_else(|| data.rows.first().map(|r| (0, r))) {
            let mut rec = v_flex()
                .p_3()
                .gap(px(6.0))
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.elevated))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(section_hdr("选中行字段检查器", p))
                        .child(pill(sel_row.label.clone(), p.amber_bg, p.amber)),
                );
            for (k, v) in parse_kv_pairs(&sel_row.value) {
                if v.len() > 26 {
                    rec = rec.child(
                        v_flex()
                            .gap(px(2.0))
                            .child(div().text_xs().text_color(rgb(p.muted)).child(k))
                            .child(div().font_family("Consolas").text_xs().text_color(rgb(p.fg)).child(v)),
                    );
                } else {
                    rec = rec.child(kv_row(k, v, p));
                }
            }
            right = right.child(rec);
        }

        if let Some(ref model) = data.contextual_inspector {
            let mut ctx = v_flex()
                .p_3()
                .gap(px(6.0))
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.elevated))
                .child(div().font_family("Consolas").text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(model.title.clone()))
                .child(div().text_xs().text_color(rgb(p.muted)).child(model.subtitle.clone()));
            for sec in &model.sections {
                ctx = ctx.child(div().pt_1().child(section_hdr(sec.title.clone(), p)));
                for f in &sec.fields {
                    ctx = ctx.child(kv_row(f.label.clone(), f.value.clone(), p));
                }
            }
            right = right.child(ctx);
        }
        root = root.child(right);
    }
    root
}
