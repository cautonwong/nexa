mod codecs;

use std::collections::BTreeMap;
use std::sync::Arc;

use codecs::{Dlt645Codec, ModbusRtuCodec};
use nexa_sdk::core::{AppArchetype, ProtocolRegistry};
use nexa_sdk::mcp::{McpTaskPolicy, McpTaskRegistry};
use nexa_sdk::os::{GpuAdapterPreference, GpuDeviceGuard};
use nexa_sdk::runtime::SnapshotChannel;
use nexa_sdk::storage::LocalFirstStore;
use nexa_sdk::NexaAppBuilder;

#[derive(Debug, Clone)]
pub struct TelemetryPoint {
    pub seq: u64,
    pub protocol: String,
    pub summary: String,
}

fn main() -> anyhow::Result<()> {
    // 1. Open Trait+Registry protocol seam
    let protocols = ProtocolRegistry::new();
    protocols.register(Arc::new(Dlt645Codec))?;
    protocols.register(Arc::new(ModbusRtuCodec))?;

    // 2. UI-decoupled 120 FPS snapshot ring
    let telemetry = SnapshotChannel::<TelemetryPoint>::bounded(64);
    let dlt_frame = protocols
        .get("dlt645-2007")
        .unwrap()
        .encode("read_reply", &[0x00, 0x01, 0x01, 0x02, 0x04, 0x22])?;
    let dlt_decoded = protocols.decode_auto(&dlt_frame)?;
    telemetry.publish(TelemetryPoint {
        seq: 1,
        protocol: dlt_decoded.protocol_id.clone(),
        summary: dlt_decoded.summary.clone(),
    });

    let modbus_frame = protocols
        .get("modbus-rtu")
        .unwrap()
        .encode("write_single", &[0x00, 0x04, 0x00, 0xFF])?;
    let modbus_decoded = protocols.decode_auto(&modbus_frame)?;
    telemetry.publish(TelemetryPoint {
        seq: 2,
        protocol: modbus_decoded.protocol_id.clone(),
        summary: modbus_decoded.summary.clone(),
    });

    // 3. Crash-safe GPU DeviceLost guard
    let recovery_dir = std::env::temp_dir().join("nexa-meter-studio-recovery");
    let gpu_guard = GpuDeviceGuard::new("nexa-meter-studio", GpuAdapterPreference::Auto, &recovery_dir);
    if let Ok(Some(recovered)) = gpu_guard.load_and_verify_recovery() {
        eprintln!(
            "[nexa-meter-studio] recovered {} dirty register(s) from prior GPU loss",
            recovered.dirty_entries.len()
        );
    }

    // 4. Local-First SQLite WAL register persistence + MCP 2026-07-28 task gate
    let db_path = std::env::temp_dir().join("nexa-meter-studio-v3.db");
    let store = LocalFirstStore::open(&db_path, "meter-studio-node")?;
    store.put(
        "registers",
        "0x0004",
        serde_json::json!({
            "name": "CFG_MODE",
            "protocol": modbus_decoded.protocol_id,
            "value": "0x00FF",
            "metrics": modbus_decoded.metrics
        }),
    )?;

    let mcp_tasks = McpTaskRegistry::new(McpTaskPolicy::default());
    let _task = mcp_tasks.register_task("task-calib-001", "meter-mcp", "operator-session", "dlt645/write_calibration", 30_000)?;

    let mut dirty: BTreeMap<String, String> = BTreeMap::new();
    dirty.insert("0x0004:CFG_MODE".into(), "0x00FF".into());
    let _ = dirty.len();

    let app = NexaAppBuilder::new(
        "com.nexa.meter-studio",
        "Nexa Meter & Serial Studio v3.0",
        AppArchetype::HardwareConsole,
    )
    .build()?;
    app.run()
}
