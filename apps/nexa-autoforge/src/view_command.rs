//! Flagship Company-as-an-OS Command Deck (Linear x Orca x n8n):
//! - Draggable h_resizable split (Left Pipeline + Missions / Right Orca Review Workbench)
//! - Single-row horizontally scrollable Stage-Gate DAG (never wraps)
//! - Flat Linear-style mission rows with 1px hairlines and hover states
//! - 3-mode Orca Workbench: Unified Diff | Markdown Artifact Preview | I/O JSON

#![cfg(feature = "gpui-host")]

use nexa_sdk::gpui_host::gpui_kit::component::button::{Button, ButtonVariants as _};
use nexa_sdk::gpui_host::gpui_kit::component::input::{Input, InputState};
use nexa_sdk::gpui_host::gpui_kit::component::resizable::{h_resizable, resizable_panel};
use nexa_sdk::gpui_host::gpui_kit::component::scroll::ScrollableElement as _;
use nexa_sdk::gpui_host::gpui_kit::component::*;
use nexa_sdk::gpui_host::gpui_kit::prelude::*;
use nexa_sdk::gpui_host::gpui_kit::*;

use crate::mission_engine::{MissionRun, MissionStatus, NodeStatus, StageExecution};
use crate::view::AutoForgeCockpit;
use crate::view_model::CockpitView;
use crate::view_theme::{
    kv_row, mono, mono_block, neutral_tag, pill, section_hdr, status_dot, subtle_action, Palette,
};
use crate::workspace::AutoForgeWorkspace;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WorkbenchTab {
    Diff,
    Artifact,
    IoJson,
}

fn svg_icon(path: &'static str, color: u32) -> impl IntoElement {
    Icon::new(IconName::LayoutDashboard)
        .path(path)
        .size(px(14.0))
        .text_color(rgb(color))
}

fn node_colors(status: NodeStatus, p: Palette) -> (u32, u32) {
    match status {
        NodeStatus::Passed => (p.emerald_bg, p.emerald),
        NodeStatus::WaitingHitl => (p.amber_bg, p.amber),
        NodeStatus::Pinned => (p.accent_bg, p.accent),
        NodeStatus::ChangesRequested | NodeStatus::Aborted => (p.red_bg, p.red),
        NodeStatus::Pending => (p.tag_bg, p.subtle),
    }
}

