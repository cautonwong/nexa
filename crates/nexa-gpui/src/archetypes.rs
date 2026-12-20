//! Archetype-specific rich GPUI views rendered inside `NexaShellRoot`.
//! Each of the 5 target PC software archetypes gets a tailored multi-pane desktop UI
//! built with real `gpui-kit` components and native GPUI flexbox/color primitives.

extern crate gpui_kit as gpui;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::component::chart::LineChart;
use gpui_kit::component::label::Label;
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::{ActiveTheme, *};
use gpui_kit::*;
use nexa_core::AppArchetype;
use std::rc::Rc;
use crate::inspector::{ContextualInspectorModel, InspectorFieldKind};
use crate::live_data::{LiveChartPoint, LiveShellData};

pub type RowSelectCallback = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type ActionTriggerCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;

fn badge(text: impl Into<SharedString>, bg: u32, fg: u32) -> impl IntoElement {
    div()
        .px_2()
        .py(px(2.0))
        .rounded_sm()
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_xs()
        .child(text.into())
}

fn section_title(text: impl Into<SharedString>, color: Hsla) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(text.into())
}

pub fn render_archetype_body(
    archetype: AppArchetype,
    live_data: Option<&LiveShellData>,
    active_tab_index: usize,
    is_dark: bool,
    show_inspector: bool,
    show_bottom: bool,
    show_dev_tools: bool,
    on_select_row: Option<RowSelectCallback>,
    on_trigger_action: Option<ActionTriggerCallback>,
    cx: &App,
) -> AnyElement {
    if let Some(data) = live_data {
        if data.is_populated() {
            if let Some(bespoke) = crate::views::try_render_domain_view(
                archetype,
                data,
                is_dark,
                show_inspector,
                on_select_row.clone(),
                on_trigger_action.clone(),
                cx,
            ) {
                return bespoke;
            }
            return render_live_data_view(
                data,
                active_tab_index,
                is_dark,
                show_inspector,
                show_bottom,
                show_dev_tools,
                on_select_row,
                on_trigger_action,
                cx,
            )
            .into_any_element();
        }
    }
    match archetype {
        AppArchetype::Workbench => {
            render_workbench(is_dark, show_inspector, show_bottom, cx).into_any_element()
        }
        AppArchetype::Dashboard => {
            render_dashboard(is_dark, show_inspector, show_bottom, cx).into_any_element()
        }
        AppArchetype::AiWorkspace => {
            render_ai_workspace(is_dark, show_inspector, show_bottom, cx).into_any_element()
        }
        AppArchetype::HardwareConsole => {
            render_hardware_console(is_dark, show_inspector, show_bottom, cx).into_any_element()
        }
        AppArchetype::EnterpriseApp => {
            render_enterprise_app(is_dark, show_inspector, show_bottom, cx).into_any_element()
        }
    }
}

fn render_workbench(
    is_dark: bool,
    show_inspector: bool,
    show_bottom: bool,
    cx: &App,
) -> impl IntoElement {
    let surface = if is_dark { 0x1c1c1c } else { 0xf5f4ef };
    let editor_bg = if is_dark { 0x141414 } else { 0xffffff };
    let border_col = cx.theme().border;
    let muted = cx.theme().muted_foreground;

    let code_lines: &[(&str, &str, u32)] = &[
        ("01", "use nexa_sdk::{NexaAppBuilder, core::AppArchetype};", 0xb8b8b8),
        ("02", "use nexa_sdk::storage::SqliteDocumentStore;", 0xb8b8b8),
        ("03", "", 0x888888),
        ("04", "// Microkernel service wiring + FTS5 full-text index", 0x888888),
        ("05", "pub fn boot_workbench() -> anyhow::Result<()> {", 0xff7b72),
        ("06", "    let app = NexaAppBuilder::new(\"com.nexa.ide\", \"Nexa IDE\",", 0xe8e8e8),
        ("07", "        AppArchetype::Workbench).build()?;", 0xd2a8ff),
        ("08", "    let db = SqliteDocumentStore::open_in_memory()?;", 0xa5d6ff),
        ("09", "    let hits = db.search_fts(\"Lavapipe\", 10)?;", 0x22c55e),
        ("10", "    app.run()", 0xffa657),
        ("11", "}", 0xff7b72),
    ];

    let editor = v_flex()
        .flex_1()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(editor_bg))
        .overflow_hidden()
        .child(
            h_flex()
                .px_3()
                .py_2()
                .gap_2()
                .bg(rgb(surface))
                .border_b_1()
                .border_color(border_col)
                .child(badge("lib.rs  ●", 0x2c2c2c, 0xffffff))
                .child(badge("sqlite.rs", 0x242424, 0x888888))
                .child(badge("process_host.rs", 0x242424, 0x888888)),
        )
        .child(
            v_flex()
                .flex_1()
                .p_3()
                .gap_1()
                .children(code_lines.iter().map(|(ln, code, col)| {
                    let text_col = if is_dark { *col } else { 0x1f2328 };
                    h_flex()
                        .gap_3()
                        .text_sm()
                        .child(div().w(px(28.0)).text_color(muted).child(*ln))
                        .child(div().text_color(rgb(text_col)).child(*code))
                })),
        );

    let inspector = v_flex()
        .w(px(260.0))
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .p_3()
        .gap_2()
        .child(section_title("插件与运行态检查器", muted))
        .child(
            v_flex()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .child(Label::new("JS Inspector Panel"))
                        .child(badge("Active", 0x1b4721, 0x22c55e)),
                )
                .child(div().text_xs().text_color(muted).child("Cap: DockPanelMount")),
        )
        .child(
            v_flex()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .child(Label::new("Out-of-Process RPC"))
                        .child(badge("Isolated", 0x262626, 0xc8c8c8)),
                )
                .child(div().text_xs().text_color(muted).child("Crash boundary enabled")),
        )
        .child(
            v_flex()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .child(Label::new("SQLite + FTS5"))
                        .child(badge("WAL Mode", 0x3b2e13, 0xe3b341)),
                )
                .child(div().text_xs().text_color(muted).child("Full-text index ready")),
        );

    let bottom = v_flex()
        .h(px(140.0))
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(editor_bg))
        .p_3()
        .gap_1()
        .child(
            h_flex()
                .justify_between()
                .child(section_title("TERMINAL · LIVE TELEMETRY", muted))
                .child(badge("32 passed · 0 failed", 0x1b4721, 0x22c55e)),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(0x22c55e))
                .child("$ cargo test --workspace"),
        )
        .child(
            div()
                .text_xs()
                .text_color(muted)
                .child("   nexa-os::ipc::tests ... ok  |  nexa-plugin::process_host ... ok  |  nexa-storage::sqlite ... ok"),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(0xb8b8b8))
                .child("[nexa.inspect_workspace] status=healthy panels=3 plugins=1"),
        );

    let mut top_row = h_flex().flex_1().min_w_0().items_stretch().gap_3().child(editor);
    if show_inspector {
        top_row = top_row.child(inspector);
    }
    let mut root = v_flex().flex_1().gap_3().child(top_row);
    if show_bottom {
        root = root.child(bottom);
    }
    root
}

