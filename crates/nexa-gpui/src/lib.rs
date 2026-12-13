//! Anti-corruption facade over `zed-industries/gpui` and `longbridge/gpui-kit`.
//!
//! Application crates should never depend on raw `gpui` directly. Instead, they
//! depend on `nexa-sdk` (which re-exports this crate), insulating business code
//! from pre-1.0 GPUI breaking changes and allowing feature-based switching
//! between upstream GPUI (`gpui-host`) and GPUI Fast (`gpui-fast`).

pub mod a11y;
pub mod waveform;
pub use waveform::{EnvelopeBucket, SamplePoint, TriggerEdge, downsample_lttb, downsample_minmax_envelope, find_edge_trigger};
pub mod inspector;
pub mod notifications;
pub use inspector::{ContextualInspectorModel, InspectorField, InspectorFieldKind, InspectorSection, SelectionTarget, build_contextual_inspector};
pub use notifications::{NotificationCenter, StatusBarJobCapsule, ToastNotification, ToastSeverity};
pub mod ux_audit;
pub use ux_audit::{FocusVisibilityCheck, NativeFeelSpec, UxAuditFinding, UxAuditReport, UxFindingSeverity, audit_focus_not_obscured, audit_native_feel};
pub mod chrome;
pub mod sandbox;
pub use chrome::{BootstrapError, BootstrapGuard, ChromeHitRegion, DisplayServer, FrameBudgetProfiler, FrameBudgetReport, FrameSample, WindowChromeSpec};
pub use sandbox::{ExtensionCapability, ExtensionGrant, ExtensionSandbox, SandboxAuditEvent};
pub mod icons;
pub use a11y::{A11yNode, A11yPreferences, A11yRole, A11yViolation, FocusRing, audit_a11y_tree};
pub mod live_data;
pub mod webview;
pub use icons::{IconAsset, IconRegistry};
pub use webview::{WebViewBackendKind, WebViewHost, WebViewOverlayCoordinator, WebViewPolicy};
pub mod verify;
pub use live_data::{LiveActionHandler, LiveActionSpec, LiveChartPoint, LiveDataRow, LiveShellData, LiveSortField, VirtualWindowSlice};
pub use verify::{LayoutAudit, LayoutViolation, ParityReport, PixelParityOracle, PngArtifactInfo, RgbaFrame, UiRect, VerifyError, audit_theme_contrast, relative_luminance, verify_png_artifact, wcag_contrast_ratio};

#[cfg(feature = "gpui-host")]
mod archetypes;

use std::sync::Arc;

use nexa_command::{CommandRegistry, CommandSpec};
use nexa_core::AppArchetype;
use nexa_theme::{Density, ThemeRegistry, ThemeTokens};
use nexa_workspace::{WorkspaceManager, WorkspacePerspective};
use serde_json::json;

#[cfg(feature = "gpui-host")]
pub use gpui_kit;

/// Parsed RGB values derived from `nexa_theme::ThemeTokens` for GPU rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeColorPalette {
    pub background: u32,
    pub foreground: u32,
    pub primary: u32,
    pub muted: u32,
    pub border: u32,
}

impl ThemeColorPalette {
    pub fn from_tokens(tokens: &ThemeTokens) -> Self {
        Self {
            background: parse_hex_rgb(&tokens.background).unwrap_or(0x0f1117),
            foreground: parse_hex_rgb(&tokens.foreground).unwrap_or(0xe6edf3),
            primary: parse_hex_rgb(&tokens.primary).unwrap_or(0x3b82f6),
            muted: parse_hex_rgb(&tokens.muted).unwrap_or(0x1c212b),
            border: parse_hex_rgb(&tokens.border).unwrap_or(0x2b3240),
        }
    }
}

