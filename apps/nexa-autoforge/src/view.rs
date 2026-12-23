//! Pixel-composed native GPUI cockpit for `nexa-autoforge` (Orca-density layout):
//! left company/org tree + center organization/connectors/event-stream workbench +
//! right contextual inspector. Reads `AutoForgeWorkspace` directly; never uses `LiveShellData`.

#![cfg(feature = "gpui-host")]

use std::sync::{Arc, Mutex};

use nexa_sdk::gpui_host::gpui_kit;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::view_model::{build_cockpit, CockpitTab, CockpitView, EventRow, OrgTreeRow, PositionRow};
use crate::workspace::AutoForgeWorkspace;

#[derive(Clone, Copy)]
struct Palette {
    canvas: u32,
    panel: u32,
    elevated: u32,
    inset: u32,
    fg: u32,
    muted: u32,
    subtle: u32,
    amber: u32,
    amber_bg: u32,
    emerald: u32,
    emerald_bg: u32,
    red: u32,
    red_bg: u32,
    border: u32,
}

pub fn custom_root(
    workspace: Arc<Mutex<AutoForgeWorkspace>>,
) -> nexa_sdk::gpui_host::CustomRootView {
    nexa_sdk::gpui_host::CustomRootView::new(std::rc::Rc::new(move |_window, cx| {
        let ws = Arc::clone(&workspace);
        let entity = cx.new(|_| AutoForgeCockpit::new(ws));
        nexa_sdk::gpui_host::gpui_kit::AnyView::from(entity)
    }))
}

fn palette() -> Palette {
    Palette {
        canvas: 0x0f0f10,
        panel: 0x151517,
        elevated: 0x1c1c1f,
        inset: 0x0b0b0c,
        fg: 0xf4f4f5,
        muted: 0x9ca3af,
        subtle: 0x6b7280,
        amber: 0xf59e0b,
        amber_bg: 0x2f230d,
        emerald: 0x22c55e,
        emerald_bg: 0x112b1c,
        red: 0xef4444,
        red_bg: 0x331418,
        border: 0x2a2a2e,
    }
}

fn pill(text: impl Into<SharedString>, bg: u32, fg: u32) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px_2()
        .py(px(1.0))
        .rounded_sm()
        .bg(rgb(bg))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(text.into())
}

fn mono(text: impl Into<SharedString>, color: u32) -> impl IntoElement {
    div()
        .font_family("Consolas")
        .text_xs()
        .text_color(rgb(color))
        .child(text.into())
}

pub struct AutoForgeCockpit {
    workspace: Arc<Mutex<AutoForgeWorkspace>>,
    tab: CockpitTab,
    active_company: Option<String>,
}

impl AutoForgeCockpit {
    pub fn new(workspace: Arc<Mutex<AutoForgeWorkspace>>) -> Self {
        Self {
            workspace,
            tab: CockpitTab::Organization,
            active_company: None,
        }
    }

    fn snapshot(&self) -> Option<CockpitView> {
        let guard = self.workspace.lock().ok()?;
        Some(build_cockpit(
            &guard,
            self.active_company.as_deref(),
            self.tab,
        ))
    }
}

fn render_org_tree(rows: &[OrgTreeRow], p: Palette) -> impl IntoElement {
    let mut list = v_flex().gap(px(1.0));
    for (idx, row) in rows.iter().enumerate() {
        let indent = f32::from(row.depth) * 12.0;
        list = list.child(
            h_flex()
                .id(SharedString::from(format!("org-row-{idx}")))
                .w_full()
                .pl(px(8.0 + indent))
                .pr(px(8.0))
                .py(px(4.0))
                .gap_2()
                .items_center()
                .justify_between()
                .rounded_sm()
                .bg(rgb(if row.muted { p.canvas } else { p.elevated }))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(if row.muted {
                            FontWeight::NORMAL
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .text_color(rgb(if row.muted { p.muted } else { p.fg }))
                        .child(row.label.clone()),
                )
                .child(pill(row.badge.clone(), p.inset, p.subtle)),
        );
    }
    list
}

fn render_positions(rows: &[PositionRow], p: Palette) -> impl IntoElement {
    let mut list = v_flex().gap(px(4.0));
    for (idx, row) in rows.iter().enumerate() {
        let (badge, badge_bg, badge_fg) = match &row.assigned_bot {
            Some(bot) => (bot.clone(), p.emerald_bg, p.emerald),
            None => ("UNSTAFFED".into(), p.amber_bg, p.amber),
        };
        list = list.child(
            h_flex()
                .id(SharedString::from(format!("pos-row-{idx}")))
                .w_full()
                .px_3()
                .py(px(6.0))
                .gap_3()
                .items_center()
                .justify_between()
                .rounded_sm()
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.panel))
                .child(
                    v_flex()
                        .min_w_0()
                        .gap(px(1.0))
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.fg))
                                .child(row.title.clone()),
                        )
                        .child(mono(
                            format!(
                                "{} · {} · {} duties",
                                row.unit_name, row.role_id, row.duties
                            ),
                            p.subtle,
                        )),
                )
                .child(pill(badge, badge_bg, badge_fg)),
        );
    }
    list
}

