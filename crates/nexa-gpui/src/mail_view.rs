//! Native GPUI Flectar-Mail-faithful UI & UX renderer (`MailSurface` router).
//!
//! Renders browser-style persistent tabs, 4-zone native desktop layout (App Rail +
//! collapsible Profile/Folder Sidebar + Conversation-Threaded Message List +
//! Zero-WebView Native Rust HTML Reader with Privacy Shield Banner), Calendar week grid,
//! Contacts master-detail directory, Native Composer, and Settings.

extern crate gpui_kit as gpui;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, *};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use nexa_view_model::{
    MailLayoutMode, MailMessageView, MailRenderedBlock, MailSuiteViewModel, MailSurface,
};

use crate::archetypes::ActionTriggerCallback;

fn pill(text: impl Into<SharedString>, bg: u32, fg: u32) -> impl IntoElement {
    div()
        .px_2()
        .py(px(2.0))
        .rounded_sm()
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_xs()
        .child(text.into())
}

fn click_btn(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    action: String,
    bg: u32,
    fg: u32,
    border_col: Hsla,
    on_trigger: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let mut el = div()
        .id(id.into())
        .px_2()
        .py(px(4.0))
        .rounded_sm()
        .border_1()
        .border_color(border_col)
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .child(label.into());
    if let Some(cb) = on_trigger {
        el = el.on_click(move |_, window, cx| cb(action.clone(), window, cx));
    }
    el
}

#[derive(Clone)]
pub struct MailComposeInputs {
    pub to: Entity<InputState>,
    pub subject: Entity<InputState>,
    pub body: Entity<InputState>,
}