fn render_dashboard(
    is_dark: bool,
    show_inspector: bool,
    show_bottom: bool,
    cx: &App,
) -> impl IntoElement {
    let surface = if is_dark { 0x1c1c1c } else { 0xf5f4ef };
    let border_col = cx.theme().border;
    let muted = cx.theme().muted_foreground;

    let kpis = [
        ("NVDA", "$142.85", "+3.42%", 0x1b4721, 0x22c55e),
        ("BTC-USD", "$98,420", "+1.85%", 0x1b4721, 0x22c55e),
        ("FEED LATENCY", "3.8 ms", "P99 6.1ms", 0x262626, 0xc8c8c8),
        ("ORDERBOOK", "12,000", "Synced", 0x3b2e13, 0xe3b341),
    ];

    let kpi_row = h_flex().gap_3().children(kpis.iter().map(|(k, v, d, bg, fg)| {
        v_flex()
            .flex_1()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(border_col)
            .bg(rgb(surface))
            .gap_1()
            .child(div().text_xs().text_color(muted).child(*k))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_lg().font_weight(FontWeight::BOLD).child(*v))
                    .child(badge(*d, *bg, *fg)),
            )
    }));

    let watchlist_rows = [
        ("NVDA", "NVIDIA Corp.", "$142.85", "+3.42%", true),
        ("AAPL", "Apple Inc.", "$238.10", "+0.84%", true),
        ("MSFT", "Microsoft", "$452.30", "-0.41%", false),
        ("BTC-USD", "Bitcoin Spot", "$98,420", "+1.85%", true),
        ("ETH-USD", "Ethereum Spot", "$3,680", "-0.92%", false),
    ];

    let watchlist = v_flex()
        .flex_1()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .gap_2()
        .child(section_title("LIVE WATCHLIST · COMPACT DENSITY", muted))
        .children(watchlist_rows.iter().map(|(sym, name, price, chg, up)| {
            let (bg, fg) = if *up {
                (0x1b4721, 0x22c55e)
            } else {
                (0x4c1d24, 0xff7b72)
            };
            h_flex()
                .py_1()
                .px_2()
                .justify_between()
                .items_center()
                .border_b_1()
                .border_color(border_col)
                .child(
                    h_flex()
                        .gap_3()
                        .child(div().w(px(72.0)).font_weight(FontWeight::SEMIBOLD).child(*sym))
                        .child(div().text_sm().text_color(muted).child(*name)),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(div().text_sm().child(*price))
                        .child(badge(*chg, bg, fg)),
                )
        }));

    let depth_levels = [
        ("ASK 142.92", 180.0_f32, 0x7f1d1d, "1,420"),
        ("ASK 142.90", 130.0_f32, 0x991b1b, "980"),
        ("ASK 142.88", 90.0_f32, 0xb91c1c, "640"),
        ("BID 142.85", 150.0_f32, 0x166534, "1,280"),
        ("BID 142.83", 195.0_f32, 0x15803d, "1,850"),
        ("BID 142.80", 220.0_f32, 0x14532d, "2,410"),
    ];

    let orderbook = v_flex()
        .w(px(300.0))
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .gap_2()
        .child(section_title("ORDERBOOK DEPTH (NVDA)", muted))
        .children(depth_levels.iter().map(|(lvl, w, col, qty)| {
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_xs()
                .child(div().w(px(76.0)).text_color(muted).child(*lvl))
                .child(
                    div()
                        .flex_1()
                        .h(px(14.0))
                        .rounded_xs()
                        .bg(rgb(0x141414))
                        .child(div().w(px(*w * 0.65)).h_full().rounded_xs().bg(rgb(*col))),
                )
                .child(div().w(px(42.0)).child(*qty))
        }));

    let mut mid = h_flex().flex_1().min_w_0().items_stretch().gap_3().child(watchlist);
    if show_inspector {
        mid = mid.child(orderbook);
    }

    let bottom = v_flex()
        .h(px(110.0))
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .gap_1()
        .child(section_title("实时行情遥测流", muted))
        .child(
            div()
                .text_xs()
                .text_color(rgb(0x22c55e))
                .child("[market.subscribe] subscribed=NVDA latency_ms=4 background_job=market-snapshot"),
        )
        .child(
            div()
                .text_xs()
                .text_color(muted)
                .child("[nexa-runtime] BackgroundRuntime worker pool healthy · 0 dropped ticks"),
        );

    let mut root = v_flex().flex_1().gap_3().child(kpi_row).child(mid);
    if show_bottom {
        root = root.child(bottom);
    }
    root
}

