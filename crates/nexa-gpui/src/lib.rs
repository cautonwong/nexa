//! Anti-corruption facade over `zed-industries/gpui` and `longbridge/gpui-kit`.
//!
//! Application crates should never depend on raw `gpui` directly. Instead, they
//! depend on `nexa-sdk` (which re-exports this crate), insulating business code
//! from pre-1.0 GPUI breaking changes and allowing feature-based switching
//! between upstream GPUI (`gpui-host`) and GPUI Fast (`gpui-fast`).

pub mod a11y;
pub mod runtime_guards;
pub use runtime_guards::{AtlasMemoryAction, AtlasMemoryBudget, EditableTextA11yState, ScrollAxis, ScrollDelta, TextSelectionRange, decode_clipboard_uri_list, encode_clipboard_uri_list, evaluate_atlas_memory_budget, isolate_nested_scroll_delta};
pub use nexa_view_model::domain_views;
pub mod mcp_apps;
pub use mcp_apps::{MCP_APP_UI_MIME, McpAppUiResource, build_binary_3pane_mcp_app, build_oscilloscope_mcp_app};
pub use domain_views::{
    ChannelCursorDelta, CursorMeasurement, HexDisasmLinkView, LinkedSectionEntry,
    MultiChannelOscilloscope, OscilloscopeChannel, OscilloscopeCursor,
    export_shareable_html_report,
};
pub use nexa_view_model::waveform;
pub use waveform::{EnvelopeBucket, SamplePoint, TriggerEdge, downsample_lttb, downsample_minmax_envelope, find_edge_trigger};
pub use nexa_view_model::inspector;
pub use nexa_view_model::notifications;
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
pub use nexa_view_model::live_data;
pub mod webview;
pub use icons::{IconAsset, IconRegistry};
pub use webview::{WebViewBackendKind, WebViewHost, WebViewOverlayCoordinator, WebViewPolicy};
pub mod verify;
pub use live_data::{LiveActionHandler, LiveActionSpec, LiveChartPoint, LiveDataRow, LiveShellData, LiveSortField, VirtualWindowSlice};
pub use verify::{LayoutAudit, LayoutViolation, ParityReport, PixelParityOracle, PngArtifactInfo, RgbaFrame, UiRect, VerifyError, WindowControlHitboxAudit, audit_dark_light_contrast_pair, audit_theme_contrast, audit_window_control_hitboxes, relative_luminance, verify_png_artifact, wcag_contrast_ratio};

#[cfg(feature = "gpui-host")]
mod archetypes;
#[cfg(feature = "gpui-host")]
mod custom_root;
#[cfg(feature = "gpui-host")]
mod views;
#[cfg(feature = "gpui-host")]
mod mail_view;
#[cfg(feature = "gpui-host")]
pub use custom_root::{CustomRootBuilder, CustomRootView};

use std::sync::Arc;

use nexa_command::{CommandRegistry, CommandSpec, FrecencyPaletteRanker};
use nexa_core::AppArchetype;
use nexa_theme::{ThemeRegistry, ThemeTokens};
use nexa_workspace::{WorkspaceManager, WorkspacePerspective, WorkspacePresetManager};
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
            background: parse_hex_rgb(&tokens.background).unwrap_or(0x141414),
            foreground: parse_hex_rgb(&tokens.foreground).unwrap_or(0xe8e8e8),
            primary: parse_hex_rgb(&tokens.primary).unwrap_or(0xe8e8e8),
            muted: parse_hex_rgb(&tokens.muted).unwrap_or(0x1c1c1c),
            border: parse_hex_rgb(&tokens.border).unwrap_or(0x2c2c2c),
        }
    }
}

