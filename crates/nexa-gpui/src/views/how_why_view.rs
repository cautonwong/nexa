//! Bespoke Sourcegraph/Cursor-style Codebase Explorer UI for Nexa How & Why.
//!
//! Left  : Scrollable Code Anchor & Symbol Navigator (file:line + layer badge)
//! Right : Real Multi-Line Source Code Viewer (18 lines with Consolas line numbers
//!         & highlighted anchor line) + Architecture Concepts + Token Savings Meter

extern crate gpui_kit as gpui;

use std::fs;
use std::path::Path;

use gpui_kit::component::*;
use gpui_kit::*;

use crate::archetypes::RowSelectCallback;
use crate::live_data::LiveShellData;
use crate::views::{Palette, kv_row, pill, progress_track, section_hdr};

fn parse_saved_pct(s: &str) -> f32 {
    if let Some(i) = s.find('%') {
        let prefix = &s[..i];
        let num: String = prefix
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if let Ok(v) = num.parse::<f32>() {
            return v.clamp(0.0, 100.0);
        }
    }
    100.0
}

/// Read real multi-line source context around `file:line` from current working directory.
fn load_source_excerpt(key_with_line: &str, fallback_sig: &str) -> Vec<(usize, String, bool)> {
    // key looks like `#1 crates/nexa-gpui/src/lib.rs:233` or `crates/...:42`
    let cleaned = key_with_line
        .split_whitespace()
        .last()
        .unwrap_or(key_with_line);
    if let Some((path_str, line_str)) = cleaned.rsplit_once(':') {
        if let Ok(target_line) = line_str.parse::<usize>() {
            let candidates = [
                Path::new(path_str).to_path_buf(),
                std::env::current_dir().unwrap_or_default().join(path_str),
            ];
            for cand in candidates {
                if let Ok(content) = fs::read_to_string(&cand) {
                    let lines: Vec<&str> = content.lines().collect();
                    if !lines.is_empty() {
                        let start = target_line.saturating_sub(3).max(1);
                        let end = (start + 10).min(lines.len());
                        return (start..=end)
                            .map(|ln| (ln, lines[ln - 1].to_string(), ln == target_line))
                            .collect();
                    }
                }
            }
        }
    }
    vec![(1, fallback_sig.to_string(), true)]
}