fn render_ai_workspace(
    is_dark: bool,
    show_inspector: bool,
    show_bottom: bool,
    cx: &App,
) -> impl IntoElement {
    let surface = if is_dark { 0x1c1c1c } else { 0xf5f4ef };
    let border_col = cx.theme().border;
    let muted = cx.theme().muted_foreground;

    let chat = v_flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .p_3()
        .gap_3()
        .child(
            h_flex()
                .justify_between()
                .child(section_title("SESSION · GPUI ARCHITECTURE REVIEW", muted))
                .child(badge("gemini-2.5-pro", 0x262626, 0xc8c8c8)),
        )
        .child(
            v_flex()
                .p_3()
                .rounded_md()
                .bg(rgb(0x242424))
                .gap_1()
                .child(div().text_xs().text_color(rgb(0xd4d4d4)).child("YOU"))
                .child(Label::new(
                    "Verify SQLite FTS5 indexing and ProcessPluginHost crash isolation.",
                )),
        )
        .child(
            v_flex()
                .flex_1()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(border_col)
                .bg(rgb(0x141414))
                .gap_2()
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().text_xs().text_color(rgb(0x22c55e)).child("NEXA AGENT"))
                        .child(badge("3 tool calls verified", 0x1b4721, 0x22c55e)),
                )
                .child(Label::new(
                    "All 11 crates pass (32 tests, 0 warnings). SQLite FTS5 and ProcessPluginHost isolation are active.",
                ))
                .child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .bg(rgb(0x1c1c1c))
                        .text_xs()
                        .text_color(rgb(0xb8b8b8))
                        .child("• nexa-storage::SqliteDocumentStore -> WAL + FTS5 MATCH verified\n• nexa-plugin::ProcessPluginHost -> stdio JSON-RPC + Faulted isolation"),
                ),
        )
        .child(
            h_flex()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(border_col)
                .bg(rgb(0x141414))
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Ask Nexa Agent or type /command..."),
                )
                .child(Button::new("ai-send").primary().small().label("Run Agent")),
        );

    let trace = v_flex()
        .w(px(280.0))
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .p_3()
        .gap_2()
        .child(section_title("MCP 工具追踪", muted))
        .child(
            v_flex()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .child(Label::new("sqlite.fts_search"))
                        .child(badge("4 ms", 0x1b4721, 0x22c55e)),
                )
                .child(div().text_xs().text_color(muted).child("Matched session-001")),
        )
        .child(
            v_flex()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .child(Label::new("com.nexa.ai.mcp-card"))
                        .child(badge("Active", 0x262626, 0xc8c8c8)),
                )
                .child(div().text_xs().text_color(muted).child("Panel: tool-trace")),
        )
        .child(
            v_flex()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .child(Label::new("vault.get_secret"))
                        .child(badge("0600 Vault", 0x3b2e13, 0xe3b341)),
                )
                .child(div().text_xs().text_color(muted).child("default-provider key loaded")),
        );

    let mut top = h_flex().flex_1().min_w_0().items_stretch().gap_3().child(chat);
    if show_inspector {
        top = top.child(trace);
    }
    let mut root = v_flex().flex_1().gap_3().child(top);
    if show_bottom {
        root = root.child(
            h_flex()
                .h(px(42.0))
                .px_3()
                .items_center()
                .justify_between()
                .rounded_md()
                .border_1()
                .border_color(border_col)
                .bg(rgb(surface))
                .child(div().text_xs().text_color(muted).child("Context Window: 18% used · Sessions persisted in DocumentStore"))
                .child(badge("MCP Connected", 0x1b4721, 0x22c55e)),
        );
    }
    root
}

#[derive(Clone)]
struct VoltageSample {
    tick: &'static str,
    volts: f64,
}

fn render_hardware_console(
    is_dark: bool,
    show_inspector: bool,
    show_bottom: bool,
    cx: &App,
) -> impl IntoElement {
    let surface = if is_dark { 0x1c1c1c } else { 0xf5f4ef };
    let term_bg = if is_dark { 0x141414 } else { 0xffffff };
    let border_col = cx.theme().border;
    let muted = cx.theme().muted_foreground;

    let samples = vec![
        VoltageSample { tick: "00s", volts: 219.8 },
        VoltageSample { tick: "05s", volts: 220.1 },
        VoltageSample { tick: "10s", volts: 220.4 },
        VoltageSample { tick: "15s", volts: 220.9 },
        VoltageSample { tick: "20s", volts: 220.6 },
        VoltageSample { tick: "25s", volts: 221.2 },
        VoltageSample { tick: "30s", volts: 220.4 },
    ];

    let waveform = v_flex()
        .h(px(145.0))
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(term_bg))
        .gap_1()
        .child(
            h_flex()
                .justify_between()
                .child(section_title("LIVE AC VOLTAGE WAVEFORM (DL/T645-2007 · 120 FPS GPU)", muted))
                .child(badge("220.4 V RMS · 50.00 Hz", 0x262626, 0xc8c8c8)),
        )
        .child(
            div().flex_1().w_full().child(
                LineChart::new(samples)
                    .id("hw-voltage-waveform")
                    .x(|s| s.tick)
                    .y(|s| s.volts)
                    .dot()
                    .appear(false),
            ),
        );

    let regs = [
        ("0x0000", "CTRL_REG", "0x0001", false),
        ("0x0004", "CFG_MODE", "0x00FF  (was 0x0010)", true),
        ("0x0201", "DI_VOLT_A", "220.4 V  (DL/T645 BCD)", false),
        ("0x0202", "DI_CURR_A", "1.520 A  (DL/T645 BCD)", false),
        ("0x0014", "MODBUS_CRC", "0xA4F2  (CRC-16 OK)", false),
    ];

    let reg_grid = v_flex()
        .size_full()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .gap_2()
        .overflow_hidden()
        .child(
            h_flex()
                .justify_between()
                .child(section_title("SMART METER REGISTER MAP · /dev/pts · 2400 8E1", muted))
                .child(badge("CONNECTED · SYNCED", 0x1b4721, 0x22c55e)),
        )
        .child(waveform)
        .children(regs.iter().map(|(addr, name, val, modified)| {
            let row_bg = if *modified { 0x2d2211 } else { term_bg };
            h_flex()
                .px_3()
                .py_1()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .bg(rgb(row_bg))
                .justify_between()
                .items_center()
                .child(
                    h_flex()
                        .gap_3()
                        .child(div().w(px(64.0)).text_color(rgb(0xb8b8b8)).child(*addr))
                        .child(div().w(px(110.0)).font_weight(FontWeight::SEMIBOLD).child(*name)),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().text_sm().child(*val))
                        .when(*modified, |el| el.child(badge("MODIFIED", 0x5a3e0a, 0xf59e0b))),
                )
        }));

    let undo_panel = v_flex()
        .size_full()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .gap_2()
        .overflow_hidden()
        .child(section_title("MCP 2026-07-28 SECURITY GATE", muted))
        .child(
            v_flex()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .gap_1()
                .child(Label::new("dlt645/write_calibration"))
                .child(div().text_xs().text_color(muted).child("Task TTL <= 30s · Caller Bound"))
                .child(badge("Consent Guard Active", 0x1b4721, 0x22c55e)),
        )
        .child(section_title("UNDO / REDO STACK", muted))
        .child(
            v_flex()
                .p_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .gap_1()
                .child(Label::new("write-register-0x04"))
                .child(div().text_xs().text_color(muted).child("0x0010 -> 0x00FF · Reversible"))
                .child(badge("Undo Verified (cmd-z)", 0x262626, 0xc8c8c8)),
        )
        .child(section_title("LOCAL-FIRST SQLITE SYNC", muted))
        .child(div().text_xs().text_color(muted).child("WAL + HLC · 0 pending ops · WASM Fuel OK"));

    let uart = v_flex()
        .size_full()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(term_bg))
        .gap_1()
        .overflow_hidden()
        .child(section_title("PROTOCOL STREAM (DL/T645-2007 · MODBUS RTU · MCP)", muted))
        .child(div().text_xs().text_color(rgb(0xb8b8b8)).child("[DLT645 TX] FE FE FE FE 68 01 00 00 00 00 20 68 11 04 33 34 34 35 B7 16"))
        .child(div().text_xs().text_color(rgb(0x22c55e)).child("[DLT645 RX] 68 ... 91 06 ... -> Phase A = 220.4 V (CS OK · Persisted HLC)"))
        .child(div().text_xs().text_color(rgb(0xf59e0b)).child("[MODBUS RTU] Slave=0x01 FC=0x03 Reg=0x0004 Val=0x00FF (CRC16=0xA4F2 OK)"));

    let top = if show_inspector {
        h_resizable("hw-main-split")
            .child(resizable_panel().child(div().size_full().overflow_hidden().pr_1().child(reg_grid)))
            .child(
                resizable_panel()
                    .size(px(270.0))
                    .size_range(px(200.0)..px(400.0))
                    .child(div().size_full().overflow_hidden().pl_1().child(undo_panel)),
            )
            .into_any_element()
    } else {
        reg_grid.into_any_element()
    };

    if show_bottom {
        v_resizable("hw-vert-split")
            .child(resizable_panel().child(div().size_full().overflow_hidden().pb_1().child(top)))
            .child(
                resizable_panel()
                    .size(px(120.0))
                    .size_range(px(80.0)..px(240.0))
                    .child(div().size_full().overflow_hidden().pt_1().child(uart)),
            )
            .into_any_element()
    } else {
        top
    }
}