pub fn render_mail_suite_view(
    mail: &MailSuiteViewModel,
    filter_query: &str,
    is_dark: bool,
    on_trigger: Option<ActionTriggerCallback>,
    compose_inputs: Option<&MailComposeInputs>,
    cx: &App,
) -> impl IntoElement {
    let rail_bg = if is_dark { 0x141414 } else { 0xf2f1ec };
    let sidebar_bg = if is_dark { 0x171717 } else { 0xf5f4ef };
    let list_bg = if is_dark { 0x151515 } else { 0xfaf9f6 };
    let reader_bg = if is_dark { 0x141414 } else { 0xffffff };
    let card_bg = if is_dark { 0x1c1c1c } else { 0xf5f4ef };
    let tabbar_bg = if is_dark { 0x141414 } else { 0xefeee8 };
    let tab_active_bg = if is_dark { 0x222222 } else { 0xffffff };
    let accent = 0x3a3a3a;
    let border_col = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    let fg = cx.theme().foreground;
    let fg_u32 = if is_dark { 0xe8e8e8 } else { 0x171716 };
    let muted_u32 = if is_dark { 0x888888 } else { 0x6e6d67 };

    // 1. Browser-style persistent tab bar (Flectar Beta 1)
    let mut tab_strip = h_flex().gap_1().items_center().flex_1().overflow_hidden();
    for tab in &mail.open_tabs {
        let active = tab.id == mail.active_tab_id;
        let t_bg = if active { tab_active_bg } else { tabbar_bg };
        let switch_id = format!("mail:tab-switch:{}", tab.id);
        let close_id = format!("mail:tab-close:{}", tab.id);
        let on_sw = on_trigger.clone();
        let on_cl = on_trigger.clone();

        let mut tab_el = h_flex()
            .id(SharedString::from(format!("flectar-tab-{}", tab.id)))
            .px_2()
            .py(px(4.0))
            .gap_2()
            .items_center()
            .rounded_sm()
            .border_1()
            .border_color(if active { rgb(accent).into() } else { border_col })
            .bg(rgb(t_bg))
            .cursor_pointer()
            .child(
                div()
                    .text_xs()
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if active { fg } else { muted })
                    .child(tab.title.clone()),
            );
        if let Some(cb) = on_sw {
            tab_el = tab_el.on_click(move |_, window, cx| cb(switch_id.clone(), window, cx));
        }
        if tab.closable {
            let mut x_btn = div()
                .id(SharedString::from(format!("flectar-tab-x-{}", tab.id)))
                .px(px(3.0))
                .rounded_sm()
                .text_xs()
                .text_color(muted)
                .cursor_pointer()
                .child("×");
            if let Some(cb) = on_cl {
                x_btn = x_btn.on_click(move |_, window, cx| { cx.stop_propagation(); cb(close_id.clone(), window, cx); });
            }
            tab_el = tab_el.child(x_btn);
        }
        tab_strip = tab_strip.child(tab_el);
    }

    let tray_bg = if mail.memory_status.tray_trimmed {
        0x15803d
    } else if is_dark {
        0x242424
    } else {
        0xeae8e0
    };
    let tray_fg = if mail.memory_status.tray_trimmed {
        0xffffff
    } else if is_dark {
        0xd4d4d4
    } else {
        0x171716
    };

    let tab_bar = h_flex().w_full().flex_wrap().px_2().py(px(5.0)).gap_2().items_center()
        .justify_between().bg(rgb(tabbar_bg)).border_b_1().border_color(border_col)
        .child(tab_strip.flex_1().min_w_0().flex_wrap())
        .child(
            h_flex().flex_shrink_0().gap_1().items_center()
                .child(click_btn(
                    "flectar-top-compose",
                    "+ Compose",
                    "mail:compose".into(),
                    accent,
                    0xffffff,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "flectar-top-layout",
                    match mail.layout_mode {
                        MailLayoutMode::Full => "Layout: Full",
                        MailLayoutMode::Minimal => "Layout: Minimal",
                    },
                    "mail:toggle-layout".into(),
                    tab_active_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "flectar-top-tray",
                    if mail.memory_status.tray_trimmed {
                        format!("RAM Trimmed · {} KiB Cap", mail.memory_status.cache_cap_kib)
                    } else {
                        format!("Trim RAM · {} KiB Cap", mail.memory_status.cache_cap_kib)
                    },
                    "mail:tray-trim".into(),
                    tray_bg,
                    tray_fg,
                    border_col,
                    on_trigger.clone(),
                )),
        );

    // 2. Far-left 52px Vertical App Rail
    let total_unread: usize = mail.accounts.iter().map(|a| a.unread_count).sum();
    let rail_items: [(&str, &str, MailSurface, &str, Option<usize>); 4] = [
        ("rail-mail", "Mail", MailSurface::Mail, "mail:surface:mail", Some(total_unread)),
        ("rail-cal", "Cal", MailSurface::Calendar, "mail:surface:calendar", None),
        ("rail-people", "People", MailSurface::Contacts, "mail:surface:contacts", None),
        ("rail-set", "Set", MailSurface::Settings, "mail:surface:settings", None),
    ];

    let mut app_rail = v_flex()
        .w(px(56.0))
        .h_full()
        .py_2()
        .px_1()
        .gap_2()
        .items_center()
        .bg(rgb(rail_bg))
        .border_r_1()
        .border_color(border_col);

    for (id, label, surf, action, badge_n) in rail_items {
        let active = mail.active_surface == surf;
        let on_cb = on_trigger.clone();
        let act = action.to_string();
        let mut tile = v_flex()
            .id(SharedString::from(id))
            .w_full()
            .py(px(6.0))
            .gap(px(2.0))
            .items_center()
            .rounded_sm()
            .cursor_pointer()
            .bg(rgb(if active { accent } else { rail_bg }))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if active { rgb(0xffffff).into() } else { muted })
                    .child(label),
            );
        if let Some(n) = badge_n {
            if n > 0 {
                tile = tile.child(pill(
                    n.to_string(),
                    if active { 0x2e2e2e } else { 0x3a3a3a },
                    0xffffff,
                ));
            }
        }
        if let Some(cb) = on_cb {
            tile = tile.on_click(move |_, window, cx| cb(act.clone(), window, cx));
        }
        app_rail = app_rail.child(tile);
    }

    // 3. Active Surface Content
    let main_surface = match mail.active_surface {
        MailSurface::Mail => render_mail_3pane(
            mail,
            filter_query,
            is_dark,
            sidebar_bg,
            list_bg,
            reader_bg,
            card_bg,
            accent,
            fg_u32,
            muted_u32,
            border_col,
            fg,
            muted,
            on_trigger.clone(),
        )
        .into_any_element(),
        MailSurface::Calendar => render_calendar_surface(
            mail,
            is_dark,
            reader_bg,
            card_bg,
            accent,
            border_col,
            fg,
            muted,
            on_trigger.clone(),
        )
        .into_any_element(),
        MailSurface::Contacts => render_contacts_surface(
            mail,
            is_dark,
            list_bg,
            reader_bg,
            card_bg,
            accent,
            border_col,
            fg,
            muted,
            on_trigger.clone(),
        )
        .into_any_element(),
        MailSurface::Compose => render_compose_surface(
            mail,
            is_dark,
            reader_bg,
            card_bg,
            accent,
            fg_u32,
            border_col,
            fg,
            muted,
            on_trigger.clone(),
            compose_inputs,
        )
        .into_any_element(),
        MailSurface::Settings => render_settings_surface(
            mail,
            is_dark,
            reader_bg,
            card_bg,
            accent,
            fg_u32,
            border_col,
            fg,
            muted,
            on_trigger.clone(),
        )
        .into_any_element(),
    };

    // 4. Optional status toast strip at bottom
    let mut root = v_flex()
        .flex_1()
        .w_full()
        .h_full()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .overflow_hidden()
        .child(tab_bar)
        .child(
            h_flex()
                .flex_1()
                .w_full()
                .overflow_hidden()
                .child(app_rail)
                .child(main_surface),
        );

    if let Some(ref toast) = mail.last_toast {
        root = root.child(
            h_flex()
                .w_full()
                .px_3()
                .py(px(4.0))
                .justify_between()
                .items_center()
                .bg(rgb(tabbar_bg))
                .border_t_1()
                .border_color(border_col)
                .child(
                    div()
                        .text_xs()
                        .text_color(fg)
                        .child(format!("Nexa Mail · {toast}")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("Zero WebView · No JS · Remote Tracking Pixels Blocked by Default"),
                ),
        );
    }

    root
}

