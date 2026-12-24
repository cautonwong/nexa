//! Chairman Sovereign Cockpit (Linear x Orca x Industrial Precision):
//! - Level 1: Full-height split — Hairline Telemetry Strip + Company Directory Table | Live Chairman HITL Queue & Fleet Pulse
//! - Level 2: Full-height split — Sovereign Org Topology Tree with inline clickable Bots | Company Governance & Active Missions
//! - Level 3: Full-height Master-Detail — Flat Hairline Bot Roster | Live Output/Diff Workbench & Guardrail Inspector

#![cfg(feature = "gpui-host")]

use std::collections::BTreeSet;

use nexa_sdk::gpui_host::gpui_kit::component::input::{Input, InputState};
use nexa_sdk::gpui_host::gpui_kit::component::resizable::{h_resizable, resizable_panel};
use nexa_sdk::gpui_host::gpui_kit::component::scroll::ScrollableElement as _;
use nexa_sdk::gpui_host::gpui_kit::component::*;
use nexa_sdk::gpui_host::gpui_kit::prelude::*;
use nexa_sdk::gpui_host::gpui_kit::*;

use crate::bot_foundry::BotSpec;
use crate::enterprise::{EnterpriseInstance, SlotRoleKind};
use crate::mission_engine::{MissionRun, MissionStatus, NodeStatus, StageExecution};
use crate::org::{OrgChart, OrgPosition, OrgUnit, OrgUnitKind};
use crate::view::AutoForgeCockpit;
use crate::view_theme::{
    contrast_btn, diff_line, hairline_v, kv_row, mono, monogram, neutral_tag, pill, primary_btn,
    section_hdr, status_dot, subtle_action, ui_text, Palette,
};
use crate::workspace::AutoForgeWorkspace;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoldingDrill {
    Companies,
    OrgChart { company_id: String },
    DeptBots { company_id: String, unit_id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldingFilter {
    All,
    HitlOnly,
    RunningOnly,
    KilledOnly,
}

pub struct HoldingViewState<'a> {
    pub drill: &'a HoldingDrill,
    pub filter: HoldingFilter,
    pub search_input: &'a Entity<InputState>,
    pub mission_input: &'a Entity<InputState>,
    pub hitl_note_input: &'a Entity<InputState>,
    pub selected_pos_id: Option<&'a str>,
}

pub fn render_holding_view(
    ws: &AutoForgeWorkspace,
    st: HoldingViewState<'_>,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    match st.drill {
        HoldingDrill::Companies => render_company_directory(ws, st.filter, st.search_input, st.mission_input, st.hitl_note_input, p, cx),
        HoldingDrill::OrgChart { company_id } => render_company_org_chart(ws, company_id, p, cx),
        HoldingDrill::DeptBots { company_id, unit_id } => {
            render_department_bots(ws, company_id, unit_id, st.filter, st.search_input, st.selected_pos_id, p, cx)
        }
    }
}

/// Orca-style calm 2-level Company -> Department tree for the left rail.
pub fn render_sidebar_company_tree(
    ws: &AutoForgeWorkspace,
    active_company: &str,
    drill: &HoldingDrill,
    holding_mode: bool,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement {
    let mut tree = v_flex().gap(px(2.0));
    for (idx, ent) in ws.state.enterprises.iter().enumerate() {
        let cid = ent.enterprise_id.clone();
        let is_active_co = cid == active_company;
        let hitl = company_hitl_count(ws, &cid);
        let active_m = company_active_missions(ws, &cid);
        let dot = if ent.governance.kill_switch_active {
            p.red
        } else if hitl > 0 {
            p.accent
        } else if active_m > 0 {
            p.emerald
        } else {
            p.subtle
        };
        let hover_bg = p.hover;
        let cid_click = cid.clone();
        let is_co_selected = holding_mode && matches!(drill, HoldingDrill::OrgChart { company_id } if company_id == &cid);
        tree = tree.child(
            h_flex()
                .id(SharedString::from(format!("rail-co-{idx}")))
                .cursor_pointer()
                .w_full()
                .px(px(8.0))
                .py(px(5.0))
                .gap_2()
                .items_center()
                .justify_between()
                .rounded(px(5.0))
                .bg(rgb(if is_co_selected { p.selected } else if is_active_co { p.elevated } else { p.surface }))
                .hover(move |s| s.bg(rgb(hover_bg)))
                .on_click(cx.listener(move |this, _, _, cx| this.enter_company(cid_click.clone(), cx)))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(status_dot(dot))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_weight(if is_active_co { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(rgb(if is_active_co { p.fg } else { p.muted }))
                                .child(ent.name.clone()),
                        ),
                )
                .when(hitl > 0, |el| el.child(mono(format!("{hitl}"), p.accent))),
        );

        if is_active_co
            && let Some(chart) = ws.state.org_charts.get(&cid)
        {
            for (d_idx, unit) in department_units(chart).into_iter().enumerate() {
                let uid = unit.unit_id.clone();
                let cid_d = cid.clone();
                let uid_d = uid.clone();
                let is_dept_active = holding_mode
                    && matches!(drill, HoldingDrill::DeptBots { company_id, unit_id } if company_id == &cid && unit_id == &uid);
                let hover_d = p.hover;
                tree = tree.child(
                    h_flex()
                        .id(SharedString::from(format!("rail-dept-{idx}-{d_idx}")))
                        .cursor_pointer()
                        .w_full()
                        .pl(px(16.0))
                        .pr(px(8.0))
                        .py(px(4.0))
                        .gap(px(8.0))
                        .items_center()
                        .rounded(px(4.0))
                        .bg(rgb(if is_dept_active { p.selected } else { p.surface }))
                        .hover(move |s| s.bg(rgb(hover_d)))
                        .on_click(cx.listener(move |this, _, _, cx| this.enter_department(cid_d.clone(), uid_d.clone(), cx)))
                        .child(div().w(px(1.5)).h(px(11.0)).rounded_full().bg(rgb(if is_dept_active { p.accent } else { p.subtle })))
                        .child(div().flex_1().min_w_0().truncate().text_xs().text_color(rgb(if is_dept_active { p.fg } else { p.muted })).child(unit.name.clone())),
                );
            }
        }
    }
    tree
}

fn company_hitl_count(ws: &AutoForgeWorkspace, company_id: &str) -> usize {
    ws.state
        .missions
        .iter()
        .filter(|m| m.enterprise_id == company_id)
        .flat_map(|m| m.stages.iter())
        .filter(|s| s.status == NodeStatus::WaitingHitl)
        .count()
}

fn company_active_missions(ws: &AutoForgeWorkspace, company_id: &str) -> usize {
    ws.state
        .missions
        .iter()
        .filter(|m| m.enterprise_id == company_id && matches!(m.status, MissionStatus::Running | MissionStatus::AwaitingHitl))
        .count()
}

fn department_units(chart: &OrgChart) -> Vec<&OrgUnit> {
    let depts: Vec<&OrgUnit> = chart
        .units
        .iter()
        .filter(|u| matches!(u.kind, OrgUnitKind::Department | OrgUnitKind::Team))
        .collect();
    if depts.is_empty() { chart.units.iter().collect() } else { depts }
}

fn latest_stage_for_bot<'a>(
    ws: &'a AutoForgeWorkspace,
    company_id: &str,
    bot_id: &str,
) -> Option<(usize, usize, &'a MissionRun, &'a StageExecution)> {
    for (m_idx, mission) in ws.state.missions.iter().enumerate().rev() {
        if mission.enterprise_id != company_id {
            continue;
        }
        if let Some((s_idx, stage)) = mission.stages.iter().enumerate().rev().find(|(_, s)| s.bot_id == bot_id) {
            return Some((m_idx, s_idx, mission, stage));
        }
    }
    None
}