fn render_enterprise_app(
    is_dark: bool,
    show_inspector: bool,
    show_bottom: bool,
    cx: &App,
) -> impl IntoElement {
    let surface = if is_dark { 0x1c1c1c } else { 0xffffff };
    let border_col = cx.theme().border;
    let muted = cx.theme().muted_foreground;

    let tickets = [
        ("PO-2026-0091", "Cloud GPU Cluster Renewal", "$48,200", "Pending", 0xfef3c7, 0x92400e),
        ("PO-2026-0092", "STM32 Eval Board Batch", "$6,450", "Approved", 0xdcfce7, 0x166534),
        ("EXP-2026-0418", "Q4 Security Audit", "$12,800", "Urgent", 0xfee2e2, 0x991b1b),
        ("INV-2026-1102", "Enterprise SSO License", "$19,500", "Approved", 0xdcfce7, 0x166534),
    ];

    let table = v_flex()
        .flex_1()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .gap_2()
        .child(
            h_flex()
                .justify_between()
                .child(section_title("APPROVAL WORKFLOW QUEUE", muted))
                .child(badge("4 Records · Deep-Link Active", 0xeae8e0, 0x171716)),
        )
        .children(tickets.iter().map(|(id, title, amt, status, bg, fg)| {
            h_flex()
                .px_3()
                .py_2()
                .justify_between()
                .items_center()
                .border_b_1()
                .border_color(border_col)
                .child(
                    h_flex()
                        .gap_3()
                        .child(div().w(px(136.0)).font_weight(FontWeight::SEMIBOLD).child(*id))
                        .child(div().text_sm().child(*title)),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(div().font_weight(FontWeight::MEDIUM).child(*amt))
                        .child(badge(*status, *bg, *fg)),
                )
        }));

    let inspector = v_flex()
        .w(px(290.0))
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .gap_2()
        .child(section_title("DEEP-LINK TICKET INSPECTOR", muted))
        .child(Label::new("Ticket: PO-2026-0091"))
        .child(div().text_xs().text_color(muted).child("nexa://approval/detail?ticket=PO-2026-0091"))
        .child(div().text_sm().child("Amount: $48,200.00"))
        .child(div().text_sm().child("Plugin: Legacy Approval WebView"))
        .child(
            h_flex()
                .gap_2()
                .pt_2()
                .child(Button::new("erp-approve").primary().small().label("Approve"))
                .child(Button::new("erp-reject").small().label("Request Revision")),
        );

    let bottom = h_flex()
        .h(px(46.0))
        .px_3()
        .items_center()
        .justify_between()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(surface))
        .child(
            div()
                .text_xs()
                .text_color(muted)
                .child("[SingleInstanceIpc] Ready on Unix socket · RotatingFileLogger active"),
        )
        .child(badge("WebViewEmbed Granted", 0xdcfce7, 0x166534));

    let mut top = h_flex().flex_1().min_w_0().items_stretch().gap_3().child(table);
    if show_inspector {
        top = top.child(inspector);
    }
    let mut root = v_flex().flex_1().gap_3().child(top);
    if show_bottom {
        root = root.child(bottom);
    }
    root
}


fn render_contextual_inspector_card(
    model: &ContextualInspectorModel,
    is_dark: bool,
    row_bg: u32,
    code_bg: u32,
    border_col: Hsla,
    muted: Hsla,
    show_dev_tools: bool,
) -> impl IntoElement {
    let num_fg = if is_dark { 0xf0f0f0 } else { 0x171716 };
    let code_fg = if is_dark { 0xd4d4d4 } else { 0x3f3e39 };
    let sections: Vec<_> = model
        .sections
        .iter()
        .filter(|sec| {
            show_dev_tools
                || (!sec.title.to_uppercase().contains("GOVERNANCE")
                    && !sec.title.to_uppercase().contains("MCP"))
        })
        .collect();
    v_flex()
        .p_3()
        .gap_2()
        .rounded_md()
        .border_1()
        .border_color(border_col)
        .bg(rgb(row_bg))
        .child(
            div()
                .min_w_0()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(model.title.clone()),
        )
        .child(div().min_w_0().text_xs().text_color(muted).truncate().child(model.subtitle.clone()))
        .children(sections.into_iter().map(|sec| {
            v_flex()
                .gap_1()
                .pt_1()
                .border_t_1()
                .border_color(border_col)
                .child(section_title(sec.title.to_uppercase(), muted))
                .children(sec.fields.iter().map(|f| {
                    let val_el: AnyElement = match f.kind {
                        InspectorFieldKind::Badge => {
                            let is_alarm = f.value.contains("ALARM") || f.value.contains("HIGH");
                            let (bg, fg) = if is_alarm {
                                (0x4c1d24, 0xfca5a5)
                            } else if f.value.len() <= 8 {
                                (0x143322, 0x4ade80)
                            } else {
                                (0x242424, 0xd4d4d4)
                            };
                            div().max_w(px(170.0)).overflow_hidden().truncate().child(badge(f.value.clone(), bg, fg)).into_any_element()
                        }
                        InspectorFieldKind::NumericTabular => div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(num_fg))
                            .child(f.value.clone())
                            .into_any_element(),
                        InspectorFieldKind::ReadOnlyCode => div()
                            .px_2()
                            .py(px(1.0))
                            .rounded_xs()
                            .bg(rgb(code_bg))
                            .text_xs()
                            .text_color(rgb(code_fg))
                            .child(f.value.clone())
                            .into_any_element(),
                        InspectorFieldKind::Text => div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .child(f.value.clone())
                            .into_any_element(),
                    };
                    h_flex()
                        .min_w_0()
                        .gap_2()
                        .justify_between()
                        .items_center()
                        .text_xs()
                        .child(div().flex_shrink_0().text_color(muted).child(f.label.clone()))
                        .child(div().min_w_0().overflow_hidden().child(val_el))
                }))
        }))
        .when(show_dev_tools, |this| {
            this.child(
                v_flex()
                    .mt_1()
                    .p_2()
                    .gap_1()
                    .rounded_xs()
                    .border_1()
                    .border_color(border_col)
                    .bg(rgb(code_bg))
                    .child(
                        h_flex()
                            .min_w_0()
                            .justify_between()
                            .items_center()
                            .child(section_title("CLI EQUIVALENT", muted))
                            .child(
                                Clipboard::new("copy-cli-equivalent")
                                    .value(model.cli_equivalent.clone())
                                    .label("Copy CLI"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0x22c55e))
                            .child(format!("$ {}", model.cli_equivalent)),
                    ),
            )
        })
}

