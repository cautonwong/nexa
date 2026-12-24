//! Flagship Sovereign GPUI Workbench for `nexa-autoforge` (Company-as-an-OS):
//! Draggable h_resizable panes, 1.2s live HTTP auto-sync, restrained topbar,
//! interactive Cmd+K Command Palette, and flat Linear x Orca surfaces.

#![cfg(feature = "gpui-host")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use nexa_sdk::gpui_host::gpui_kit::component::button::{Button, ButtonVariants as _};
use nexa_sdk::gpui_host::gpui_kit::component::input::{Input, InputEvent, InputState};
use nexa_sdk::gpui_host::gpui_kit::component::resizable::{h_resizable, resizable_panel};
use nexa_sdk::gpui_host::gpui_kit::component::scroll::ScrollableElement as _;
use nexa_sdk::gpui_host::gpui_kit::component::*;
use nexa_sdk::gpui_host::gpui_kit::prelude::*;
use nexa_sdk::gpui_host::gpui_kit::*;

use crate::config_studio::{self, ConfigKind};
use crate::mission_engine;
use crate::view_command::{render_command_deck, WorkbenchTab};
use crate::view_holding::{render_holding_view, render_sidebar_company_tree, HoldingDrill, HoldingFilter, HoldingViewState};
use crate::view_model::{
    build_cockpit, AlertRow, BotRow, CockpitTab, CockpitView, ConnectorRow, EdgeEvidenceRow,
    EventRow, InspectorPanelData, OrgTreeRow, PositionRow,
};
use crate::view_studio::render_config_studio;
use crate::view_theme::{
    kv_row, mono, neutral_tag, pill, section_hdr, status_dot, subtle_action, ui_text, Palette,
};
use crate::workspace::AutoForgeWorkspace;

fn tab_icon(tab: CockpitTab) -> IconName {
    match tab {
        CockpitTab::CommandDeck => IconName::LayoutDashboard,
        CockpitTab::Organization => IconName::Folder,
        CockpitTab::BotFoundry => IconName::Bot,
        CockpitTab::Connectors => IconName::Globe,
        CockpitTab::ConfigStudio => IconName::Settings2,
        CockpitTab::EventStream => IconName::File,
        CockpitTab::AlertsAndEdge => IconName::TriangleAlert,
    }
}

fn tab_cn_label(tab: CockpitTab) -> &'static str {
    match tab {
        CockpitTab::CommandDeck => "作战台",
        CockpitTab::Organization => "组织与岗位",
        CockpitTab::BotFoundry => "Bot 兵工厂",
        CockpitTab::Connectors => "外部连接器",
        CockpitTab::ConfigStudio => "配置工作室",
        CockpitTab::EventStream => "事件账本",
        CockpitTab::AlertsAndEdge => "告警与边缘证明",
    }
}

pub fn custom_root(
    workspace: Arc<Mutex<AutoForgeWorkspace>>,
) -> nexa_sdk::gpui_host::CustomRootView {
    nexa_sdk::gpui_host::CustomRootView::new(std::rc::Rc::new(move |window, cx| {
        let ws = Arc::clone(&workspace);
        let entity = cx.new(|cx| AutoForgeCockpit::new(ws, window, cx));
        nexa_sdk::gpui_host::gpui_kit::AnyView::from(entity)
    }))
}

pub struct AutoForgeCockpit {
    workspace: Arc<Mutex<AutoForgeWorkspace>>,
    holding_mode: bool,
    holding_drill: HoldingDrill,
    holding_filter: HoldingFilter,
    selected_bot_pos_id: Option<String>,
    holding_search_input: Entity<InputState>,
    tab: CockpitTab,
    studio_kind: ConfigKind,
    active_company: Option<String>,
    selected_idx: usize,
    selected_mission_idx: usize,
    selected_stage_idx: usize,
    workbench_tab: WorkbenchTab,
    palette_open: bool,
    is_dark: bool,
    last_sync_sig: (usize, usize, usize),
    status_msg: String,
    mission_input: Entity<InputState>,
    hitl_note_input: Entity<InputState>,
    studio_field_a: Entity<InputState>,
    studio_field_b: Entity<InputState>,
    palette_input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
    _sync_task: Task<()>,
}