fn role_kind_label(kind: SlotRoleKind) -> &'static str {
    match kind {
        SlotRoleKind::Execution => "执行",
        SlotRoleKind::Review => "SoD 复核",
        SlotRoleKind::RiskCompliance => "风控合规",
        SlotRoleKind::Arbitration => "终局仲裁",
    }
}

fn is_oversight_role(kind: SlotRoleKind) -> bool {
    !matches!(kind, SlotRoleKind::Execution)
}

fn preview_lines(raw: &str, max_lines: usize, max_chars: usize) -> Vec<String> {
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(max_lines)
        .map(|line| {
            if line.chars().count() <= max_chars {
                line.to_string()
            } else {
                let head: String = line.chars().take(max_chars).collect();
                format!("{head}…")
            }
        })
        .collect()
}

fn diff_preview_lines(raw: &str, max_lines: usize, max_chars: usize) -> Vec<String> {
    let body: Vec<String> = raw.lines().map(str::trim)
        .filter(|l| !l.is_empty() && *l != "+" && *l != "-" && !l.starts_with("--- ") && !l.starts_with("+++ ") && !l.starts_with("@@"))
        .take(max_lines)
        .map(|line| if line.chars().count() <= max_chars { line.to_string() } else { format!("{}…", line.chars().take(max_chars).collect::<String>()) })
        .collect();
    if body.is_empty() { preview_lines(raw, max_lines, max_chars) } else { body }
}

fn hairline_bar(ratio: f32, fill_color: u32, p: Palette) -> impl IntoElement {
    div().w_full().h(px(2.5)).rounded_full().bg(rgb(p.inset)).overflow_hidden()
        .child(div().h_full().w(relative(ratio.clamp(0.0, 1.0))).rounded_full().bg(rgb(fill_color)))
}

fn telemetry_stat(label: &'static str, value: String, tone: u32, p: Palette) -> impl IntoElement {
    h_flex().gap(px(6.0)).items_baseline().flex_shrink_0()
        .child(div().text_xs().text_color(rgb(p.subtle)).child(label))
        .child(div().font_family("Consolas").text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(tone)).child(value))
}

fn seg_filter(id: &'static str, label: String, active: bool, target: HoldingFilter, p: Palette, cx: &mut Context<AutoForgeCockpit>) -> impl IntoElement {
    let hover_bg = p.hover;
    div().id(id).cursor_pointer().px(px(9.0)).py(px(3.5)).rounded(px(4.0))
        .bg(rgb(if active { p.elevated } else { p.canvas })).hover(move |s| s.bg(rgb(hover_bg)))
        .text_xs().font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
        .text_color(rgb(if active { p.fg } else { p.muted })).child(label)
        .on_click(cx.listener(move |this, _, _, cx| this.set_holding_filter(target, cx)))
}

// ============================================================================
// LEVEL 1: HOLDING DIRECTORY + CHAIRMAN SOVEREIGN HITL INBOX (SPLIT WORKSPACE)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn render_company_directory(
    ws: &AutoForgeWorkspace,
    filter: HoldingFilter,
    search_input: &Entity<InputState>,
    mission_input: &Entity<InputState>,
    hitl_note_input: &Entity<InputState>,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    let query = search_input.read(cx).value().trim().to_lowercase();
    let mut ranked: Vec<(&EnterpriseInstance, usize, usize)> = ws
        .state
        .enterprises
        .iter()
        .map(|ent| (ent, company_hitl_count(ws, &ent.enterprise_id), company_active_missions(ws, &ent.enterprise_id)))
        .collect();
    ranked.sort_by(|a, b| {
        b.0.governance.kill_switch_active.cmp(&a.0.governance.kill_switch_active)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.0.enterprise_id.cmp(&b.0.enterprise_id))
    });

    let all_count = ranked.len();
    let hitl_co_count = ranked.iter().filter(|(_, h, _)| *h > 0).count();
    let run_co_count = ranked.iter().filter(|(_, _, m)| *m > 0).count();
    let kill_co_count = ranked.iter().filter(|(e, _, _)| e.governance.kill_switch_active).count();
    let total_hitl: usize = ranked.iter().map(|(_, h, _)| *h).sum();
    let total_staffed: usize = ws.state.org_charts.values().map(|c| c.assignments.len()).sum();
    let total_seats: usize = ws.state.org_charts.values().map(|c| c.positions.len()).sum();
    let total_spent: f64 = ranked.iter().map(|(e, _, _)| e.governance.spent_token_usd).sum();
    let total_budget: f64 = ranked.iter().map(|(e, _, _)| e.governance.token_budget_usd.monthly_total_usd).sum();

    let visible: Vec<(&EnterpriseInstance, usize, usize)> = ranked
        .into_iter()
        .filter(|(ent, hitl, active_m)| {
            let pass_filter = match filter {
                HoldingFilter::All => true,
                HoldingFilter::HitlOnly => *hitl > 0,
                HoldingFilter::RunningOnly => *active_m > 0,
                HoldingFilter::KilledOnly => ent.governance.kill_switch_active,
            };
            let pass_q = query.is_empty()
                || ent.name.to_lowercase().contains(&query)
                || ent.enterprise_id.to_lowercase().contains(&query)
                || ent.process.name.to_lowercase().contains(&query);
            pass_filter && pass_q
        })
        .collect();

    let edge_count: usize = ws.state.enterprises.iter().map(|e| e.attached_edge_adapters.len()).sum();
    let evo_count = ws.state.feedback_queue.len();

    let hero = v_flex().w_full().px_6().pt_5().pb_4().gap_4()
        .child(
            h_flex().w_full().items_end().justify_between().gap_4()
                .child(
                    v_flex().gap(px(4.0)).min_w_0()
                        .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(rgb(p.fg)).child("控股集团总览"))
                        .child(
                            h_flex().gap(px(10.0)).items_center()
                                .child(mono(format!("{all_count:02} 子公司"), p.muted)).child(mono("·", p.subtle))
                                .child(mono(format!("{total_staffed}/{total_seats} Bots"), p.muted)).child(mono("·", p.subtle))
                                .child(mono(format!("${total_spent:.1}/${total_budget:.0}"), p.muted)).child(mono("·", p.subtle))
                                .child(mono(format!("EVO {evo_count}"), if evo_count > 0 { p.amber } else { p.subtle })).child(mono("·", p.subtle))
                                .child(mono(format!("边缘 {edge_count}"), p.subtle))
                                .when(total_hitl > 0, |el| el.child(mono("·", p.subtle)).child(mono(format!("{total_hitl} 待签批"), p.accent))),
                        ),
                )
                .child(contrast_btn("btn-forge-ent-home", "+ 孵化新公司", p).on_click(cx.listener(|this, _, _, cx| this.trigger_forge_enterprise(cx)))),
        )
        .child(
            h_flex().w_full().px_3().py(px(7.0)).gap(px(10.0)).items_center().rounded(px(8.0)).bg(rgb(p.surface)).border_1().border_color(p.border_strong)
                .child(mono(">", p.subtle))
                .child(div().flex_1().min_w_0().child(Input::new(mission_input).small()))
                .child(subtle_action("btn-dispatch-home", "下达指令 ↵", false, p).on_click(cx.listener(|this, _, _, cx| this.dispatch_mission_from_input(cx)))),
        );

    let section_bar = h_flex().w_full().px_6().pb(px(10.0)).gap_3().items_center().justify_between()
        .child(
            h_flex().gap_3().items_center().child(section_hdr("子公司", p))
                .child(
                    h_flex().gap(px(2.0)).items_center()
                        .child(seg_filter("flt-all", format!("全部 {all_count}"), filter == HoldingFilter::All, HoldingFilter::All, p, cx))
                        .child(seg_filter("flt-hitl", format!("待签批 {hitl_co_count}"), filter == HoldingFilter::HitlOnly, HoldingFilter::HitlOnly, p, cx))
                        .child(seg_filter("flt-run", format!("运行中 {run_co_count}"), filter == HoldingFilter::RunningOnly, HoldingFilter::RunningOnly, p, cx))
                        .child(seg_filter("flt-kill", format!("熔断 {kill_co_count}"), filter == HoldingFilter::KilledOnly, HoldingFilter::KilledOnly, p, cx)),
                ),
        )
        .child(div().w(px(210.0)).child(Input::new(search_input).small()));

    let mut company_rows = v_flex().w_full().px_6().gap(px(8.0));
    if visible.is_empty() {
        company_rows = company_rows.child(
            div()
                .w_full()
                .px_4()
                .py_6()
                .rounded(px(8.0))
                .bg(rgb(p.surface))
                .child(ui_text("当前筛选条件下无匹配子公司 · 点击「全部」或清空搜索框恢复", p.muted)),
        );
    } else {
        for (idx, (ent, hitl, active_m)) in visible.into_iter().enumerate() {
            company_rows = company_rows.child(render_company_row(ws, ent, hitl, active_m, idx, p, cx));
        }
    }

    let missions_section = render_holding_missions_strip(ws, p, cx);
    let scroll_body = v_flex()
        .w_full()
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .child(hero)
        .child(section_bar)
        .child(company_rows)
        .child(missions_section);

    let left_pane = v_flex().size_full().bg(rgb(p.canvas)).child(scroll_body);

    let right_pane = render_holding_sovereign_inbox(ws, hitl_note_input, p, cx);

    h_resizable("holding-l1-split")
        .child(resizable_panel().child(div().size_full().overflow_hidden().child(left_pane)))
        .child(
            resizable_panel()
                .size(px(356.0))
                .size_range(px(300.0)..px(500.0))
                .child(div().size_full().overflow_hidden().child(right_pane)),
        )
        .into_any_element()
}