#[allow(clippy::too_many_arguments)]
fn render_mail_3pane(
    mail: &MailSuiteViewModel,
    filter_query: &str,
    is_dark: bool,
    sidebar_bg: u32,
    list_bg: u32,
    reader_bg: u32,
    card_bg: u32,
    accent: u32,
    fg_u32: u32,
    muted_u32: u32,
    border_col: Hsla,
    fg: Hsla,
    muted: Hsla,
    on_trigger: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let mut panes = h_flex().flex_1().h_full().overflow_hidden();

    // Pane A: Folder & Color-Coded Accounts Sidebar (hidden in Minimal mode)
    if mail.layout_mode == MailLayoutMode::Full {
        let mut sidebar = v_flex()
            .w(px(212.0))
            .h_full()
            .p_2()
            .gap_2()
            .bg(rgb(sidebar_bg))
            .border_r_1()
            .border_color(border_col)
            .overflow_hidden();

        sidebar = sidebar.child(click_btn(
            "sidebar-new-msg",
            "+ New Message",
            "mail:compose".into(),
            accent,
            0xffffff,
            border_col,
            on_trigger.clone(),
        ));

        sidebar = sidebar.child(
            div()
                .pt_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child("FOLDERS"),
        );

        for f in &mail.folders {
            let active = mail.selected_folder.eq_ignore_ascii_case(&f.id);
            let act = format!("mail:folder:{}", f.id);
            let on_cb = on_trigger.clone();
            let mut row = h_flex()
                .id(SharedString::from(format!("folder-row-{}", f.id)))
                .px_2()
                .py(px(5.0))
                .justify_between()
                .items_center()
                .rounded_sm()
                .cursor_pointer()
                .bg(rgb(if active { card_bg } else { sidebar_bg }))
                .child(
                    div()
                        .text_xs()
                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                        .text_color(if active { fg } else { muted })
                        .child(f.label.clone()),
                );
            if f.badge_count > 0 {
                row = row.child(pill(
                    f.badge_count.to_string(),
                    if active { accent } else { card_bg },
                    if active { 0xffffff } else { fg_u32 },
                ));
            }
            if let Some(cb) = on_cb {
                row = row.on_click(move |_, window, cx| cb(act.clone(), window, cx));
            }
            sidebar = sidebar.child(row);
        }

        sidebar = sidebar.child(
            div()
                .pt_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child("PROFILES & ACCOUNTS"),
        );

        let all_active = mail.selected_account_id.is_none();
        let on_all = on_trigger.clone();
        let mut all_row = h_flex()
            .id("acct-row-all")
            .px_2()
            .py(px(5.0))
            .gap_2()
            .items_center()
            .rounded_sm()
            .cursor_pointer()
            .bg(rgb(if all_active { card_bg } else { sidebar_bg }))
            .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(accent)))
            .child(
                div()
                    .text_xs()
                    .font_weight(if all_active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if all_active { fg } else { muted })
                    .child("All Accounts (Unified)"),
            );
        if let Some(cb) = on_all {
            all_row = all_row.on_click(move |_, window, cx| cb("mail:account:all".into(), window, cx));
        }
        sidebar = sidebar.child(all_row);

        for acct in &mail.accounts {
            let active = mail.selected_account_id.as_deref() == Some(acct.id.as_str());
            let dot_rgb = crate::parse_hex_rgb(&acct.color_hex).unwrap_or(accent);
            let act = format!("mail:account:{}", acct.id);
            let on_cb = on_trigger.clone();
            let mut row = h_flex()
                .id(SharedString::from(format!("acct-row-{}", acct.id)))
                .px_2()
                .py(px(5.0))
                .justify_between()
                .items_center()
                .rounded_sm()
                .cursor_pointer()
                .bg(rgb(if active { card_bg } else { sidebar_bg }))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(dot_rgb)))
                        .child(
                            v_flex()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if active { fg } else { muted })
                                        .child(acct.label.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(acct.email.clone()),
                                ),
                        ),
                );
            if acct.unread_count > 0 {
                row = row.child(pill(acct.unread_count.to_string(), dot_rgb, 0xffffff));
            }
            if let Some(cb) = on_cb {
                row = row.on_click(move |_, window, cx| cb(act.clone(), window, cx));
            }
            sidebar = sidebar.child(row);
        }

        panes = panes.child(sidebar);
    }

    // Pane B: Message List Pane (340px) with Conversation Threading
    let visible = mail.visible_messages(filter_query);
    let selected_id = mail.selected_message().map(|m| m.id);
    let mut list_pane = v_flex()
        .w(px(340.0))
        .h_full()
        .bg(rgb(list_bg))
        .border_r_1()
        .border_color(border_col)
        .overflow_hidden();

    list_pane = list_pane.child(
        h_flex()
            .px_3()
            .py_2()
            .justify_between()
            .items_center()
            .border_b_1()
            .border_color(border_col)
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(format!("{} ({})", mail.selected_folder, visible.len())),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(click_btn(
                        "list-toggle-threads",
                        if mail.thread_mode { "Threads" } else { "Single" },
                        "mail:toggle-threads".into(),
                        if mail.thread_mode { accent } else { card_bg },
                        if mail.thread_mode { 0xffffff } else { fg_u32 },
                        border_col,
                        on_trigger.clone(),
                    ))
                    .child(click_btn(
                        "list-toggle-unread",
                        "Unread",
                        "mail:toggle-unread".into(),
                        if mail.unread_only { accent } else { card_bg },
                        if mail.unread_only { 0xffffff } else { fg_u32 },
                        border_col,
                        on_trigger.clone(),
                    )),
            ),
    );

    let mut thread_counts = std::collections::HashMap::<&str, usize>::new();
    for m in mail.messages.iter().filter(|m| m.folder != "TRASH") {
        *thread_counts.entry(m.thread_id.as_str()).or_insert(0) += 1;
    }

    let mut rows_col = v_flex().flex_1().p_2().gap_1().overflow_hidden();
    for msg in &visible {
        let is_sel = selected_id == Some(msg.id);
        let acct_col = crate::parse_hex_rgb(&msg.account_color).unwrap_or(accent);
        let av_col = crate::parse_hex_rgb(&msg.avatar_color).unwrap_or(accent);
        let t_count = thread_counts.get(msg.thread_id.as_str()).copied().unwrap_or(0);
        let sel_act = format!("mail:select:{}", msg.id);
        let star_act = format!("mail:star:{}", msg.id);
        let on_sel = on_trigger.clone();
        let on_star = on_trigger.clone();

        let mut star_el = div()
            .id(SharedString::from(format!("msg-star-{}", msg.id)))
            .px(px(4.0))
            .text_xs()
            .text_color(rgb(if msg.starred { 0xf59e0b } else { muted_u32 }))
            .cursor_pointer()
            .child(if msg.starred { "★" } else { "☆" });
        if let Some(cb) = on_star {
            star_el = star_el.on_click(move |_, window, cx| { cx.stop_propagation(); cb(star_act.clone(), window, cx); });
        }

        let mut badges = h_flex().gap_1().items_center();
        if mail.thread_mode && t_count > 1 {
            badges = badges.child(pill(format!("{t_count}"), card_bg, fg_u32));
        }
        if msg.blocked_trackers > 0 {
            badges = badges.child(pill(
                format!("🛡 -{}px", msg.blocked_trackers),
                if is_dark { 0x3b2e13 } else { 0xfef3c7 },
                if is_dark { 0xfbbf24 } else { 0x92400e },
            ));
        }
        if !msg.attachments.is_empty() {
            badges = badges.child(pill(format!("📎 {}", msg.attachments.len()), card_bg, fg_u32));
        }

        let mut row = h_flex()
            .id(SharedString::from(format!("msg-row-{}", msg.id)))
            .w_full()
            .p_2()
            .gap_2()
            .rounded_sm()
            .border_1()
            .border_color(if is_sel { rgb(accent).into() } else { border_col })
            .bg(rgb(if is_sel { card_bg } else { list_bg }))
            .cursor_pointer()
            // Account color stripe
            .child(div().w(px(3.0)).h_full().rounded_sm().bg(rgb(acct_col)))
            // Circular sender avatar
            .child(
                div()
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded_full()
                    .bg(rgb(av_col))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xffffff))
                    .child(msg.avatar_initials.clone()),
            )
            // Content column
            .child(
                v_flex()
                    .flex_1()
                    .gap(px(2.0))
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .when(msg.unread, |this| {
                                        this.child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(rgb(accent)))
                                    })
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(if msg.unread {
                                                FontWeight::BOLD
                                            } else {
                                                FontWeight::MEDIUM
                                            })
                                            .text_color(fg)
                                            .child(msg.sender_name.clone()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(div().text_xs().text_color(muted).child(msg.date_short.clone()))
                                    .child(star_el),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if msg.unread {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(fg)
                            .child(msg.subject.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(msg.preview.chars().take(54).collect::<String>()),
                    )
                    .child(badges),
            );

        if let Some(cb) = on_sel {
            row = row.on_click(move |_, window, cx| cb(sel_act.clone(), window, cx));
        }
        rows_col = rows_col.child(row);
    }
    if visible.is_empty() {
        rows_col = rows_col.child(
            div()
                .p_4()
                .text_xs()
                .text_color(muted)
                .child("No messages in this view."),
        );
    }
    list_pane = list_pane.child(rows_col);
    panes = panes.child(list_pane);

    // Pane C: Right Native Rust HTML Reading Pane
    let reader_pane = if let Some(msg) = mail.selected_message() {
        render_reading_pane(
            mail,
            msg,
            is_dark,
            reader_bg,
            card_bg,
            accent,
            fg_u32,
            border_col,
            fg,
            muted,
            on_trigger,
        )
        .into_any_element()
    } else {
        v_flex()
            .flex_1()
            .h_full()
            .items_center()
            .justify_center()
            .bg(rgb(reader_bg))
            .child(div().text_sm().text_color(muted).child("Select a message to read"))
            .into_any_element()
    };

    panes.child(reader_pane)
}

