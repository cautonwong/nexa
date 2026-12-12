mod engine;

use engine::DataStudioEngine;
use nexa_sdk::core::AppArchetype;
use nexa_sdk::NexaAppBuilder;

fn main() -> anyhow::Result<()> {
    let mut engine = DataStudioEngine::open_in_memory()?;
    engine.import_csv(
        "telemetry_samples",
        "meter_id,voltage_v,current_a\nM-001,220.4,1.520\nM-002,220.6,1.495\n",
    )?;
    let schema = engine.introspect_schema()?;
    let _preview = engine.query_read_only("SELECT meter_id, voltage_v FROM telemetry_samples")?;
    eprintln!(
        "[nexa-data-studio] loaded {} table(s) ({} rows)",
        schema.len(),
        schema.first().map(|t| t.row_count).unwrap_or(0)
    );

    let app = NexaAppBuilder::new(
        "com.nexa.data-studio",
        "Nexa Data & SQLite Studio v3.0",
        AppArchetype::EnterpriseApp,
    )
    .build()?;
    app.run()
}