fn company_status(ent: &EnterpriseInstance, hitl: usize, active_m: usize, p: Palette) -> (u32, String) {
    if ent.governance.kill_switch_active {
        (p.red, "已熔断".into())
    } else if hitl > 0 {
        (p.accent, format!("待签批 · {hitl}"))
    } else if active_m > 0 {
        (p.emerald, format!("运行中 · {active_m}"))
    } else {
        (p.subtle, "待命".into())
    }
}

fn render_company_row(
    ws: &AutoForgeWorkspace,
    ent: &EnterpriseInstance,
    hitl: usize,
    active_m: usize,
    idx: usize,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement {
    let cid = ent.enterprise_id.clone();
    let cid_cmd = ent.enterprise_id.clone();
    let chart = ws.state.org_charts.get(&ent.enterprise_id);
    let dept_count = chart.map(|c| department_units(c).len()).unwrap_or(0);
    let staffed = chart.map(|c| c.assignments.len()).unwrap_or(ent.staffing.len());
    let seats = chart.map(|c| c.positions.len()).unwrap_or(ent.process.slots.len());
    let gate_label = ent
        .process
        .stage_gates
        .get(ent.active_gate_index)
        .map(|g| g.gate_id.clone())
        .unwrap_or_else(|| "G0".into());
    let (dot, st_label) = company_status(ent, hitl, active_m, p);
    let budget_ratio = if ent.governance.token_budget_usd.monthly_total_usd > 0.0 {
        (ent.governance.spent_token_usd / ent.governance.token_budget_usd.monthly_total_usd) as f32
    } else {
        0.0
    };
    let hover_bg = p.hover;

    let mut gate_track = h_flex().gap(px(4.0)).items_center().flex_shrink_0();
    for (g_idx, g) in ent.process.stage_gates.iter().enumerate() {
        let color = if g_idx < ent.active_gate_index {
            p.emerald
        } else if g_idx == ent.active_gate_index {
            if hitl > 0 { p.accent } else { p.fg }
        } else {
            p.subtle
        };
        if g_idx > 0 {
            gate_track = gate_track.child(div().w(px(12.0)).h(px(1.0)).bg(p.border_strong));
        }
        gate_track = gate_track.child(
            h_flex()
                .gap(px(4.0))
                .items_center()
                .child(status_dot(color))
                .child(mono(g.gate_id.split('_').next().unwrap_or(&g.gate_id).to_string(), if g_idx == ent.active_gate_index { color } else { p.subtle })),
        );
    }

    h_flex()
        .id(SharedString::from(format!("co-row-{idx}")))
        .cursor_pointer()
        .w_full()
        .px_4()
        .py(px(14.0))
        .gap_4()
        .items_center()
        .rounded(px(8.0))
        .border_1()
        .border_color(if hitl > 0 { hsla(0.055, 0.85, 0.52, 0.25) } else { p.border })
        .bg(rgb(p.surface))
        .hover(move |s| s.bg(rgb(hover_bg)))
        .on_click(cx.listener(move |this, _, _, cx| this.enter_company(cid.clone(), cx)))
        .child(monogram(&ent.name, hitl > 0, p))
        .child(
            v_flex()
                .flex_1()
                .min_w(px(160.0))
                .gap(px(3.0))
                .child(div().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(ent.name.clone()))
                .child(ui_text(format!("{dept_count} 部门 · {staffed}/{seats} Bots · {gate_label}"), p.muted)),
        )
        .child(gate_track)
        .child(
            v_flex()
                .w(px(96.0))
                .flex_shrink_0()
                .gap(px(5.0))
                .items_end()
                .child(mono(format!("${:.1} / ${:.0}", ent.governance.spent_token_usd, ent.governance.token_budget_usd.monthly_total_usd), p.muted))
                .child(hairline_bar(budget_ratio, if budget_ratio > 0.75 { p.accent } else { p.muted }, p)),
        )
        .child(
            h_flex()
                .w(px(82.0))
                .flex_shrink_0()
                .gap(px(6.0))
                .items_center()
                .justify_end()
                .child(div().text_xs().font_weight(if hitl > 0 { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).text_color(rgb(dot)).child(st_label))
                .child(
                    div()
                        .id(SharedString::from(format!("co-deck-{idx}")))
                        .cursor_pointer()
                        .px(px(5.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .text_xs()
                        .text_color(rgb(p.subtle))
                        .hover(move |s| s.text_color(rgb(p.fg)))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_company_command_deck(cid_cmd.clone(), cx)))
                        .child("→"),
                ),
        )
}

fn render_holding_missions_strip(
    ws: &AutoForgeWorkspace,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement {
    let mut list = v_flex().w_full();
    for (idx, m) in ws.state.missions.iter().rev().take(6).enumerate() {
        let co_name = ws
            .state
            .enterprises
            .iter()
            .find(|e| e.enterprise_id == m.enterprise_id)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| m.enterprise_id.clone());
        let cid = m.enterprise_id.clone();
        let dir = preview_lines(&m.directive, 1, 56).into_iter().next().unwrap_or_default();
        let mut stage_track = h_flex().gap(px(6.0)).items_center().flex_shrink_0();
        for (si, st) in m.stages.iter().enumerate() {
            let sc = match st.status {
                NodeStatus::WaitingHitl => p.accent,
                NodeStatus::Passed | NodeStatus::Pinned => p.emerald,
                NodeStatus::ChangesRequested => p.amber,
                NodeStatus::Aborted => p.red,
                NodeStatus::Pending => p.subtle,
            };
            if si > 0 {
                stage_track = stage_track.child(div().w(px(8.0)).h(px(1.0)).bg(p.border_strong));
            }
            stage_track = stage_track.child(
                h_flex()
                    .gap(px(4.0))
                    .items_center()
                    .child(status_dot(sc))
                    .child(mono(st.gate_id.split('_').next().unwrap_or(&st.gate_id).to_string(), if st.status == NodeStatus::WaitingHitl { p.accent } else { p.subtle })),
            );
        }
        let hover_bg = p.surface;
        list = list.child(
            h_flex()
                .id(SharedString::from(format!("hold-msn-{idx}")))
                .cursor_pointer()
                .w_full()
                .px_3()
                .py(px(10.0))
                .gap_3()
                .items_center()
                .justify_between()
                .rounded(px(6.0))
                .border_b_1()
                .border_color(p.border)
                .hover(move |s| s.bg(rgb(hover_bg)))
                .on_click(cx.listener(move |this, _, _, cx| this.open_company_command_deck(cid.clone(), cx)))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(px(180.0))
                        .gap_3()
                        .items_center()
                        .child(mono(m.mission_id.clone(), p.subtle))
                        .child(ui_text(dir, p.fg))
                        .child(ui_text(co_name, p.subtle)),
                )
                .child(stage_track),
        );
    }
    v_flex()
        .w_full()
        .px_6()
        .pt_6()
        .pb_5()
        .gap_2()
        .child(
            h_flex()
                .w_full()
                .pb_1()
                .justify_between()
                .items_center()
                .child(section_hdr("活跃任务流水线", p))
                .child(mono(format!("{} MISSIONS", ws.state.missions.len()), p.subtle)),
        )
        .child(list)
}

fn render_holding_sovereign_inbox(
    ws: &AutoForgeWorkspace,
    hitl_note_input: &Entity<InputState>,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement {
    let mut pending = Vec::new();
    for (m_idx, mission) in ws.state.missions.iter().enumerate() {
        for (s_idx, st) in mission.stages.iter().enumerate() {
            if st.status == NodeStatus::WaitingHitl {
                pending.push((m_idx, s_idx, mission, st));
            }
        }
    }

    let mut queue = v_flex().gap_0();
    if pending.is_empty() {
        queue = queue.child(
            div()
                .px_4()
                .py_5()
                .border_b_1()
                .border_color(p.border)
                .child(ui_text("全部子公司自治运行中 · 当前无待董事长签批事项", p.subtle)),
        );
    } else {
        for (i, (m_idx, s_idx, mission, st)) in pending.iter().enumerate() {
            let co_name = ws
                .state
                .enterprises
                .iter()
                .find(|e| e.enterprise_id == mission.enterprise_id)
                .map(|e| e.name.clone())
                .unwrap_or_else(|| mission.enterprise_id.clone());
            let cid_open = mission.enterprise_id.clone();
            let dir = preview_lines(&mission.directive, 1, 44).into_iter().next().unwrap_or_default();
            let snippet_src = if !st.unified_diff.trim().is_empty() { &st.unified_diff } else { &st.output_payload };
            let meaningful: Vec<String> = diff_preview_lines(snippet_src, 8, 56)
                .into_iter()
                .filter(|l| {
                    let t = l.trim_start_matches(['+', '-', '#', ' ']);
                    !t.starts_with("**Enterprise")
                        && !t.starts_with("Enterprise:")
                        && !t.starts_with("**Mission")
                        && !t.starts_with("Mission:")
                        && !t.starts_with("**Assigned")
                        && !t.starts_with("Assigned Bot:")
                        && !t.starts_with("**Role")
                        && !t.starts_with("Role Containment:")
                })
                .take(2)
                .collect();
            let mut diff_box = v_flex().w_full().py(px(2.0)).gap(px(2.0));
            for line in meaningful {
                diff_box = diff_box.child(diff_line(line, p));
            }
            let m_i = *m_idx;
            let s_i = *s_idx;
            queue = queue.child(
                v_flex()
                    .w_full()
                    .px_4()
                    .py(px(14.0))
                    .gap(px(8.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap(px(6.0))
                                    .items_center()
                                    .min_w_0()
                                    .child(status_dot(p.accent))
                                    .child(ui_text(co_name, p.muted)),
                            )
                            .child(mono(format!("{} · {}", mission.mission_id, st.gate_id.split('_').next().unwrap_or(&st.gate_id)), p.subtle)),
                    )
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).truncate().child(dir))
                    .child(diff_box)
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .items_center()
                            .pt(px(2.0))
                            .child(
                                primary_btn(format!("inbox-approve-{i}"), "批准放行", p)
                                    .on_click(cx.listener(move |this, _, _, cx| this.hitl_approve(m_i, s_i, cx))),
                            )
                            .child(
                                subtle_action(format!("inbox-changes-{i}"), "退回", false, p)
                                    .on_click(cx.listener(move |this, _, _, cx| this.hitl_request_changes(m_i, s_i, cx))),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("inbox-deck-{i}")))
                                    .cursor_pointer()
                                    .ml_auto()
                                    .text_xs()
                                    .text_color(rgb(p.subtle))
                                    .hover(move |s| s.text_color(rgb(p.fg)))
                                    .on_click(cx.listener(move |this, _, _, cx| this.open_company_command_deck(cid_open.clone(), cx)))
                                    .child("详审 →"),
                            ),
                    ),
            );
        }
    }

    let mut pulse = v_flex().gap_0();
    for ev in ws.state.stream.events().iter().rev().take(5) {
        pulse = pulse.child(
            h_flex()
                .w_full()
                .px_4()
                .py(px(7.0))
                .gap_2()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(p.border)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(6.0))
                        .items_center()
                        .child(status_dot(p.subtle))
                        .child(ui_text(ev.kind.label(), p.muted)),
                )
                .child(mono(format!("#{}", ev.seq), p.subtle)),
        );
    }

    v_flex()
        .size_full()
        .bg(rgb(p.surface))
        .border_l_1()
        .border_color(p.border)
        .child(
            h_flex()
                .w_full()
                .h(px(42.0))
                .px_4()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(p.border)
                .child(section_hdr("待董事长签批", p))
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(1.5))
                        .rounded_full()
                        .bg(rgb(if pending.is_empty() { p.elevated } else { p.accent_bg }))
                        .font_family("Consolas")
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if pending.is_empty() { p.subtle } else { p.accent }))
                        .child(format!("{}", pending.len())),
                ),
        )
        .child(
            div()
                .w_full()
                .px_4()
                .py(px(8.0))
                .border_b_1()
                .border_color(p.border)
                .child(Input::new(hitl_note_input).small()),
        )
        .child(
            v_flex()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(queue),
        )
        .child(
            v_flex()
                .flex_shrink_0()
                .border_t_1()
                .border_color(p.border)
                .bg(rgb(p.inset))
                .child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py(px(7.0))
                        .justify_between()
                        .items_center()
                        .border_b_1()
                        .border_color(p.border)
                        .child(section_hdr("实时签名脉冲", p))
                        .child(mono(format!("{} EVENTS", ws.state.stream.events().len()), p.subtle)),
                )
                .child(pulse),
        )
}

