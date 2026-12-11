//! Anti-corruption facade over `zed-industries/gpui` and `longbridge/gpui-kit`.
//!
//! Application crates should never depend on raw `gpui` directly. Instead, they
//! depend on `nexa-sdk` (which re-exports this crate), insulating business code
//! from pre-1.0 GPUI breaking changes and allowing feature-based switching
//! between upstream GPUI (`gpui-host`) and GPUI Fast (`gpui-fast`).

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

/// Headless-testable view model driving the desktop shell (Sidebar, Dock, StatusBar, Palette).
pub struct ShellViewModel {
    pub title: String,
    pub archetype: AppArchetype,
    pub workspace: Arc<WorkspaceManager>,
    pub commands: Arc<CommandRegistry>,
    pub themes: Arc<ThemeRegistry>,
    pub palette: CommandPaletteState,
    pub status_items: Vec<StatusBarItem>,
    pub active_nav_item: String,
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
        let status_items = vec![
            StatusBarItem {
                id: "archetype".into(),
                label: archetype.as_str().into(),
                align_right: false,
            },
            StatusBarItem {
                id: "perspective".into(),
                label: perspective.name.clone(),
                align_right: false,
            },
            StatusBarItem {
                id: "theme".into(),
                label: themes.active().name,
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
            active_nav_item,
        }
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

    pub fn set_status_item(&mut self, item: StatusBarItem) {
        if let Some(existing) = self.status_items.iter_mut().find(|i| i.id == item.id) {
            *existing = item;
        } else {
            self.status_items.push(item);
        }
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
            width_px: 1440.0,
            height_px: 900.0,
        }
    }
}

/// Launches the real GPU-accelerated desktop window using `gpui-kit` v0.13.0.
#[cfg(feature = "gpui-host")]
pub fn launch_desktop_host(config: HostLaunchConfig) -> anyhow::Result<()> {
    extern crate gpui_kit as gpui;
    use gpui_kit::assets::Assets;
    use gpui_kit::component::button::Button;
    use gpui_kit::component::label::Label;
    use gpui_kit::component::sidebar::{
        Sidebar, SidebarCollapsible, SidebarHeader, SidebarMenu, SidebarMenuItem,
    };
    use gpui_kit::component::{ActiveTheme, IconName, *};
    use gpui_kit::*;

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
                    SidebarMenuItem::new(id.clone())
                        .icon(IconName::LayoutDashboard)
                        .active(self.vm.active_nav_item == *id)
                })
                .collect();

            let sidebar = Sidebar::new("nexa-sidebar")
                .collapsible(SidebarCollapsible::Icon)
                .collapsed(collapsed)
                .header(SidebarHeader::new().child(Label::new(self.vm.title.clone())))
                .child(SidebarMenu::new().children(nav_items));

            let main_content = div()
                .v_flex()
                .flex_1()
                .size_full()
                .p_4()
                .gap_3()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(Label::new(format!(
                            "{} — {}",
                            self.vm.title, perspective.name
                        )))
                        .child(
                            Button::new("toggle-sidebar")
                                .small()
                                .label(if collapsed {
                                    "Show Sidebar"
                                } else {
                                    "Hide Sidebar"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.toggle_sidebar();
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().border)
                        .p_4()
                        .child(Label::new(format!(
                            "Archetype: {} | Commands: {} | Theme: {}",
                            self.vm.archetype.as_str(),
                            self.vm.commands.list_all().len(),
                            self.vm.themes.active().name
                        ))),
                );

            v_flex()
                .size_full()
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground)
                .child(h_flex().flex_1().size_full().child(sidebar).child(main_content))
        }
    }

    gpui_kit::application()
        .with_assets(Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let vm = ShellViewModel::new(
                config.title.clone(),
                config.archetype,
                Arc::clone(&config.workspace),
                Arc::clone(&config.commands),
                Arc::clone(&config.themes),
            );
            gpui_kit::open_window(WindowOptions::default(), cx, move |_, cx| {
                cx.new(|_| NexaShellRoot { vm })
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
        "[nexa-gpui:headless] Booted `{}` | archetype={} | perspective={} | sidebar={} | bg=#{:06x} | status_items={} | viewport={}x{}",
        vm.title,
        vm.archetype.as_str(),
        config.perspective.name,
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
    fn shell_view_model_drives_palette_and_sidebar() {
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

        vm.open_command_palette();
        assert!(vm.palette.open);
        vm.palette.set_query("save", &vm.commands);
        assert_eq!(vm.palette.matches.len(), 1);
        let result = vm.palette.execute_selected(&vm.commands).unwrap().unwrap();
        assert_eq!(result["saved"], true);
        assert!(!vm.palette.open);
    }
}
