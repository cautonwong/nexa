//! Zero-Handwritten-YAML Visual Config & Blueprint Studio (all 6 CORE-SCHEMAS-V1 schemas)
//! with native gpui-kit Buttons, compact Inputs, live Draft 2020-12 validation, and Git export.

#![cfg(feature = "gpui-host")]

use nexa_sdk::gpui_host::gpui_kit::component::button::{Button, ButtonVariants as _};
use nexa_sdk::gpui_host::gpui_kit::component::input::{Input, InputState};
use nexa_sdk::gpui_host::gpui_kit::component::scroll::ScrollableElement as _;
use nexa_sdk::gpui_host::gpui_kit::component::*;
use nexa_sdk::gpui_host::gpui_kit::prelude::*;
use nexa_sdk::gpui_host::gpui_kit::*;

use crate::config_studio::{build_studio_snapshot, ConfigKind};
use crate::view::AutoForgeCockpit;
use crate::view_theme::{kv_row, mono, neutral_tag, pill, section_hdr, Palette};
use crate::workspace::AutoForgeWorkspace;

pub fn render_config_studio(
    ws: &AutoForgeWorkspace,
    kind: ConfigKind,
    field_a: &Entity<InputState>,
    field_b: &Entity<InputState>,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    let snap = build_studio_snapshot(ws, kind);

    let mut schema_bar = h_flex().gap_1().flex_wrap().items_center();
    for k in ConfigKind::ALL {
        let active = k == kind;
        let mut btn = Button::new(SharedString::from(format!("studio-kind-{:?}", k)))
            .small()
            .label(k.label());
        if active {
            btn = btn.primary();
        }
        schema_bar = schema_bar.child(btn.on_click(cx.listener(move |this, _, _, cx| {
            this.set_studio_kind(k, cx);
        })));
    }

    let form_body = match kind {
        ConfigKind::EnterpriseBlueprint => render_blueprint_form(ws, field_a, field_b, p, cx),
        ConfigKind::Catalog => render_catalog_form(ws, p),
        ConfigKind::BotManifest => render_bot_manifest_form(ws, field_a, field_b, p, cx),
        ConfigKind::WorkflowDag => render_workflow_form(ws, p, cx),
        ConfigKind::Connectors => render_connectors_studio_form(ws, field_a, field_b, p, cx),
        ConfigKind::ProjectInterface => render_project_form(ws, p),
    };

    let mut yaml_lines = v_flex().gap(px(2.0));
    for (idx, line) in snap.yaml_preview.lines().enumerate() {
        let color = if line.trim_start().starts_with('#') {
            p.subtle
        } else if line.contains(": ") || line.ends_with(':') {
            p.fg
        } else {
            p.muted
        };
        yaml_lines = yaml_lines.child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .w(px(24.0))
                        .text_right()
                        .font_family("Consolas")
                        .text_xs()
                        .text_color(rgb(p.subtle))
                        .child(format!("{}", idx + 1)),
                )
                .child(mono(line.to_string(), color)),
        );
    }

    let yaml_pane = v_flex()
        .w(px(430.0))
        .flex_shrink_0()
        .h_full()
        .p_3()
        .gap_2()
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border)
        .bg(rgb(p.inset))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(mono(snap.filename.clone(), p.fg))
                .child(pill(
                    if snap.valid { "Schema Check OK" } else { "SCHEMA ERROR" },
                    if snap.valid { p.emerald_bg } else { p.red_bg },
                    if snap.valid { p.emerald } else { p.red },
                )),
        )
        .child(div().w_full().h(px(1.0)).bg(p.border))
        .child(v_flex().flex_1().min_h_0().overflow_y_scrollbar().child(yaml_lines));

    v_flex()
        .flex_1()
        .min_h_0()
        .p_4()
        .gap_3()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .gap_3()
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(rgb(p.fg)).child("Visual Config & Blueprint Studio"))
                        .child(div().text_xs().text_color(rgb(p.muted)).child("Author all 6 CORE-SCHEMAS-V1 configs visually — zero hand-written YAML, live validation & Git export")),
                )
                .child(
                    Button::new("studio-export-yaml")
                        .primary()
                        .small()
                        .label("Export 6 YAML Files")
                        .on_click(cx.listener(|this, _, _, cx| this.export_yaml_pack(cx))),
                ),
        )
        .child(schema_bar)
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(v_flex().flex_1().min_w_0().h_full().overflow_y_scrollbar().gap_3().child(form_body))
                .child(yaml_pane),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_add_bar(
    title: &str,
    hint: &str,
    btn_id: &str,
    btn_label: &str,
    field_a: &Entity<InputState>,
    field_b: &Entity<InputState>,
    p: Palette,
    on_add: impl Fn(&mut AutoForgeCockpit, &ClickEvent, &mut Window, &mut Context<AutoForgeCockpit>) + 'static,
    cx: &mut Context<AutoForgeCockpit>,
) -> impl IntoElement {
    v_flex()
        .p_3()
        .gap_2()
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border_strong)
        .bg(rgb(p.elevated))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(section_hdr(title.to_string(), p))
                .child(div().text_xs().text_color(rgb(p.subtle)).child(hint.to_string())),
        )
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().w(px(160.0)).child(Input::new(field_a).small()))
                .child(div().flex_1().min_w_0().child(Input::new(field_b).small()))
                .child(
                    Button::new(SharedString::from(btn_id.to_string()))
                        .primary()
                        .small()
                        .label(btn_label.to_string())
                        .on_click(cx.listener(on_add)),
                ),
        )
}