#[allow(clippy::too_many_arguments)]
fn render_reading_pane(
    mail: &MailSuiteViewModel,
    msg: &MailMessageView,
    is_dark: bool,
    reader_bg: u32,
    card_bg: u32,
    accent: u32,
    fg_u32: u32,
    border_col: Hsla,
    fg: Hsla,
    muted: Hsla,
    on_trigger: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let acct_col = crate::parse_hex_rgb(&msg.account_color).unwrap_or(accent);
    let av_col = crate::parse_hex_rgb(&msg.avatar_color).unwrap_or(accent);
    let trusted = mail.is_sender_trusted(&msg.sender_email) || msg.images_loaded_once;

    let toolbar = h_flex()
        .px_3()
        .py_2()
        .gap_1()
        .justify_between()
        .items_center()
        .border_b_1()
        .border_color(border_col)
        .child(
            h_flex()
                .gap_1()
                .child(click_btn(
                    "rd-reply",
                    "Reply",
                    "mail:reply".into(),
                    accent,
                    0xffffff,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "rd-reply-all",
                    "Reply All",
                    "mail:reply-all".into(),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "rd-fwd",
                    "Forward",
                    "mail:forward".into(),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "rd-read-toggle",
                    if msg.unread { "Mark Read" } else { "Unread" },
                    format!("mail:toggle-read:{}", msg.id),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "rd-snooze",
                    "Snooze",
                    format!("mail:snooze:{}", msg.id),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "rd-star",
                    if msg.starred { "★ Starred" } else { "☆ Star" },
                    format!("mail:star:{}", msg.id),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "rd-archive",
                    "Archive",
                    format!("mail:archive:{}", msg.id),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "rd-delete",
                    "Trash",
                    format!("mail:delete:{}", msg.id),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                )),
        )
        .child(
            h_flex()
                .gap_1()
                .child(click_btn(
                    "rd-reader",
                    if mail.reader_mode { "Reader: ON" } else { "Reader Mode" },
                    "mail:toggle-reader".into(),
                    if mail.reader_mode { accent } else { card_bg },
                    if mail.reader_mode { 0xffffff } else { fg_u32 },
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "rd-tab",
                    "Open in Tab",
                    format!("mail:tab-open:{}", msg.id),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                )),
        );

    let mut content = v_flex()
        .flex_1()
        .p(px(if mail.reader_mode { 24.0 } else { 14.0 }))
        .gap_3()
        .overflow_hidden();

    // Subject + Sender Meta Header
    content = content.child(
        v_flex()
            .gap_2()
            .pb_2()
            .border_b_1()
            .border_color(border_col)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg)
                            .child(msg.subject.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(pill(msg.account_label.clone(), acct_col, 0xffffff))
                            .when(msg.openpgp_signed, |this| {
                                this.child(pill("OpenPGP Signed", 0x15803d, 0xffffff))
                            }),
                    ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .bg(rgb(av_col))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xffffff))
                                    .child(msg.avatar_initials.clone()),
                            )
                            .child(
                                v_flex()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child(format!("{} <{}>", msg.sender_name, msg.sender_email)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(format!("To: {}", msg.to)),
                                    ),
                            ),
                    )
                    .child(div().text_xs().text_color(muted).child(msg.date_full.clone())),
            ),
    );

    // Flectar Privacy Shield Banner
    if msg.blocked_trackers > 0 || msg.stripped_scripts > 0 {
        let banner_bg = if trusted {
            if is_dark { 0x102a1d } else { 0xdcfce7 }
        } else if is_dark {
            0x33270f
        } else {
            0xfef3c7
        };
        let banner_fg = if trusted {
            if is_dark { 0x86efac } else { 0x166534 }
        } else if is_dark {
            0xfcd34d
        } else {
            0x92400e
        };
        let mut banner = h_flex()
            .p_2()
            .gap_2()
            .justify_between()
            .items_center()
            .rounded_sm()
            .border_1()
            .border_color(border_col)
            .bg(rgb(banner_bg))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(banner_fg))
                    .child(if trusted {
                        format!(
                            "🛡 Remote images allowed · {} script(s) permanently stripped (Zero WebView)",
                            msg.stripped_scripts
                        )
                    } else {
                        format!(
                            "🛡 Remote images blocked ({} tracker(s) intercepted · {} script(s) stripped) — Zero WebView",
                            msg.blocked_trackers, msg.stripped_scripts
                        )
                    }),
            );
        if !trusted {
            banner = banner.child(
                h_flex()
                    .gap_1()
                    .child(click_btn(
                        "shield-load-once",
                        "Load Once",
                        format!("mail:load-images:{}", msg.id),
                        card_bg,
                        fg_u32,
                        border_col,
                        on_trigger.clone(),
                    ))
                    .child(click_btn(
                        "shield-trust-sender",
                        "Trust Sender",
                        format!("mail:trust-sender:{}", msg.sender_email),
                        accent,
                        0xffffff,
                        border_col,
                        on_trigger.clone(),
                    )),
            );
        }
        content = content.child(banner);
    }

    // Native Rust Semantic HTML Body
    let mut body_box = v_flex().gap_2();
    for blk in &msg.blocks {
        match blk {
            MailRenderedBlock::Heading { level, text } => {
                body_box = body_box.child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(if *level <= 2 {
                            text.clone()
                        } else {
                            format!("▸ {text}")
                        }),
                );
            }
            MailRenderedBlock::Paragraph { text } => {
                body_box = body_box.child(div().text_sm().text_color(fg).child(text.clone()));
            }
            MailRenderedBlock::Quote { text } => {
                body_box = body_box.child(
                    h_flex()
                        .gap_2()
                        .p_2()
                        .rounded_sm()
                        .bg(rgb(card_bg))
                        .child(div().w(px(3.0)).h_full().bg(rgb(accent)))
                        .child(div().text_xs().text_color(muted).child(text.clone())),
                );
            }
            MailRenderedBlock::ListItem { text } => {
                body_box = body_box.child(
                    h_flex()
                        .gap_2()
                        .pl_2()
                        .child(div().text_xs().text_color(rgb(accent)).child("•"))
                        .child(div().text_sm().text_color(fg).child(text.clone())),
                );
            }
            MailRenderedBlock::Link { text, href } => {
                body_box = body_box.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(accent))
                                .child(text.clone()),
                        )
                        .child(div().text_xs().text_color(muted).child(format!("({href})"))),
                );
            }
            MailRenderedBlock::BlockedImage {
                alt,
                src,
                is_tracker,
            } => {
                let tag = if trusted {
                    format!("🖼 Remote image permitted: {alt} ({src})")
                } else if *is_tracker {
                    format!("🛡 Blocked 1×1 tracking pixel: {src}")
                } else {
                    format!("🖼 Blocked remote image [{alt}]: {src}")
                };
                body_box = body_box.child(
                    div()
                        .px_2()
                        .py(px(4.0))
                        .rounded_sm()
                        .border_1()
                        .border_color(border_col)
                        .bg(rgb(card_bg))
                        .text_xs()
                        .text_color(muted)
                        .child(tag),
                );
            }
            MailRenderedBlock::CodeBlock { text } => {
                body_box = body_box.child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(border_col)
                        .bg(rgb(card_bg))
                        .text_xs()
                        .text_color(fg)
                        .child(text.clone()),
                );
            }
            MailRenderedBlock::TableRow { cells, is_header } => {
                let mut row_el = h_flex()
                    .w_full()
                    .gap_2()
                    .px_2()
                    .py(px(4.0))
                    .rounded_sm()
                    .border_b_1()
                    .border_color(border_col)
                    .bg(rgb(if *is_header { card_bg } else { reader_bg }));
                for cell in cells {
                    row_el = row_el.child(
                        div()
                            .flex_1()
                            .text_xs()
                            .font_weight(if *is_header { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .text_color(fg)
                            .child(cell.clone()),
                    );
                }
                body_box = body_box.child(row_el);
            }
            MailRenderedBlock::Divider => {
                body_box = body_box.child(div().w_full().h(px(1.0)).bg(border_col));
            }
        }
    }
    content = content.child(body_box);

    // Attachments strip
    if !msg.attachments.is_empty() {
        let mut att_row = h_flex().gap_2().flex_wrap().pt_2().border_t_1().border_color(border_col);
        for att in &msg.attachments {
            att_row = att_row.child(
                h_flex()
                    .px_2()
                    .py(px(4.0))
                    .gap_2()
                    .rounded_sm()
                    .border_1()
                    .border_color(border_col)
                    .bg(rgb(card_bg))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(format!("📎 {}", att.filename)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{} B · sha256:{}", att.size_bytes, att.sha256_short)),
                    ),
            );
        }
        content = content.child(att_row);
    }

    // Conversation thread stack
    let thread_msgs = mail.thread_messages(&msg.thread_id);
    if thread_msgs.len() > 1 {
        let mut stack = v_flex()
            .gap_1()
            .pt_2()
            .border_t_1()
            .border_color(border_col)
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(format!("CONVERSATION THREAD ({} MESSAGES)", thread_msgs.len())),
            );
        for tm in thread_msgs {
            let active = tm.id == msg.id;
            let sel_act = format!("mail:select:{}", tm.id);
            let on_cb = on_trigger.clone();
            let mut item = h_flex()
                .id(SharedString::from(format!("thread-item-{}", tm.id)))
                .px_2()
                .py(px(4.0))
                .justify_between()
                .rounded_sm()
                .border_1()
                .border_color(if active { rgb(accent).into() } else { border_col })
                .bg(rgb(card_bg))
                .cursor_pointer()
                .child(
                    div()
                        .text_xs()
                        .text_color(fg)
                        .child(format!("{}: {}", tm.sender_name, tm.preview)),
                )
                .child(div().text_xs().text_color(muted).child(tm.date_short.clone()));
            if let Some(cb) = on_cb {
                item = item.on_click(move |_, window, cx| cb(sel_act.clone(), window, cx));
            }
            stack = stack.child(item);
        }
        content = content.child(stack);
    }

    v_flex()
        .flex_1()
        .h_full()
        .bg(rgb(reader_bg))
        .overflow_hidden()
        .child(toolbar)
        .child(content)
}