pub fn render(
    data: &LiveShellData,
    p: Palette,
    on_select_row: Option<RowSelectCallback>,
) -> impl IntoElement {
    let filtered: Vec<(usize, crate::live_data::LiveDataRow)> = data
        .filtered_rows()
        .into_iter()
        .map(|(i, r)| (i, r.clone()))
        .collect();
    let row_count = filtered.len();
    let selected = data.selected_row.unwrap_or(0);
    let sel_row = data.rows.get(selected).or_else(|| data.rows.first());


    // Top Repo & Token Savings Banner
    let banner = h_flex()
        .w_full()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .gap_3()
        .justify_between()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(
            div()
                .font_family("Consolas")
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.fg))
                .truncate()
                .child(data.header_subtitle.clone()),
        )
        .child(pill(data.status_badge.clone(), p.emerald_bg, p.emerald));

    // Left Pane: Code Anchors & Symbols Navigator
    let on_sel = on_select_row.clone();
    let sym_list = uniform_list(
        "how-why-symbols",
        row_count,
        move |range, _w, _cx| {
            range
                .map(|pos| {
                    let (idx, ref row) = filtered[pos];
                    let is_sel = selected == idx;
                    let cb = on_sel.clone();
                    let mut item = h_flex()
                        .id(SharedString::from(format!("hw-sym-{idx}")))
                        .w_full()
                        .h(px(48.0))
                        .px_3()
                        .gap_2()
                        .items_center()
                        .cursor_pointer()
                        .border_b_1()
                        .border_color(p.border)
                        .bg(rgb(if is_sel { p.active } else { p.surface }))
                        .child(
                            div()
                                .w(px(2.0))
                                .h(px(26.0))
                                .flex_shrink_0()
                                .rounded_xs()
                                .bg(rgb(if is_sel { p.amber } else { p.surface })),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .font_family("Consolas")
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(if is_sel { p.fg } else { p.muted }))
                                        .truncate()
                                        .child(if row.label == "code-match" {
                                            row.key
                                                .rsplit('/')
                                                .next()
                                                .unwrap_or(&row.key)
                                                .to_string()
                                        } else {
                                            row.label.clone()
                                        }),
                                )
                                .child(
                                    div()
                                        .font_family("Consolas")
                                        .text_xs()
                                        .text_color(rgb(p.subtle))
                                        .truncate()
                                        .child(row.key.clone()),
                                ),
                        )
                        .child(pill(
                            row.tag.clone().unwrap_or_else(|| "sym".into()),
                            p.inset,
                            p.muted,
                        ));
                    if let Some(cb) = cb {
                        item = item.on_click(move |_, w, cx| cb(idx, w, cx));
                    }
                    item
                })
                .collect()
        },
    )
    .flex_1()
    .size_full();

    let left = v_flex()
        .w(px(330.0))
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
                .child(pill(format!("{row_count} 项"), p.elevated, p.muted)),
        )
        .child(div().flex_1().min_h_0().flex().flex_col().child(sym_list));

    // Right Pane: Real Multi-Line Source Code Viewer + Architecture Overview + Telemetry Cards
    let mut right = v_flex()
        .id("hw-right-detail")
        .flex_1()
        .min_w_0()
        .h_full()
        .p_3()
        .gap_2()
        .bg(rgb(p.canvas))
        .overflow_y_scroll();

    if let Some(row) = sel_row {
        let excerpt = load_source_excerpt(&row.key, &row.value);
        let mut code_box = v_flex()
            .w_full()
            .py_1()
            .rounded_sm()
            .border_1()
            .border_color(p.border)
            .bg(rgb(p.inset));
        for (ln, text, is_target) in excerpt {
            code_box = code_box.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py(px(1.0))
                    .gap_3()
                    .items_center()
                    .bg(rgb(if is_target { p.amber_bg } else { p.inset }))
                    .child(
                        div()
                            .w(px(40.0))
                            .flex_shrink_0()
                            .font_family("Consolas")
                            .text_xs()
                            .text_color(rgb(if is_target { p.amber } else { p.subtle }))
                            .child(format!("{ln:>4}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family("Consolas")
                            .text_xs()
                            .font_weight(if is_target { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .text_color(rgb(if is_target { p.fg } else { p.muted }))
                            .child(text),
                    ),
            );
        }
        right = right.child(
            v_flex()
                .p_3()
                .gap_2()
                .rounded_md()
                .border_1()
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
                                .min_w_0()
                                .child(pill(row.key.clone(), p.amber_bg, p.amber))
                                .child(
                                    div()
                                        .font_family("Consolas")
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(p.fg))
                                        .truncate()
                                        .child(row.label.clone()),
                                ),
                        )
                        .child(pill(row.tag.clone().unwrap_or_else(|| "symbol".into()), p.elevated, p.muted)),
                )
                .child(code_box),
        );
    }

    // Architecture / Concepts Answer Card
    if let Some(ans) = data.inspector_cards.iter().find(|c| matches!(c.id.as_str(), "how-overview" | "why-evidence" | "arch-summary")) {
        let mut acard = v_flex()
            .p_3()
            .gap(px(6.0))
            .rounded_md()
            .border_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(section_hdr(ans.title.clone(), p))
                    .child(pill(ans.badge.clone(), p.elevated, p.muted)),
            );
        for (k, v) in &ans.rows {
            acard = acard.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .items_start()
                    .py(px(3.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .w(px(90.0))
                            .flex_shrink_0()
                            .font_family("Consolas")
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.amber))
                            .child(k.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(rgb(p.fg))
                            .child(v.clone()),
                    ),
            );
        }
        right = right.child(acard);
    }

    // Bottom 2-column Telemetry: Token Savings Meter + Repo & AI Connection
    let mut bottom_row = h_flex().w_full().min_w_0().gap_3();
    if let Some(tok) = data.inspector_cards.iter().find(|c| c.id == "token-meter") {
        let pct = parse_saved_pct(&tok.badge);
        let mut tcard = v_flex()
            .flex_1()
            .min_w_0()
            .p_3()
            .gap(px(6.0))
            .rounded_md()
            .border_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(section_hdr("TOKEN 节省仪表", p))
                    .child(pill(tok.badge.clone(), p.emerald_bg, p.emerald)),
            )
            .child(progress_track(pct, p.emerald, p));
        for (k, v) in &tok.rows {
            tcard = tcard.child(kv_row(k.clone(), v.clone(), p));
        }
        bottom_row = bottom_row.child(tcard);
    }
    if let Some(repo) = data.inspector_cards.iter().find(|c| c.id == "ai-repo-config") {
        let mut rcard = v_flex()
            .flex_1()
            .min_w_0()
            .p_3()
            .gap(px(6.0))
            .rounded_md()
            .border_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(section_hdr("代码库与模型连接", p))
                    .child(pill(repo.badge.clone(), p.elevated, p.muted)),
            );
        for (k, v) in &repo.rows {
            rcard = rcard.child(kv_row(k.clone(), v.clone(), p));
        }
        bottom_row = bottom_row.child(rcard);
    }
    right = right.child(bottom_row);

    v_flex()
        .flex_1()
        .size_full()
        .bg(rgb(p.canvas))
        .overflow_hidden()
        .child(banner)
        .child(h_flex().flex_1().min_h_0().w_full().overflow_hidden().child(left).child(right))
}