// ============================================================================
// LEVEL 2: COMPANY ORG TOPOLOGY TREE + GOVERNANCE INSPECTOR
// ============================================================================

fn render_company_org_chart(
    ws: &AutoForgeWorkspace,
    company_id: &str,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    let Some(ent) = ws.state.enterprises.iter().find(|e| e.enterprise_id == company_id) else {
        return v_flex().size_full().p_5().child(ui_text("未找到对应子公司", p.amber)).into_any_element();
    };
    let Some(chart) = ws.state.org_charts.get(company_id) else {
        return v_flex()
            .size_full()
            .p_5()
            .gap_3()
            .child(ui_text(format!("子公司 {} 尚未初始化组织架构", ent.name), p.amber))
            .child(subtle_action("back-no-chart", "← 返回公司清单", false, p).on_click(cx.listener(|this, _, _, cx| this.go_holding_home(cx))))
            .into_any_element();
    };

    let depts = department_units(chart);
    let cid_deck = ent.enterprise_id.clone();
    let staff_ratio = if !chart.positions.is_empty() { chart.assignments.len() as f32 / chart.positions.len() as f32 } else { 0.0 };
    let budget_ratio = if ent.governance.token_budget_usd.monthly_total_usd > 0.0 {
        (ent.governance.spent_token_usd / ent.governance.token_budget_usd.monthly_total_usd) as f32
    } else {
        0.0
    };

    let mut dept_tree = v_flex().w_full().pl(px(20.0)).gap_0();
    let dept_len = depts.len();
    for (idx, unit) in depts.iter().enumerate() {
        let is_last = idx + 1 == dept_len;
        dept_tree = dept_tree.child(render_dept_branch(ws, ent, chart, unit, idx, is_last, p, cx));
    }

    let left_pane = v_flex()
        .size_full()
        .bg(rgb(p.canvas))
        .child(
            h_flex()
                .w_full()
                .h(px(38.0))
                .px_5()
                .items_center()
                .justify_between()
                .bg(rgb(p.surface))
                .border_b_1()
                .border_color(p.border)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            subtle_action("crumb-home-org", "← 控股集团", false, p)
                                .on_click(cx.listener(|this, _, _, cx| this.go_holding_home(cx))),
                        )
                        .child(mono("/", p.subtle))
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(ent.name.clone()))
                        .child(mono(ent.enterprise_id.clone(), p.subtle)),
                )
                .child(
                    primary_btn("org-open-deck", "进入公司作战台 →", p)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_company_command_deck(cid_deck.clone(), cx))),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_h_0()
                .p_5()
                .gap_0()
                .overflow_y_scrollbar()
                .child(
                    h_flex()
                        .w_full()
                        .px_4()
                        .py_3()
                        .justify_between()
                        .items_center()
                        .rounded(px(6.0))
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(p.border_strong)
                        .child(
                            h_flex()
                                .gap_3()
                                .items_center()
                                .child(status_dot(p.accent))
                                .child(
                                    v_flex()
                                        .gap(px(2.0))
                                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(format!("董事长主权根节点 (L4) · {}", ent.name)))
                                        .child(ui_text(format!("流程模板: {} · {} 个直属部门", ent.process.name, depts.len()), p.muted)),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_4()
                                .items_center()
                                .child(telemetry_stat("在岗编制", format!("{}/{}", chart.assignments.len(), chart.positions.len()), p.emerald, p))
                                .child(hairline_v(p))
                                .child(telemetry_stat("算力", format!("${:.2}/${:.0}", ent.governance.spent_token_usd, ent.governance.token_budget_usd.monthly_total_usd), p.fg, p)),
                        ),
                )
                .child(dept_tree),
        );

    let right_pane = render_company_governance_pane(ws, ent, staff_ratio, budget_ratio, p);

    h_resizable("holding-l2-split")
        .child(resizable_panel().child(div().size_full().overflow_hidden().child(left_pane)))
        .child(
            resizable_panel()
                .size(px(340.0))
                .size_range(px(280.0)..px(460.0))
                .child(div().size_full().overflow_hidden().child(right_pane)),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_dept_branch(
    ws: &AutoForgeWorkspace,
    ent: &EnterpriseInstance,
    chart: &OrgChart,
    unit: &OrgUnit,
    idx: usize,
    is_last: bool,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement {
    let positions: Vec<&OrgPosition> = chart.positions.iter().filter(|pos| pos.unit_id == unit.unit_id).collect();
    let total_pos = positions.len();
    let mut staffed = 0usize;
    let mut hitl_count = 0usize;
    let mut has_oversight = false;
    let mut engines = BTreeSet::new();
    let mut bot_rows = v_flex().gap_0();

    for (b_i, pos) in positions.iter().enumerate() {
        if is_oversight_role(pos.role_kind) {
            has_oversight = true;
        }
        let assigned = chart.assignments.get(&pos.position_id);
        let bot = assigned.and_then(|bid| ws.state.foundry.get(bid));
        let live = assigned.and_then(|bid| latest_stage_for_bot(ws, &ent.enterprise_id, bid));
        if bot.is_some() {
            staffed += 1;
        }
        if let Some(b) = bot {
            engines.insert(b.runtime.driver.short_badge());
        }
        if let Some((_, _, _, st)) = live
            && st.status == NodeStatus::WaitingHitl
        {
            hitl_count += 1;
        }
        let (b_dot, b_state, task_summary) = match (bot, live) {
            (None, _) => (p.amber, "空缺".to_string(), "尚未指派数字员工".to_string()),
            (Some(_), Some((_, _, m, st))) if st.status == NodeStatus::WaitingHitl => {
                let d = preview_lines(&m.directive, 1, 36).into_iter().next().unwrap_or_default();
                (p.accent, "待签批".to_string(), format!("{} · {}", st.gate_id, d))
            }
            (Some(_), Some((_, _, m, st))) => {
                let d = preview_lines(&m.directive, 1, 36).into_iter().next().unwrap_or_default();
                (p.emerald, st.status.label().to_string(), format!("{} · {}", st.gate_id, d))
            }
            (Some(b), None) => (p.subtle, "待命".to_string(), format!("{} v{}", b.display_name, b.version)),
        };
        let cid_b = ent.enterprise_id.clone();
        let uid_b = unit.unit_id.clone();
        let pid_b = pos.position_id.clone();
        let hover_bg = p.hover;
        bot_rows = bot_rows.child(
            h_flex()
                .id(SharedString::from(format!("org-bot-{idx}-{b_i}")))
                .cursor_pointer()
                .w_full()
                .px_3()
                .py(px(7.0))
                .gap_3()
                .items_center()
                .justify_between()
                .border_t_1()
                .border_color(p.border)
                .hover(move |s| s.bg(rgb(hover_bg)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_dept_bot(pid_b.clone(), cx);
                    this.enter_department(cid_b.clone(), uid_b.clone(), cx);
                }))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .w(px(210.0))
                        .min_w_0()
                        .child(status_dot(b_dot))
                        .child(div().truncate().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.fg)).child(pos.title.clone())),
                )
                .child(div().flex_1().min_w_0().child(ui_text(task_summary, p.muted)))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_shrink_0()
                        .child(mono(bot.map(|b| b.runtime.driver.short_badge()).unwrap_or("-"), p.subtle))
                        .child(div().w(px(54.0)).text_xs().text_color(rgb(b_dot)).child(b_state)),
                ),
        );
    }

    let dot = if hitl_count > 0 { p.accent } else if staffed < total_pos { p.amber } else { p.emerald };
    let cid_u = ent.enterprise_id.clone();
    let uid_u = unit.unit_id.clone();
    let hover_bg = p.hover;
    let eng_text = if engines.is_empty() { "-".into() } else { engines.into_iter().collect::<Vec<_>>().join(" · ") };

    h_flex()
        .w_full()
        .items_stretch()
        .child(
            div()
                .w(px(24.0))
                .flex_shrink_0()
                .relative()
                .child(if is_last { div().w(px(1.0)).h(px(26.0)).bg(p.border_strong) } else { div().w(px(1.0)).h_full().bg(p.border_strong) })
                .child(div().absolute().top(px(26.0)).left(px(0.0)).w(px(20.0)).h(px(1.0)).bg(p.border_strong)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .mt_3()
                .rounded(px(6.0))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(if hitl_count > 0 { p.border_strong } else { p.border })
                .overflow_hidden()
                .child(
                    h_flex()
                        .id(SharedString::from(format!("dept-hdr-{idx}")))
                        .cursor_pointer()
                        .w_full()
                        .px_3()
                        .py(px(10.0))
                        .justify_between()
                        .items_center()
                        .hover(move |s| s.bg(rgb(hover_bg)))
                        .on_click(cx.listener(move |this, _, _, cx| this.enter_department(cid_u.clone(), uid_u.clone(), cx)))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(status_dot(dot))
                                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(unit.name.clone()))
                                .when(has_oversight, |el| el.child(neutral_tag("SoD 独立复核", p)))
                                .child(mono(format!("{staffed}/{total_pos}"), p.subtle)),
                        )
                        .child(
                            h_flex()
                                .gap_3()
                                .items_center()
                                .child(mono(eng_text, p.subtle))
                                .child(div().text_xs().text_color(rgb(p.accent)).child("进入部门 →")),
                        ),
                )
                .child(bot_rows),
        )
}