pub fn parse_hex_rgb(hex: &str) -> Option<u32> {
    let trimmed = hex.trim().trim_start_matches('#');
    if trimmed.len() == 6 {
        u32::from_str_radix(trimmed, 16).ok()
    } else if trimmed.len() == 8 {
        u32::from_str_radix(&trimmed[..6], 16).ok()
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusBarItem {
    pub id: String,
    pub label: String,
    pub align_right: bool,
}

/// An open workspace tab rendered by the interactive `TabBar`.
/// Pending destructive MCP tool call awaiting explicit user consent in the desktop shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingMcpApproval {
    pub server_id: String,
    pub tool_name: String,
    pub summary: String,
    pub ttl_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceTab {
    pub id: String,
    pub title: String,
    pub dirty: bool,
}

/// Interactive state machine for the global Command Palette (Cmd/Ctrl+K).
#[derive(Debug, Clone, Default)]
pub struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub matches: Vec<CommandSpec>,
    pub selected_index: usize,
}

impl CommandPaletteState {
    pub fn open_with(&mut self, commands: &CommandRegistry) {
        self.open = true;
        self.query.clear();
        self.matches = commands.search_palette("");
        self.selected_index = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.matches.clear();
        self.selected_index = 0;
    }

    pub fn set_query(&mut self, query: impl Into<String>, commands: &CommandRegistry) {
        self.query = query.into();
        self.matches = commands.search_palette(&self.query);
        self.selected_index = 0;
    }

    pub fn select_next(&mut self) {
        if !self.matches.is_empty() {
            self.selected_index = (self.selected_index + 1) % self.matches.len();
        }
    }

    pub fn select_prev(&mut self) {
        if !self.matches.is_empty() {
            self.selected_index = if self.selected_index == 0 {
                self.matches.len() - 1
            } else {
                self.selected_index - 1
            };
        }
    }

    pub fn execute_selected(
        &mut self,
        commands: &CommandRegistry,
    ) -> anyhow::Result<Option<serde_json::Value>> {
        let Some(spec) = self.matches.get(self.selected_index).cloned() else {
            return Ok(None);
        };
        let result = commands.execute(&spec.id, &json!({}))?;
        self.close();
        Ok(Some(result))
    }
}

/// Headless-testable view model driving the desktop shell (Sidebar, Resizable Dock, TabBar, StatusBar, Palette).
pub struct ShellViewModel {
    pub title: String,
    pub archetype: AppArchetype,
    pub workspace: Arc<WorkspaceManager>,
    pub commands: Arc<CommandRegistry>,
    pub themes: Arc<ThemeRegistry>,
    pub palette: CommandPaletteState,
    pub status_items: Vec<StatusBarItem>,
    pub open_tabs: Vec<WorkspaceTab>,
    pub active_tab_index: usize,
    pub active_nav_item: String,
    pub show_inspector: bool,
    pub show_bottom_drawer: bool,
    pub is_dark: bool,
    pub pending_mcp_approval: Option<PendingMcpApproval>,
    pub last_approval_decision: Option<bool>,
    pub toast_message: Option<String>,
    pub live_data: Option<Arc<std::sync::RwLock<LiveShellData>>>,
    pub live_action_handler: Option<LiveActionHandler>,
}

impl ShellViewModel {
    pub fn new(
        title: impl Into<String>,
        archetype: AppArchetype,
        workspace: Arc<WorkspaceManager>,
        commands: Arc<CommandRegistry>,
        themes: Arc<ThemeRegistry>,
    ) -> Self {
        let perspective = workspace.active_perspective();
        let active_nav_item = perspective
            .left_dock
            .first()
            .cloned()
            .unwrap_or_else(|| "home".into());
        let is_dark = !matches!(archetype, AppArchetype::EnterpriseApp);
        let engine_label = if cfg!(feature = "gpui-fast") {
            "Engine: GPUI-Fast"
        } else if cfg!(feature = "gpui-host") {
            "Engine: GPUI-Kit"
        } else {
            "Engine: Headless"
        };

        let open_tabs = default_tabs_for_archetype(archetype);

        let status_items = vec![
            StatusBarItem {
                id: "archetype".into(),
                label: format!("Archetype: {}", archetype.as_str()),
                align_right: false,
            },
            StatusBarItem {
                id: "perspective".into(),
                label: format!("Perspective: {}", perspective.name),
                align_right: false,
            },
            StatusBarItem {
                id: "engine".into(),
                label: engine_label.into(),
                align_right: false,
            },
            StatusBarItem {
                id: "commands".into(),
                label: format!("{} Commands", commands.list_all().len()),
                align_right: true,
            },
            StatusBarItem {
                id: "theme".into(),
                label: if is_dark {
                    "Nexa Dark".into()
                } else {
                    "Nexa Light".into()
                },
                align_right: true,
            },
            StatusBarItem {
                id: "density".into(),
                label: match themes.density() {
                    Density::Compact => "Compact".into(),
                    Density::Comfortable => "Comfortable".into(),
                },
                align_right: true,
            },
        ];

        Self {
            title: title.into(),
            archetype,
            workspace,
            commands,
            themes,
            palette: CommandPaletteState::default(),
            status_items,
            open_tabs,
            active_tab_index: 0,
            active_nav_item,
            show_inspector: true,
            show_bottom_drawer: true,
            is_dark,
            pending_mcp_approval: None,
            last_approval_decision: None,
            toast_message: None,
            live_data: None,
            live_action_handler: None,
        }
    }

    pub fn open_tab(&mut self, id: impl Into<String>, title: impl Into<String>) {
        let id = id.into();
        if let Some(pos) = self.open_tabs.iter().position(|t| t.id == id) {
            self.active_tab_index = pos;
            return;
        }
        self.open_tabs.push(WorkspaceTab {
            id,
            title: title.into(),
            dirty: false,
        });
        self.active_tab_index = self.open_tabs.len() - 1;
    }

    pub fn select_tab(&mut self, index: usize) {
        if index < self.open_tabs.len() {
            self.active_tab_index = index;
        }
    }

    pub fn close_tab(&mut self, index: usize) {
        if index < self.open_tabs.len() && self.open_tabs.len() > 1 {
            self.open_tabs.remove(index);
            if self.active_tab_index >= self.open_tabs.len() {
                self.active_tab_index = self.open_tabs.len() - 1;
            }
        }
    }

    pub fn request_mcp_approval(&mut self, req: PendingMcpApproval) {
        self.pending_mcp_approval = Some(req);
        self.last_approval_decision = None;
    }

    pub fn resolve_mcp_approval(&mut self, approved: bool) -> Option<PendingMcpApproval> {
        self.last_approval_decision = Some(approved);
        self.pending_mcp_approval.take()
    }

    pub fn toggle_sidebar(&mut self) -> bool {
        self.workspace.toggle_sidebar()
    }

    pub fn sidebar_visible(&self) -> bool {
        self.workspace.active_perspective().show_sidebar
    }

    pub fn open_command_palette(&mut self) {
        self.palette.open_with(&self.commands);
    }

    pub fn color_palette(&self) -> ThemeColorPalette {
        ThemeColorPalette::from_tokens(&self.themes.active())
    }

    pub fn trigger_live_action(&mut self, action_id: &str) -> Result<String, String> {
        let Some(ref ld) = self.live_data else {
            return Err("no live data bound".into());
        };
        let Some(ref handler) = self.live_action_handler else {
            return Err("no live action handler bound".into());
        };
        let mut guard = ld.write().map_err(|_| "live data lock poisoned".to_string())?;
        let res = handler(action_id, &mut guard);
        match &res {
            Ok(msg) => {
                self.toast_message = Some(msg.clone());
                guard.bottom_log_lines.push(format!("[action:{action_id}] {msg}"));
            }
            Err(err) => {
                self.toast_message = Some(format!("Blocked: {err}"));
                guard.bottom_log_lines.push(format!("[action:{action_id}][ERR] {err}"));
            }
        }
        res
    }

    pub fn select_live_row(&mut self, idx: usize) {
        if let Some(ref ld) = self.live_data {
            if let Ok(mut guard) = ld.write() {
                if idx < guard.rows.len() {
                    guard.selected_row = Some(idx);
                }
            }
        }
    }

    pub fn set_status_item(&mut self, item: StatusBarItem) {
        if let Some(existing) = self.status_items.iter_mut().find(|i| i.id == item.id) {
            *existing = item;
        } else {
            self.status_items.push(item);
        }
    }
}

fn default_tabs_for_archetype(archetype: AppArchetype) -> Vec<WorkspaceTab> {
    match archetype {
        AppArchetype::Workbench => vec![
            WorkspaceTab { id: "lib.rs".into(), title: "crates/nexa-core/src/lib.rs".into(), dirty: true },
            WorkspaceTab { id: "workspace.rs".into(), title: "crates/nexa-workspace/src/lib.rs".into(), dirty: false },
            WorkspaceTab { id: "sync.rs".into(), title: "crates/nexa-storage/src/sync.rs".into(), dirty: false },
        ],
        AppArchetype::Dashboard => vec![
            WorkspaceTab { id: "overview".into(), title: "Live Telemetry".into(), dirty: false },
            WorkspaceTab { id: "alerts".into(), title: "Anomaly Alerts".into(), dirty: false },
        ],
        AppArchetype::AiWorkspace => vec![
            WorkspaceTab { id: "agent".into(), title: "MCP Agent Thread".into(), dirty: false },
            WorkspaceTab { id: "tools".into(), title: "Connected MCP Tools".into(), dirty: false },
        ],
        AppArchetype::HardwareConsole => vec![
            WorkspaceTab { id: "dlt645".into(), title: "COM4 · DL/T645-2007 Live".into(), dirty: false },
            WorkspaceTab { id: "registers".into(), title: "Calibration Registers".into(), dirty: true },
            WorkspaceTab { id: "mcp-diag".into(), title: "MCP Diagnostics & Sync".into(), dirty: false },
        ],
        AppArchetype::EnterpriseApp => vec![
            WorkspaceTab { id: "approvals".into(), title: "PO Approvals Queue".into(), dirty: false },
            WorkspaceTab { id: "audit".into(), title: "Compliance Audit Log".into(), dirty: false },
        ],
    }
}

/// Describes the initial window and host configuration for a Nexa desktop app.
#[derive(Clone)]
pub struct HostLaunchConfig {
    pub title: String,
    pub archetype: AppArchetype,
    pub perspective: WorkspacePerspective,
    pub workspace: Arc<WorkspaceManager>,
    pub commands: Arc<CommandRegistry>,
    pub themes: Arc<ThemeRegistry>,
    pub width_px: f32,
    pub height_px: f32,
    pub live_data: Option<Arc<std::sync::RwLock<LiveShellData>>>,
    pub live_action_handler: Option<LiveActionHandler>,
}

impl HostLaunchConfig {
    pub fn new(
        title: impl Into<String>,
        archetype: AppArchetype,
        workspace: Arc<WorkspaceManager>,
        commands: Arc<CommandRegistry>,
        themes: Arc<ThemeRegistry>,
    ) -> Self {
        let perspective = workspace.active_perspective();
        Self {
            title: title.into(),
            archetype,
            perspective,
            workspace,
            commands,
            themes,
            width_px: 1280.0,
            height_px: 800.0,
            live_data: None,
            live_action_handler: None,
        }
    }
}

/// Launches the real GPU-accelerated desktop window using `gpui-kit` v0.13.0,
/// complete with native OS menus, draggable `h_resizable` split panes, and `TabBar`.
#[cfg(feature = "gpui-host")]
pub fn launch_desktop_host(config: HostLaunchConfig) -> anyhow::Result<()> {
    extern crate gpui_kit as gpui;
    use gpui_kit::assets::Assets;
    use gpui_kit::component::button::{Button, ButtonVariants};
    use gpui_kit::prelude::FluentBuilder;
    use gpui_kit::component::label::Label;
    use gpui_kit::component::resizable::{h_resizable, resizable_panel};
    use gpui_kit::component::sidebar::{
        Sidebar, SidebarCollapsible, SidebarHeader, SidebarMenu, SidebarMenuItem,
    };
    use gpui_kit::component::tab::{Tab, TabBar};
    use gpui_kit::component::{ActiveTheme, IconName, Theme, ThemeMode, *};
    use gpui_kit::*;

    gpui_kit::actions!(nexa_shell, [QuitApp, OpenCommandPalette, ToggleSidebarAction]);

    struct NexaShellRoot {
        vm: ShellViewModel,
    }

    impl Render for NexaShellRoot {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let perspective = self.vm.workspace.active_perspective();
            let collapsed = !perspective.show_sidebar;
            let nav_items: Vec<SidebarMenuItem> = perspective
                .left_dock
                .iter()
                .map(|id| {
                    let nav_id = id.clone();
                    SidebarMenuItem::new(id.clone())
                        .icon(IconName::LayoutDashboard)
                        .active(self.vm.active_nav_item == *id)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.vm.active_nav_item = nav_id.clone();
                            cx.notify();
                        }))
                })
                .collect();

            let sidebar = Sidebar::new("nexa-sidebar")
                .w_full()
                .collapsible(SidebarCollapsible::Icon)
                .collapsed(collapsed)
                .header(
                    SidebarHeader::new().child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_sm()
                            .truncate()
                            .child(self.vm.title.clone()),
                    ),
                )
                .child(SidebarMenu::new().children(nav_items));

            let topbar = h_flex()
                .px_4()
                .py_2()
                .justify_between()
                .items_center()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_sm()
                                .child(format!("{} — {}", self.vm.title, perspective.name)),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("cmd-palette")
                                .small()
                                .label("⌘K Palette")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.vm.palette.open {
                                        this.vm.palette.close();
                                    } else {
                                        this.vm.open_command_palette();
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("toggle-inspector")
                                .small()
                                .label("Inspector")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.show_inspector = !this.vm.show_inspector;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("toggle-theme")
                                .small()
                                .label(if self.vm.is_dark { "Light" } else { "Dark" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.is_dark = !this.vm.is_dark;
                                    let mode = if this.vm.is_dark {
                                        ThemeMode::Dark
                                    } else {
                                        ThemeMode::Light
                                    };
                                    Theme::change(mode, None, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("toggle-sidebar")
                                .small()
                                .label(if collapsed { "Sidebar +" } else { "Sidebar −" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.toggle_sidebar();
                                    cx.notify();
                                })),
                        ),
                );

            let tab_bar = TabBar::new("nexa-workspace-tabs")
                .underline()
                .selected_index(self.vm.active_tab_index)
                .on_click(cx.listener(|this, idx: &usize, _, cx| {
                    this.vm.select_tab(*idx);
                    cx.notify();
                }))
                .children(self.vm.open_tabs.iter().map(|tab| {
                    let label = if tab.dirty {
                        format!("{} •", tab.title)
                    } else {
                        tab.title.clone()
                    };
                    Tab::new().label(label)
                }));

            let live_snapshot = self
                .vm
                .live_data
                .as_ref()
                .and_then(|ld| ld.read().ok().map(|g| g.clone()));
            let live_actions = live_snapshot
                .as_ref()
                .map(|d| d.actions.clone())
                .unwrap_or_default();
            let toast_banner = self.vm.toast_message.clone();
            let body = archetypes::render_archetype_body(
                self.vm.archetype,
                live_snapshot.as_ref(),
                self.vm.active_tab_index,
                self.vm.is_dark,
                self.vm.show_inspector,
                self.vm.show_bottom_drawer,
                cx,
            );

            let left_status = self
                .vm
                .status_items
                .iter()
                .filter(|s| !s.align_right)
                .map(|s| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(s.label.clone())
                });
            let right_status = self
                .vm
                .status_items
                .iter()
                .filter(|s| s.align_right)
                .map(|s| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(s.label.clone())
                });

            let status_bar = h_flex()
                .px_4()
                .py_1()
                .justify_between()
                .items_center()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(h_flex().gap_4().children(left_status))
                .child(h_flex().gap_4().children(right_status));

            let main_column = v_flex()
                .flex_1()
                .size_full()
                .child(topbar)
                .child(
                    h_flex()
                        .px_3()
                        .py_1()
                        .justify_between()
                        .items_center()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(tab_bar)
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .children(live_actions.into_iter().map(|act| {
                                    let action_id = act.id.clone();
                                    let mut btn = Button::new(SharedString::from(format!("live-act-{}", act.id)))
                                        .small()
                                        .label(act.label);
                                    if act.primary {
                                        btn = btn.primary();
                                    }
                                    btn.on_click(cx.listener(move |this, _, _, cx| {
                                        let _ = this.vm.trigger_live_action(&action_id);
                                        cx.notify();
                                    }))
                                })),
                        ),
                )
                .when_some(toast_banner, |this, msg| {
                    this.child(
                        div()
                            .px_4()
                            .py_1()
                            .text_xs()
                            .bg(cx.theme().secondary)
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(msg),
                    )
                })
                .child(div().flex_1().p_3().flex().flex_col().child(body))
                .child(status_bar);

            let workspace_split = if collapsed {
                h_flex().flex_1().size_full().child(sidebar).child(main_column).into_any_element()
            } else {
                h_resizable("nexa-shell-split")
                    .child(
                        resizable_panel()
                            .size(px(256.0))
                            .size_range(px(200.0)..px(380.0))
                            .child(div().size_full().overflow_hidden().child(sidebar)),
                    )
                    .child(resizable_panel().child(div().size_full().overflow_hidden().child(main_column)))
                    .into_any_element()
            };

            let mut root = v_flex()
                .relative()
                .size_full()
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground)
                .on_action(cx.listener(|this, _: &OpenCommandPalette, _, cx| {
                    this.vm.open_command_palette();
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &ToggleSidebarAction, _, cx| {
                    this.vm.toggle_sidebar();
                    cx.notify();
                }))
                .child(workspace_split);

            if self.vm.palette.open {
                let matches = self.vm.palette.matches.clone();
                let palette_modal = div()
                    .absolute()
                    .top(px(56.0))
                    .left(px(320.0))
                    .w(px(540.0))
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().popover)
                    .p_3()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(Label::new("Command Palette"))
                                    .child(Button::new("close-palette").small().label("Esc").on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.vm.palette.close();
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .children(matches.into_iter().take(6).map(|spec| {
                                h_flex()
                                    .px_2()
                                    .py_1()
                                    .justify_between()
                                    .rounded_sm()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .child(Label::new(format!("{} — {}", spec.category, spec.title)))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(spec.default_keystroke.unwrap_or_default()),
                                    )
                            })),
                    );
                root = root.child(palette_modal);
            }

            if let Some(req) = self.vm.pending_mcp_approval.clone() {
                let approval_modal = div()
                    .absolute()
                    .top(px(96.0))
                    .left(px(360.0))
                    .w(px(460.0))
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().popover)
                    .p_4()
                    .child(
                        v_flex()
                            .gap_3()
                            .child(Label::new(format!(
                                "MCP Approval Required: {}/{}",
                                req.server_id, req.tool_name
                            )))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{} (Max TTL: {}ms)", req.summary, req.ttl_ms)),
                            )
                            .child(
                                h_flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(Button::new("mcp-deny").small().label("Deny").on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.vm.resolve_mcp_approval(false);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(
                                        Button::new("mcp-approve")
                                            .small()
                                            .primary()
                                            .label("Approve")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.vm.resolve_mcp_approval(true);
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    );
                root = root.child(approval_modal);
            }

            root
        }
    }

    let initial_dark = !matches!(config.archetype, AppArchetype::EnterpriseApp);
    let app_title = config.title.clone();

    gpui_kit::application()
        .with_assets(Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.on_action(|_: &QuitApp, cx| cx.quit());
            cx.set_menus(vec![
                Menu {
                    name: app_title.clone().into(),
                    disabled: false,
                    items: vec![MenuItem::action("Quit", QuitApp)],
                },
                Menu {
                    name: "View".into(),
                    disabled: false,
                    items: vec![
                        MenuItem::action("Command Palette", OpenCommandPalette),
                        MenuItem::action("Toggle Sidebar", ToggleSidebarAction),
                    ],
                },
            ]);
            Theme::change(
                if initial_dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                },
                None,
                cx,
            );
            let vm = ShellViewModel::new(
                config.title.clone(),
                config.archetype,
                Arc::clone(&config.workspace),
                Arc::clone(&config.commands),
                Arc::clone(&config.themes),
            );
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some(config.title.clone().into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |_, cx| cx.new(|_| NexaShellRoot { vm }))
                .detach_and_log_err(cx);
        });
    Ok(())
}

