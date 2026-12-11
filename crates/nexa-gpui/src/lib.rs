//! Anti-corruption facade over `zed-industries/gpui` and `longbridge/gpui-kit`.
//!
//! Application crates should never depend on raw `gpui` directly. Instead, they
//! depend on `nexa-sdk` (which re-exports this crate), insulating business code
//! from pre-1.0 GPUI breaking changes and allowing feature-based switching
//! between upstream GPUI (`gpui-host`) and GPUI Fast (`gpui-fast`).

use nexa_core::AppArchetype;
use nexa_workspace::WorkspacePerspective;

#[cfg(feature = "gpui-host")]
pub use gpui_kit;

/// Describes the initial window and host configuration for a Nexa desktop app.
#[derive(Debug, Clone)]
pub struct HostLaunchConfig {
    pub title: String,
    pub archetype: AppArchetype,
    pub perspective: WorkspacePerspective,
    pub width_px: f32,
    pub height_px: f32,
}

impl HostLaunchConfig {
    pub fn new(title: impl Into<String>, archetype: AppArchetype) -> Self {
        Self {
            title: title.into(),
            archetype,
            perspective: WorkspacePerspective::preset_for(archetype),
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
    use gpui_kit::component::label::Label;
    use gpui_kit::component::{ActiveTheme, *};
    use gpui_kit::*;

    struct NexaShellRoot {
        config: HostLaunchConfig,
    }

    impl Render for NexaShellRoot {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .v_flex()
                .size_full()
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground)
                .p_6()
                .gap_3()
                .child(Label::new(format!(
                    "{} ({})",
                    self.config.title,
                    self.config.archetype.as_str()
                )))
                .child(Label::new(format!(
                    "Active perspective: {}",
                    self.config.perspective.name
                )))
        }
    }

    gpui_kit::application()
        .with_assets(Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let cfg = config.clone();
            gpui_kit::open_window(WindowOptions::default(), cx, move |_, cx| {
                cx.new(|_| NexaShellRoot { config: cfg })
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

/// Headless fallback used in CI and terminal verification when `gpui-host` is not enabled.
#[cfg(not(feature = "gpui-host"))]
pub fn launch_desktop_host(config: HostLaunchConfig) -> anyhow::Result<()> {
    println!(
        "[nexa-gpui:headless] Booted `{}` | archetype={} | perspective={} | viewport={}x{}",
        config.title,
        config.archetype.as_str(),
        config.perspective.name,
        config.width_px,
        config.height_px
    );
    Ok(())
}