fn render_company_governance_pane(
    ws: &AutoForgeWorkspace,
    ent: &EnterpriseInstance,
    staff_ratio: f32,
    budget_ratio: f32,
    p: Palette,
) -> impl IntoElement {
    let mut gates = v_flex().gap(px(6.0));
    for (i, g) in ent.process.stage_gates.iter().enumerate() {
        let done = i < ent.active_gate_index;
        let curr = i == ent.active_gate_index;
        let c = if curr { p.accent } else if done { p.emerald } else { p.subtle };
        gates = gates.child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .py(px(3.0))
                .child(h_flex().gap_2().items_center().child(status_dot(c)).child(ui_text(format!("{} · {}", g.gate_id, g.label), if curr { p.fg } else { p.muted })))
                .child(ui_text(if curr { "当前" } else if done { "已过门" } else { "待触发" }, c)),
        );
    }
    let active_missions: Vec<&MissionRun> = ws.state.missions.iter().filter(|m| m.enterprise_id == ent.enterprise_id).collect();
    let mut m_list = v_flex().gap(px(6.0));
    for m in active_missions.iter().rev().take(4) {
        let d = preview_lines(&m.directive, 1, 38).into_iter().next().unwrap_or_default();
        m_list = m_list.child(
            v_flex()
                .py(px(4.0))
                .border_b_1()
                .border_color(p.border)
                .gap(px(2.0))
                .child(h_flex().justify_between().child(mono(m.mission_id.clone(), p.accent)).child(ui_text(format!("{:?}", m.status), p.muted)))
                .child(ui_text(d, p.fg)),
        );
    }
    if active_missions.is_empty() {
        m_list = m_list.child(ui_text("暂无进行中的任务单", p.subtle));
    }

    v_flex()
        .size_full()
        .bg(rgb(p.surface))
        .border_l_1()
        .border_color(p.border)
        .child(h_flex().h(px(38.0)).px_4().items_center().border_b_1().border_color(p.border).child(section_hdr("公司治理与阶段门", p)))
        .child(
            v_flex()
                .flex_1()
                .min_h_0()
                .p_4()
                .gap_4()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(kv_row("编制满员率", format!("{:.0}%", staff_ratio * 100.0), p))
                        .child(kv_row("月度算力预算", format!("${:.2} / ${:.0}", ent.governance.spent_token_usd, ent.governance.token_budget_usd.monthly_total_usd), p))
                        .child(div().py(px(4.0)).child(hairline_bar(budget_ratio, if budget_ratio > 0.75 { p.accent } else { p.emerald }, p)))
                        .child(kv_row("PO 签批阈值", format!("{:.0} {:?}", ent.governance.cash_approval_threshold, ent.governance.base_currency), p))
                        .child(kv_row("边缘硬件节点", if ent.attached_edge_adapters.is_empty() { "云端无硬件".into() } else { ent.attached_edge_adapters.join(", ") }, p))
                        .child(kv_row("熔断开关", if ent.governance.kill_switch_active { "已触发隔离" } else { "正常在线" }, p)),
                )
                .child(v_flex().gap_2().child(section_hdr("Stage-Gate 阶段门", p)).child(gates))
                .child(v_flex().gap_2().child(section_hdr("近期任务单", p)).child(m_list)),
        )
}

