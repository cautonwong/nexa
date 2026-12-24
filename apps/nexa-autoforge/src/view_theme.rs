//! Linear x Orca x Industrial Precision design system for `nexa-autoforge`.
//! Obsidian/paper surfaces, 1px hairline separation, CJK-safe sans typography
//! (Consolas reserved strictly for ASCII IDs, numbers, and diffs), and single
//! safety-orange accent reserved for sovereign focus & HITL gates.

#![cfg(feature = "gpui-host")]

use nexa_sdk::gpui_host::gpui_kit::component::*;
use nexa_sdk::gpui_host::gpui_kit::*;

#[derive(Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub canvas: u32,
    pub surface: u32,
    pub elevated: u32,
    pub hover: u32,
    pub inset: u32,
    pub selected: u32,
    pub fg: u32,
    pub muted: u32,
    pub subtle: u32,
    pub tag_bg: u32,
    pub tag_fg: u32,
    pub accent: u32,
    pub accent_bg: u32,
    pub amber: u32,
    pub amber_bg: u32,
    pub emerald: u32,
    pub emerald_bg: u32,
    pub red: u32,
    pub red_bg: u32,
    pub border: Hsla,
    pub border_strong: Hsla,
}

impl Palette {
    pub fn for_theme(is_dark: bool) -> Self {
        if is_dark {
            Self {
                is_dark: true,
                canvas: 0x0b0c0f,
                surface: 0x101216,
                elevated: 0x16191f,
                hover: 0x1d2129,
                inset: 0x08090c,
                selected: 0x1a1e26,
                fg: 0xeceef2,
                muted: 0x8e95a3,
                subtle: 0x5b6270,
                tag_bg: 0x171a20,
                tag_fg: 0x9ca3b0,
                accent: 0xff5a0a,
                accent_bg: 0x24140c,
                amber: 0xf59e0b,
                amber_bg: 0x21190b,
                emerald: 0x22c55e,
                emerald_bg: 0x0d2116,
                red: 0xef4444,
                red_bg: 0x261214,
                border: hsla(0.0, 0.0, 1.0, 0.055),
                border_strong: hsla(0.0, 0.0, 1.0, 0.11),
            }
        } else {
            Self {
                is_dark: false,
                canvas: 0xf6f6f4,
                surface: 0xffffff,
                elevated: 0xf0f0ec,
                hover: 0xe7e7e2,
                inset: 0xf1f1ed,
                selected: 0xecece6,
                fg: 0x111318,
                muted: 0x545b68,
                subtle: 0x767d8a,
                tag_bg: 0xebebea,
                tag_fg: 0x4b515e,
                accent: 0xd9480f,
                accent_bg: 0xfff0e8,
                amber: 0xb45309,
                amber_bg: 0xfef3c7,
                emerald: 0x15803d,
                emerald_bg: 0xdcfce7,
                red: 0xb91c1c,
                red_bg: 0xfee2e2,
                border: hsla(0.0, 0.0, 0.0, 0.07),
                border_strong: hsla(0.0, 0.0, 0.0, 0.13),
            }
        }
    }
}

pub fn status_dot(color: u32) -> impl IntoElement {
    div()
        .w(px(6.0))
        .h(px(6.0))
        .rounded_full()
        .flex_shrink_0()
        .bg(rgb(color))
}

pub fn hairline_v(p: Palette) -> impl IntoElement {
    div().w(px(1.0)).h(px(14.0)).flex_shrink_0().bg(p.border_strong)
}

pub fn ui_text(text: impl Into<SharedString>, color: u32) -> impl IntoElement {
    div()
        .min_w_0()
        .truncate()
        .text_xs()
        .text_color(rgb(color))
        .child(text.into())
}

pub fn neutral_tag(text: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(4.0))
        .bg(rgb(p.tag_bg))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p.tag_fg))
        .child(text.into())
}

pub fn pill(text: impl Into<SharedString>, bg: u32, fg: u32) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .bg(rgb(bg))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(text.into())
}

/// Strictly for ASCII IDs, numbers, currency, hashes, and code/diff lines.
pub fn mono(text: impl Into<SharedString>, color: u32) -> impl IntoElement {
    div()
        .min_w_0()
        .truncate()
        .font_family("Consolas")
        .text_xs()
        .text_color(rgb(color))
        .child(text.into())
}

pub fn mono_block(text: impl Into<SharedString>, color: u32, p: Palette) -> impl IntoElement {
    div()
        .w_full()
        .p_3()
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(rgb(p.inset))
        .font_family("Consolas")
        .text_xs()
        .text_color(rgb(color))
        .child(text.into())
}