#[allow(clippy::too_many_arguments)]
fn render_calendar_surface(
    mail: &MailSuiteViewModel,
    _is_dark: bool,
    reader_bg: u32,
    card_bg: u32,
    accent: u32,
    border_col: Hsla,
    fg: Hsla,
    muted: Hsla,
    on_trigger: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let days = ["Mon 14", "Tue 15", "Wed 16", "Thu 17", "Fri 18", "Sat 19", "Sun 20"];
    let mut grid = h_flex().flex_1().gap_2().p_3().overflow_hidden();

    for (day_idx, day_label) in days.iter().enumerate() {
        let mut col = v_flex()
            .flex_1()
            .h_full()
            .p_2()
            .gap_2()
            .rounded_sm()
            .border_1()
            .border_color(border_col)
            .bg(rgb(card_bg))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(*day_label),
            );
        for ev in mail.calendar_events.iter().filter(|e| e.day_index == day_idx) {
            let col_rgb = crate::parse_hex_rgb(&ev.account_color).unwrap_or(accent);
            let is_sel = mail.selected_event_uid.as_deref() == Some(ev.uid.as_str());
            let act = format!("mail:cal-select:{}", ev.uid);
            let on_cb = on_trigger.clone();
            let mut ev_card = h_flex()
                .id(SharedString::from(format!("cal-ev-{}", ev.uid)))
                .p_2()
                .gap_2()
                .rounded_sm()
                .border_1()
                .border_color(if is_sel { rgb(accent).into() } else { border_col })
                .bg(rgb(reader_bg))
                .cursor_pointer()
                .child(div().w(px(3.0)).h_full().bg(rgb(col_rgb)))
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(ev.title.clone()),
                        )
                        .child(div().text_xs().text_color(muted).child(ev.time_range.clone()))
                        .child(div().text_xs().text_color(muted).child(ev.location.clone())),
                );
            if let Some(cb) = on_cb {
                ev_card = ev_card.on_click(move |_, window, cx| cb(act.clone(), window, cx));
            }
            col = col.child(ev_card);
        }
        grid = grid.child(col);
    }

    let selected_ev = mail
        .selected_event_uid
        .as_deref()
        .and_then(|uid| mail.calendar_events.iter().find(|e| e.uid == uid))
        .or_else(|| mail.calendar_events.first());

    let mut root = v_flex()
        .flex_1()
        .h_full()
        .bg(rgb(reader_bg))
        .child(
            h_flex()
                .px_3()
                .py_2()
                .justify_between()
                .items_center()
                .border_b_1()
                .border_color(border_col)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child("December 2026 · Local CalDAV / ICS Week View"),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(pill(
                            format!("{} Events Cached Offline", mail.calendar_events.len()),
                            card_bg,
                            if _is_dark { 0xe8e8e8 } else { 0x171716 },
                        ))
                        .child(click_btn(
                            "cal-quick-add",
                            "+ New Event",
                            "mail:cal:quick-add".into(),
                            accent,
                            0xffffff,
                            border_col,
                            on_trigger.clone(),
                        )),
                ),
        )
        .child(grid);

    if let Some(ev) = selected_ev {
        root = root.child(
            h_flex()
                .px_3()
                .py_2()
                .justify_between()
                .items_center()
                .border_t_1()
                .border_color(border_col)
                .bg(rgb(card_bg))
                .child(
                    v_flex()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(fg)
                                .child(format!("{} · {} ({})", ev.title, ev.date_label, ev.time_range)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("Location: {} · {}", ev.location, ev.description)),
                        ),
                )
                .child(pill(ev.account_id.to_uppercase(), accent, 0xffffff)),
        );
    }

    root
}