// ============================================================================
// LEVEL 3: DEPARTMENT BOTS MASTER-DETAIL WORKBENCH
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn render_department_bots(
    ws: &AutoForgeWorkspace,
    company_id: &str,
    unit_id: &str,
    filter: HoldingFilter,
    search_input: &Entity<InputState>,
    selected_pos_id: Option<&str>,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    let Some(ent) = ws.state.enterprises.iter().find(|e| e.enterprise_id == company_id) else {
        return v_flex().size_full().p_5().child(ui_text("未找到对应子公司", p.amber)).into_any_element();
    };
    let Some(chart) = ws.state.org_charts.get(company_id) else {
        return render_company_org_chart(ws, company_id, p, cx);
    };
    let dept_name = chart.units.iter().find(|u| u.unit_id == unit_id).map(|u| u.name.clone()).unwrap_or_else(|| unit_id.to_string());
    let query = search_input.read(cx).value().trim().to_lowercase();
    let all_positions: Vec<&OrgPosition> = chart.positions.iter().filter(|pos| pos.unit_id == unit_id).collect();
    let active_pos_id = selected_pos_id
        .filter(|id| all_positions.iter().any(|pos| pos.position_id == *id))
        .or_else(|| all_positions.first().map(|pos| pos.position_id.as_str()));

    let visible: Vec<&OrgPosition> = all_positions
        .iter()
        .copied()
        .filter(|pos| {
            let bid = chart.assignments.get(&pos.position_id);
            let bot = bid.and_then(|id| ws.state.foundry.get(id));
            let live = bid.and_then(|id| latest_stage_for_bot(ws, company_id, id));
            let pass_f = match filter {
                HoldingFilter::All => true,
                HoldingFilter::HitlOnly => matches!(live, Some((_, _, _, st)) if st.status == NodeStatus::WaitingHitl),
                HoldingFilter::RunningOnly => live.is_some(),
                HoldingFilter::KilledOnly => bot.is_none(),
            };
            let pass_q = query.is_empty()
                || pos.title.to_lowercase().contains(&query)
                || pos.position_id.to_lowercase().contains(&query)
                || bot.is_some_and(|b| b.display_name.to_lowercase().contains(&query) || b.bot_id.to_lowercase().contains(&query));
            pass_f && pass_q
        })
        .collect();

    let cid_back = ent.enterprise_id.clone();
    let cid_deck = ent.enterprise_id.clone();
    let mut bot_list = v_flex().flex_1().min_h_0().overflow_y_scrollbar();

    for (idx, pos) in visible.iter().enumerate() {
        let assigned_bot_id = chart.assignments.get(&pos.position_id);
        let bot = assigned_bot_id.and_then(|bid| ws.state.foundry.get(bid));
        let live = assigned_bot_id.and_then(|bid| latest_stage_for_bot(ws, company_id, bid));
        let is_selected = active_pos_id == Some(pos.position_id.as_str());
        let pos_id_click = pos.position_id.clone();
        let needs_hitl = matches!(live, Some((_, _, _, st)) if st.status == NodeStatus::WaitingHitl);
        let (dot_color, state_label) = match (bot, live) {
            (None, _) => (p.amber, "空缺岗位".into()),
            (Some(_), Some((_, _, _, st))) if st.status == NodeStatus::WaitingHitl => (p.accent, "等待签批".into()),
            (Some(_), Some((_, _, _, st))) if st.status == NodeStatus::Passed => (p.emerald, format!("已完成 · {}", st.gate_id)),
            (Some(_), Some((_, _, _, st))) => (p.emerald, format!("{} · {}", st.status.label(), st.gate_id)),
            (Some(b), None) if b.is_certified_active() => (p.subtle, "在岗待命".into()),
            (Some(_), None) => (p.amber, "未认证".into()),
        };
        let activity_line = match live {
            Some((_, _, mission, st)) => {
                let dir = preview_lines(&mission.directive, 1, 58).into_iter().next().unwrap_or_default();
                format!("[{}] {} · {}", mission.mission_id, st.gate_id, dir)
            }
            None => format!("阶段 {} · 技能: {}", pos.process_stage.as_deref().unwrap_or("通用"), pos.required_skills.join(", ")),
        };
        let hover_bg = p.hover;

        bot_list = bot_list.child(
            h_flex()
                .id(SharedString::from(format!("dept-bot-{idx}")))
                .cursor_pointer()
                .w_full()
                .border_b_1()
                .border_color(p.border)
                .bg(rgb(if is_selected { p.selected } else { p.canvas }))
                .hover(move |s| s.bg(rgb(hover_bg)))
                .on_click(cx.listener(move |this, _, _, cx| this.select_dept_bot(pos_id_click.clone(), cx)))
                .child(div().w(px(2.5)).self_stretch().bg(rgb(if is_selected { p.accent } else if needs_hitl { p.accent } else { p.canvas })))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .px_4()
                        .py(px(11.0))
                        .gap(px(5.0))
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
                                        .child(status_dot(dot_color))
                                        .child(div().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(pos.title.clone()))
                                        .child(ui_text(bot.map(|b| format!("{} v{}", b.display_name, b.version)).unwrap_or_else(|| "未指派".into()), p.subtle))
                                        .when(is_oversight_role(pos.role_kind), |el| el.child(neutral_tag(role_kind_label(pos.role_kind), p))),
                                )
                                .child(
                                    h_flex()
                                        .gap_3()
                                        .items_center()
                                        .flex_shrink_0()
                                        .child(mono(bot.map(|b| b.runtime.driver.short_badge()).unwrap_or("-"), p.subtle))
                                        .child(div().text_xs().font_weight(if needs_hitl { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).text_color(rgb(dot_color)).child(state_label)),
                                ),
                        )
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .pl(px(14.0))
                                .child(ui_text(activity_line, if needs_hitl { p.fg } else { p.muted }))
                                .when_some(live, |el, (_, _, _, st)| el.child(mono(format!("${:.2}", st.cost_usd), p.subtle))),
                        ),
                ),
        );
    }

    let left_pane = v_flex()
        .size_full()
        .bg(rgb(p.canvas))
        .child(
            h_flex()
                .w_full()
                .h(px(38.0))
                .px_5()
                .items_center()
                .justify_between()
                .bg(rgb(p.surface))
                .border_b_1()
                .border_color(p.border)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(subtle_action("crumb-home-bots", "控股集团", false, p).on_click(cx.listener(|this, _, _, cx| this.go_holding_home(cx))))
                        .child(mono("/", p.subtle))
                        .child(subtle_action("crumb-co-bots", ent.name.clone(), false, p).on_click(cx.listener(move |this, _, _, cx| this.enter_company(cid_back.clone(), cx))))
                        .child(mono("/", p.subtle))
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(dept_name))
                        .child(mono(format!("{} 岗", all_positions.len()), p.subtle)),
                )
                .child(subtle_action("dept-open-deck", "公司作战台 →", false, p).on_click(cx.listener(move |this, _, _, cx| this.open_company_command_deck(cid_deck.clone(), cx)))),
        )
        .child(
            h_flex()
                .w_full()
                .px_5()
                .py(px(8.0))
                .gap_2()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(p.border)
                .child(div().w(px(230.0)).child(Input::new(search_input).small()))
                .child(
                    h_flex()
                        .gap(px(2.0))
                        .items_center()
                        .child(seg_filter("bflt-all", format!("全部 {}", all_positions.len()), filter == HoldingFilter::All, HoldingFilter::All, p, cx))
                        .child(seg_filter("bflt-hitl", "待签批".into(), filter == HoldingFilter::HitlOnly, HoldingFilter::HitlOnly, p, cx))
                        .child(seg_filter("bflt-run", "有任务".into(), filter == HoldingFilter::RunningOnly, HoldingFilter::RunningOnly, p, cx)),
                ),
        )
        .child(bot_list);

    let selected_pos = active_pos_id.and_then(|id| all_positions.iter().copied().find(|pos| pos.position_id == id));
    let right_pane = render_bot_live_inspector(ws, company_id, chart, selected_pos, p, cx);

    h_resizable("holding-dept-split")
        .child(resizable_panel().child(div().size_full().overflow_hidden().child(left_pane)))
        .child(
            resizable_panel()
                .size(px(460.0))
                .size_range(px(340.0)..px(620.0))
                .child(div().size_full().overflow_hidden().child(right_pane)),
        )
        .into_any_element()
}