fn render_blueprint_form(
    ws: &AutoForgeWorkspace,
    field_a: &Entity<InputState>,
    field_b: &Entity<InputState>,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    let Some(ent) = ws.active_enterprise() else {
        return div().child("No active enterprise").into_any_element();
    };
    let mut gates = v_flex().gap_2();
    for (idx, g) in ent.process.stage_gates.iter().enumerate() {
        let mut hitl_btn = Button::new(SharedString::from(format!("gate-hitl-{idx}")))
            .small()
            .label(if g.requires_human_signoff { "HITL: ON" } else { "HITL: OFF" });
        if g.requires_human_signoff {
            hitl_btn = hitl_btn.primary();
        }
        let mut legal_btn = Button::new(SharedString::from(format!("gate-legal-{idx}")))
            .small()
            .label(if g.named_legal_signoff_required { "LEGAL: ON" } else { "LEGAL: OFF" });
        if g.named_legal_signoff_required {
            legal_btn = legal_btn.danger();
        }
        gates = gates.child(
            h_flex()
                .w_full()
                .px_3()
                .py(px(8.0))
                .justify_between()
                .items_center()
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.surface))
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(format!("{} · {}", g.gate_id, g.label)))
                        .child(div().text_xs().text_color(rgb(p.subtle)).child("Toggle human & named legal signoff gates")),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(hitl_btn.on_click(cx.listener(move |this, _, _, cx| this.toggle_gate_signoff(idx, false, cx))))
                        .child(legal_btn.on_click(cx.listener(move |this, _, _, cx| this.toggle_gate_signoff(idx, true, cx)))),
                ),
        );
    }

    v_flex()
        .gap_3()
        .child(
            v_flex()
                .p_3()
                .gap_2()
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.surface))
                .child(section_hdr("GOVERNANCE & BUDGET CONTROLS", p))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().text_color(rgb(p.fg)).child("Base Currency"))
                        .child(Button::new("studio-currency").small().label(format!("{:?} (Cycle)", ent.governance.base_currency)).on_click(cx.listener(|this, _, _, cx| this.cycle_currency(cx)))),
                )
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().text_color(rgb(p.fg)).child(format!("Cash PO Approval Threshold: {:.0}", ent.governance.cash_approval_threshold)))
                        .child(
                            h_flex()
                                .gap_1()
                                .child(Button::new("cash-minus").small().label("-100").on_click(cx.listener(|this, _, _, cx| this.adjust_cash(-100.0, cx))))
                                .child(Button::new("cash-plus").small().label("+100").on_click(cx.listener(|this, _, _, cx| this.adjust_cash(100.0, cx)))),
                        ),
                )
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().text_color(rgb(p.fg)).child(format!("Monthly Token Budget: ${:.0}", ent.governance.token_budget_usd.monthly_total_usd)))
                        .child(
                            h_flex()
                                .gap_1()
                                .child(Button::new("bud-minus").small().label("-$50").on_click(cx.listener(|this, _, _, cx| this.adjust_budget(-50.0, cx))))
                                .child(Button::new("bud-plus").small().label("+$50").on_click(cx.listener(|this, _, _, cx| this.adjust_budget(50.0, cx)))),
                        ),
                ),
        )
        .child(render_add_bar(
            "ADD STAGE GATE",
            "Left: Gate ID (e.g. G4) · Right: Stage label",
            "btn-add-gate",
            "+ Add Gate",
            field_a,
            field_b,
            p,
            |this, _, _, cx| this.studio_add_stage_gate(cx),
            cx,
        ))
        .child(section_hdr("STAGE GATES", p))
        .child(gates)
        .into_any_element()
}

fn render_catalog_form(ws: &AutoForgeWorkspace, p: Palette) -> AnyElement {
    let mut roles = v_flex().gap_2();
    for r in ws.state.catalog.roles() {
        roles = roles.child(
            v_flex()
                .px_3()
                .py(px(8.0))
                .gap(px(3.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.surface))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(r.title.clone()))
                        .child(neutral_tag(r.role_id.clone(), p)),
                )
                .child(mono(format!("{} · {} baseline skills", r.mission, r.baseline_skills.len()), p.subtle)),
        );
    }
    v_flex()
        .gap_2()
        .child(section_hdr(format!("ROLE CONTAINMENT CATALOG ({} roles · {} skills)", ws.state.catalog.roles().len(), ws.state.catalog.skills().len()), p))
        .child(roles)
        .into_any_element()
}

