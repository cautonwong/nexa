use nexa_sdk::command::{CommandRegistry, CommandSpec};
use nexa_sdk::core::{AppArchetype, KernelContext, PlatformModule};
use nexa_sdk::plugin::{Capability, MultiPluginManager, PluginManifest, PluginRuntimeKind};
use nexa_sdk::workspace::{DockPlacement, PanelDescriptor, PanelRegistry};
use nexa_sdk::NexaAppBuilder;
use serde_json::json;

struct SampleDomainModule;

impl PlatformModule for SampleDomainModule {
    fn id(&self) -> &'static str {
        "demo.domain"
    }

    fn on_startup(&self, ctx: &KernelContext) -> anyhow::Result<()> {
        let commands = ctx.services.require::<CommandRegistry>()?;
        commands.register(
            CommandSpec {
                id: "demo.inspect_workspace".into(),
                title: "Inspect Active Workspace".into(),
                category: "Demo".into(),
                default_keystroke: Some("cmd-shift-i".into()),
                when: None,
            },
            |_| Ok(json!({ "status": "healthy", "panels": 3 })),
        );

        let panels = ctx.services.require::<PanelRegistry>()?;
        panels.register(PanelDescriptor {
            id: "demo.telemetry".into(),
            title: "Live Telemetry".into(),
            icon: "activity".into(),
            default_placement: DockPlacement::Bottom,
            closable: true,
        });

        let plugins = ctx.services.require::<MultiPluginManager>()?;
        plugins.install(
            PluginManifest {
                id: "com.nexa.demo.js-inspector".into(),
                name: "JS Inspector Panel".into(),
                version: "0.1.0".into(),
                runtime: PluginRuntimeKind::GpuiShellJs,
                entrypoint: "plugins/inspector/index.js".into(),
                requested_capabilities: vec![Capability::DockPanelMount],
                contributed_panels: vec!["js-inspector".into()],
                contributed_commands: vec!["js-inspector.refresh".into()],
            },
            vec![Capability::DockPanelMount],
        )?;
        plugins.activate("com.nexa.demo.js-inspector")?;
        Ok(())
    }
}

fn main() -> anyhow::Result<()> {
    let app = NexaAppBuilder::new(
        "com.nexa.workbench-demo",
        "Nexa Workbench Demo",
        AppArchetype::Workbench,
    )
    .with_module(SampleDomainModule)
    .build()?;

    let inspect_result = app
        .commands
        .execute("demo.inspect_workspace", &json!({}))?;
    println!("[demo] command result: {inspect_result}");
    println!("[demo] registered panels: {}", app.panels.list().len());
    println!("[demo] active plugins: {}", app.plugins.list().len());

    app.run()
}