fn mission_colors(status: MissionStatus, p: Palette) -> (u32, u32) {
    match status {
        MissionStatus::Completed => (p.emerald_bg, p.emerald),
        MissionStatus::AwaitingHitl => (p.amber_bg, p.amber),
        MissionStatus::Running => (p.accent_bg, p.accent),
        MissionStatus::ChangesRequested | MissionStatus::Aborted => (p.red_bg, p.red),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_command_deck(
    ws: &AutoForgeWorkspace,
    vm: &CockpitView,
    mission_input: &Entity<InputState>,
    hitl_note_input: &Entity<InputState>,
    selected_mission_idx: usize,
    selected_stage_idx: usize,
    wb_tab: WorkbenchTab,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    let ent = ws.active_enterprise();
    let (spent, limit) = ent
        .map(|e| (e.governance.spent_token_usd, e.governance.token_budget_usd.monthly_total_usd))
        .unwrap_or((0.0, 200.0));

    let active_run: Option<&MissionRun> = ws
        .state
        .missions
        .get(selected_mission_idx)
        .or_else(|| ws.state.missions.first());

    let header = h_flex()
        .w_full()
        .px_5()
        .py_3()
        .justify_between()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .min_w_0()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).truncate().child(vm.active_company_name.clone()))
                .child(neutral_tag(format!("岗位 {}/{}", vm.kpis.staffed, vm.kpis.positions), p))
                .child(neutral_tag(format!("认证 Bot {}/{}", vm.kpis.bots_certified, vm.kpis.bots_total), p))
                .child(neutral_tag(format!("预算 ${spent:.1}/${limit:.0}"), p)),
        )
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .flex_shrink_0()
                .child(status_dot(if vm.kpis.chain_valid { p.emerald } else { p.red }))
                .child(mono(format!("{} 任务 · {} 审计事件", ws.state.missions.len(), vm.kpis.events), p.subtle)),
        );

    let composer = h_flex()
        .w_full()
        .px_5()
        .py_3()
        .gap_2()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(svg_icon("icons/zap.svg", if vm.kpis.kill_switch_active { p.red } else { p.accent }))
        .child(div().flex_1().min_w_0().child(Input::new(mission_input).small()))
        .child(
            Button::new("btn-dispatch-mission")
                .primary()
                .small()
                .label("下发执行")
                .on_click(cx.listener(|this, _, _, cx| this.dispatch_mission_from_input(cx))),
        );

    let dag_section = v_flex()
        .w_full()
        .px_5()
        .py_4()
        .gap_3()
        .border_b_1()
        .border_color(p.border)
        .bg(rgb(p.inset))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(svg_icon("icons/workflow.svg", p.subtle))
                        .child(section_hdr("STAGE-GATE 流水线", p)),
                )
                .children(active_run.map(|r| {
                    let (bg, fg) = mission_colors(r.status, p);
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(mono(format!("{} · 来源 {}", r.mission_id, r.source), p.muted))
                        .child(pill(r.status.label(), bg, fg))
                })),
        )
        .child(render_dag_strip(ws, active_run, selected_stage_idx, p, cx));

    let runs_section = v_flex()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(
            h_flex()
                .w_full()
                .px_5()
                .py_2()
                .justify_between()
                .items_center()
                .border_b_1()
                .border_color(p.border)
                .child(section_hdr(format!("任务队列 ({})", ws.state.missions.len()), p))
                .child(mono("点击任意任务切换流水线与审阅台", p.subtle)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(render_missions_list(&ws.state.missions, selected_mission_idx, p, cx)),
        );

    let left_pane = v_flex()
        .size_full()
        .min_w_0()
        .bg(rgb(p.canvas))
        .child(header)
        .child(composer)
        .child(dag_section)
        .child(runs_section);

    let right_pane = render_node_workbench(
        active_run,
        selected_mission_idx,
        selected_stage_idx,
        hitl_note_input,
        wb_tab,
        p,
        cx,
    );

    h_resizable("autoforge-command-split")
        .child(resizable_panel().child(div().size_full().overflow_hidden().child(left_pane)))
        .child(
            resizable_panel()
                .size(px(450.0))
                .size_range(px(340.0)..px(760.0))
                .child(div().size_full().overflow_hidden().child(right_pane)),
        )
        .into_any_element()
}

fn dag_connector(p: Palette) -> impl IntoElement {
    h_flex()
        .items_center()
        .flex_shrink_0()
        .px(px(2.0))
        .child(div().w(px(18.0)).h(px(1.5)).bg(p.border_strong))
        .child(svg_icon("icons/arrow-right.svg", p.subtle))
}