impl AutoForgeCockpit {
    pub fn new(
        workspace: Arc<Mutex<AutoForgeWorkspace>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mission_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入董事长指令，按 Enter 启动 Stage-Gate 流水线...")
        });
        let hitl_note_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("填写审批批注，或给 MetaTrainer 的修正意见...")
        });
        let studio_field_a = cx.new(|cx| InputState::new(window, cx).placeholder("ID / 名称..."));
        let studio_field_b =
            cx.new(|cx| InputState::new(window, cx).placeholder("标签 / Endpoint / 路径白名单..."));
        let palette_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入命令或直接输入任务指令按 Enter (forge / gemini / export / studio / kill)...")
        });
        let holding_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索公司 / 流程 / 岗位 / Bot..."));

        let sub_mission = cx.subscribe_in(
            &mission_input,
            window,
            |this, _state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.dispatch_mission_from_input(cx);
                }
            },
        );
        let sub_palette = cx.subscribe_in(
            &palette_input,
            window,
            |this, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let cmd = state.read(cx).value().to_string();
                    this.execute_palette_command(&cmd, cx);
                }
            },
        );

        let initial_sig = workspace
            .lock()
            .map(|g| (g.state.missions.len(), g.state.stream.events().len(), g.state.feedback_queue.len()))
            .unwrap_or((0, 0, 0));

        // 1.2s non-blocking live sync so external HTTP POST /v1/inbox/push appears automatically
        let sync_task = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(1200)).await;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        if let Ok(guard) = this.workspace.lock() {
                            let sig = (
                                guard.state.missions.len(),
                                guard.state.stream.events().len(),
                                guard.state.feedback_queue.len(),
                            );
                            if sig != this.last_sync_sig {
                                let added = sig.0.saturating_sub(this.last_sync_sig.0);
                                this.last_sync_sig = sig;
                                if added > 0 {
                                    this.selected_mission_idx = 0;
                                    this.selected_stage_idx = 0;
                                    this.status_msg = format!("Live 同步 · 收到 {added} 条外部新任务");
                                }
                                cx.notify();
                            }
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        });

        Self {
            workspace,
            holding_mode: true,
            holding_drill: HoldingDrill::Companies,
            holding_filter: HoldingFilter::All,
            selected_bot_pos_id: None,
            holding_search_input: holding_search_input.clone(),
            tab: CockpitTab::CommandDeck,
            studio_kind: ConfigKind::EnterpriseBlueprint,
            active_company: None,
            selected_idx: 0,
            selected_mission_idx: 0,
            selected_stage_idx: 0,
            workbench_tab: WorkbenchTab::Diff,
            palette_open: false,
            is_dark: true,
            last_sync_sig: initial_sig,
            status_msg: "就绪 · 7x24 HTTP 控制面与磁盘签名流水线在线".into(),
            mission_input,
            hitl_note_input,
            studio_field_a,
            studio_field_b,
            palette_input,
            _subscriptions: vec![
                sub_mission,
                sub_palette,
                cx.subscribe_in(&holding_search_input, window, |_this, _s, _e: &InputEvent, _w, cx| cx.notify()),
            ],
            _sync_task: sync_task,
        }
    }

    fn execute_palette_command(&mut self, raw: &str, cx: &mut Context<Self>) {
        let cmd = raw.trim().to_lowercase();
        self.palette_open = false;
        match cmd.as_str() {
            "studio" | "yaml" => self.set_tab(CockpitTab::ConfigStudio, cx),
            "bots" | "foundry" => self.set_tab(CockpitTab::BotFoundry, cx),
            "org" => self.set_tab(CockpitTab::Organization, cx),
            "export" => self.export_yaml_pack(cx),
            "inbox" => self.poll_inbox(cx),
            "gemini" => self.sim_gemini_push(cx),
            "forge" => self.run_ws_action("forge-enterprise", cx),
            "kill" => self.run_ws_action("toggle-kill-switch", cx),
            "reload" => self.reload_disk(cx),
            _ if !cmd.is_empty() => {
                self.apply_ws_mut(|ws| mission_engine::dispatch_mission(ws, raw.trim(), "cmd-palette"), cx);
                self.tab = CockpitTab::CommandDeck;
                self.selected_mission_idx = 0;
                self.selected_stage_idx = 0;
            }
            _ => {}
        }
        cx.notify();
    }

    pub fn set_tab(&mut self, tab: CockpitTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.selected_idx = 0;
        cx.notify();
    }

    pub fn set_studio_kind(&mut self, kind: ConfigKind, cx: &mut Context<Self>) {
        self.studio_kind = kind;
        cx.notify();
    }

    pub fn select_mission(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.selected_mission_idx = idx;
        self.selected_stage_idx = 0;
        cx.notify();
    }

    pub fn select_stage(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.selected_stage_idx = idx;
        cx.notify();
    }

    pub fn set_workbench_tab(&mut self, tab: WorkbenchTab, cx: &mut Context<Self>) {
        self.workbench_tab = tab;
        cx.notify();
    }

    pub fn dispatch_mission_from_input(&mut self, cx: &mut Context<Self>) {
        let text = self.mission_input.read(cx).value().to_string();
        let directive = if text.trim().is_empty() {
            "评估 2026 边缘 AI 微型 SaaS 机会并生成 G0 提案".to_string()
        } else {
            text.trim().to_string()
        };
        self.apply_ws_mut(|ws| mission_engine::dispatch_mission(ws, &directive, "chairman-cockpit"), cx);
        self.selected_mission_idx = 0;
        self.selected_stage_idx = 0;
        cx.notify();
    }

    pub fn poll_inbox(&mut self, cx: &mut Context<Self>) {
        self.apply_ws_mut(mission_engine::poll_inbox_drops, cx);
        self.selected_mission_idx = 0;
        self.selected_stage_idx = 0;
        cx.notify();
    }

    pub fn sim_gemini_push(&mut self, cx: &mut Context<Self>) {
        self.apply_ws_mut(|ws| {
            let _ = mission_engine::drop_gemini_research_sample(ws)?;
            mission_engine::poll_inbox_drops(ws)
        }, cx);
        self.selected_mission_idx = 0;
        self.selected_stage_idx = 0;
        cx.notify();
    }

    pub fn open_mission_folder(&mut self, m_idx: usize, cx: &mut Context<Self>) {
        self.apply_ws_mut(|ws| mission_engine::open_mission_workspace(ws, m_idx), cx);
    }

    pub fn run_live_cli_stage(&mut self, m_idx: usize, s_idx: usize, cx: &mut Context<Self>) {
        self.apply_ws_mut(|ws| mission_engine::run_stage_live_cli(ws, m_idx, s_idx), cx);
    }

    pub fn pin_stage(&mut self, m_idx: usize, s_idx: usize, cx: &mut Context<Self>) {
        self.apply_ws_mut(|ws| mission_engine::pin_stage_output(ws, m_idx, s_idx), cx);
    }

    pub fn replay_from_stage(&mut self, m_idx: usize, s_idx: usize, cx: &mut Context<Self>) {
        self.apply_ws_mut(|ws| mission_engine::rerun_downstream(ws, m_idx, s_idx), cx);
    }

    pub fn hitl_approve(&mut self, m_idx: usize, s_idx: usize, cx: &mut Context<Self>) {
        let note = self.hitl_note_input.read(cx).value().to_string();
        self.apply_ws_mut(|ws| mission_engine::hitl_approve_stage(ws, m_idx, s_idx, &note), cx);
        if let Ok(guard) = self.workspace.lock()
            && let Some(run) = guard.state.missions.get(m_idx)
        {
            self.selected_stage_idx = run.active_stage;
        }
        cx.notify();
    }

    pub fn hitl_request_changes(&mut self, m_idx: usize, s_idx: usize, cx: &mut Context<Self>) {
        let note = self.hitl_note_input.read(cx).value().to_string();
        self.apply_ws_mut(|ws| mission_engine::hitl_request_changes(ws, m_idx, s_idx, &note), cx);
    }

    pub fn hitl_abort(&mut self, m_idx: usize, cx: &mut Context<Self>) {
        let note = self.hitl_note_input.read(cx).value().to_string();
        self.apply_ws_mut(|ws| mission_engine::hitl_abort_mission(ws, m_idx, &note), cx);
    }

    pub fn cycle_currency(&mut self, cx: &mut Context<Self>) { self.apply_ws_mut(config_studio::cycle_currency, cx); }
    pub fn adjust_cash(&mut self, delta: f64, cx: &mut Context<Self>) { self.apply_ws_mut(|ws| config_studio::adjust_cash_threshold(ws, delta), cx); }
    pub fn adjust_budget(&mut self, delta: f64, cx: &mut Context<Self>) { self.apply_ws_mut(|ws| config_studio::adjust_monthly_budget(ws, delta), cx); }
    pub fn toggle_gate_signoff(&mut self, idx: usize, legal: bool, cx: &mut Context<Self>) { self.apply_ws_mut(|ws| config_studio::toggle_gate_signoff(ws, idx, legal), cx); }
    pub fn cycle_bot_class(&mut self, bot_id: String, cx: &mut Context<Self>) { self.apply_ws_mut(|ws| config_studio::cycle_bot_classification(ws, &bot_id), cx); }
    pub fn cycle_slot_k(&mut self, idx: usize, cx: &mut Context<Self>) { self.apply_ws_mut(|ws| config_studio::cycle_slot_explore_k(ws, idx), cx); }

    pub fn studio_add_stage_gate(&mut self, cx: &mut Context<Self>) {
        let a = self.studio_field_a.read(cx).value().to_string();
        let b = self.studio_field_b.read(cx).value().to_string();
        self.apply_ws_mut(|ws| config_studio::add_stage_gate(ws, &a, &b), cx);
    }

    pub fn studio_add_connector(&mut self, cx: &mut Context<Self>) {
        let a = self.studio_field_a.read(cx).value().to_string();
        let b = self.studio_field_b.read(cx).value().to_string();
        self.apply_ws_mut(|ws| config_studio::add_connector_visual(ws, &a, &b), cx);
    }

    pub fn studio_add_allowlist(&mut self, cx: &mut Context<Self>) {
        let a = self.studio_field_a.read(cx).value().to_string();
        let b = self.studio_field_b.read(cx).value().to_string();
        self.apply_ws_mut(|ws| config_studio::add_bot_allowlist_path(ws, &a, &b), cx);
    }

    pub fn export_yaml_pack(&mut self, cx: &mut Context<Self>) { self.apply_ws_mut(config_studio::export_yaml_pack, cx); }

    pub fn toggle_connector_by_id(&mut self, cid: String, cx: &mut Context<Self>) {
        if let Ok(mut guard) = self.workspace.lock() {
            match guard.toggle_connector(&cid) {
                Ok(en) => self.status_msg = format!("连接器 `{cid}` -> {}", if en { "已启用" } else { "已停用" }),
                Err(err) => self.status_msg = format!("切换失败: {err}"),
            }
        }
        cx.notify();
    }

    fn apply_ws_mut<F>(&mut self, f: F, cx: &mut Context<Self>)
    where
        F: FnOnce(&mut AutoForgeWorkspace) -> Result<String, String>,
    {
        if let Ok(mut guard) = self.workspace.lock() {
            match f(&mut guard) {
                Ok(msg) => self.status_msg = msg,
                Err(err) => self.status_msg = format!("Error: {err}"),
            }
            self.last_sync_sig = (
                guard.state.missions.len(),
                guard.state.stream.events().len(),
                guard.state.feedback_queue.len(),
            );
        }
        cx.notify();
    }

    fn run_ws_action(&mut self, action_id: &str, cx: &mut Context<Self>) {
        if let Ok(mut guard) = self.workspace.lock() {
            guard.selected_row = self.selected_idx;
            match guard.handle_action(action_id) {
                Ok(msg) => {
                    self.status_msg = msg;
                    if let Some(ent) = guard.active_enterprise() {
                        self.active_company = Some(ent.enterprise_id.clone());
                    }
                }
                Err(err) => self.status_msg = format!("执行失败: {err}"),
            }
        }
        cx.notify();
    }

    pub(crate) fn go_holding_home(&mut self, cx: &mut Context<Self>) {
        self.holding_mode = true;
        self.holding_drill = HoldingDrill::Companies;
        cx.notify();
    }

    pub(crate) fn enter_company(&mut self, company_id: String, cx: &mut Context<Self>) {
        self.holding_mode = true;
        self.holding_drill = HoldingDrill::OrgChart { company_id: company_id.clone() };
        self.switch_company(company_id, cx);
    }

    pub(crate) fn enter_department(&mut self, company_id: String, unit_id: String, cx: &mut Context<Self>) {
        self.holding_mode = true;
        self.holding_drill = HoldingDrill::DeptBots { company_id: company_id.clone(), unit_id };
        self.switch_company(company_id, cx);
    }

    pub(crate) fn open_company_command_deck(&mut self, company_id: String, cx: &mut Context<Self>) {
        self.holding_mode = false;
        self.tab = CockpitTab::CommandDeck;
        self.switch_company(company_id, cx);
    }

    pub(crate) fn trigger_forge_enterprise(&mut self, cx: &mut Context<Self>) { self.run_ws_action("forge-enterprise", cx); }
    pub(crate) fn set_holding_filter(&mut self, f: HoldingFilter, cx: &mut Context<Self>) { self.holding_filter = f; cx.notify(); }
    pub(crate) fn select_dept_bot(&mut self, pos_id: String, cx: &mut Context<Self>) { self.selected_bot_pos_id = Some(pos_id); cx.notify(); }

    fn switch_company(&mut self, company_id: String, cx: &mut Context<Self>) {
        if let Ok(mut guard) = self.workspace.lock()
            && guard.set_active_company(&company_id)
        {
            self.active_company = Some(company_id.clone());
            self.selected_idx = 0;
            self.status_msg = format!("已切换公司 -> {company_id}");
        }
        cx.notify();
    }

    fn reload_disk(&mut self, cx: &mut Context<Self>) {
        if let Ok(mut guard) = self.workspace.lock() {
            match guard.reload_from_disk() {
                Ok(msg) => {
                    self.status_msg = msg;
                    if let Some(ent) = guard.active_enterprise() {
                        self.active_company = Some(ent.enterprise_id.clone());
                    }
                    self.selected_idx = 0;
                }
                Err(err) => self.status_msg = format!("刷新失败: {err}"),
            }
        }
        cx.notify();
    }

    fn render_left_rail(&self, vm: &CockpitView, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let hover_bg = p.hover;
        let is_home = self.holding_mode && matches!(self.holding_drill, HoldingDrill::Companies);
        let home_btn = h_flex()
            .id("nav-holding-home")
            .cursor_pointer()
            .w_full()
            .px(px(8.0))
            .py(px(6.0))
            .justify_between()
            .items_center()
            .rounded(px(6.0))
            .bg(rgb(if is_home { p.selected } else { p.surface }))
            .hover(move |s| s.bg(rgb(hover_bg)))
            .on_click(cx.listener(|this, _, _, cx| this.go_holding_home(cx)))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Icon::new(IconName::LayoutDashboard).size(px(13.5)).text_color(rgb(if is_home { p.fg } else { p.subtle })))
                    .child(div().text_xs().font_weight(if is_home { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).text_color(rgb(if is_home { p.fg } else { p.muted })).child("控股总览")),
            )
            .child(mono(format!("{:02}", vm.company_options.len()), p.subtle));

        let company_tree = if let Ok(guard) = self.workspace.lock() {
            render_sidebar_company_tree(&guard, &vm.active_company, &self.holding_drill, self.holding_mode, p, cx).into_any_element()
        } else {
            v_flex().into_any_element()
        };

        let mut sub_nav = v_flex().gap(px(1.5));
        for tab in CockpitTab::ALL {
            let active = !self.holding_mode && self.tab == tab;
            let hover_t = p.hover;
            let badge = match tab {
                CockpitTab::CommandDeck => format!("{}", self.last_sync_sig.0),
                CockpitTab::Organization => format!("{}/{}", vm.kpis.staffed, vm.kpis.positions),
                CockpitTab::BotFoundry => format!("{}", vm.kpis.bots_total),
                CockpitTab::Connectors => format!("{}", vm.kpis.connectors_enabled),
                CockpitTab::ConfigStudio => "6".to_string(),
                CockpitTab::EventStream => format!("{}", vm.kpis.events),
                CockpitTab::AlertsAndEdge => format!("{}", vm.kpis.alerts),
            };
            sub_nav = sub_nav.child(
                h_flex()
                    .id(SharedString::from(format!("nav-{:?}", tab)))
                    .cursor_pointer()
                    .w_full()
                    .px(px(8.0))
                    .py(px(5.0))
                    .justify_between()
                    .items_center()
                    .rounded(px(5.0))
                    .bg(rgb(if active { p.selected } else { p.surface }))
                    .hover(move |s| s.bg(rgb(hover_t)))
                    .on_click(cx.listener(move |this, _, _, cx| { this.holding_mode = false; this.set_tab(tab, cx); }))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(tab_icon(tab)).size(px(13.0)).text_color(rgb(if active { p.accent } else { p.subtle })))
                            .child(div().text_xs().font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).text_color(rgb(if active { p.fg } else { p.muted })).child(tab_cn_label(tab))),
                    )
                    .child(mono(badge, p.subtle)),
            );
        }

        v_flex()
            .size_full().bg(rgb(p.surface)).border_r_1().border_color(p.border).p_3().gap_4().overflow_y_scrollbar()
            .child(v_flex().gap(px(4.0)).child(home_btn).child(div().pt_2().child(section_hdr("子公司与部门", p))).child(company_tree))
            .child(v_flex().pt_3().border_t_1().border_color(p.border).gap(px(4.0)).child(section_hdr("公司子系统", p)).child(sub_nav))
    }

    fn render_positions(&self, rows: &[PositionRow], p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut list = v_flex().flex_1().min_h_0().overflow_y_scrollbar();
        for (idx, pos) in rows.iter().enumerate() {
            let sel = idx == self.selected_idx;
            let staffed = pos.assigned_bot.is_some();
            let hover_bg = p.hover;
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("pos-row-{idx}")))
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
                    .on_click(cx.listener(move |this, _, _, cx| { this.selected_idx = idx; cx.notify(); }))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(status_dot(if staffed { p.emerald } else { p.amber }))
                                    .child(div().truncate().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(pos.title.clone()))
                                    .child(neutral_tag(pos.unit_name.clone(), p)),
                            )
                            .child(mono(format!("{} · 契约={} · {} 项职责", pos.position_id, pos.role_id, pos.duties), p.subtle)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .children(pos.driver_badge.clone().map(|d| neutral_tag(d, p)))
                            .child(pill(
                                pos.assigned_bot.clone().unwrap_or_else(|| "空缺岗位".into()),
                                if staffed { p.emerald_bg } else { p.amber_bg },
                                if staffed { p.emerald } else { p.amber },
                            )),
                    ),
            );
        }
        v_flex()
            .size_full()
            .child(h_flex().px_5().py_3().border_b_1().border_color(p.border).child(section_hdr("组织岗位与严格权限围栏", p)))
            .child(list)
            .into_any_element()
    }

    fn render_bots(&self, rows: &[BotRow], p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let toolbar = h_flex()
            .gap(px(6.0))
            .child(Button::new("btn-meta-forge").primary().small().label("+ 锻造 Bot").on_click(cx.listener(|this, _, _, cx| this.run_ws_action("meta-forge-bot", cx))))
            .child(subtle_action("btn-clone-bot", "克隆", false, p).on_click(cx.listener(|this, _, _, cx| this.run_ws_action("clone-selected-bot", cx))))
            .child(subtle_action("btn-train-bot", "MetaTrain", false, p).on_click(cx.listener(|this, _, _, cx| this.run_ws_action("meta-train-bot", cx))))
            .child(subtle_action("btn-arena-bot", "竞技场评测", false, p).on_click(cx.listener(|this, _, _, cx| this.run_ws_action("meta-arena", cx))))
            .child(subtle_action("btn-certify-bot", "Ed25519 认证", false, p).on_click(cx.listener(|this, _, _, cx| this.run_ws_action("certify-bot", cx))));

        let mut list = v_flex().flex_1().min_h_0().overflow_y_scrollbar();
        for (idx, bot) in rows.iter().enumerate() {
            let sel = idx == self.selected_idx;
            let hover_bg = p.hover;
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("bot-row-{idx}")))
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
                    .on_click(cx.listener(move |this, _, _, cx| { this.selected_idx = idx; cx.notify(); }))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(status_dot(if bot.certified { p.emerald } else { p.amber }))
                                    .child(div().truncate().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(bot.display_name.clone()))
                                    .child(neutral_tag(format!("v{} · gen {}", bot.version, bot.generation), p))
                                    .children(bot.legal_guard.then(|| pill("LEGAL GUARD", p.amber_bg, p.amber))),
                            )
                            .child(mono(format!("{} · {} · {} / {} · {}", bot.bot_id, bot.domain, bot.driver_badge, bot.model, bot.classification), p.subtle)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .child(neutral_tag(bot.kind.clone(), p))
                            .child(pill(bot.cert_badge.clone(), if bot.certified { p.emerald_bg } else { p.amber_bg }, if bot.certified { p.emerald } else { p.amber })),
                    ),
            );
        }
        v_flex()
            .size_full()
            .child(h_flex().w_full().px_5().py_3().justify_between().items_center().border_b_1().border_color(p.border).child(section_hdr("BOT 兵工厂 · 有界自进化", p)).child(toolbar))
            .child(list)
            .into_any_element()
    }

    fn render_connectors(&self, rows: &[ConnectorRow], p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut list = v_flex().flex_1().min_h_0().overflow_y_scrollbar();
        for (idx, c) in rows.iter().enumerate() {
            let sel = idx == self.selected_idx;
            let cid = c.connector_id.clone();
            let hover_bg = p.hover;
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("conn-row-{idx}")))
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
                    .on_click(cx.listener(move |this, _, _, cx| { this.selected_idx = idx; cx.notify(); }))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(h_flex().gap_2().items_center().child(status_dot(if c.enabled { p.emerald } else { p.subtle })).child(div().truncate().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(c.name.clone())))
                            .child(mono(format!("{} · {} · {} · {}", c.connector_id, c.kind, c.direction, c.endpoint), p.subtle)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .children(c.feeds_position.clone().map(|pos| neutral_tag(pos, p)))
                            .child(subtle_action(format!("conn-toggle-{idx}"), if c.enabled { "已启用" } else { "已停用" }, c.enabled, p).on_click(cx.listener(move |this, _, _, cx| this.toggle_connector_by_id(cid.clone(), cx)))),
                    ),
            );
        }
        v_flex()
            .size_full()
            .child(h_flex().px_5().py_3().border_b_1().border_color(p.border).child(section_hdr("外部连接器 · HTTP Webhook / Gemini Web / Drive / FileSpool", p)))
            .child(list)
            .into_any_element()
    }

    fn render_events(&self, rows: &[EventRow], p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut list = v_flex().flex_1().min_h_0().overflow_y_scrollbar();
        for (idx, ev) in rows.iter().enumerate() {
            let sel = idx == self.selected_idx;
            let hover_bg = p.hover;
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("ev-row-{idx}")))
                    .cursor_pointer()
                    .w_full()
                    .px_5()
                    .py(px(9.0))
                    .gap_3()
                    .items_center()
                    .border_b_1()
                    .border_color(p.border)
                    .bg(rgb(if sel { p.selected } else { p.canvas }))
                    .hover(move |s| s.bg(rgb(hover_bg)))
                    .on_click(cx.listener(move |this, _, _, cx| { this.selected_idx = idx; cx.notify(); }))
                    .child(neutral_tag(format!("#{}", ev.seq), p))
                    .child(neutral_tag(ev.kind.clone(), p))
                    .child(v_flex().flex_1().min_w_0().gap(px(2.0)).child(mono(format!("{} · {} · {}", ev.source, ev.route, ev.occurred_at), p.fg)).child(mono(ev.payload_preview.clone(), p.subtle)))
                    .child(neutral_tag(ev.hash_short.clone(), p)),
            );
        }
        v_flex()
            .size_full()
            .child(h_flex().px_5().py_3().border_b_1().border_color(p.border).child(section_hdr("事件账本 · Append-Only SHA-256 哈希链", p)))
            .child(list)
            .into_any_element()
    }

    fn render_alerts(&self, alerts: &[AlertRow], evidences: &[EdgeEvidenceRow], p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut list = v_flex().flex_1().min_h_0().overflow_y_scrollbar();
        for (idx, a) in alerts.iter().enumerate() {
            let sel = idx == self.selected_idx;
            let hover_bg = p.hover;
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("alert-row-{idx}")))
                    .cursor_pointer()
                    .w_full()
                    .px_5()
                    .py(px(9.0))
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(p.border)
                    .bg(rgb(if sel { p.selected } else { p.canvas }))
                    .hover(move |s| s.bg(rgb(hover_bg)))
                    .on_click(cx.listener(move |this, _, _, cx| { this.selected_idx = idx; cx.notify(); }))
                    .child(v_flex().flex_1().min_w_0().gap(px(2.0)).child(div().truncate().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(a.title.clone())).child(mono(format!("{} · gate={} · {}", a.event_id, a.gate_id, a.timestamp_utc), p.subtle)))
                    .child(pill(if a.is_p0 { "P0 HITL" } else { &a.kind }, if a.is_p0 { p.red_bg } else { p.amber_bg }, if a.is_p0 { p.red } else { p.amber })),
            );
        }
        for (idx, ev) in evidences.iter().enumerate() {
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("edge-row-{idx}")))
                    .w_full()
                    .px_5()
                    .py(px(9.0))
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(p.border)
                    .bg(rgb(p.surface))
                    .child(v_flex().flex_1().min_w_0().gap(px(2.0)).child(div().truncate().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(ev.summary.clone())).child(mono(format!("{} · {} · {}", ev.evidence_id, ev.adapter_id, ev.enterprise_id), p.subtle)))
                    .child(pill(if ev.sig_verified { "Ed25519 OK" } else { &ev.status }, if ev.sig_verified { p.emerald_bg } else { p.amber_bg }, if ev.sig_verified { p.emerald } else { p.amber })),
            );
        }
        v_flex()
            .size_full()
            .child(h_flex().w_full().px_5().py_3().justify_between().items_center().border_b_1().border_color(p.border).child(section_hdr("告警与边缘物理证明 (Ed25519)", p)).child(Button::new("btn-run-edge").primary().small().label("运行边缘适配器").on_click(cx.listener(|this, _, _, cx| this.run_ws_action("run-edge-adapter", cx)))))
            .child(list)
            .into_any_element()
    }
}

