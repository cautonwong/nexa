use nexa_sdk::core::{AppArchetype, KernelContext, PlatformModule};
use nexa_sdk::plugin::{Capability, MultiPluginManager, PluginManifest, PluginRuntimeKind};
use nexa_sdk::storage::DocumentStore;
use nexa_sdk::NexaAppBuilder;
use serde_json::json;

struct AgentSessionModule;

impl PlatformModule for AgentSessionModule {
    fn id(&self) -> &'static str {
        "ai.sessions"
    }

    fn on_startup(&self, ctx: &KernelContext) -> anyhow::Result<()> {
        let storage = ctx.services.require::<DocumentStore>()?;
        storage.put(
            "sessions",
            "session-001",
            json!({ "title": "GPUI Architecture Review", "model": "gemini-2.5-pro" }),
        );

        let plugins = ctx.services.require::<MultiPluginManager>()?;
        plugins.install(
            PluginManifest {
                id: "com.nexa.ai.mcp-card".into(),
                name: "MCP Tool Card".into(),
                version: "0.1.0".into(),
                runtime: PluginRuntimeKind::GpuiShellJs,
                entrypoint: "plugins/mcp-card/index.js".into(),
                requested_capabilities: vec![Capability::DockPanelMount],
                contributed_panels: vec!["tool-trace".into()],
                contributed_commands: vec![],
            },
            vec![Capability::DockPanelMount],
        )?;
        plugins.activate("com.nexa.ai.mcp-card")?;
        Ok(())
    }
}

fn main() -> anyhow::Result<()> {
    let app = NexaAppBuilder::new(
        "com.nexa.ai-workspace-demo",
        "Nexa AI Agent Studio",
        AppArchetype::AiWorkspace,
    )
    .with_module(AgentSessionModule)
    .build()?;

    app.secrets
        .set_secret("nexa-ai", "default-provider", "demo-key-placeholder")?;
    println!(
        "[ai-workspace-demo] stored sessions: {:?}",
        app.storage.list_keys("sessions", "session-")
    );
    app.run()
}