#[allow(clippy::too_many_arguments)]
fn render_contacts_surface(
    mail: &MailSuiteViewModel,
    _is_dark: bool,
    list_bg: u32,
    reader_bg: u32,
    card_bg: u32,
    accent: u32,
    border_col: Hsla,
    fg: Hsla,
    muted: Hsla,
    on_trigger: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let mut left = v_flex()
        .w(px(300.0))
        .h_full()
        .p_2()
        .gap_1()
        .bg(rgb(list_bg))
        .border_r_1()
        .border_color(border_col)
        .child(
            h_flex()
                .px_2()
                .py_1()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(format!("CONTACTS ({})", mail.contacts.len())),
                )
                .child(click_btn(
                    "ct-quick-add",
                    "+ Add",
                    "mail:contact:quick-add".into(),
                    accent,
                    0xffffff,
                    border_col,
                    on_trigger.clone(),
                )),
        );

    let sel_contact = mail
        .selected_contact_email
        .as_deref()
        .and_then(|em| mail.contacts.iter().find(|c| c.email == em))
        .or_else(|| mail.contacts.first());

    for c in &mail.contacts {
        let is_sel = sel_contact.map(|sc| sc.email == c.email).unwrap_or(false);
        let av_col = crate::parse_hex_rgb(&c.avatar_color).unwrap_or(accent);
        let act = format!("mail:contact-select:{}", c.email);
        let on_cb = on_trigger.clone();
        let mut row = h_flex()
            .id(SharedString::from(format!("contact-row-{}", c.email)))
            .p_2()
            .gap_2()
            .items_center()
            .rounded_sm()
            .border_1()
            .border_color(if is_sel { rgb(accent).into() } else { border_col })
            .bg(rgb(if is_sel { card_bg } else { list_bg }))
            .cursor_pointer()
            .child(
                div()
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded_full()
                    .bg(rgb(av_col))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff))
                    .child(c.initials.clone()),
            )
            .child(
                v_flex()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(c.full_name.clone()))
                    .child(div().text_xs().text_color(muted).child(c.org.clone())),
            );
        if let Some(cb) = on_cb {
            row = row.on_click(move |_, window, cx| cb(act.clone(), window, cx));
        }
        left = left.child(row);
    }

    let right = if let Some(c) = sel_contact {
        let av_col = crate::parse_hex_rgb(&c.avatar_color).unwrap_or(accent);
        v_flex()
            .flex_1()
            .h_full()
            .p_4()
            .gap_3()
            .bg(rgb(reader_bg))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                div()
                                    .w(px(44.0))
                                    .h(px(44.0))
                                    .rounded_full()
                                    .bg(rgb(av_col))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xffffff))
                                    .child(c.initials.clone()),
                            )
                            .child(
                                v_flex()
                                    .child(div().text_base().font_weight(FontWeight::BOLD).text_color(fg).child(c.full_name.clone()))
                                    .child(div().text_xs().text_color(muted).child(c.org.clone())),
                            ),
                    )
                    .child(click_btn(
                        "contact-send-mail",
                        "Send Email",
                        format!("mail:contact-mail:{}", c.email),
                        accent,
                        0xffffff,
                        border_col,
                        on_trigger,
                    )),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_sm()
                    .border_1()
                    .border_color(border_col)
                    .bg(rgb(card_bg))
                    .child(div().text_xs().text_color(fg).child(format!("Email: {}", c.email)))
                    .child(div().text_xs().text_color(fg).child(format!("Phone: {}", c.phone)))
                    .child(div().text_xs().text_color(muted).child(format!("Notes: {}", c.notes))),
            )
            .into_any_element()
    } else {
        v_flex()
            .flex_1()
            .h_full()
            .items_center()
            .justify_center()
            .bg(rgb(reader_bg))
            .child(div().text_xs().text_color(muted).child("No contacts cached"))
            .into_any_element()
    };

    h_flex().flex_1().h_full().child(left).child(right)
}

