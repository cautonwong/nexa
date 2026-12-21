//! Bespoke Ops Console UI for Nexa Agent Mission Control.
//!
//! Top SHA-256 Audit Chain Integrity Banner + Left Approval & Audit Event Stream
//! (with inline Approve / Deny action buttons on pending items) + Right Payload/Chain
//! Inspector, Team Budget Progress Bars, and MCP Server Posture.

extern crate gpui_kit as gpui;

use gpui_kit::component::*;
use gpui_kit::*;

use crate::archetypes::{ActionTriggerCallback, RowSelectCallback};
use crate::live_data::LiveShellData;
use crate::views::{Palette, kv_row, pill, progress_track, section_hdr};

fn parse_pct(s: &str) -> f32 {
    if let Some(open) = s.find('(') {
        if let Some(pct_i) = s[open..].find('%') {
            if let Ok(v) = s[open + 1..open + pct_i].trim().parse::<f32>() {
                return v.clamp(0.0, 100.0);
            }
        }
    }
    0.0
}

pub fn render(
    data: &LiveShellData,
    p: Palette,
    show_inspector: bool,
    on_select_row: Option<RowSelectCallback>,
    on_trigger_action: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let chain_broken = data
        .inspector_cards
        .iter()
        .find(|c| c.id == "audit-status")
        .and_then(|c| c.rows.iter().find(|(k, _)| k == "Chain Integrity"))
        .is_some_and(|(_, v)| v.contains("BROKEN") || v.contains("FAIL"));
    let has_pending = data.status_badge.contains("PENDING");
    let (banner_lbl, banner_bg, banner_fg) = if chain_broken {
        ("● CHAIN BROKEN", p.red_bg, p.red)
    } else if has_pending {
        ("● SHA-256 INTACT · PENDING", p.amber_bg, p.amber)
    } else {
        ("● SHA-256 CHAIN INTACT", p.emerald_bg, p.emerald)
    };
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
            h_flex()
                .gap_3()
                .items_center()
                .min_w_0()
                .child(pill(banner_lbl, banner_bg, banner_fg))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.fg))
                        .truncate()
                        .child(data.header_subtitle.clone()),
                ),
        )
        .child(
            div()
                .font_family("Consolas")
                .text_xs()
                .text_color(rgb(p.subtle))
                .child("Control Plane · SQLite WAL"),
        );

    // Left/Center: Live Approval & Audit Event Stream
    let filtered = data.filtered_rows();
    let selected = data.selected_row;
    let mut stream = v_flex()
        .id("agent-audit-stream")
        .flex_1()
        .min_w_0()
        .h_full()
        .p_4()
        .gap_2()
        .bg(rgb(p.canvas))
        .overflow_y_scroll()
        .child(
            h_flex()
                .pb_1()
                .justify_between()
                .items_center()
                .child(section_hdr("实时审批队列与 SHA-256 工具审计流", p))
                .child(pill(format!("{} 条记录", filtered.len()), p.elevated, p.muted)),
        );

    for (idx, row) in &filtered {
        let is_sel = selected == Some(*idx);
        let tag = row.tag.as_deref().unwrap_or("OK");
        let is_pending = tag.contains("AWAITING") || tag.contains("PENDING");
        let (tbg, tfg) = if tag.contains("BLOCKED") || tag.contains("DENIED") || tag.contains("PHISHING") {
            (p.red_bg, p.red)
        } else if is_pending || tag.contains("QUEUED") {
            (p.amber_bg, p.amber)
        } else {
            (p.emerald_bg, p.emerald)
        };
        let (actor, tool) = row
            .label
            .split_once("->")
            .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
            .unwrap_or_else(|| (row.label.clone(), String::new()));

        let cb = on_select_row.clone();
        let mut card = v_flex()
            .id(SharedString::from(format!("agent-ev-{idx}")))
            .w_full()
            .p_3()
            .gap(px(6.0))
            .rounded_md()
            .cursor_pointer()
            .border_1()
            .border_color(if is_sel || is_pending { rgb(p.amber).into() } else { p.border })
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
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.fg))
                                    .truncate()
                                    .child(actor),
                            )
                            .child(div().text_xs().text_color(rgb(p.subtle)).child("→"))
                            .child(pill(tool, p.amber_bg, p.amber)),
                    )
                    .child(pill(tag.to_string(), tbg, tfg)),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .font_family("Consolas")
                            .text_xs()
                            .text_color(rgb(p.subtle))
                            .truncate()
                            .child(row.value.clone()),
                    )
                    .child(
                        if is_pending {
                            let on_app = on_trigger_action.clone();
                            let on_den = on_trigger_action.clone();
                            let mut act_row = h_flex().gap_2().items_center().flex_shrink_0();
                            let mut btn_ok = div()
                                .id(SharedString::from(format!("agent-approve-{idx}")))
                                .px_3()
                                .py(px(3.0))
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(rgb(p.emerald_bg))
                                .border_1()
                                .border_color(rgb(p.emerald))
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.emerald))
                                .child("批准执行");
                            let approve_key = row.key.clone();
                            if let Some(cb) = on_app {
                                btn_ok = btn_ok.on_click(move |_, w, cx| {
                                    cb(format!("approve:{approve_key}"), w, cx)
                                });
                            }
                            let mut btn_no = div()
                                .id(SharedString::from(format!("agent-deny-{idx}")))
                                .px_3()
                                .py(px(3.0))
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(rgb(p.red_bg))
                                .border_1()
                                .border_color(rgb(p.red))
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.red))
                                .child("拒绝");
                            let deny_key = row.key.clone();
                            if let Some(cb) = on_den {
                                btn_no = btn_no.on_click(move |_, w, cx| {
                                    cb(format!("deny:{deny_key}"), w, cx)
                                });
                            }
                            act_row = act_row.child(btn_ok).child(btn_no);
                            act_row.into_any_element()
                        } else {
                            div()
                                .font_family("Consolas")
                                .text_xs()
                                .text_color(rgb(p.subtle))
                                .child("SHA-256 VERIFIED")
                                .into_any_element()
                        },
                    ),
            );
        if let Some(cb) = cb {
            let row_idx = *idx;
            card = card.on_click(move |_, w, cx| cb(row_idx, w, cx));
        }
        stream = stream.child(card);
    }

    // Right Panel: Selected Event Inspector + Budget Bars + Security Posture + MCP Servers
    let mut body = h_flex().flex_1().min_h_0().w_full().overflow_hidden().child(stream);
    if show_inspector {
        let mut right = v_flex()
            .id("agent-right-inspector")
            .w(px(370.0))
            .flex_shrink_0()
            .h_full()
            .p_3()
            .gap_2()
            .border_l_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .overflow_y_scroll();

        // Selected Event Payload & Policy Gate Proof
        if let Some(sel_row) = selected.and_then(|s| data.rows.get(s)).or_else(|| data.rows.first()) {
            let sel_tag = sel_row.tag.as_deref().unwrap_or("VERIFIED");
            let (sbg, sfg) = if sel_tag.contains("BLOCKED") {
                (p.red_bg, p.red)
            } else if sel_tag.contains("AWAITING") || sel_tag.contains("QUEUED") {
                (p.amber_bg, p.amber)
            } else {
                (p.emerald_bg, p.emerald)
            };
            let (sel_actor, sel_tool) = sel_row
                .label
                .split_once("->")
                .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
                .unwrap_or_else(|| (sel_row.label.clone(), String::new()));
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
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(section_hdr("选中事件载荷与链校验", p))
                            .child(pill(sel_tag.to_string(), sbg, sfg)),
                    )
                    .child(
                        v_flex()
                            .p_2()
                            .gap(px(3.0))
                            .rounded_sm()
                            .border_1()
                            .border_color(p.border)
                            .bg(rgb(p.inset))
                            .child(kv_row("event_id", sel_row.key.clone(), p))
                            .child(kv_row("actor", sel_actor, p))
                            .child(kv_row("tool", sel_tool, p))
                            .child(kv_row("digest", sel_row.value.clone(), p)),
                    ),
            );
        }

        if let Some(budget_card) = data.inspector_cards.iter().find(|c| c.id == "budget-ledger") {
            let mut bcard = v_flex()
                .p_3()
                .gap(px(8.0))
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.elevated))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(section_hdr("团队预算配额 (SQLITE)", p))
                        .child(pill(budget_card.badge.clone(), p.amber_bg, p.amber)),
                );
            for (team, val) in &budget_card.rows {
                let pct = parse_pct(val);
                let bar_col = if pct >= 80.0 { p.red } else if pct >= 50.0 { p.amber } else { p.emerald };
                bcard = bcard.child(
                    v_flex()
                        .gap(px(4.0))
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .child(div().font_family("Consolas").text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(team.clone()))
                                .child(div().font_family("Consolas").text_xs().text_color(rgb(p.muted)).child(val.clone())),
                        )
                        .child(progress_track(pct, bar_col, p)),
                );
            }
            right = right.child(bcard);
        }

        for card in data.inspector_cards.iter().filter(|c| c.id != "budget-ledger") {
            let mut c = v_flex()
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
                        .gap_2()
                        .child(section_hdr(card.title.clone(), p))
                        .child(pill(card.badge.clone(), p.inset, p.muted)),
                );
            for (k, v) in &card.rows {
                c = c.child(kv_row(k.clone(), v.clone(), p));
            }
            right = right.child(c);
        }
        body = body.child(right);
    }

    v_flex()
        .flex_1()
        .size_full()
        .bg(rgb(p.canvas))
        .overflow_hidden()
        .child(banner)
        .child(body)
}