fn render_event_rows(rows: &[EventRow], p: Palette) -> impl IntoElement {
    let mut list = v_flex().gap(px(2.0));
    for (idx, row) in rows.iter().enumerate() {
        list = list.child(
            h_flex()
                .id(SharedString::from(format!("event-row-{idx}")))
                .w_full()
                .px_2()
                .py(px(4.0))
                .gap_2()
                .items_center()
                .rounded_sm()
                .bg(rgb(if idx % 2 == 0 { p.panel } else { p.canvas }))
                .child(mono(format!("#{:03}", row.seq), p.subtle))
                .child(pill(row.kind.clone(), p.inset, p.fg))
                .child(mono(row.source.clone(), p.muted))
                .child(div().flex_1())
                .child(pill(row.route.clone(), p.amber_bg, p.amber))
                .child(mono(row.hash_short.clone(), p.subtle)),
        );
    }
    list
}

impl Render for AutoForgeCockpit {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette();
        let Some(vm) = self.snapshot() else {
            return v_flex()
                .size_full()
                .bg(rgb(p.canvas))
                .items_center()
                .justify_center()
                .child(div().text_sm().text_color(rgb(p.red)).child("workspace lock poisoned"));
        };

        let topbar = h_flex()
            .w_full()
            .h(px(42.0))
            .flex_shrink_0()
            .px_4()
            .gap_3()
            .items_center()
            .justify_between()
            .bg(rgb(p.panel))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(p.emerald)))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.fg))
                            .child("AutoForge · Virtual Enterprise OS"),
                    )
                    .child(pill(
                        format!("{} companies", vm.kpis.companies),
                        p.inset,
                        p.muted,
                    ))
                    .child(pill(
                        format!("{}/{} staffed", vm.kpis.staffed, vm.kpis.positions),
                        p.amber_bg,
                        p.amber,
                    ))
                    .child(pill(
                        format!("{} alerts", vm.kpis.alerts),
                        if vm.kpis.alerts > 0 { p.red_bg } else { p.emerald_bg },
                        if vm.kpis.alerts > 0 { p.red } else { p.emerald },
                    )),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(pill(
                        format!(
                            "stream {} · chain {}",
                            vm.kpis.events,
                            if vm.kpis.chain_valid { "VALID" } else { "BROKEN" }
                        ),
                        if vm.kpis.chain_valid { p.emerald_bg } else { p.red_bg },
                        if vm.kpis.chain_valid { p.emerald } else { p.red },
                    ))
                    .child(pill(
                        format!("connectors {}/{}", vm.kpis.connectors_enabled, vm.kpis.connectors_total),
                        p.inset,
                        p.muted,
                    )),
            );

        let mut tabs = h_flex().gap_1();
        for tab in [CockpitTab::Organization, CockpitTab::Connectors, CockpitTab::EventStream] {
            let active = tab == self.tab;
            tabs = tabs.child(
                div()
                    .id(SharedString::from(format!("cockpit-tab-{tab:?}")))
                    .px_3()
                    .py(px(4.0))
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(rgb(if active { p.elevated } else { p.panel }))
                    .border_1()
                    .border_color(rgb(if active { p.amber } else { p.border }))
                    .text_xs()
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if active { p.fg } else { p.muted }))
                    .child(tab.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = tab;
                        cx.notify();
                    })),
            );
        }

        let body = match self.tab {
            CockpitTab::Organization => h_flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .p_3()
                .child(
                    v_flex()
                        .w(px(300.0))
                        .flex_shrink_0()
                        .gap_2()
                        .overflow_y_scrollbar()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.muted)).child(format!("ORG · {}", vm.active_company)))
                        .child(render_positions(&vm.positions, p)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .overflow_y_scrollbar()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.muted)).child("ORG TREE"))
                        .child(render_org_tree(&vm.org_tree, p)),
                )
                .into_any_element(),
            CockpitTab::Connectors => {
                let mut list = v_flex().gap_2().overflow_y_scrollbar();
                for (idx, c) in vm.connectors.iter().enumerate() {
                    list = list.child(
                        h_flex()
                            .id(SharedString::from(format!("conn-row-{idx}")))
                            .w_full()
                            .px_3()
                            .py(px(6.0))
                            .gap_3()
                            .items_center()
                            .justify_between()
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.panel))
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap(px(1.0))
                                    .child(div().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(c.name.clone()))
                                    .child(mono(format!("{} · {} · {}", c.connector_id, c.kind, c.endpoint), p.subtle)),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .children(
                                        c.feeds_position
                                            .clone()
                                            .map(|pos| pill(pos, p.inset, p.muted)),
                                    )
                                    .child(pill(
                                        if c.enabled { "ENABLED" } else { "DISABLED" },
                                        if c.enabled { p.emerald_bg } else { p.amber_bg },
                                        if c.enabled { p.emerald } else { p.amber },
                                    )),
                            ),
                    );
                }
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .gap_2()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.muted)).child("CONNECTORS · external systems ↔ event stream"))
                    .child(list)
                    .into_any_element()
            }
            CockpitTab::EventStream => v_flex()
                .flex_1()
                .min_h_0()
                .p_3()
                .gap_2()
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.muted)).child("EVENT STREAM · append-only, hash-chained"))
                .child(v_flex().flex_1().min_h_0().gap(px(2.0)).overflow_y_scrollbar().child(render_event_rows(&vm.events, p)))
                .into_any_element(),
        };

        v_flex()
            .size_full()
            .bg(rgb(p.canvas))
            .text_color(rgb(p.fg))
            .child(topbar)
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .bg(rgb(p.panel))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(tabs)
                    .child(div().flex_1())
                    .child(mono(format!("active={}", vm.active_company), p.subtle)),
            )
            .child(body)
    }
}