fn render_org_tree(rows: &[OrgTreeRow], p: Palette) -> impl IntoElement {
    let mut list = v_flex().gap(px(1.5));
    for (idx, row) in rows.iter().enumerate() {
        let indent = f32::from(row.depth) * 10.0;
        list = list.child(
            h_flex()
                .id(SharedString::from(format!("org-row-{idx}")))
                .w_full()
                .pl(px(8.0 + indent))
                .pr(px(6.0))
                .py(px(3.5))
                .gap_2()
                .items_center()
                .justify_between()
                .rounded(px(4.0))
                .child(div().flex_1().min_w_0().truncate().text_xs().font_weight(if row.depth <= 1 { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).text_color(rgb(if row.muted { p.muted } else { p.fg })).child(row.label.clone()))
                .child(mono(row.badge.clone(), p.subtle)),
        );
    }
    list
}

fn render_inspector(insp: &InspectorPanelData, p: Palette) -> impl IntoElement {
    let (badge_bg, badge_fg) = match insp.badge_tone.as_str() {
        "ok" => (p.emerald_bg, p.emerald),
        "danger" => (p.red_bg, p.red),
        _ => (p.amber_bg, p.amber),
    };
    let mut fields = v_flex().gap(px(2.0));
    for (k, v) in &insp.fields {
        fields = fields.child(kv_row(k.clone(), v.clone(), p));
    }
    let mut logs = v_flex().gap(px(4.0));
    for line in &insp.recent_logs {
        logs = logs.child(mono(line.clone(), p.muted));
    }
    v_flex()
        .size_full()
        .bg(rgb(p.surface))
        .border_l_1()
        .border_color(p.border)
        .p_4()
        .gap_4()
        .overflow_y_scrollbar()
        .child(
            v_flex()
                .gap(px(4.0))
                .pb_3()
                .border_b_1()
                .border_color(p.border)
                .child(h_flex().justify_between().items_center().child(section_hdr("属性检查器", p)).child(pill(insp.badge.clone(), badge_bg, badge_fg)))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(insp.title.clone()))
                .child(div().text_xs().text_color(rgb(p.muted)).child(insp.subtitle.clone())),
        )
        .child(v_flex().gap_1().child(section_hdr("契约与运行态", p)).child(fields))
        .child(v_flex().gap_1().child(section_hdr("审计日志", p)).child(logs))
}