pub fn diff_line(line: String, p: Palette) -> impl IntoElement {
    let (bar_color, fg, cleaned) = if let Some(rest) = line.strip_prefix('+').filter(|_| !line.starts_with("+++")) {
        let t = rest.trim_start_matches('-').trim_start_matches('#').trim().replace("**", "").replace('`', "");
        (Some(p.emerald), p.fg, t)
    } else if let Some(rest) = line.strip_prefix('-').filter(|_| !line.starts_with("---")) {
        let t = rest.trim().replace("**", "").replace('`', "");
        (Some(p.red), p.muted, t)
    } else if line.starts_with("@@") {
        (Some(p.accent), p.accent, line.clone())
    } else {
        (None, p.muted, line.replace("**", "").replace('`', ""))
    };
    let mut el = h_flex()
        .w_full()
        .gap(px(8.0))
        .items_center()
        .px(px(7.0))
        .py(px(2.0))
        .min_w_0();
    if let Some(c) = bar_color {
        el = el.border_l_2().border_color(rgb(c));
    }
    el.child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_xs()
            .text_color(rgb(fg))
            .child(cleaned),
    )
}

pub fn section_hdr(text: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p.subtle))
        .child(text.into())
}

pub fn subtle_action(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    p: Palette,
) -> Stateful<Div> {
    let bg = if active { p.accent_bg } else { p.elevated };
    let fg = if active { p.accent } else { p.muted };
    let hover_bg = p.hover;
    let hover_fg = p.fg;
    div()
        .id(id.into())
        .cursor_pointer()
        .flex_shrink_0()
        .px(px(9.0))
        .py(px(4.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(if active { rgb(p.accent).into() } else { p.border })
        .bg(rgb(bg))
        .hover(move |s| s.bg(rgb(hover_bg)).text_color(rgb(hover_fg)))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(label.into())
}

pub fn action_btn(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    bg: u32,
    fg: u32,
    border: Hsla,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .cursor_pointer()
        .flex_shrink_0()
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(rgb(bg))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(label.into())
}

pub fn ghost_btn(id: impl Into<SharedString>, label: impl Into<SharedString>, p: Palette) -> Stateful<Div> {
    subtle_action(id, label, false, p)
}

pub fn primary_btn(id: impl Into<SharedString>, label: impl Into<SharedString>, p: Palette) -> Stateful<Div> {
    let bg = p.accent;
    let fg = 0xffffff;
    div()
        .id(id.into())
        .cursor_pointer()
        .flex_shrink_0()
        .px(px(11.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .bg(rgb(bg))
        .hover(|s| s.bg(rgb(0xff6f29)))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(fg))
        .child(label.into())
}

pub fn contrast_btn(id: impl Into<SharedString>, label: impl Into<SharedString>, p: Palette) -> Stateful<Div> {
    let (bg, fg, hover_bg) = if p.is_dark {
        (0xeceef2, 0x0b0c0f, 0xffffff)
    } else {
        (0x111318, 0xffffff, 0x262a33)
    };
    div()
        .id(id.into())
        .cursor_pointer()
        .flex_shrink_0()
        .px(px(11.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .bg(rgb(bg))
        .hover(move |s| s.bg(rgb(hover_bg)))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(fg))
        .child(label.into())
}

pub fn monogram(name: &str, active: bool, p: Palette) -> impl IntoElement {
    let code: String = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .take(2)
        .filter_map(|s| s.chars().next())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let label = if code.is_empty() { "AF".to_string() } else { code };
    let (bg, fg, bdr) = if active {
        (p.accent_bg, p.accent, hsla(0.055, 0.9, 0.52, 0.35))
    } else {
        (p.elevated, p.fg, p.border_strong)
    };
    div()
        .w(px(30.0))
        .h(px(30.0))
        .flex_shrink_0()
        .rounded(px(7.0))
        .bg(rgb(bg))
        .border_1()
        .border_color(bdr)
        .flex()
        .items_center()
        .justify_center()
        .font_family("Consolas")
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(fg))
        .child(label)
}

pub fn progress_bar(pct: f32, fill: u32, p: Palette) -> impl IntoElement {
    let clamped = pct.clamp(0.0, 100.0);
    div()
        .w_full()
        .h(px(3.0))
        .rounded_full()
        .bg(rgb(p.inset))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(clamped / 100.0))
                .rounded_full()
                .bg(rgb(fill)),
        )
}

pub fn metric_tile(
    title: impl Into<SharedString>,
    value: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    pct: f32,
    accent: u32,
    p: Palette,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w(px(130.0))
        .px_3()
        .py(px(10.0))
        .gap(px(5.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(rgb(p.surface))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(div().text_xs().text_color(rgb(p.subtle)).child(title.into()))
                .child(status_dot(accent)),
        )
        .child(div().text_base().font_weight(FontWeight::BOLD).text_color(rgb(p.fg)).child(value.into()))
        .child(progress_bar(pct, accent, p))
        .child(div().text_xs().text_color(rgb(p.muted)).truncate().child(sub.into()))
}

pub fn kv_row(key: impl Into<SharedString>, val: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    h_flex()
        .w_full()
        .justify_between()
        .items_center()
        .gap_3()
        .py(px(3.5))
        .border_b_1()
        .border_color(p.border)
        .child(div().text_xs().text_color(rgb(p.subtle)).flex_shrink_0().child(key.into()))
        .child(ui_text(val.into(), p.fg))
}