fn render_live_data_view(
    data: &LiveShellData,
    active_tab_index: usize,
    is_dark: bool,
    show_inspector: bool,
    show_bottom: bool,
    show_dev_tools: bool,
    on_select_row: Option<RowSelectCallback>,
    on_trigger_action: Option<ActionTriggerCallback>,
    cx: &App,
) -> impl IntoElement {
    let surface = if is_dark { 0x191919 } else { 0xf5f4ef };
    let row_bg = if is_dark { 0x181818 } else { 0xffffff };
    let row_bg_alt = if is_dark { 0x1b1b1b } else { 0xefeee8 };
    let code_bg = if is_dark { 0x141414 } else { 0xefeee8 };
    let border_col = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    let fg = cx.theme().foreground;
    let filtered = data.filtered_rows();
    let total_rows = data.rows.len();
    let visible_rows = filtered.len();
    let mut all_cards = Vec::new();
    if data.contextual_inspector.is_none() {
        if let Some(sel) = data.selected_row_card() {
            all_cards.push(sel);
        }
    }
    all_cards.extend(data.inspector_cards.iter().filter(|c| {
        if show_dev_tools {
            return true;
        }
        let up = c.title.to_uppercase();
        !up.contains("MCP") && !up.contains("GOVERNANCE") && !up.contains("CLI EQUIVALENT")
    }).cloned());

    let alert_rows = filtered.iter().filter(|(_, r)| {
        r.highlight || r.tag.as_deref().is_some_and(|t| {
            t.contains("ALARM") || t.contains("SPIKE") || t.contains("ERROR") || t.contains("BREACH") || t.contains("WARN") || t.contains("RISK")
        })
    }).count();
    let healthy_rows = visible_rows.saturating_sub(alert_rows);
    let kpi_bg = if is_dark { 0x161616 } else { 0xf5f4ef };
    let kpi_strip = h_flex().w_full().border_b_1().border_color(border_col).bg(rgb(kpi_bg))
        .child(
            v_flex().flex_1().px_4().py(px(10.0)).gap(px(2.0)).border_r_1().border_color(border_col)
                .child(div().text_xs().text_color(muted).child("当前视图记录"))
                .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("{visible_rows} / {total_rows}")))
        )
        .child(
            v_flex().flex_1().px_4().py(px(10.0)).gap(px(2.0)).border_r_1().border_color(border_col)
                .child(div().text_xs().text_color(muted).child("正常项"))
                .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).text_color(rgb(if is_dark { 0x4ade80 } else { 0x15803d })).child(format!("{healthy_rows}")))
        )
        .child(
            v_flex().flex_1().px_4().py(px(10.0)).gap(px(2.0)).border_r_1().border_color(border_col)
                .child(div().text_xs().text_color(muted).child("告警 / 关注"))
                .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).text_color(if alert_rows > 0 { rgb(if is_dark { 0xfbbf24 } else { 0xb45309 }) } else { rgb(if is_dark { 0xa3a3a3 } else { 0x6e6d67 }) }).child(format!("{alert_rows}")))
        )
        .child(
            v_flex().flex_1().px_4().py(px(10.0)).gap(px(2.0))
                .child(div().text_xs().text_color(muted).child("运行状态"))
                .child(
                    h_flex().gap(px(6.0)).items_center()
                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(0x22c55e)))
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).truncate().child(data.status_badge.clone()))
                )
        );

    let mut center_col = v_flex().flex_1().bg(rgb(surface)).overflow_hidden()
        .child(
            h_flex().min_w_0().px_4().py(px(10.0)).gap_3().justify_between().items_center().border_b_1().border_color(border_col)
                .child(div().min_w_0().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(data.header_subtitle.clone()))
                .child(div().text_xs().text_color(muted).flex_shrink_0().child(format!("共 {total_rows} 项"))),
        )
        .child(kpi_strip);

    let is_workspace_tabs = data.tab_titles.iter().any(|t| t.contains("📂") || t.contains("➕") || t.contains("收件箱"));
    if !is_workspace_tabs && active_tab_index == 1 && (!all_cards.is_empty() || data.contextual_inspector.is_some()) {
        if let Some(ref model) = data.contextual_inspector {
            center_col = center_col.child(render_contextual_inspector_card(
                model, is_dark, row_bg, code_bg, border_col, muted, show_dev_tools,
            ));
        }
        center_col = center_col.children(all_cards.iter().map(|card| {
            v_flex()
                .p_3()
                .gap_2()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .bg(rgb(row_bg))
                .child(
                    h_flex()
                        .justify_between()
                        .child(section_title(card.title.clone(), muted))
                        .child(badge(card.badge.clone(), 0x2c2c2c, 0xffffff)),
                )
                .children(card.rows.iter().map(|(k, v)| {
                    h_flex()
                        .justify_between()
                        .text_sm()
                        .child(div().text_color(muted).child(k.clone()))
                        .child(div().font_weight(FontWeight::MEDIUM).child(v.clone()))
                }))
        }));
    } else if !is_workspace_tabs && active_tab_index >= 2 && !data.bottom_log_lines.is_empty() {
        center_col = center_col.children(data.bottom_log_lines.iter().rev().take(20).map(|line| {
            div()
                .px_3()
                .py_1()
                .rounded_sm()
                .border_1()
                .border_color(border_col)
                .bg(rgb(row_bg))
                .text_xs()
                .child(line.clone())
        }));
    } else {
        if data.chart_points.len() >= 8 && data.chart_points.iter().any(|p| p.value.abs() > 1e-6) {
            let pts: Vec<LiveChartPoint> = data.chart_points.clone();
            let chart_title = data
                .chart_title
                .clone()
                .unwrap_or_else(|| "LIVE GPU TELEMETRY".into());
            let chart_badge = data
                .chart_badge
                .clone()
                .unwrap_or_else(|| "120 FPS GPU".into());
            let chart = LineChart::new(pts)
                .x(|p: &LiveChartPoint| SharedString::from(p.label.clone()))
                .y(|p: &LiveChartPoint| p.value)
                .stroke(rgb(0xd97706))
                .tick_margin(10);

            center_col = center_col.child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(border_col)
                    .bg(rgb(row_bg))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_shrink_0()
                            .gap_2()
                            .justify_between()
                            .items_center()
                            .child(div().min_w_0().truncate().child(section_title(chart_title, muted)))
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_2()
                                    .items_center()
                                    .when_some(data.waveform_summary.clone(), |this, summary| {
                                        this.child(badge(summary, if is_dark { 0x3b2e13 } else { 0xfef3c7 }, if is_dark { 0xfcd34d } else { 0x92400e }))
                                    })
                                    .child(badge(chart_badge, if is_dark { 0x262626 } else { 0xeae8e0 }, if is_dark { 0xd4d4d4 } else { 0x171716 })),
                            ),
                    )
                    .child(div().w_full().h(px(86.0)).overflow_hidden().child(chart)),
            );
        }

        if let Some(ref scope) = data.oscilloscope {
            center_col = center_col.child(render_oscilloscope_panel(
                scope,
                is_dark,
                border_col,
                row_bg,
                muted,
                fg,
                on_trigger_action.clone(),
            ));
        }

        if let Some(ref link) = data.hex_disasm_link {
            center_col = center_col.child(render_hex_disasm_link_panel(
                link,
                is_dark,
                border_col,
                row_bg,
                muted,
                fg,
                on_trigger_action.clone(),
            ));
        }

        let owned_rows: Vec<(usize, crate::live_data::LiveDataRow)> = filtered
            .into_iter()
            .map(|(i, r)| (i, r.clone()))
            .collect();
        let row_count = owned_rows.len();
        let selected_row = data.selected_row;
        let on_sel = on_select_row.clone();

        let vlist = uniform_list(
            "live-rows-vlist",
            row_count,
            move |range, _window, _cx| {
                range
                    .map(|display_pos| {
                        let (idx, ref row) = owned_rows[display_pos];
                        let is_selected = selected_row == Some(idx);
                        let _ = row_bg_alt;
                        let bg = if is_selected {
                            if is_dark { 0x222222 } else { 0xefeee8 }
                        } else {
                            row_bg
                        };
                        let accent = if is_selected {
                            0xd97706
                        } else if row.highlight {
                            0xf59e0b
                        } else {
                            bg
                        };
                        let key_bg = if is_dark { 0x202020 } else { 0xefeee8 };
                        let key_fg = if is_dark { 0xb5b5b5 } else { 0x4b4a45 };
                        let cb = on_sel.clone();
                        let mut row_el = h_flex()
                            .id(SharedString::from(format!("live-row-{idx}")))
                            .cursor_pointer()
                            .w_full()
                            .h(px(44.0))
                            .min_w_0()
                            .px_4()
                            .gap_3()
                            .items_center()
                            .overflow_hidden()
                            .border_b_1()
                            .border_color(border_col)
                            .bg(rgb(bg))
                            .hover(move |s| s.bg(rgb(if is_dark { 0x222222 } else { 0xefeee8 })))
                            .child(div().w(px(2.0)).h(px(20.0)).flex_shrink_0().rounded_xs().bg(rgb(accent)))
                            .child(
                                div().w(px(76.0)).flex_shrink_0().overflow_hidden().child(
                                    div().px(px(6.0)).py(px(2.0)).rounded_xs().bg(rgb(key_bg)).text_xs().text_color(rgb(key_fg)).truncate().child(row.key.clone())
                                )
                            )
                            .child(div().flex_1().min_w_0().overflow_hidden().truncate().text_sm().font_weight(if is_selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).text_color(fg).child(row.label.clone()))
                            .child(div().w(px(176.0)).flex_shrink_0().overflow_hidden().truncate().text_xs().font_weight(FontWeight::MEDIUM).text_color(if is_dark { rgb(0xd4d4d4) } else { rgb(0x3f3e39) }).child(row.value.clone()))
                            .when_some(row.tag.clone(), |this, t| {
                                let dot_col = if t.contains("ALARM") || t.contains("SPIKE") || t.contains("ERROR") || t.contains("BREACH") {
                                    0xef4444
                                } else if row.highlight || t.contains("WARN") || t.contains("RISK") {
                                    0xf59e0b
                                } else if t.contains("OK") || t.contains("MET") || t.contains("PASS") || t.contains("RESOLVED") {
                                    0x22c55e
                                } else {
                                    0x7a7a7a
                                };
                                this.child(
                                    h_flex().w(px(96.0)).flex_shrink_0().gap(px(6.0)).items_center().overflow_hidden()
                                        .child(div().w(px(6.0)).h(px(6.0)).flex_shrink_0().rounded_full().bg(rgb(dot_col)))
                                        .child(div().min_w_0().truncate().text_xs().text_color(muted).child(t)),
                                )
                            });
                        if let Some(cb) = cb {
                            row_el = row_el.on_click(move |_ev, window, cx| {
                                cb(idx, window, cx);
                            });
                        }
                        row_el
                    })
                    .collect()
            },
        )
        .flex_1()
        .size_full();

        let col_hdr = h_flex().w_full().h(px(32.0)).px_4().gap_3().items_center()
            .bg(rgb(if is_dark { 0x151515 } else { 0xf2f1ec })).border_b_1().border_color(border_col)
            .child(div().w(px(2.0)).flex_shrink_0())
            .child(div().w(px(76.0)).flex_shrink_0().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child("编号"))
            .child(div().flex_1().min_w_0().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child("名称 / 主题"))
            .child(div().w(px(176.0)).flex_shrink_0().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child("实时读数 / 摘要"))
            .child(div().w(px(96.0)).flex_shrink_0().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child("状态"));
        center_col = center_col.child(col_hdr).child(if row_count == 0 {
            v_flex().flex_1().items_center().justify_center().gap_1().p_6()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child("暂无匹配记录"))
                .child(div().text_xs().text_color(muted).child("清空上方搜索词或切换筛选条件"))
                .into_any_element()
        } else {
            div().flex_1().min_h(px(160.0)).flex().flex_col().child(vlist).into_any_element()
        });
    }

    let main_pane: AnyElement = if show_bottom && !data.bottom_log_lines.is_empty() {
        let log_drawer = v_flex()
            .size_full()
            .p_2()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(border_col)
            .bg(rgb(row_bg))
            .child(section_title("实时协议与审计日志", muted))
            .children(data.bottom_log_lines.iter().rev().take(6).map(|line| {
                div().text_xs().text_color(muted).child(line.clone())
            }));
        v_resizable("live-vert-split")
            .child(resizable_panel().child(center_col))
            .child(
                resizable_panel()
                    .size(px(130.0))
                    .size_range(px(80.0)..px(260.0))
                    .child(log_drawer),
            )
            .into_any_element()
    } else {
        center_col.into_any_element()
    };

    if show_inspector && (!all_cards.is_empty() || data.contextual_inspector.is_some()) {
        let mut inspector = v_flex().id("live-inspector-scroll").size_full().p_4().gap_3()
            .border_l_1().border_color(border_col)
            .bg(rgb(if is_dark { 0x161616 } else { 0xf5f4ef })).overflow_y_scroll();

        if let Some(ref model) = data.contextual_inspector {
            inspector = inspector.child(render_contextual_inspector_card(
                model, is_dark, surface, code_bg, border_col, muted, show_dev_tools,
            ));
        }

        inspector = inspector.children(all_cards.iter().map(|card| {
            v_flex()
                .pt_3()
                .pb_2()
                .gap_2()
                .border_t_1()
                .border_color(border_col)
                .child(
                    h_flex().min_w_0().gap_2().justify_between().items_center()
                        .child(div().min_w_0().truncate().child(section_title(card.title.clone(), muted)))
                        .child(div().flex_shrink_0().text_xs().text_color(muted).child(card.badge.clone())),
                )
                .children(card.rows.iter().map(|(k, v)| {
                    h_flex().min_w_0().gap_3().justify_between().text_xs()
                        .child(div().text_color(muted).flex_shrink_0().child(k.clone()))
                        .child(div().min_w_0().overflow_hidden().truncate().font_weight(FontWeight::MEDIUM).child(v.clone()))
                }))
        }));

        h_resizable("live-main-split")
            .child(resizable_panel().child(main_pane))
            .child(
                resizable_panel()
                    .size(px(320.0))
                    .size_range(px(240.0)..px(460.0))
                    .child(inspector),
            )
            .into_any_element()
    } else {
        div()
            .flex_1()
            .size_full()
            .flex()
            .child(main_pane)
            .into_any_element()
    }
}