pub fn parse_hex_rgb(hex: &str) -> Option<u32> {
    let trimmed = hex.trim().trim_start_matches('#');
    if !trimmed.is_ascii() { return None; }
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
    pub show_dev_tools: bool,
    pub show_more_actions: bool,
    pub show_bottom_drawer: bool,
    pub is_dark: bool,
    pub pending_mcp_approval: Option<PendingMcpApproval>,
    pub last_approval_decision: Option<bool>,
    pub toast_message: Option<String>,
    pub live_data: Option<Arc<std::sync::RwLock<LiveShellData>>>,
    pub live_action_handler: Option<LiveActionHandler>,
    pub notifications: NotificationCenter,
    pub presets: WorkspacePresetManager,
    pub frecency: FrecencyPaletteRanker,
    pub frame_profiler: FrameBudgetProfiler,
    pub clock_ms: u64,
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
        let is_dark = true;
        let engine_label = if cfg!(feature = "gpui-fast") {
            "Engine: GPUI-Fast"
        } else if cfg!(feature = "gpui-host") {
            "Engine: GPUI-Kit"
        } else {
            "Engine: Headless"
        };

        let _ = engine_label;
        let _ = perspective;
        let open_tabs = default_tabs_for_archetype(archetype);
        if workspace.active_perspective().show_sidebar {
            workspace.toggle_sidebar();
        }

        let status_items = vec![
            StatusBarItem {
                id: "cmd-hint".into(),
                label: "⌘K 命令面板".into(),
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
            show_dev_tools: false,
            show_more_actions: false,
            show_bottom_drawer: false,
            is_dark,
            pending_mcp_approval: None,
            last_approval_decision: None,
            toast_message: None,
            live_data: None,
            live_action_handler: None,
            notifications: NotificationCenter::new(4),
            presets: WorkspacePresetManager::with_builtin_presets(),
            frecency: FrecencyPaletteRanker::default(),
            frame_profiler: FrameBudgetProfiler::new(120),
            clock_ms: 1_000,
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
            if index < self.active_tab_index { self.active_tab_index -= 1; }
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

    pub fn attach_live_binding(
        &mut self,
        live_data: Option<Arc<std::sync::RwLock<LiveShellData>>>,
        live_action_handler: Option<LiveActionHandler>,
    ) {
        if let Some(ref ld) = live_data {
            if let Ok(guard) = ld.read() {
                if !guard.tab_titles.is_empty() {
                    self.open_tabs = guard
                        .tab_titles
                        .iter()
                        .enumerate()
                        .map(|(i, t)| WorkspaceTab {
                            id: format!("live-tab-{i}"),
                            title: t.clone(),
                            dirty: false,
                        })
                        .collect();
                    self.active_tab_index = 0;
                }
                if let Some(ref job) = guard.active_job {
                    self.notifications.upsert_job_capsule(job.clone());
                }
            }
        }
        self.live_data = live_data;
        self.live_action_handler = live_action_handler;
    }

    pub fn apply_workspace_preset(&mut self, preset_id: &str) -> bool {
        if self.presets.switch_to(preset_id).is_ok() {
            let name = self.presets.current().name.clone();
            match preset_id {
                "stress-test" => {
                    self.show_inspector = true;
                    self.show_bottom_drawer = false;
                }
                "packet-capture" => {
                    self.show_inspector = false;
                    self.show_bottom_drawer = true;
                }
                _ => {
                    self.show_inspector = true;
                    self.show_bottom_drawer = true;
                }
            }
            self.clock_ms = self.clock_ms.saturating_add(500);
            self.notifications.push_toast(
                ToastSeverity::Info,
                format!("Workspace preset switched -> {name}"),
                None,
                self.clock_ms,
                None,
            );
            self.set_status_item(StatusBarItem {
                id: "perspective".into(),
                label: format!("Preset: {name}"),
                align_right: false,
            });
            true
        } else {
            false
        }
    }

    pub fn reset_workspace_preset(&mut self) {
        let cur_id = self.presets.current().id.clone();
        let _ = self.presets.reset_to_builtin(&cur_id);
        self.show_inspector = true;
        self.show_bottom_drawer = true;
        self.clock_ms = self.clock_ms.saturating_add(500);
        self.notifications.push_toast(
            ToastSeverity::Info,
            format!("Reset workspace preset `{cur_id}` to built-in default"),
            None,
            self.clock_ms,
            None,
        );
    }

    pub fn trigger_live_action(&mut self, action_id: &str) -> Result<String, String> {
        let Some(ref ld) = self.live_data else {
            return Err("no live data bound".into());
        };
        let Some(ref handler) = self.live_action_handler else {
            return Err("no live action handler bound".into());
        };
        self.clock_ms = self.clock_ms.saturating_add(250);
        self.notifications.tick(self.clock_ms);
        self.frecency.record_execution(action_id, self.clock_ms, false);

        let (res, undo_action, job_capsule, pending_approval, updated_tabs) = {
            let mut guard = ld.write().map_err(|_| "live data lock poisoned".to_string())?;
            guard.undo_action_id = None;
            let res = handler(action_id, &mut guard);
            match &res {
                Ok(msg) if !action_id.starts_with("select-row:") => guard.bottom_log_lines.push(format!("[action:{action_id}] {msg}")),
                Err(err) => guard.bottom_log_lines.push(format!("[action:{action_id}][ERR] {err}")),
                _ => {}
            }
            if guard.bottom_log_lines.len() > 500 {
                let excess = guard.bottom_log_lines.len() - 500;
                guard.bottom_log_lines.drain(..excess);
            }
            (res, guard.undo_action_id.take(), guard.active_job.clone(), guard.pending_approval_prompt.take(), guard.tab_titles.clone())
        };
        if !updated_tabs.is_empty() {
            let active_marker = updated_tabs.iter().position(|t| t.starts_with('●'));
            self.open_tabs = updated_tabs.into_iter().enumerate().map(|(i, title)| WorkspaceTab { id: format!("live-tab-{i}"), title, dirty: false }).collect();
            self.active_tab_index = active_marker.unwrap_or_else(|| self.active_tab_index.min(self.open_tabs.len().saturating_sub(1)));
        }

        if let Some(job) = job_capsule {
            self.notifications.upsert_job_capsule(job);
        }
        if let Some((server_id, tool_name, summary, ttl_ms)) = pending_approval {
            self.request_mcp_approval(PendingMcpApproval {
                server_id,
                tool_name,
                summary,
                ttl_ms,
            });
        }

        match &res {
            Ok(msg) => {
                if !action_id.starts_with("select-row:") {
                    self.toast_message = Some(msg.clone());
                    let sev = if msg.contains("ALARM") || msg.contains("SPIKE") {
                        ToastSeverity::Warning
                    } else {
                        ToastSeverity::Success
                    };
                    self.notifications
                        .push_toast(sev, msg.clone(), undo_action, self.clock_ms, None);
                }
            }
            Err(err) => {
                self.toast_message = Some(format!("Blocked: {err}"));
                self.notifications.push_toast(
                    ToastSeverity::Error,
                    format!("Action `{action_id}` failed: {err}"),
                    None,
                    self.clock_ms,
                    None,
                );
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
    /// Optional app-owned root view. When set, the host skips `LiveShellData` entirely
    /// and renders this view as the whole window content.
    #[cfg(feature = "gpui-host")]
    pub custom_root: Option<CustomRootView>,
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
            #[cfg(feature = "gpui-host")]
            custom_root: None,
        }
    }

    #[cfg(feature = "gpui-host")]
    pub fn with_custom_root(mut self, root: CustomRootView) -> Self {
        self.custom_root = Some(root);
        self
    }
}

/// Launches the real GPU-accelerated desktop window using `gpui-kit` v1.0.0,
/// complete with native OS menus, draggable `h_resizable` split panes, and `TabBar`.
#[cfg(feature = "gpui-host")]
pub fn launch_desktop_host(config: HostLaunchConfig) -> anyhow::Result<()> {
    extern crate gpui_kit as gpui;
    use std::rc::Rc;

    if let Some(custom_root) = config.custom_root.clone() {
        let app_title = config.title.clone();
        gpui_kit::application()
            .with_assets(gpui_kit::assets::Assets)
            .run(move |cx| {
                gpui_kit::init(cx);
                Theme::change(ThemeMode::Dark, None, cx);
                let options = WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some(app_title.clone().into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                let root = custom_root.clone();
                gpui_kit::open_window(options, cx, move |window, cx| {
                    let view = root.build(window, cx);
                    cx.new(|_| custom_root::CustomRootHost { view })
                })
                .detach_and_log_err(cx);
            });
        return Ok(());
    }
    use std::time::Instant;

    use std::time::Duration;

    use gpui_kit::assets::Assets;
    use gpui_kit::component::button::{Button, ButtonVariants};
    use gpui_kit::component::input::{Input, InputEvent, InputState};
    use gpui_kit::component::label::Label;
    use gpui_kit::component::resizable::{h_resizable, resizable_panel};
    use gpui_kit::component::sidebar::{
        Sidebar, SidebarCollapsible, SidebarHeader, SidebarMenu, SidebarMenuItem,
    };
    use gpui_kit::component::tab::{Tab, TabBar};
    use gpui_kit::component::{ActiveTheme, IconName, Theme, ThemeMode, *};
    use gpui_kit::prelude::FluentBuilder;
    use gpui_kit::*;

    gpui_kit::actions!(nexa_shell, [QuitApp, OpenCommandPalette, ToggleSidebarAction]);

    struct NexaShellRoot {
        vm: ShellViewModel,
        filter_input: Entity<InputState>,
        connection_input: Entity<InputState>,
        palette_input: Entity<InputState>,
        mail_compose_inputs: mail_view::MailComposeInputs,
        auto_poll_running: bool,
        auto_poll_task: Option<Task<()>>,
        _subscriptions: Vec<Subscription>,
    }

    impl NexaShellRoot {
        fn new(vm: ShellViewModel, window: &mut Window, cx: &mut Context<Self>) -> Self {
            let initial_target = vm
                .live_data
                .as_ref()
                .and_then(|ld| ld.read().ok().map(|g| g.connection_target.clone()))
                .unwrap_or_else(|| "loopback".into());

            let filter_input = cx.new(|cx| {
                InputState::new(window, cx).placeholder("搜索编号、名称或状态…")
            });
            let connection_input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("loopback | tcp://host:502 | serial:///dev/ttyUSB0@2400:E")
                    .default_value(initial_target)
            });
            let palette_input = cx.new(|cx| {
                InputState::new(window, cx).placeholder("Type command or live action (Enter to run)...")
            });
            let mail_to_input = cx.new(|cx| InputState::new(window, cx).placeholder("recipient@example.com"));
            let mail_subject_input = cx.new(|cx| InputState::new(window, cx).placeholder("Message subject..."));
            let mail_body_input = cx.new(|cx| InputState::new(window, cx).placeholder("Write your message (zero WebView, zero telemetry)..."));
            let mail_compose_inputs = mail_view::MailComposeInputs {
                to: mail_to_input.clone(),
                subject: mail_subject_input.clone(),
                body: mail_body_input.clone(),
            };

            let sub_filter = cx.subscribe_in(&filter_input, window, |this, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    let q = state.read(cx).value().to_string();
                    if let Some(ref ld) = this.vm.live_data {
                        if let Ok(mut guard) = ld.write() {
                            guard.filter_query = q;
                        }
                    }
                    cx.notify();
                }
            });

            let sub_conn = cx.subscribe_in(&connection_input, window, |this, state, event: &InputEvent, _window, cx| {
                let target = state.read(cx).value().to_string();
                match event {
                    InputEvent::Change => {
                        if let Some(ref ld) = this.vm.live_data {
                            if let Ok(mut guard) = ld.write() {
                                guard.connection_target = target;
                            }
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        if let Some(ref ld) = this.vm.live_data {
                            if let Ok(mut guard) = ld.write() {
                                guard.connection_target = target;
                            }
                        }
                        let poll_id = this
                            .vm
                            .live_data
                            .as_ref()
                            .and_then(|ld| ld.read().ok().and_then(|g| g.auto_poll_action_id.clone()))
                            .unwrap_or_else(|| "poll-modbus-tcp".into());
                        let _ = this.vm.trigger_live_action(&poll_id);
                        cx.notify();
                    }
                    _ => {}
                }
            });

            let sub_palette = cx.subscribe_in(&palette_input, window, |this, state, event: &InputEvent, _window, cx| {
                let q = state.read(cx).value().to_string();
                match event {
                    InputEvent::Change => {
                        this.vm.palette.set_query(q, &this.vm.commands);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        let live_actions = this
                            .vm
                            .live_data
                            .as_ref()
                            .and_then(|ld| ld.read().ok().map(|g| g.actions.clone()))
                            .unwrap_or_default();
                        let mut specs: Vec<CommandSpec> = live_actions
                            .iter()
                            .map(|a| CommandSpec {
                                id: format!("live:{}", a.id),
                                title: a.label.clone(),
                                category: "Live Action".into(),
                                default_keystroke: None,
                                when: None,
                            })
                            .collect();
                        specs.extend(this.vm.commands.list_all());
                        let ranked = this.vm.frecency.rank(
                            &specs,
                            &q,
                            Some(this.vm.archetype.as_str()),
                            this.vm.clock_ms,
                        );
                        if let Some(top) = ranked.first() {
                            let cmd_id = top.command.id.clone();
                            if let Some(live_id) = cmd_id.strip_prefix("live:") {
                                let _ = this.vm.trigger_live_action(live_id);
                            } else {
                                let _ = this.vm.commands.execute(&cmd_id, &json!({}));
                                this.vm.clock_ms = this.vm.clock_ms.saturating_add(100);
                                this.vm.frecency.record_execution(&cmd_id, this.vm.clock_ms, false);
                            }
                            this.vm.palette.close();
                            cx.notify();
                        }
                    }
                    _ => {}
                }
            });

            let sub_mail_to = cx.subscribe_in(&mail_to_input, window, |this, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if let Some(ref ld) = this.vm.live_data {
                        if let Ok(mut guard) = ld.write() {
                            if let Some(ref mut suite) = guard.mail_suite {
                                if let Some(ref mut draft) = suite.composer {
                                    draft.to = val;
                                }
                            }
                        }
                    }
                }
            });
            let sub_mail_subj = cx.subscribe_in(&mail_subject_input, window, |this, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if let Some(ref ld) = this.vm.live_data {
                        if let Ok(mut guard) = ld.write() {
                            if let Some(ref mut suite) = guard.mail_suite {
                                if let Some(ref mut draft) = suite.composer {
                                    draft.subject = val;
                                }
                            }
                        }
                    }
                }
            });
            let sub_mail_body = cx.subscribe_in(&mail_body_input, window, |this, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if let Some(ref ld) = this.vm.live_data {
                        if let Ok(mut guard) = ld.write() {
                            if let Some(ref mut suite) = guard.mail_suite {
                                if let Some(ref mut draft) = suite.composer {
                                    draft.body = val;
                                }
                            }
                        }
                    }
                }
            });

            Self {
                vm,
                filter_input,
                connection_input,
                palette_input,
                mail_compose_inputs,
                auto_poll_running: false,
                auto_poll_task: None,
                _subscriptions: vec![
                    sub_filter,
                    sub_conn,
                    sub_palette,
                    sub_mail_to,
                    sub_mail_subj,
                    sub_mail_body,
                ],
            }
        }

        fn toggle_auto_poll(&mut self, cx: &mut Context<Self>) {
            if self.auto_poll_running {
                self.auto_poll_running = false;
                self.auto_poll_task = None;
                self.vm.clock_ms = self.vm.clock_ms.saturating_add(100);
                self.vm.notifications.push_toast(
                    ToastSeverity::Info,
                    "Continuous background auto-polling paused",
                    None,
                    self.vm.clock_ms,
                    None,
                );
                cx.notify();
                return;
            }

            self.auto_poll_running = true;
            let poll_action = self
                .vm
                .live_data
                .as_ref()
                .and_then(|ld| ld.read().ok().and_then(|g| g.auto_poll_action_id.clone()))
                .unwrap_or_else(|| "poll-modbus-tcp".into());

            self.vm.clock_ms = self.vm.clock_ms.saturating_add(100);
            self.vm.notifications.push_toast(
                ToastSeverity::Success,
                "Continuous non-blocking auto-poll started (1.0s interval)",
                None,
                self.vm.clock_ms,
                None,
            );

            self.auto_poll_task = Some(cx.spawn(async move |weak, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(1000)).await;
                    let keep_going = weak
                        .update(cx, |this, cx| {
                            if !this.auto_poll_running {
                                return false;
                            }
                            let _ = this.vm.trigger_live_action(&poll_action);
                            this.vm.notifications.tick(this.vm.clock_ms);
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        break;
                    }
                }
            }));
            cx.notify();
        }
    }

    impl Render for NexaShellRoot {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let frame_start = Instant::now();
            self.vm.notifications.tick(self.vm.clock_ms);
            let perspective = self.vm.workspace.active_perspective();
            let collapsed = !perspective.show_sidebar;
            let active_preset_id = self.vm.presets.current().id.clone();

            let live_snapshot = self
                .vm
                .live_data
                .as_ref()
                .and_then(|ld| ld.read().ok().map(|g| g.clone()));
            let live_actions = live_snapshot
                .as_ref()
                .map(|d| d.actions.clone())
                .unwrap_or_default();

            let live_tabs = live_snapshot
                .as_ref()
                .map(|s| s.tab_titles.as_slice())
                .filter(|t| !t.is_empty());
            let nav_items: Vec<SidebarMenuItem> = if let Some(titles) = live_tabs {
                titles
                    .iter()
                    .enumerate()
                    .map(|(idx, title)| {
                        SidebarMenuItem::new(title.clone())
                            .icon(IconName::LayoutDashboard)
                            .active(self.vm.active_tab_index == idx)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.vm.select_tab(idx);
                                cx.notify();
                            }))
                    })
                    .collect()
            } else {
                perspective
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
                    .collect()
            };

            let sidebar = Sidebar::new("nexa-sidebar")
                .w_full()
                .collapsible(SidebarCollapsible::Icon)
                .collapsed(collapsed)
                .header(SidebarHeader::new().child(div().font_weight(FontWeight::SEMIBOLD).text_xs().text_color(cx.theme().muted_foreground).truncate().child("工作区")))
                .child(SidebarMenu::new().children(nav_items));

            let preset_buttons = [("meter-debug", "Meter Debug"), ("stress-test", "Stress"), ("packet-capture", "Capture")];
            let mut auto_poll_btn = Button::new("toggle-auto-poll").small().label(if self.auto_poll_running { "Auto-Poll: ON (1s)" } else { "Auto-Poll: OFF" });
            if self.auto_poll_running { auto_poll_btn = auto_poll_btn.primary(); }
            let mut dev_toggle_btn = Button::new("toggle-dev-tools").small().label(if self.vm.show_dev_tools { "Dev ON" } else { "⋯ Dev" });
            if self.vm.show_dev_tools { dev_toggle_btn = dev_toggle_btn.primary(); }

            let is_mail_hdr = live_snapshot.as_ref().and_then(|d| d.mail_suite.as_ref()).is_some();
            let _ = dev_toggle_btn;
            let topbar = h_flex().h(px(42.0)).px_4().justify_between().items_center()
                .bg(if self.vm.is_dark { rgb(0x111111) } else { rgb(0xfaf9f6) })
                .border_b_1().border_color(cx.theme().border)
                .child(
                    h_flex().gap_2().items_center().min_w_0()
                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(0xd97706)))
                        .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).text_sm().truncate().child(self.vm.title.clone()))
                )
                .child(
                    h_flex().gap(px(6.0)).flex_shrink_0().items_center()
                        .child(
                            h_flex()
                                .id("cmd-palette-trigger")
                                .px_3().py(px(4.0)).gap_2().items_center().rounded_md()
                                .border_1().border_color(cx.theme().border)
                                .bg(if self.vm.is_dark { rgb(0x181818) } else { rgb(0xf2f1ec) })
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.vm.palette.open { this.vm.palette.close(); } else { this.vm.open_command_palette(); }
                                    cx.notify();
                                }))
                                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("快速命令"))
                                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("⌘K"))
                        )
                        .child(Button::new("toggle-theme").small().label(if self.vm.is_dark { "浅色" } else { "深色" }).on_click(cx.listener(|this, _, _, cx| {
                            this.vm.is_dark = !this.vm.is_dark;
                            Theme::change(if this.vm.is_dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
                            cx.notify();
                        })))
                        .when(!is_mail_hdr, |this| {
                            this.child(Button::new("toggle-inspector").small().label(if self.vm.show_inspector { "隐藏详情" } else { "显示详情" }).on_click(cx.listener(|this, _, _, cx| {
                                this.vm.show_inspector = !this.vm.show_inspector;
                                cx.notify();
                            })))
                        })
                        .child(Button::new("toggle-sidebar").small().label(if collapsed { "展开侧栏" } else { "收起侧栏" }).on_click(cx.listener(move |this, _, _, cx| {
                            if is_mail_hdr {
                                let _ = this.vm.trigger_live_action("mail:toggle-layout");
                            } else {
                                this.vm.toggle_sidebar();
                            }
                            cx.notify();
                        }))),
                );

            let dev_drawer = h_flex().w_full().min_w_0().flex_wrap().px_3().py(px(4.0)).gap_2().items_center()
                .bg(if self.vm.is_dark { rgb(0x191919) } else { rgb(0xefeee8) })
                .border_b_1().border_color(cx.theme().border)
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Developer:"))
                .children(preset_buttons.into_iter().map(|(pid, label)| {
                    let pid_owned = pid.to_string();
                    let mut btn = Button::new(SharedString::from(format!("preset-{pid}"))).small().label(label);
                    if active_preset_id == pid { btn = btn.primary(); }
                    btn.on_click(cx.listener(move |this, _, _, cx| { this.vm.apply_workspace_preset(&pid_owned); cx.notify(); }))
                }))
                .child(Button::new("preset-reset").small().label("Reset").on_click(cx.listener(|this, _, _, cx| {
                    this.vm.reset_workspace_preset();
                    cx.notify();
                })))
                .child(auto_poll_btn.on_click(cx.listener(|this, _, _, cx| { this.toggle_auto_poll(cx); })))
                .child(Button::new("open-native-file").small().label("Open File...").on_click(cx.listener(|_this, _, _window, cx| {
                    let paths_rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Select capture / firmware / database file".into()) });
                    cx.spawn(async move |weak, cx| {
                        if let Ok(Ok(Some(paths))) = paths_rx.await {
                            if let Some(first) = paths.first() {
                                let path_str = first.display().to_string();
                                let _ = weak.update(cx, |this, cx| { let _ = this.vm.trigger_live_action(&format!("open-file:{path_str}")); cx.notify(); });
                            }
                        }
                    }).detach();
                })));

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


            let weak_entity = cx.entity().downgrade();
            let on_select_row: archetypes::RowSelectCallback =
                Rc::new(move |idx: usize, _window: &mut Window, cx: &mut App| {
                    let _ = weak_entity.update(cx, |this, cx| {
                        this.vm.select_live_row(idx);
                        let _ = this.vm.trigger_live_action(&format!("select-row:{idx}"));
                        cx.notify();
                    });
                });

            let weak_for_act = cx.entity().downgrade();
            let on_trigger_action: archetypes::ActionTriggerCallback =
                Rc::new(move |act_id: String, window: &mut Window, cx: &mut App| {
                    let _ = weak_for_act.update(cx, |this, cx| {
                        let _ = this.vm.trigger_live_action(&act_id);
                        if act_id == "mail:compose"
                            || act_id == "mail:reply"
                            || act_id == "mail:reply-all"
                            || act_id == "mail:forward"
                            || act_id.starts_with("mail:contact-mail:")
                        {
                            let draft_fields = this.vm.live_data.as_ref().and_then(|ld| {
                                ld.read().ok().and_then(|g| g.mail_suite.as_ref()?.composer.as_ref().map(|d| (d.to.clone(), d.subject.clone(), d.body.clone())))
                            });
                            if let Some((to, subj, body)) = draft_fields {
                                this.mail_compose_inputs.to.update(cx, |st, cx| st.set_value(to, window, cx));
                                this.mail_compose_inputs.subject.update(cx, |st, cx| st.set_value(subj, window, cx));
                                this.mail_compose_inputs.body.update(cx, |st, cx| st.set_value(body, window, cx));
                            }
                        }
                        cx.notify();
                    });
                });

            let body = if let Some(ref mail) = live_snapshot.as_ref().and_then(|d| d.mail_suite.as_ref()) {
                let filter_q = live_snapshot
                    .as_ref()
                    .map(|d| d.filter_query.as_str())
                    .unwrap_or("");
                let is_compose = mail.active_surface == nexa_view_model::MailSurface::Compose;
                let key_act = on_trigger_action.clone();
                div()
                    .flex_1()
                    .size_full()
                    .on_key_down(move |ev, window, cx| {
                        if is_compose || ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform {
                            return;
                        }
                        let mapped = match ev.keystroke.key.as_str() {
                            "down" | "j" => Some("mail:nav:next"),
                            "up" | "k" => Some("mail:nav:prev"),
                            "home" => Some("mail:nav:first"),
                            "end" => Some("mail:nav:last"),
                            "c" => Some("mail:compose"),
                            "r" => Some("mail:reply"),
                            "s" => Some("mail:star-selected"),
                            "u" => Some("mail:toggle-read-selected"),
                            "e" => Some("mail:archive-selected"),
                            "t" => Some("mail:toggle-threads"),
                            "m" => Some("mail:toggle-layout"),
                            "1" => Some("mail:surface:mail"),
                            "2" => Some("mail:surface:calendar"),
                            "3" => Some("mail:surface:contacts"),
                            "4" => Some("mail:surface:settings"),
                            _ => None,
                        };
                        if let Some(act) = mapped {
                            key_act(act.to_string(), window, cx);
                        }
                    })
                    .child(mail_view::render_mail_suite_view(
                        mail,
                        filter_q,
                        self.vm.is_dark,
                        Some(on_trigger_action),
                        Some(&self.mail_compose_inputs),
                        cx,
                    ))
                    .into_any_element()
            } else {
                archetypes::render_archetype_body(
                    self.vm.archetype,
                    live_snapshot.as_ref(),
                    self.vm.active_tab_index,
                    self.vm.is_dark,
                    self.vm.show_inspector,
                    self.vm.show_bottom_drawer,
                    self.vm.show_dev_tools,
                    Some(on_select_row),
                    Some(on_trigger_action),
                    cx,
                )
            };

            let build_us = (frame_start.elapsed().as_micros() as u64).max(50);
            self.vm.frame_profiler.record(FrameSample {
                build_us,
                layout_us: 120,
                paint_us: 180,
                total_subtrees: 16,
                cached_subtrees: 14,
            });
            let frame_report = self.vm.frame_profiler.report();
            let active_jobs: Vec<StatusBarJobCapsule> = self
                .vm
                .notifications
                .active_jobs()
                .into_iter()
                .cloned()
                .collect();

            let live_left_label = live_snapshot
                .as_ref()
                .map(|d| format!("● {} · {}", d.status_badge, d.header_subtitle))
                .unwrap_or_else(|| self.vm.title.clone());
            let left_status = std::iter::once(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(live_left_label),
            );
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
                .h(px(28.0))
                .px_4()
                .gap_6()
                .justify_between()
                .items_center()
                .bg(if self.vm.is_dark { rgb(0x101010) } else { rgb(0xefeee8) })
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .pr_6()
                        .gap_4()
                        .items_center()
                        .children(left_status)
                        .children(active_jobs.into_iter().map(|job| {
                            let pct = (job.progress_ratio.clamp(0.0, 1.0) * 100.0).round() as u32;
                            let eta = job
                                .eta_ms
                                .map(|ms| format!(" · ETA {:.1}s", ms as f64 / 1000.0))
                                .unwrap_or_default();
                            let bar_w = (job.progress_ratio.clamp(0.0, 1.0) * 56.0) as f32;
                            h_flex()
                                .min_w_0()
                                .max_w_full()
                                .overflow_hidden()
                                .px_2()
                                .py(px(2.0))
                                .gap_2()
                                .items_center()
                                .rounded_sm()
                                .bg(rgb(0x262626))
                                .child(
                                    div()
                                        .w(px(56.0))
                                        .h(px(6.0))
                                        .rounded_xs()
                                        .bg(rgb(0x141414))
                                        .child(
                                            div()
                                                .w(px(bar_w))
                                                .h_full()
                                                .rounded_xs()
                                                .bg(rgb(0xc8c8c8)),
                                        ),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(0xd4d4d4))
                                        .child(format!("{} {pct}%{eta}", job.label)),
                                )
                        })),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_3()
                        .items_center()
                        .when(self.vm.show_dev_tools, |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x22c55e))
                                    .child(format!(
                                        "Frame P95 {:.2}ms / 8.3ms (120Hz)",
                                        frame_report.p95_us as f64 / 1000.0
                                    )),
                            )
                        })
                        .children(right_status),
                );

            let is_mail_suite = live_snapshot.as_ref().and_then(|d| d.mail_suite.as_ref()).is_some();
            let show_target_input = self.vm.show_dev_tools
                || matches!(self.vm.archetype, nexa_core::AppArchetype::HardwareConsole | nexa_core::AppArchetype::Workbench);
            let max_inline = 5usize;
            let has_overflow = live_actions.len() > max_inline;
            let visible_count = if self.vm.show_more_actions || !has_overflow { live_actions.len() } else { max_inline };
            let overflow_count = live_actions.len().saturating_sub(max_inline);
            let mut primary_used = false;
            let command_bar = h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .px_4()
                .py_2()
                .gap_3()
                .justify_between()
                .items_center()
                .bg(if self.vm.is_dark { rgb(0x181818) } else { rgb(0xf5f4ef) })
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex().flex_wrap().gap(px(6.0)).items_center().min_w_0()
                        .children(live_actions.iter().take(visible_count).map(|act| {
                            let action_id = act.id.clone();
                            let mut btn = Button::new(SharedString::from(format!("live-act-{}", act.id))).small().label(act.label.clone());
                            if act.primary && !primary_used {
                                primary_used = true;
                                btn = btn.primary();
                            }
                            btn.on_click(cx.listener(move |this, _, _, cx| { let _ = this.vm.trigger_live_action(&action_id); cx.notify(); }))
                        }))
                        .when(has_overflow, |this| {
                            let label = if self.vm.show_more_actions { "收起 ▴".to_string() } else { format!("更多 (+{overflow_count}) ▾") };
                            this.child(
                                Button::new("toggle-more-actions").small().label(label)
                                    .on_click(cx.listener(|this, _, _, cx| { this.vm.show_more_actions = !this.vm.show_more_actions; cx.notify(); })),
                            )
                        }),
                )
                .child(
                    h_flex().gap_2().items_center().flex_shrink_0()
                        .when(show_target_input, |this| {
                            this.child(
                                h_flex().gap_1().items_center().w(px(200.0))
                                    .child(div().text_xs().flex_shrink_0().text_color(cx.theme().muted_foreground).child("目标"))
                                    .child(div().flex_1().min_w_0().child(Input::new(&self.connection_input).small())),
                            )
                        })
                        .child(
                            div().w(px(220.0)).child(Input::new(&self.filter_input).small()),
                        ),
                );
            let main_column = v_flex().flex_1().size_full()
                .bg(if self.vm.is_dark { rgb(0x141414) } else { rgb(0xfaf9f6) })
                .child(topbar)
                .when(self.vm.show_dev_tools, |this| this.child(dev_drawer))
                .when(collapsed && !is_mail_suite, |this| {
                    this.child(h_flex().w_full().min_w_0().px_4().py(px(4.0)).items_center().border_b_1().border_color(cx.theme().border).child(div().min_w_0().child(tab_bar)))
                })
                .when(!is_mail_suite, |this| this.child(command_bar))
                .child(div().flex_1().min_h_0().flex().flex_col().child(body))
                .child(status_bar);

            let workspace_split = if is_mail_suite {
                main_column.into_any_element()
            } else if collapsed {
                main_column.into_any_element()
            } else {
                h_resizable("nexa-shell-split")
                    .child(
                        resizable_panel()
                            .size(px(216.0))
                            .size_range(px(176.0)..px(320.0))
                            .child(div().size_full().overflow_hidden().bg(if self.vm.is_dark { rgb(0x111111) } else { rgb(0xf2f1ec) }).child(sidebar)),
                    )
                    .child(
                        resizable_panel()
                            .child(div().size_full().overflow_hidden().child(main_column)),
                    )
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

            // Interactive Frecency-Ranked Command Palette with live Input search
            if self.vm.palette.open {
                let mut palette_specs: Vec<CommandSpec> = live_actions
                    .iter()
                    .enumerate()
                    .map(|(idx, a)| CommandSpec {
                        id: format!("live:{}", a.id),
                        title: a.label.clone(),
                        category: "Live Action".into(),
                        default_keystroke: Some(format!("Alt+{}", idx + 1)),
                        when: None,
                    })
                    .collect();
                palette_specs.extend(self.vm.palette.matches.clone());
                let ranked = self.vm.frecency.rank(
                    &palette_specs,
                    &self.vm.palette.query,
                    Some(self.vm.archetype.as_str()),
                    self.vm.clock_ms,
                );

                let palette_modal = div()
                    .absolute()
                    .top(px(56.0))
                    .left(px(300.0))
                    .w(px(560.0))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(0xe8e8e8))
                    .bg(cx.theme().popover)
                    .p_3()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(Label::new("Command Palette · Frecency Ranked"))
                                    .child(
                                        Button::new("close-palette")
                                            .small()
                                            .label("Esc")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.vm.palette.close();
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(Input::new(&self.palette_input).small())
                            .children(ranked.into_iter().take(8).enumerate().map(|(i, item)| {
                                let cmd_id = item.command.id.clone();
                                let title = format!("{} — {}", item.command.category, item.command.title);
                                let key_hint = item
                                    .command
                                    .default_keystroke
                                    .clone()
                                    .unwrap_or_default();
                                h_flex()
                                    .id(SharedString::from(format!("pal-item-{i}")))
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .justify_between()
                                    .items_center()
                                    .rounded_sm()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(live_id) = cmd_id.strip_prefix("live:") {
                                            let _ = this.vm.trigger_live_action(live_id);
                                        } else {
                                            let _ = this.vm.commands.execute(&cmd_id, &json!({}));
                                            this.vm.clock_ms = this.vm.clock_ms.saturating_add(100);
                                            this.vm.frecency.record_execution(&cmd_id, this.vm.clock_ms, false);
                                        }
                                        this.vm.palette.close();
                                        cx.notify();
                                    }))
                                    .child(Label::new(title))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(key_hint),
                                    )
                            })),
                    );
                root = root.child(palette_modal);
            }

            // Blender-style Non-Blocking Toast Stack (bottom-right with Undo & Dismiss)
            let visible_toasts: Vec<ToastNotification> = self
                .vm
                .notifications
                .visible_toasts()
                .into_iter()
                .rev()
                .take(2)
                .cloned()
                .collect();
            if !visible_toasts.is_empty() {
                let toast_stack = v_flex()
                    .absolute()
                    .bottom(px(36.0))
                    .right(px(16.0))
                    .w(px(390.0))
                    .gap_2()
                    .children(visible_toasts.into_iter().map(|toast| {
                        let (border_hex, badge_hex, label) = match toast.severity {
                            ToastSeverity::Success => (0x238636, 0x1b4721, "OK"),
                            ToastSeverity::Warning => (0xf59e0b, 0x3b2e13, "WARN"),
                            ToastSeverity::Error => (0xf85149, 0x7f1d1d, "ERR"),
                            ToastSeverity::Info => (0xe8e8e8, 0x262626, "INFO"),
                        };
                        let toast_id = toast.id;
                        let has_undo = toast.undo_action_id.is_some();
                        h_flex()
                            .px_3()
                            .py_2()
                            .gap_2()
                            .justify_between()
                            .items_center()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border_hex))
                            .bg(cx.theme().popover)
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_1()
                                    .child(
                                        div()
                                            .px_1()
                                            .rounded_xs()
                                            .bg(rgb(badge_hex))
                                            .text_xs()
                                            .child(label),
                                    )
                                    .child(div().text_xs().child(toast.message)),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .when(has_undo, |this| {
                                        this.child(
                                            Button::new(SharedString::from(format!(
                                                "toast-undo-{toast_id}"
                                            )))
                                            .small()
                                            .primary()
                                            .label("Undo")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(undo_id) =
                                                    this.vm.notifications.trigger_undo(toast_id)
                                                {
                                                    let _ = this.vm.trigger_live_action(&undo_id);
                                                }
                                                cx.notify();
                                            })),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "toast-dismiss-{toast_id}"
                                        )))
                                        .small()
                                        .label("×")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.vm.notifications.dismiss_toast(toast_id);
                                            cx.notify();
                                        })),
                                    ),
                            )
                    }));
                root = root.child(toast_stack);
            }

            if let Some(req) = self.vm.pending_mcp_approval.clone() {
                let approval_modal = div()
                    .absolute()
                    .top(px(96.0))
                    .left(px(360.0))
                    .w(px(480.0))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(0xf59e0b))
                    .bg(cx.theme().popover)
                    .p_4()
                    .child(
                        v_flex()
                            .gap_3()
                            .child(Label::new(format!(
                                "MCP 2026-07-28 Approval Required: {}/{}",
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
                                            let _ = this.vm.trigger_live_action("mcp-denied");
                                            cx.notify();
                                        }),
                                    ))
                                    .child(
                                        Button::new("mcp-approve")
                                            .small()
                                            .primary()
                                            .label("Approve Write")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.vm.resolve_mcp_approval(true);
                                                let _ = this.vm.trigger_live_action("mcp-approved");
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

    let initial_dark = true;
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
            let mut vm = ShellViewModel::new(
                config.title.clone(),
                config.archetype,
                Arc::clone(&config.workspace),
                Arc::clone(&config.commands),
                Arc::clone(&config.themes),
            );
            vm.attach_live_binding(config.live_data.clone(), config.live_action_handler.clone());
            // Clean startup: no boilerplate ready toast.
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some(config.title.clone().into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| NexaShellRoot::new(vm, window, cx))
            })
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
        assert_eq!(palette.background, 0x141414);
        assert_eq!(palette.primary, 0xe8e8e8);
        assert_eq!(parse_hex_rgb("#你好"), None);
        assert_eq!(parse_hex_rgb("#你好ab"), None);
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
        assert!(!vm.sidebar_visible());
        assert!(vm.toggle_sidebar());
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