fn render_bot_live_inspector(
    ws: &AutoForgeWorkspace,
    company_id: &str,
    chart: &OrgChart,
    pos: Option<&OrgPosition>,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement {
    let Some(pos) = pos else {
        return v_flex()
            .size_full()
            .bg(rgb(p.surface))
            .border_l_1()
            .border_color(p.border)
            .p_5()
            .child(ui_text("选择左侧任意岗位查看数字员工实时产出与签批控制", p.muted));
    };
    let bot_id = chart.assignments.get(&pos.position_id);
    let bot: Option<&BotSpec> = bot_id.and_then(|id| ws.state.foundry.get(id));
    let live = bot_id.and_then(|id| latest_stage_for_bot(ws, company_id, id));
    let needs_hitl = matches!(live, Some((_, _, _, st)) if st.status == NodeStatus::WaitingHitl);

    let mut skills_col = v_flex().gap(px(7.0));
    if let Some(b) = bot {
        for sk in &b.skills {
            let pct = f32::from(sk.proficiency_bps) / 10000.0;
            skills_col = skills_col.child(
                v_flex()
                    .gap(px(3.0))
                    .child(h_flex().justify_between().child(mono(sk.skill_id.clone(), p.fg)).child(mono(format!("{:.1}%", pct * 100.0), p.accent)))
                    .child(hairline_bar(pct, p.accent, p)),
            );
        }
    }

    let mut live_block = v_flex().gap(px(8.0));
    if let Some((m_idx, s_idx, mission, st)) = live {
        if needs_hitl {
            let cid_jump = company_id.to_string();
            live_block = live_block.child(
                v_flex()
                    .w_full()
                    .p_3()
                    .gap_2()
                    .rounded(px(6.0))
                    .bg(rgb(p.selected))
                    .border_1()
                    .border_color(rgb(p.accent))
                    .child(ui_text("等待董事长签批放行 · 审阅下方产出后决策", p.accent))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(primary_btn("insp-approve", "✓ 批准放行", p).on_click(cx.listener(move |this, _, _, cx| this.hitl_approve(m_idx, s_idx, cx))))
                            .child(subtle_action("insp-changes", "退回修正", false, p).on_click(cx.listener(move |this, _, _, cx| this.hitl_request_changes(m_idx, s_idx, cx))))
                            .child(subtle_action("insp-pin", "Pin 数据", false, p).on_click(cx.listener(move |this, _, _, cx| this.pin_stage(m_idx, s_idx, cx))))
                            .child(subtle_action("insp-deck", "作战台 →", false, p).on_click(cx.listener(move |this, _, _, cx| this.open_company_command_deck(cid_jump.clone(), cx)))),
                    ),
            );
        }
        let body_src = if !st.unified_diff.trim().is_empty() { &st.unified_diff } else { &st.output_payload };
        let mut diff_well = v_flex().w_full().p_3().rounded(px(6.0)).bg(rgb(p.inset)).border_1().border_color(p.border).gap(px(1.5));
        for line in diff_preview_lines(body_src, 12, 64) {
            diff_well = diff_well.child(diff_line(line, p));
        }
        live_block = live_block
            .child(
                v_flex()
                    .gap(px(1.0))
                    .child(kv_row("任务与门禁", format!("{} · {} ({})", mission.mission_id, st.gate_id, st.gate_label), p))
                    .child(kv_row("执行器", if st.runner_kind.is_empty() { "sandbox".into() } else { st.runner_kind.clone() }, p))
                    .child(kv_row("产物路径", if st.artifact_path.is_empty() { "-".into() } else { st.artifact_path.clone() }, p))
                    .child(kv_row("Ed25519 签名", if st.ed25519_sig_short.is_empty() { "-".into() } else { st.ed25519_sig_short.clone() }, p)),
            )
            .child(diff_well);
    } else {
        live_block = live_block.child(ui_text("当前无活跃任务 · 数字员工处于在岗待命状态", p.subtle));
    }

    v_flex()
        .size_full()
        .bg(rgb(p.surface))
        .border_l_1()
        .border_color(p.border)
        .child(
            h_flex()
                .h(px(38.0))
                .px_4()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(p.border)
                .child(section_hdr("数字员工实时检视台", p))
                .child(pill(bot.map(|b| b.certification_label()).unwrap_or_else(|| "UNSTAFFED".into()), p.tag_bg, p.tag_fg)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_h_0()
                .p_4()
                .gap_4()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(pos.title.clone()))
                        .child(mono(bot.map(|b| format!("{} · {} · Gen {}", b.bot_id, b.domain, b.generation)).unwrap_or_else(|| pos.position_id.clone()), p.subtle)),
                )
                .child(v_flex().gap_2().child(section_hdr("实时任务与产出", p)).child(live_block))
                .child(
                    v_flex()
                        .gap(px(1.0))
                        .child(section_hdr("运行时与权限围栏", p))
                        .child(kv_row("Agent 引擎", bot.map(|b| format!("{:?} / {}", b.runtime.driver, b.runtime.model)).unwrap_or_else(|| "-".into()), p))
                        .child(kv_row("端点隔离", bot.map(|b| format!("{:?}", b.runtime.endpoint)).unwrap_or_else(|| "-".into()), p))
                        .child(kv_row("数据密级", bot.map(|b| format!("{:?}", b.max_data_classification)).unwrap_or_else(|| "-".into()), p))
                        .child(kv_row("写白名单", bot.map(|b| if b.write_allowlist.is_empty() { "只读 (Read-Only)".into() } else { b.write_allowlist.join(", ") }).unwrap_or_else(|| "-".into()), p)),
                )
                .child(v_flex().gap_2().child(section_hdr("技能熟练度", p)).child(skills_col)),
        )
}