fn render_dag_strip(
    ws: &AutoForgeWorkspace,
    active_run: Option<&MissionRun>,
    selected_stage_idx: usize,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement + use<> {
    let mut row = h_flex().w_full().py_1().gap_1().items_center().overflow_x_scrollbar();

    let trig_sub = active_run.map(|r| r.source.as_str()).unwrap_or("HTTP / Inbox");
    row = row.child(
        v_flex()
            .flex_shrink_0()
            .w(px(138.0))
            .px_3()
            .py(px(10.0))
            .gap(px(4.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(p.border)
            .bg(rgb(p.surface))
            .child(h_flex().gap_1().items_center().child(svg_icon("icons/webhook.svg", p.accent)).child(mono("TRIGGER", p.subtle)))
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child("任务入口"))
            .child(mono(trig_sub.to_string(), p.muted)),
    );

    if let Some(run) = active_run {
        for (idx, st) in run.stages.iter().enumerate() {
            let sel = idx == selected_stage_idx;
            let (bg, fg) = node_colors(st.status, p);
            let hover_bg = p.hover;
            row = row.child(dag_connector(p)).child(
                v_flex()
                    .id(SharedString::from(format!("dag-node-{idx}")))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .w(px(196.0))
                    .px_3()
                    .py(px(10.0))
                    .gap(px(5.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_l_2()
                    .border_color(if sel { rgb(p.accent).into() } else { p.border_strong })
                    .bg(rgb(if sel { p.selected } else { p.surface }))
                    .hover(move |s| s.bg(rgb(hover_bg)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_stage(idx, cx)))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(h_flex().gap_1().items_center().child(status_dot(fg)).child(mono(format!("0{} · {}", idx + 1, st.gate_id), p.muted)))
                            .child(pill(st.status.label(), bg, fg)),
                    )
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).truncate().child(st.gate_label.clone()))
                    .child(mono(format!("{} · r{}", st.bot_id, st.revision), p.subtle))
                    .child(
                        h_flex()
                            .gap_1()
                            .children(st.requires_hitl.then(|| neutral_tag("HITL", p)))
                            .children(st.requires_legal.then(|| pill("LEGAL", p.red_bg, p.red)))
                            .children(st.pinned_data.is_some().then(|| pill("PIN", p.accent_bg, p.accent)))
                            .children((!st.ed25519_sig_short.is_empty()).then(|| neutral_tag("Ed25519", p))),
                    ),
            );
        }
    } else if let Some(ent) = ws.active_enterprise() {
        for (idx, gate) in ent.process.stage_gates.iter().enumerate() {
            let slot_bot = ent
                .process
                .slots
                .iter()
                .find(|s| s.gate_id == gate.gate_id)
                .and_then(|s| ent.staffing.get(&s.slot_id))
                .cloned()
                .unwrap_or_else(|| "UNSTAFFED".into());
            row = row.child(dag_connector(p)).child(
                v_flex()
                    .id(SharedString::from(format!("dag-tpl-{idx}")))
                    .flex_shrink_0()
                    .w(px(184.0))
                    .px_3()
                    .py(px(10.0))
                    .gap(px(4.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(rgb(p.surface))
                    .child(h_flex().justify_between().items_center().child(mono(format!("0{} · {}", idx + 1, gate.gate_id), p.subtle)).child(status_dot(p.subtle)))
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).truncate().child(gate.label.clone()))
                    .child(mono(slot_bot, p.muted)),
            );
        }
    }
    row
}

fn render_missions_list(
    missions: &[MissionRun],
    selected_idx: usize,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement + use<> {
    if missions.is_empty() {
        return v_flex()
            .w_full()
            .p_6()
            .gap_1()
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.fg)).child("等待董事长下发首条任务"))
            .child(div().text_xs().text_color(rgb(p.muted)).child("在上方输入指令按 Enter，或通过 HTTP POST /v1/inbox/push 推入任务，系统会自动落盘签名产物并生成 Unified Diff。"));
    }
    let mut list = v_flex().w_full();
    for (idx, run) in missions.iter().enumerate() {
        let sel = idx == selected_idx;
        let (bg, fg) = mission_colors(run.status, p);
        let hover_bg = p.hover;
        list = list.child(
            h_flex()
                .id(SharedString::from(format!("msn-row-{idx}")))
                .cursor_pointer()
                .w_full()
                .px_5()
                .py(px(10.0))
                .gap_3()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(p.border)
                .bg(rgb(if sel { p.selected } else { p.canvas }))
                .hover(move |s| s.bg(rgb(hover_bg)))
                .on_click(cx.listener(move |this, _, _, cx| this.select_mission(idx, cx)))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .items_center()
                        .child(status_dot(fg))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).truncate().child(run.directive.clone()))
                                .child(mono(format!("{} · {} · 第 {}/{} 阶段", run.mission_id, run.source, run.active_stage + 1, run.stages.len()), p.subtle)),
                        ),
                )
                .child(pill(run.status.label(), bg, fg)),
        );
    }
    list
}

