//! Unified SDK crate for building PC desktop applications on Nexa.

pub use nexa_command as command;
pub use nexa_core as core;
pub use nexa_gpui as gpui_host;
pub use nexa_os as os;
pub use nexa_plugin as plugin;
pub use nexa_runtime as runtime;
pub use nexa_settings as settings;
pub use nexa_theme as theme;
pub use nexa_workspace as workspace;

use std::sync::Arc;

use nexa_command::{CommandRegistry, CommandSpec};
use nexa_core::{AppArchetype, KernelContext, PlatformModule};
use nexa_gpui::HostLaunchConfig;
use nexa_os::{default_secret_store, SecretStore};
use nexa_plugin::MultiPluginManager;
use nexa_runtime::BackgroundRuntime;
use nexa_settings::{SettingSchema, SettingsStore};
use nexa_theme::{Density, I18nRegistry, ThemeRegistry};
use nexa_workspace::{PanelRegistry, WorkspaceManager};
use serde_json::json;

/// Builder that assembles the Nexa microkernel, default services, and domain modules.
pub struct NexaAppBuilder {
    app_id: String,
    app_name: String,
    archetype: AppArchetype,
    modules: Vec<Box<dyn PlatformModule>>,
}

impl NexaAppBuilder {
    pub fn new(
        app_id: impl Into<String>,
        app_name: impl Into<String>,
        archetype: AppArchetype,
    ) -> Self {
        Self {
            app_id: app_id.into(),
            app_name: app_name.into(),
            archetype,
            modules: Vec::new(),
        }
    }

    pub fn with_module<M: PlatformModule>(mut self, module: M) -> Self {
        self.modules.push(Box::new(module));
        self
    }

    pub fn build(self) -> anyhow::Result<NexaApp> {
        let ctx = KernelContext::new(self.app_id, self.app_name, self.archetype);

        let commands = Arc::new(CommandRegistry::new());
        let settings = Arc::new(SettingsStore::new());
        let panels = Arc::new(PanelRegistry::new());
        let workspace = Arc::new(WorkspaceManager::with_default_archetype(self.archetype));
        let themes = Arc::new(ThemeRegistry::new());
        let i18n = Arc::new(I18nRegistry::default());
        let plugins = Arc::new(MultiPluginManager::new());
        let runtime = Arc::new(BackgroundRuntime::new());
        let secrets = default_secret_store();

        if matches!(
            self.archetype,
            AppArchetype::Dashboard | AppArchetype::HardwareConsole
        ) {
            themes.set_density(Density::Compact);
        }

        // Register baseline platform settings & commands.
        settings.register_schema(SettingSchema {
            key: "appearance.theme".into(),
            title: "Color Theme".into(),
            description: "Active semantic theme name".into(),
            category: "Appearance".into(),
            default_value: json!("Nexa Dark"),
        });

        commands.register(
            CommandSpec {
                id: "nexa.palette.open".into(),
                title: "Open Command Palette".into(),
                category: "Platform".into(),
                default_keystroke: Some("cmd-k".into()),
                when: None,
            },
            |_| Ok(json!({ "opened": true })),
        );

        let ws_for_toggle = Arc::clone(&workspace);
        commands.register(
            CommandSpec {
                id: "nexa.workspace.toggle_sidebar".into(),
                title: "Toggle Sidebar".into(),
                category: "View".into(),
                default_keystroke: Some("cmd-b".into()),
                when: None,
            },
            move |_| {
                let visible = ws_for_toggle.toggle_sidebar();
                Ok(json!({ "show_sidebar": visible }))
            },
        );

        ctx.services.register_arc(Arc::clone(&commands));
        ctx.services.register_arc(Arc::clone(&settings));
        ctx.services.register_arc(Arc::clone(&panels));
        ctx.services.register_arc(Arc::clone(&workspace));
        ctx.services.register_arc(Arc::clone(&themes));
        ctx.services.register_arc(Arc::clone(&i18n));
        ctx.services.register_arc(Arc::clone(&plugins));
        ctx.services.register_arc(Arc::clone(&runtime));
        ctx.services.register(Arc::clone(&secrets));

        for module in &self.modules {
            module.register_services(&ctx)?;
        }
        for module in &self.modules {
            module.on_startup(&ctx)?;
        }

        Ok(NexaApp {
            ctx,
            commands,
            settings,
            panels,
            workspace,
            themes,
            i18n,
            plugins,
            runtime,
            secrets,
            modules: self.modules,
        })
    }
}

pub struct NexaApp {
    pub ctx: KernelContext,
    pub commands: Arc<CommandRegistry>,
    pub settings: Arc<SettingsStore>,
    pub panels: Arc<PanelRegistry>,
    pub workspace: Arc<WorkspaceManager>,
    pub themes: Arc<ThemeRegistry>,
    pub i18n: Arc<I18nRegistry>,
    pub plugins: Arc<MultiPluginManager>,
    pub runtime: Arc<BackgroundRuntime>,
    pub secrets: Arc<dyn SecretStore>,
    modules: Vec<Box<dyn PlatformModule>>,
}

impl NexaApp {
    pub fn run(self) -> anyhow::Result<()> {
        let launch_cfg = HostLaunchConfig::new(
            &self.ctx.app_name,
            self.ctx.archetype,
            Arc::clone(&self.workspace),
            Arc::clone(&self.commands),
            Arc::clone(&self.themes),
        );
        nexa_gpui::launch_desktop_host(launch_cfg)?;
        for module in self.modules.iter().rev() {
            module.on_shutdown(&self.ctx)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyModule;
    impl PlatformModule for DummyModule {
        fn id(&self) -> &'static str {
            "dummy"
        }
    }

    #[test]
    fn builder_wires_all_kernel_services() {
        let app = NexaAppBuilder::new("com.nexa.test", "Test Terminal", AppArchetype::Dashboard)
            .with_module(DummyModule)
            .build()
            .unwrap();
        assert_eq!(app.themes.density(), Density::Compact);
        assert!(app.commands.resolve_keystroke("cmd-k").is_some());
        assert_eq!(app.settings.get("appearance.theme"), Some(json!("Nexa Dark")));
        app.secrets.set_secret("nexa", "api", "ok").unwrap();
        assert_eq!(app.secrets.get_secret("nexa", "api").unwrap(), "ok");
        let toggled = app
            .commands
            .execute("nexa.workspace.toggle_sidebar", &json!({}))
            .unwrap();
        assert_eq!(toggled["show_sidebar"], true);
    }
}