#[allow(clippy::too_many_arguments)]
fn render_compose_surface(
    mail: &MailSuiteViewModel,
    _is_dark: bool,
    reader_bg: u32,
    card_bg: u32,
    accent: u32,
    fg_u32: u32,
    border_col: Hsla,
    fg: Hsla,
    muted: Hsla,
    on_trigger: Option<ActionTriggerCallback>,
    compose_inputs: Option<&MailComposeInputs>,
) -> impl IntoElement {
    let mut panel = v_flex()
        .flex_1()
        .h_full()
        .p_4()
        .gap_3()
        .bg(rgb(reader_bg));

    if let Some(ref draft) = mail.composer {
        panel = panel
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg)
                            .child("Native Rust Composer (Protected Local Draft)"),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(click_btn(
                                "cmp-undo",
                                format!("Undo Send: {}s", draft.undo_send_delay_secs),
                                "mail:compose:cycle-undo".into(),
                                card_bg,
                                fg_u32,
                                border_col,
                                on_trigger.clone(),
                            ))
                            .child(click_btn(
                                "cmp-pgp",
                                if draft.openpgp_sign { "OpenPGP: ON" } else { "OpenPGP: OFF" },
                                "mail:compose:toggle-pgp".into(),
                                if draft.openpgp_sign { 0x15803d } else { card_bg },
                                if draft.openpgp_sign { 0xffffff } else { fg_u32 },
                                border_col,
                                on_trigger.clone(),
                            ))
                            .child(click_btn(
                                "cmp-plain",
                                if draft.plain_text_only { "Plain Text" } else { "Rich Native" },
                                "mail:compose:toggle-plain".into(),
                                card_bg,
                                fg_u32,
                                border_col,
                                on_trigger.clone(),
                            )),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_sm()
                    .border_1()
                    .border_color(border_col)
                    .bg(rgb(card_bg))
                    .child(div().text_xs().text_color(muted).child(format!("From Account: {}", draft.from_account_id)))
                    .child(if let Some(inputs) = compose_inputs {
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().w(px(56.0)).text_xs().text_color(muted).child("To:"))
                            .child(div().flex_1().child(Input::new(&inputs.to)))
                            .into_any_element()
                    } else {
                        div().text_xs().text_color(fg).child(format!("To: {}", draft.to)).into_any_element()
                    })
                    .child(if let Some(inputs) = compose_inputs {
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().w(px(56.0)).text_xs().text_color(muted).child("Subject:"))
                            .child(div().flex_1().child(Input::new(&inputs.subject)))
                            .into_any_element()
                    } else {
                        div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("Subject: {}", draft.subject)).into_any_element()
                    }),
            )
            .child(if let Some(inputs) = compose_inputs {
                v_flex()
                    .flex_1()
                    .p_2()
                    .gap_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(border_col)
                    .bg(rgb(card_bg))
                    .child(div().text_xs().text_color(muted).child("Message Body (stays local & encrypted until Send):"))
                    .child(div().flex_1().child(Input::new(&inputs.body)))
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .p_3()
                    .rounded_sm()
                    .border_1()
                    .border_color(border_col)
                    .bg(rgb(card_bg))
                    .text_sm()
                    .text_color(fg)
                    .child(draft.body.clone())
                    .into_any_element()
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(click_btn(
                        "cmp-send",
                        format!("Send (Undo {}s)", draft.undo_send_delay_secs),
                        "mail:compose:send".into(),
                        accent,
                        0xffffff,
                        border_col,
                        on_trigger.clone(),
                    ))
                    .child(click_btn(
                        "cmp-discard",
                        "Discard Draft",
                        "mail:compose:discard".into(),
                        card_bg,
                        fg_u32,
                        border_col,
                        on_trigger,
                    )),
            );
    }
    panel
}