fn render_unified_diff(diff: &str, p: Palette) -> impl IntoElement {
    if diff.is_empty() {
        return mono_block("当前阶段尚未生成产物 Diff。", p.subtle, p).into_any_element();
    }
    let mut lines_box = v_flex()
        .w_full()
        .p_2()
        .gap(px(1.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(rgb(p.inset));
    for (i, line) in diff.lines().take(80).enumerate() {
        let (row_bg, fg) = if line.starts_with('+') && !line.starts_with("+++") {
            (p.emerald_bg, p.emerald)
        } else if line.starts_with('-') && !line.starts_with("---") {
            (p.red_bg, p.red)
        } else if line.starts_with("@@") || line.starts_with("---") || line.starts_with("+++") {
            (p.tag_bg, p.accent)
        } else {
            (p.inset, p.muted)
        };
        lines_box = lines_box.child(
            h_flex()
                .w_full()
                .px(px(5.0))
                .py(px(1.5))
                .gap_2()
                .rounded(px(2.0))
                .bg(rgb(row_bg))
                .child(div().w(px(22.0)).flex_shrink_0().text_right().font_family("Consolas").text_xs().text_color(rgb(p.subtle)).child(format!("{}", i + 1)))
                .child(mono(line.to_string(), fg)),
        );
    }
    lines_box.into_any_element()
}

fn render_artifact_preview(path: &str, p: Palette) -> impl IntoElement {
    if path.is_empty() {
        return mono_block("尚未落盘产物文件。", p.subtle, p).into_any_element();
    }
    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|e| format!("无法读取产物文件 {path}: {e}"));
    let preview: String = content.lines().take(90).collect::<Vec<_>>().join("\n");
    mono_block(preview, p.fg, p).into_any_element()
}

fn render_node_workbench(
    active_run: Option<&MissionRun>,
    mission_idx: usize,
    stage_idx: usize,
    hitl_note_input: &Entity<InputState>,
    wb_tab: WorkbenchTab,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement + use<> {
    let shell = v_flex()
        .size_full()
        .bg(rgb(p.surface))
        .border_l_1()
        .border_color(p.border);

    let Some(run) = active_run else {
        return shell
            .p_5()
            .gap_2()
            .child(section_hdr("ORCA 节点审阅台", p))
            .child(div().text_xs().text_color(rgb(p.muted)).child("选择或下发任务后，在此审阅真实落盘产物、Unified Diff、实机 CLI 执行结果，并执行 Fail-Closed 人工审批。"));
    };
    let Some(st): Option<&StageExecution> = run.stages.get(stage_idx).or_else(|| run.stages.get(run.active_stage)) else {
        return shell.p_5().child(section_hdr("ORCA 节点审阅台", p));
    };
    let st_idx = st.stage_index;
    let (sbg, sfg) = node_colors(st.status, p);

    let header = v_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_2()
        .border_b_1()
        .border_color(p.border)
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(h_flex().gap_2().items_center().child(svg_icon("icons/badge-check.svg", sfg)).child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(format!("{} · {}", st.gate_id, st.gate_label))))
                .child(pill(st.status.label(), sbg, sfg)),
        )
        .child(mono(format!("Bot: {} · 执行器: {} · rev {}", st.bot_id, if st.runner_kind.is_empty() { "待运行" } else { &st.runner_kind }, st.revision), p.subtle))
        .child(
            h_flex()
                .gap(px(6.0))
                .pt_1()
                .child(subtle_action("btn-open-folder", "打开目录", false, p).on_click(cx.listener(move |this, _, _, cx| this.open_mission_folder(mission_idx, cx))))
                .child(subtle_action("btn-live-cli", "实机 CLI", false, p).on_click(cx.listener(move |this, _, _, cx| this.run_live_cli_stage(mission_idx, st_idx, cx))))
                .child(subtle_action("btn-pin-stage", "Pin 数据", st.pinned_data.is_some(), p).on_click(cx.listener(move |this, _, _, cx| this.pin_stage(mission_idx, st_idx, cx))))
                .child(subtle_action("btn-replay-stage", "重跑节点", false, p).on_click(cx.listener(move |this, _, _, cx| this.replay_from_stage(mission_idx, st_idx, cx)))),
        );

    let body = v_flex()
        .flex_1()
        .min_h_0()
        .p_4()
        .gap_3()
        .overflow_y_scrollbar()
        .child(
            v_flex()
                .gap_1()
                .child(kv_row("权限围栏", st.role_check.clone(), p))
                .child(kv_row("Ed25519 签名", if st.ed25519_sig_short.is_empty() { "-" } else { &st.ed25519_sig_short }, p))
                .child(kv_row("落盘路径", if st.artifact_path.is_empty() { "-" } else { &st.artifact_path }, p)),
        )
        .child(
            h_flex()
                .gap(px(6.0))
                .items_center()
                .child(subtle_action("wb-tab-diff", "Unified Diff", wb_tab == WorkbenchTab::Diff, p).on_click(cx.listener(|this, _, _, cx| this.set_workbench_tab(WorkbenchTab::Diff, cx))))
                .child(subtle_action("wb-tab-artifact", "产物预览", wb_tab == WorkbenchTab::Artifact, p).on_click(cx.listener(|this, _, _, cx| this.set_workbench_tab(WorkbenchTab::Artifact, cx))))
                .child(subtle_action("wb-tab-io", "I/O 契约", wb_tab == WorkbenchTab::IoJson, p).on_click(cx.listener(|this, _, _, cx| this.set_workbench_tab(WorkbenchTab::IoJson, cx)))),
        )
        .child(match wb_tab {
            WorkbenchTab::Diff => render_unified_diff(&st.unified_diff, p).into_any_element(),
            WorkbenchTab::Artifact => render_artifact_preview(&st.artifact_path, p).into_any_element(),
            WorkbenchTab::IoJson => v_flex()
                .gap_2()
                .child(section_hdr("INPUT PAYLOAD", p))
                .child(mono_block(if st.input_payload.is_empty() { "<pending>" } else { &st.input_payload }.to_string(), p.muted, p))
                .child(section_hdr("OUTPUT PAYLOAD", p))
                .child(mono_block(st.pinned_data.as_deref().or(if st.output_payload.is_empty() { None } else { Some(st.output_payload.as_str()) }).unwrap_or("<pending>").to_string(), p.fg, p))
                .into_any_element(),
        });

    let hitl_footer = v_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_2()
        .border_t_1()
        .border_color(p.border_strong)
        .bg(rgb(p.elevated))
        .child(section_hdr("董事长审批 (Fail-Closed HITL)", p))
        .children(st.chairman_note.clone().map(|n| mono(format!("上次批注: {n}"), p.amber)))
        .child(Input::new(hitl_note_input).small())
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Button::new("btn-hitl-approve")
                        .primary()
                        .small()
                        .label("批准并推进")
                        .on_click(cx.listener(move |this, _, _, cx| this.hitl_approve(mission_idx, st_idx, cx))),
                )
                .child(subtle_action("btn-hitl-changes", "打回给 Trainer", false, p).on_click(cx.listener(move |this, _, _, cx| this.hitl_request_changes(mission_idx, st_idx, cx))))
                .child(
                    Button::new("btn-hitl-abort")
                        .danger()
                        .small()
                        .label("终止")
                        .on_click(cx.listener(move |this, _, _, cx| this.hitl_abort(mission_idx, cx))),
                ),
        );

    shell.child(header).child(body).child(hitl_footer)
}