fn render_oscilloscope_panel(
    scope: &crate::domain_views::MultiChannelOscilloscope,
    is_dark: bool,
    border_col: Hsla,
    row_bg: u32,
    muted: Hsla,
    fg: Hsla,
    on_trigger_action: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let canvas_bg = if is_dark { 0x0e0e0e } else { 0xefeee8 };
    let (t0, t1) = scope.time_window_ms;
    let span_t = (t1 - t0).max(1e-6);

    let mut legend = h_flex().gap_2().items_center();
    for ch in &scope.channels {
        let ch_col = crate::parse_hex_rgb(&ch.color_hex).unwrap_or(0xe8e8e8);
        let range_txt = ch
            .min_max()
            .map(|(lo, hi)| format!("{:.1}–{:.1}{}", lo, hi, ch.unit))
            .unwrap_or_else(|| "empty".into());
        let pill_bg = if ch.visible {
            if is_dark { 0x1c1c1c } else { 0xe6e4dc }
        } else if is_dark {
            0x161616
        } else {
            0xf5f4ef
        };
        let ch_id_for_click = ch.id.clone();
        let on_act_pill = on_trigger_action.clone();
        let mut pill = h_flex()
            .id(SharedString::from(format!("scope-ch-pill-{}", ch.id)))
            .px_2()
            .py(px(2.0))
            .gap_1()
            .items_center()
            .rounded_sm()
            .cursor_pointer()
            .bg(rgb(pill_bg))
            .child(div().w(px(7.0)).h(px(7.0)).rounded_sm().bg(rgb(ch_col)))
            .child(
                div()
                    .text_xs()
                    .text_color(if ch.visible { fg } else { muted })
                    .child(format!(
                        "{} {}",
                        ch.id,
                        if ch.visible { range_txt } else { "OFF".into() }
                    )),
            );
        if let Some(cb) = on_act_pill {
            pill = pill.on_click(move |_, window, cx| {
                cb(format!("scope-toggle:{ch_id_for_click}"), window, cx);
            });
        }
        legend = legend.child(pill);
    }

    let mut traces = v_flex()
        .gap_1()
        .p_2()
        .rounded_sm()
        .bg(rgb(canvas_bg))
        .border_1()
        .border_color(border_col);

    const SAMPLES: usize = 32;
    for ch in scope.channels.iter().filter(|c| c.visible && !c.samples.is_empty()) {
        let ch_col = crate::parse_hex_rgb(&ch.color_hex).unwrap_or(0xe8e8e8);
        let pts: Vec<LiveChartPoint> = (0..SAMPLES)
            .map(|b| {
                let t = t0 + (b as f64 / (SAMPLES - 1) as f64) * span_t;
                let val = ch.sample_at(t).unwrap_or(0.0);
                LiveChartPoint {
                    label: format!("{t:.1}ms"),
                    value: (val * 100.0).round() / 100.0,
                }
            })
            .collect();
        let ch_chart = LineChart::new(pts)
            .x(|p: &LiveChartPoint| SharedString::from(p.label.clone()))
            .y(|p: &LiveChartPoint| p.value)
            .stroke(rgb(ch_col))
            .tick_margin(4);
        traces = traces.child(
            h_flex()
                .h(px(58.0))
                .gap_2()
                .items_center()
                .child(
                    v_flex()
                        .w(px(64.0))
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(ch_col))
                                .child(format!("{} ({})", ch.id, ch.unit)),
                        )
                        .child(div().text_xs().text_color(muted).child(ch.label.clone())),
                )
                .child(div().flex_1().h_full().child(ch_chart)),
        );
    }

    let mut cursor_strip = h_flex().w_full().min_w_0().flex_wrap().gap_2().items_center().justify_between();
    if let Some(m) = scope.measure_cursors() {
        let freq_txt = m
            .freq_hz
            .map(|f| format!("{f:.2} Hz"))
            .unwrap_or_else(|| "∞ Hz".into());
        let mut left = h_flex()
            .gap_2()
            .items_center()
            .child(badge(
                format!("C1={:.1}ms · C2={:.1}ms", m.t1_ms, m.t2_ms),
                0x3b2e13,
                0xf0b429,
            ))
            .child(badge(
                format!("Δt={:.2}ms · {freq_txt}", m.dt_ms),
                0x163a2a,
                0x3fb950,
            ));
        for d in &m.channels {
            left = left.child(badge(
                format!(
                    "{}: {:.1}→{:.1}{} ({:+.2})",
                    d.channel_id, d.v1, d.v2, d.unit, d.delta_v
                ),
                0x222222,
                0xb8b8b8,
            ));
        }
        cursor_strip = cursor_strip.child(left);
    }

    let ctrl_bg = if is_dark { 0x1c1c1c } else { 0xe6e4dc };
    let mut scope_ctrls = h_flex().flex_shrink_0().flex_wrap().gap_1().items_center();
    let ctrl_specs: &[(&str, &str, &str)] = &[
        ("scope-ctrl-zin", "放大", "scope-zoom-in"),
        ("scope-ctrl-zout", "缩小", "scope-zoom-out"),
        ("scope-ctrl-panl", "◀", "scope-pan-left"),
        ("scope-ctrl-panr", "▶", "scope-pan-right"),
        ("scope-ctrl-c1n", "C1▶", "scope-c1-next"),
        ("scope-ctrl-c2p", "C2◀", "scope-c2-prev"),
        ("scope-ctrl-c2n", "C2▶", "scope-c2-next"),
        ("scope-ctrl-rst", "重置", "scope-reset"),
    ];
    for (el_id, label, act_id) in ctrl_specs {
        let act_owned = (*act_id).to_string();
        let on_act_btn = on_trigger_action.clone();
        let mut btn = h_flex()
            .id(SharedString::from(*el_id))
            .px_2()
            .py(px(2.0))
            .rounded_sm()
            .cursor_pointer()
            .bg(rgb(ctrl_bg))
            .text_xs()
            .text_color(fg)
            .child(*label);
        if let Some(cb) = on_act_btn {
            btn = btn.on_click(move |_, window, cx| {
                cb(act_owned.clone(), window, cx);
            });
        }
        scope_ctrls = scope_ctrls.child(btn);
    }
    cursor_strip = cursor_strip.child(scope_ctrls);

    v_flex()
        .p_2()
        .gap_2()
        .rounded_sm()
        .border_1()
        .border_color(border_col)
        .bg(rgb(row_bg))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(section_title(
                    format!("{} · {:.1}–{:.1}ms", scope.title, t0, t1),
                    muted,
                ))
                .child(legend),
        )
        .child(traces)
        .child(cursor_strip)
}

