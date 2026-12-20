//! Domain-bespoke GPUI views for each flagship Nexa application.
//!
//! Shared crates provide primitives (windowing, theme, shortcuts, storage, MCP);
//! each application domain owns its own purpose-built layout and visual hierarchy.

extern crate gpui_kit as gpui;

pub mod agent_view;
pub mod binary_view;
pub mod data_view;
pub mod how_why_view;
pub mod meter_view;

use gpui_kit::component::{ActiveTheme, *};
use gpui_kit::*;
use nexa_core::AppArchetype;

use crate::archetypes::{ActionTriggerCallback, RowSelectCallback};
use crate::live_data::LiveShellData;

#[derive(Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub canvas: u32,
    pub surface: u32,
    pub elevated: u32,
    pub inset: u32,
    pub hover: u32,
    pub active: u32,
    pub fg: u32,
    pub muted: u32,
    pub subtle: u32,
    pub amber: u32,
    pub amber_bg: u32,
    pub emerald: u32,
    pub emerald_bg: u32,
    pub red: u32,
    pub red_bg: u32,
    pub border: Hsla,
}

impl Palette {
    pub fn new(is_dark: bool, cx: &App) -> Self {
        if is_dark {
            Self {
                is_dark: true,
                canvas: 0x0f0f10,
                surface: 0x151517,
                elevated: 0x1c1c1f,
                inset: 0x0b0b0c,
                hover: 0x1f1f23,
                active: 0x252529,
                fg: 0xf4f4f5,
                muted: 0x9ca3af,
                subtle: 0x6b7280,
                amber: 0xf59e0b,
                amber_bg: 0x2f230d,
                emerald: 0x22c55e,
                emerald_bg: 0x112b1c,
                red: 0xef4444,
                red_bg: 0x331418,
                border: cx.theme().border,
            }
        } else {
            Self {
                is_dark: false,
                canvas: 0xfaf9f5,
                surface: 0xf3f1ea,
                elevated: 0xffffff,
                inset: 0xebe8de,
                hover: 0xeeece3,
                active: 0xe6e3d8,
                fg: 0x18181b,
                muted: 0x57564f,
                subtle: 0x7c7a72,
                amber: 0xb45309,
                amber_bg: 0xfef3c7,
                emerald: 0x15803d,
                emerald_bg: 0xdcfce7,
                red: 0xdc2626,
                red_bg: 0xfee2e2,
                border: cx.theme().border,
            }
        }
    }
}

pub fn pill(text: impl Into<SharedString>, bg: u32, fg: u32) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px_2()
        .py(px(2.0))
        .rounded_sm()
        .bg(rgb(bg))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(text.into())
}

pub fn section_hdr(text: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p.muted))
        .child(text.into())
}

pub fn kv_row(k: impl Into<SharedString>, v: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    h_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .justify_between()
        .items_center()
        .py(px(3.0))
        .child(div().flex_shrink_0().text_xs().text_color(rgb(p.muted)).child(k.into()))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.fg))
                .child(v.into()),
        )
}

pub fn progress_track(pct: f32, fill: u32, p: Palette) -> impl IntoElement {
    let clamped = pct.clamp(0.0, 100.0);
    div()
        .w_full()
        .h(px(6.0))
        .rounded_sm()
        .bg(rgb(p.inset))
        .overflow_hidden()
        .child(
            div()
                .w(relative(clamped / 100.0))
                .h_full()
                .rounded_sm()
                .bg(rgb(fill)),
        )
}

/// Routes each flagship app to its dedicated domain-bespoke GPUI view.
pub fn try_render_domain_view(
    archetype: AppArchetype,
    data: &LiveShellData,
    is_dark: bool,
    show_inspector: bool,
    on_select_row: Option<RowSelectCallback>,
    on_trigger_action: Option<ActionTriggerCallback>,
    cx: &App,
) -> Option<AnyElement> {
    let p = Palette::new(is_dark, cx);
    if data.oscilloscope.is_some() || archetype == AppArchetype::HardwareConsole {
        return Some(meter_view::render(data, p, show_inspector, on_select_row, on_trigger_action).into_any_element());
    }
    if data.hex_disasm_link.is_some() {
        return Some(binary_view::render(data, p, show_inspector, on_select_row, on_trigger_action).into_any_element());
    }
    if archetype == AppArchetype::EnterpriseApp && data.mail_suite.is_none() {
        return Some(data_view::render(data, p, show_inspector, on_select_row, on_trigger_action).into_any_element());
    }
    if archetype == AppArchetype::AiWorkspace {
        if data.inspector_cards.iter().any(|c| c.id == "token-meter") {
            return Some(how_why_view::render(data, p, on_select_row).into_any_element());
        }
        return Some(agent_view::render(data, p, show_inspector, on_select_row, on_trigger_action).into_any_element());
    }
    None
}