impl Render for AutoForgeCockpit {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_theme(self.is_dark);
        let Ok(guard) = self.workspace.lock() else {
            return div().size_full().bg(rgb(p.canvas)).text_color(rgb(p.fg)).p_4().child("AutoForge workspace lock unavailable").into_any_element();
        };
        let cp_url = guard.state.control_plane_url.clone();
        let vm = build_cockpit(&guard, self.active_company.as_deref(), self.tab, self.selected_idx);
        let center = if self.holding_mode {
            render_holding_view(
                &guard,
                HoldingViewState {
                    drill: &self.holding_drill,
                    filter: self.holding_filter,
                    search_input: &self.holding_search_input,
                    mission_input: &self.mission_input,
                    hitl_note_input: &self.hitl_note_input,
                    selected_pos_id: self.selected_bot_pos_id.as_deref(),
                },
                p,
                cx,
            )
        } else {
            match self.tab {
                CockpitTab::CommandDeck => render_command_deck(&guard, &vm, &self.mission_input, &self.hitl_note_input, self.selected_mission_idx, self.selected_stage_idx, self.workbench_tab, p, cx),
                CockpitTab::Organization => self.render_positions(&vm.positions, p, cx),
                CockpitTab::BotFoundry => self.render_bots(&vm.bots, p, cx),
                CockpitTab::Connectors => self.render_connectors(&vm.connectors, p, cx),
                CockpitTab::ConfigStudio => render_config_studio(&guard, self.studio_kind, &self.studio_field_a, &self.studio_field_b, p, cx),
                CockpitTab::EventStream => self.render_events(&vm.events, p, cx),
                CockpitTab::AlertsAndEdge => self.render_alerts(&vm.alerts, &vm.edge_evidences, p, cx),
            }
        };
        drop(guard);