fn render_hex_disasm_link_panel(
    link: &crate::domain_views::HexDisasmLinkView,
    is_dark: bool,
    border_col: Hsla,
    row_bg: u32,
    muted: Hsla,
    fg: Hsla,
    on_trigger_action: Option<ActionTriggerCallback>,
) -> impl IntoElement {
    let pane_bg = if is_dark { 0x141414 } else { 0xf5f4ef };
    let active_bg = if is_dark { 0x222222 } else { 0xeae8e0 };
    let active = link.active_entry();

    let mut sec_col = v_flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .p_2()
        .gap_1()
        .rounded_sm()
        .border_1()
        .border_color(border_col)
        .bg(rgb(pane_bg))
        .child(section_title(
            format!("段与符号 ({}", link.entries.len()),
            muted,
        ));
    for (row_idx, entry) in link.entries.iter().take(6).enumerate() {
        let is_active = active.is_some_and(|a| a.file_offset == entry.file_offset);
        let target_off = entry.file_offset;
        let on_act_row = on_trigger_action.clone();
        let mut row_el = h_flex()
            .id(SharedString::from(format!("link-sec-row-{row_idx}")))
            .px_2()
            .py(px(2.0))
            .justify_between()
            .rounded_sm()
            .cursor_pointer()
            .bg(rgb(if is_active { active_bg } else { pane_bg }))
            .gap_2()
            .min_w_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_weight(if is_active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(fg)
                    .child(format!("{} · {}", entry.section_name, entry.symbol_name)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("0x{:06X}", entry.file_offset)),
            );
        if let Some(cb) = on_act_row {
            row_el = row_el.on_click(move |_, window, cx| {
                cb(format!("jump-offset:{target_off}"), window, cx);
            });
        }
        sec_col = sec_col.child(row_el);
    }

    let (hex_vaddr, hex_bytes, disasm_txt, entropy_val) = match active {
        Some(e) => (
            format!("vaddr 0x{:08X} · off 0x{:08X}", e.vaddr, e.file_offset),
            e.hex_preview.clone(),
            e.disasm_preview.clone(),
            e.entropy,
        ),
        None => (
            "no active offset".into(),
            "--".into(),
            "(none)".into(),
            0.0,
        ),
    };

    let hex_col = v_flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .p_2()
        .gap_1()
        .rounded_sm()
        .border_1()
        .border_color(border_col)
        .bg(rgb(pane_bg))
        .child(section_title("十六进制与虚拟地址", muted))
        .child(div().text_xs().text_color(muted).child(hex_vaddr))
        .child(
            div()
                .p_2()
                .rounded_sm()
                .bg(rgb(if is_dark { 0x1c1c1c } else { 0xe6e4dc }))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .child(hex_bytes),
        );

    let (ent_bg, ent_fg, ent_tag) = if entropy_val >= 7.2 {
        (0x4c1d24, 0xf85149, "PACKED/ENC")
    } else if entropy_val >= 5.5 {
        (0x3b2e13, 0xe3b341, "CODE")
    } else {
        (0x163a2a, 0x3fb950, "DATA")
    };
    let bar_pct = ((entropy_val / 8.0).clamp(0.05, 1.0) * 100.0) as f32;

    let disasm_col = v_flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .p_2()
        .gap_1()
        .rounded_sm()
        .border_1()
        .border_color(border_col)
        .bg(rgb(pane_bg))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(section_title("反汇编与信息熵", muted))
                .child(badge(format!("H={entropy_val:.2} · {ent_tag}"), ent_bg, ent_fg)),
        )
        .child(
            div()
                .p_2()
                .rounded_sm()
                .bg(rgb(if is_dark { 0x1c1c1c } else { 0xe6e4dc }))
                .text_xs()
                .text_color(fg)
                .child(disasm_txt),
        )
        .child(
            div()
                .w_full()
                .h(px(5.0))
                .rounded_sm()
                .bg(rgb(if is_dark { 0x242424 } else { 0xd8d5cb }))
                .child(
                    div()
                        .w(px(bar_pct * 1.4))
                        .h(px(5.0))
                        .rounded_sm()
                        .bg(rgb(ent_fg)),
                ),
        );

    v_flex()
        .p_2()
        .gap_2()
        .rounded_sm()
        .border_1()
        .border_color(border_col)
        .bg(rgb(row_bg))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(section_title(
                    format!("三栏联动分析 · {}", link.file_label),
                    muted,
                ))
                .child(div().min_w_0().max_w(px(360.0)).overflow_hidden().truncate().child(badge(link.summary_line(), if is_dark { 0x242424 } else { 0xe6e4dc }, if is_dark { 0xd4d4d4 } else { 0x171716 }))),
        )
        .child(h_flex().gap_2().w_full().min_w_0().overflow_hidden().child(sec_col).child(hex_col).child(disasm_col))
}