/// Headless fallback used in CI and terminal verification when `gpui-host` is not enabled.
#[cfg(not(feature = "gpui-host"))]
pub fn launch_desktop_host(config: HostLaunchConfig) -> anyhow::Result<()> {
    let vm = ShellViewModel::new(
        config.title,
        config.archetype,
        config.workspace,
        config.commands,
        config.themes,
    );
    let palette = vm.color_palette();
    println!(
        "[nexa-gpui:headless] Booted `{}` | archetype={} | perspective={} | tabs={} | sidebar={} | bg=#{:06x} | status_items={} | viewport={}x{}",
        vm.title,
        vm.archetype.as_str(),
        config.perspective.name,
        vm.open_tabs.len(),
        vm.sidebar_visible(),
        palette.background,
        vm.status_items.len(),
        config.width_px,
        config.height_px
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_palette_parses_hex_colors() {
        let dark = ThemeTokens::default_dark();
        let palette = ThemeColorPalette::from_tokens(&dark);
        assert_eq!(palette.background, 0x0f1117);
        assert_eq!(palette.primary, 0x3b82f6);
    }

    #[test]
    fn shell_view_model_drives_palette_tabs_and_sidebar() {
        let ws = Arc::new(WorkspaceManager::with_default_archetype(
            AppArchetype::Workbench,
        ));
        let cmds = Arc::new(CommandRegistry::new());
        let themes = Arc::new(ThemeRegistry::new());

        cmds.register(
            CommandSpec {
                id: "file.save".into(),
                title: "Save File".into(),
                category: "File".into(),
                default_keystroke: Some("cmd-s".into()),
                when: None,
            },
            |_| Ok(json!({ "saved": true })),
        );

        let mut vm = ShellViewModel::new("Test App", AppArchetype::Workbench, ws, cmds, themes);
        assert!(vm.sidebar_visible());
        assert!(!vm.toggle_sidebar());
        assert!(!vm.sidebar_visible());

        assert_eq!(vm.open_tabs.len(), 3);
        vm.open_tab("readme", "README.md");
        assert_eq!(vm.open_tabs.len(), 4);
        assert_eq!(vm.active_tab_index, 3);
        vm.close_tab(3);
        assert_eq!(vm.open_tabs.len(), 3);
        assert_eq!(vm.active_tab_index, 2);

        vm.open_command_palette();
        assert!(vm.palette.open);
        vm.palette.set_query("save", &vm.commands);
        assert_eq!(vm.palette.matches.len(), 1);
        let result = vm.palette.execute_selected(&vm.commands).unwrap().unwrap();
        assert_eq!(result["saved"], true);
        assert!(!vm.palette.open);
    }
}