#[allow(clippy::too_many_arguments)]
fn render_settings_surface(
    mail: &MailSuiteViewModel,
    _is_dark: bool,
    reader_bg: u32,
    card_bg: u32,
    accent: u32,
    fg_u32: u32,
    border_col: Hsla,
    fg: Hsla,
    muted: Hsla,
    on_trigger: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let mut acct_list = v_flex().gap_1();
    for a in &mail.accounts {
        let dot = crate::parse_hex_rgb(&a.color_hex).unwrap_or(accent);
        acct_list = acct_list.child(
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(dot)))
                        .child(div().text_xs().text_color(fg).child(format!("{} ({})", a.label, a.email))),
                )
                .child(div().text_xs().text_color(muted).child(format!("{} / {}", a.imap_host, a.smtp_host))),
        );
    }

    v_flex()
        .flex_1()
        .h_full()
        .p_4()
        .gap_3()
        .bg(rgb(reader_bg))
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::BOLD)
                .text_color(fg)
                .child("Nexa Mail Settings · Flectar-Class Native Controls"),
        )
        .child(
            v_flex()
                .p_3()
                .gap_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .bg(rgb(card_bg))
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("ACCOUNTS & COLOR PROFILES"))
                .child(acct_list),
        )
        .child(
            h_flex()
                .gap_3()
                .child(
                    v_flex()
                        .flex_1()
                        .p_3()
                        .gap_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(border_col)
                        .bg(rgb(card_bg))
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("PRIVACY & ZERO-WEBVIEW ENGINE"))
                        .child(div().text_xs().text_color(fg).child("• Native Rust HTML block renderer (zero WebView / zero JS)"))
                        .child(div().text_xs().text_color(fg).child("• Remote images & tracking pixels blocked by default"))
                        .child(div().text_xs().text_color(muted).child(format!("• Trusted senders allowlist: {}", mail.trusted_senders.len())))
                        .child(div().text_xs().text_color(fg).child(format!("• OpenPGP/MIME engine: {}", if mail.gpg_status.is_empty() { "Probing GnuPG..." } else { &mail.gpg_status })))
                        .child(div().text_xs().text_color(muted).child(format!("• OAuth2 PKCE / XOAUTH2: {}", if mail.oauth2_status.is_empty() { "Ready (Gmail / Outlook)" } else { &mail.oauth2_status })))
                        .child(h_flex().gap_2().child(click_btn("set-oauth-gmail", "Connect Gmail OAuth2", "mail:oauth2:gmail".into(), accent, 0xffffff, border_col, on_trigger.clone())).child(click_btn("set-oauth-outlook", "Connect Outlook OAuth2", "mail:oauth2:outlook".into(), card_bg, fg_u32, border_col, on_trigger.clone()))),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .p_3()
                        .gap_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(border_col)
                        .bg(rgb(card_bg))
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("STORAGE & LOW-RAM BUDGET"))
                        .child(div().text_xs().text_color(fg).child(format!("• SQLite WAL + FTS5 cache cap: {} KiB", mail.memory_status.cache_cap_kib)))
                        .child(div().text_xs().text_color(fg).child(format!(
                            "• Breakdown: {} msgs · {} events · {} contacts",
                            mail.memory_status.total_messages,
                            mail.calendar_events.len(),
                            mail.contacts.len()
                        )))
                        .when_some(mail.db_backup_info.clone(), |this, info| {
                            this.child(div().text_xs().text_color(muted).child(format!("• Backup: {info}")))
                        })
                        .child(
                            h_flex()
                                .gap_2()
                                .child(click_btn(
                                    "set-tray-trim",
                                    "Trim Tray RAM Now",
                                    "mail:tray-trim".into(),
                                    accent,
                                    0xffffff,
                                    border_col,
                                    on_trigger.clone(),
                                ))
                                .child(click_btn(
                                    "set-backup-db",
                                    "Backup SQLite Snapshot",
                                    "mail:backup-db".into(),
                                    card_bg,
                                    fg_u32,
                                    border_col,
                                    on_trigger.clone(),
                                )),
                        ),
                ),
        )
        .child(
            h_flex()
                .gap_2()
                .child(click_btn(
                    "set-layout-toggle",
                    format!("Toggle Layout ({:?})", mail.layout_mode),
                    "mail:toggle-layout".into(),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "set-threads-toggle",
                    format!("Toggle Threading ({})", if mail.thread_mode { "ON" } else { "OFF" }),
                    "mail:toggle-threads".into(),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger.clone(),
                ))
                .child(click_btn(
                    "set-corners-toggle",
                    format!("Corners: {}", if mail.corners_rounded { "Rounded" } else { "Square" }),
                    "mail:toggle-corners".into(),
                    card_bg,
                    fg_u32,
                    border_col,
                    on_trigger,
                )),
        )
}
