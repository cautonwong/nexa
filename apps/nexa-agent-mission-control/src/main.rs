mod control;

use control::MissionControl;
use nexa_sdk::core::AppArchetype;
use nexa_sdk::mcp::{ElicitationRequest, McpTaskPolicy};
use nexa_sdk::NexaAppBuilder;

fn main() -> anyhow::Result<()> {
    let mut mc = MissionControl::new(McpTaskPolicy::default());
    let tid = mc.submit_destructive_action(
        "agent-firmware-01",
        "dlt645/write_calibration",
        "Calibration update requires operator approval",
        30_000,
    )?;
    mc.resolve_action(&tid, true)?;
    mc.check_elicitation("agent-firmware-01", &ElicitationRequest { request_id: "init-1".into(), prompt: "Confirm port".into(), fields: vec![] })?;
    eprintln!(
        "[nexa-agent-mission-control] audit chain intact={} ({} entries)",
        mc.audit.verify_integrity(),
        mc.audit.len()
    );

    let app = NexaAppBuilder::new(
        "com.nexa.agent-mission-control",
        "Nexa Agent Mission Control v3.0",
        AppArchetype::AiWorkspace,
    )
    .build()?;
    app.run()
}