        let crumb_tail = if self.holding_mode {
            match &self.holding_drill {
                HoldingDrill::Companies => "控股集团 · 公司清单".to_string(),
                HoldingDrill::OrgChart { .. } => format!("{} · 组织架构", vm.active_company_name),
                HoldingDrill::DeptBots { unit_id, .. } => format!("{} · 部门 {unit_id}", vm.active_company_name),
            }
        } else {
            format!("{} · {}", vm.active_company_name, tab_cn_label(self.tab))
        };
        let topbar = h_flex()
            .w_full().h(px(40.0)).px_4().gap_3().items_center().justify_between()
            .bg(rgb(p.surface)).border_b_1().border_color(p.border)
            .child(
                h_flex().gap_2().items_center()
                    .child(div().w(px(20.0)).h(px(20.0)).rounded(px(5.0)).bg(rgb(if p.is_dark { 0xeceef2 } else { 0x111318 })).flex().items_center().justify_center().font_family("Consolas").text_xs().font_weight(FontWeight::BOLD).text_color(rgb(if p.is_dark { 0x0b0c0f } else { 0xffffff })).child("A"))
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child("AutoForge"))
                    .child(mono("/", p.subtle))
                    .child(div().text_xs().text_color(rgb(p.muted)).child(crumb_tail)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        subtle_action("btn-palette", "⌘K 命令", self.palette_open, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.palette_open = !this.palette_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        subtle_action(
                            "btn-kill-switch",
                            if vm.kpis.kill_switch_active { "已熔断" } else { "熔断" },
                            vm.kpis.kill_switch_active,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.run_ws_action("toggle-kill-switch", cx))),
                    )
                    .child(
                        subtle_action("btn-theme", if self.is_dark { "浅色" } else { "深色" }, false, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.is_dark = !this.is_dark;
                                Theme::change(if this.is_dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
                                cx.notify();
                            })),
                    ),
            );

        let status_bar = h_flex()
            .w_full().h(px(24.0)).px_4().gap_3().items_center().justify_between()
            .bg(rgb(p.surface)).border_t_1().border_color(p.border)
            .child(ui_text(self.status_msg.clone(), p.subtle))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .flex_shrink_0()
                    .child(mono(cp_url, p.subtle))
                    .child(mono(vm.state_path_label.clone(), p.subtle))
                    .child(h_flex().gap(px(5.0)).items_center().child(status_dot(if vm.kpis.chain_valid { p.emerald } else { p.red })).child(mono(if vm.kpis.chain_valid { "SHA-256" } else { "CHAIN ERR" }, p.muted))),
            );

        let show_inspector = !self.holding_mode && !matches!(self.tab, CockpitTab::CommandDeck | CockpitTab::ConfigStudio);
        let main_area = if show_inspector {
            h_resizable("autoforge-tab-inspector")
                .child(resizable_panel().child(div().size_full().overflow_hidden().bg(rgb(p.canvas)).child(center)))
                .child(resizable_panel().size(px(320.0)).size_range(px(260.0)..px(520.0)).child(div().size_full().overflow_hidden().child(render_inspector(&vm.inspector, p))))
                .into_any_element()
        } else {
            div().size_full().overflow_hidden().bg(rgb(p.canvas)).child(center).into_any_element()
        };

        let workspace_split = h_resizable("autoforge-shell-split")
            .child(
                resizable_panel()
                    .size(px(220.0))
                    .size_range(px(188.0)..px(290.0))
                    .child(div().size_full().overflow_hidden().child(self.render_left_rail(&vm, p, cx))),
            )
            .child(resizable_panel().child(main_area));

        let mut root = v_flex()
            .size_full()
            .bg(rgb(p.canvas))
            .text_color(rgb(p.fg))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                let key = event.keystroke.key.as_str();
                if key.eq_ignore_ascii_case("k")
                    && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                {
                    this.palette_open = !this.palette_open;
                    cx.notify();
                } else if key == "escape" && this.palette_open {
                    this.palette_open = false;
                    cx.notify();
                }
            }))
            .child(topbar);

        if self.palette_open {
            root = root.child(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .bg(rgb(p.elevated))
                    .border_b_1()
                    .border_color(p.border_strong)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(neutral_tag("⌘K", p))
                            .child(div().flex_1().min_w_0().child(Input::new(&self.palette_input).small()))
                            .child(subtle_action("btn-palette-close", "关闭", false, p).on_click(cx.listener(|this, _, _, cx| { this.palette_open = false; cx.notify(); }))),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .flex_wrap()
                            .child(subtle_action("pal-forge", "+ 孵化新公司", false, p).on_click(cx.listener(|this, _, _, cx| this.execute_palette_command("forge", cx))))
                            .child(subtle_action("pal-gemini", "模拟 Gemini 推单", false, p).on_click(cx.listener(|this, _, _, cx| this.execute_palette_command("gemini", cx))))
                            .child(subtle_action("pal-inbox", "拉取收件箱", false, p).on_click(cx.listener(|this, _, _, cx| this.execute_palette_command("inbox", cx))))
                            .child(subtle_action("pal-export", "导出 6 套 YAML", false, p).on_click(cx.listener(|this, _, _, cx| this.execute_palette_command("export", cx))))
                            .child(subtle_action("pal-reload", "刷新磁盘状态", false, p).on_click(cx.listener(|this, _, _, cx| this.execute_palette_command("reload", cx)))),
                    ),
            );
        }

        root.child(div().flex_1().min_h_0().w_full().child(workspace_split))
            .child(status_bar)
            .into_any_element()
    }
}