fn render_bot_manifest_form(
    ws: &AutoForgeWorkspace,
    field_a: &Entity<InputState>,
    field_b: &Entity<InputState>,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    let mut list = v_flex().gap_2();
    for (idx, b) in ws.state.foundry.list().into_iter().enumerate() {
        let bid = b.bot_id.clone();
        list = list.child(
            h_flex()
                .px_3()
                .py(px(8.0))
                .justify_between()
                .items_center()
                .gap_3()
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.surface))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(format!("{} (v{}) · {}", b.display_name, b.version, b.bot_id)))
                        .child(mono(format!("allowlist: [{}] · ask_first", b.write_allowlist.join(", ")), p.subtle)),
                )
                .child(
                    Button::new(SharedString::from(format!("bot-class-{idx}")))
                        .small()
                        .label(format!("{:?}", b.max_data_classification))
                        .on_click(cx.listener(move |this, _, _, cx| this.cycle_bot_class(bid.clone(), cx))),
                ),
        );
    }
    v_flex()
        .gap_3()
        .child(render_add_bar(
            "ADD BOT WRITE ALLOWLIST PATH",
            "Left: bot_id · Right: glob path (e.g. docs/specs/**)",
            "btn-add-allowlist",
            "+ Add Path",
            field_a,
            field_b,
            p,
            |this, _, _, cx| this.studio_add_allowlist(cx),
            cx,
        ))
        .child(section_hdr("BOT MANIFEST CONTRACTS (CLICK CLASSIFICATION TO CYCLE L0/L1/L2)", p))
        .child(list)
        .into_any_element()
}

fn render_workflow_form(
    ws: &AutoForgeWorkspace,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    let Some(ent) = ws.active_enterprise() else {
        return div().child("No active workflow").into_any_element();
    };
    let mut list = v_flex().gap_2();
    for (idx, s) in ent.process.slots.iter().enumerate() {
        list = list.child(
            h_flex()
                .px_3()
                .py(px(8.0))
                .justify_between()
                .items_center()
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.surface))
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(s.title.clone()))
                        .child(mono(format!("{} · gate={} · skills={}", s.slot_id, s.gate_id, s.required_skills.join(",")), p.subtle)),
                )
                .child(
                    Button::new(SharedString::from(format!("slot-k-{idx}")))
                        .small()
                        .label(format!("explore_k = {}", s.explore_k_candidates))
                        .on_click(cx.listener(move |this, _, _, cx| this.cycle_slot_k(idx, cx))),
                ),
        );
    }
    v_flex().gap_2().child(section_hdr("WORKFLOW DAG NODES & EXPLORE-K CANDIDATES", p)).child(list).into_any_element()
}

fn render_connectors_studio_form(
    ws: &AutoForgeWorkspace,
    field_a: &Entity<InputState>,
    field_b: &Entity<InputState>,
    p: Palette,
    cx: &mut Context<AutoForgeCockpit>,
) -> AnyElement {
    let mut list = v_flex().gap_2();
    for (idx, c) in ws.state.connectors.list().into_iter().enumerate() {
        let cid = c.connector_id.clone();
        let mut btn = Button::new(SharedString::from(format!("studio-conn-{idx}")))
            .small()
            .label(if c.enabled { "ENABLED" } else { "DISABLED" });
        if c.enabled {
            btn = btn.primary();
        }
        list = list.child(
            h_flex()
                .px_3()
                .py(px(8.0))
                .justify_between()
                .items_center()
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(rgb(p.surface))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.fg)).child(c.name.clone()))
                        .child(mono(format!("{} · {}", c.kind.label(), c.endpoint), p.subtle)),
                )
                .child(btn.on_click(cx.listener(move |this, _, _, cx| this.toggle_connector_by_id(cid.clone(), cx)))),
        );
    }
    v_flex()
        .gap_3()
        .child(render_add_bar(
            "REGISTER INBOUND WEBHOOK / CONNECTOR",
            "Left: Name · Right: Endpoint URL or local path",
            "btn-add-conn",
            "+ Add Connector",
            field_a,
            field_b,
            p,
            |this, _, _, cx| this.studio_add_connector(cx),
            cx,
        ))
        .child(section_hdr("EXTERNAL CONNECTORS & CLOUD INGRESS", p))
        .child(list)
        .into_any_element()
}

fn render_project_form(ws: &AutoForgeWorkspace, p: Palette) -> AnyElement {
    let Some(ent) = ws.active_enterprise() else {
        return div().child("No active enterprise").into_any_element();
    };
    v_flex()
        .p_3()
        .gap_2()
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(section_hdr("PROJECT PROFILE & SYSTEM INTERFACE", p))
        .child(kv_row("Project ID", format!("{}-main", ent.enterprise_id), p))
        .child(kv_row("Blueprint ID", ent.enterprise_id.clone(), p))
        .child(kv_row("Target Markets", "CN, US, EU", p))
        .child(kv_row("Edge Adapters", ent.attached_edge_adapters.join(", "), p))
        .child(kv_row("Control Plane", ws.state.control_plane_url.clone(), p))
        .into_any_element()
}
