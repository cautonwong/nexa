pub mod dlt645;
pub mod modbus;
pub mod serial;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nexa_sdk::NexaAppBuilder;
use nexa_sdk::command::UndoableAction;
use nexa_sdk::core::{AppArchetype, KernelContext, PlatformModule};
use nexa_sdk::mcp::{
    McpTaskPolicy, McpTaskRegistry, McpTransport, McpTransportError,
};
use nexa_sdk::os::AppMenuSpec;
use nexa_sdk::runtime::SnapshotChannel;
use nexa_sdk::storage::LocalFirstStore;
use serde_json::{Value, json};

struct RegisterWriteAction {
    reg_value: Arc<AtomicU32>,
    prev: u32,
    next: u32,
}

impl UndoableAction for RegisterWriteAction {
    fn label(&self) -> &str {
        "write-register-0x04"
    }

    fn apply(&self) -> anyhow::Result<()> {
        self.reg_value.store(self.next, Ordering::SeqCst);
        Ok(())
    }

    fn revert(&self) -> anyhow::Result<()> {
        self.reg_value.store(self.prev, Ordering::SeqCst);
        Ok(())
    }
}

/// Built-in MCP diagnostic transport exposing DL/T645-2007 & Modbus RTU inspection to AI agents.
struct MeterDiagTransport;

impl McpTransport for MeterDiagTransport {
    fn request(&self, method: &str, params: Option<Value>) -> Result<Value, McpTransportError> {
        match method {
            "initialize" => Ok(json!({
                "protocol_version": "2026-07-28",
                "server_name": "dlt645-modbus-diag",
                "server_version": env!("CARGO_PKG_VERSION"),
                "capabilities": { "tools": true, "resources": false, "prompts": false }
            })),
            "tools/list" => Ok(json!({
                "tools": [
                    {
                        "name": "read_register",
                        "description": "Read active power / voltage register over DL/T645-2007",
                        "input_schema": {},
                        "destructive": false
                    },
                    {
                        "name": "write_calibration",
                        "description": "Write meter calibration constant (requires operator consent)",
                        "input_schema": {},
                        "destructive": true
                    }
                ]
            })),
            "tools/call" => {
                let name = params
                    .as_ref()
                    .and_then(|p| p.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                Ok(json!({
                    "content": [{ "type": "text", "text": format!("dlt645:{name}:220.4V") }],
                    "is_error": false
                }))
            }
            _ => Ok(Value::Null),
        }
    }
}

struct SerialTelemetryModule;

impl PlatformModule for SerialTelemetryModule {
    fn id(&self) -> &'static str {
        "hardware.serial"
    }

    fn on_startup(&self, _ctx: &KernelContext) -> anyhow::Result<()> {
        Ok(())
    }
}

fn main() -> anyhow::Result<()> {
    let app = NexaAppBuilder::new(
        "com.nexa.hardware-console-demo",
        "Nexa Smart Meter & IoT Console v2.0",
        AppArchetype::HardwareConsole,
    )
    .with_module(SerialTelemetryModule)
    .build()?;

    // 1. Native desktop menu specification.
    let menu = AppMenuSpec::standard_desktop(&app.ctx.app_name);

    // 2. UI-decoupled SnapshotChannel for high-frequency telemetry frames.
    let telemetry_ch = SnapshotChannel::bounded(32);
    telemetry_ch.publish(220.4_f64);

    // 3. Modbus RTU + DL/T645-2007 protocol smoke check.
    let mb_frame = modbus::ModbusRtuFrame::read_holding_registers(0x01, 0x0004, 2);
    let mb_bytes = mb_frame.encode();

    // 4. Local-First SQLite WAL + HLC store for calibration & frame persistence.
    let lf_store = LocalFirstStore::open_in_memory("bench-console-01")?;
    lf_store.put(
        "calibration",
        "meter-645-01",
        json!({"voltage_v": telemetry_ch.drain_latest().unwrap_or(0.0), "modbus_len": mb_bytes.len()}),
    )?;
    let sync_batch = lf_store.pull_changes_since(0)?;

    // 5. Connect MCP diagnostic server + 2026-07-28 caller-bound task registry.
    let srv = app
        .mcp
        .connect_server("meter-diag", Arc::new(MeterDiagTransport))?;
    let diag_out = app
        .mcp
        .call_tool("meter-diag", "read_register", json!({"di": "02010100"}))?;
    let task_reg = McpTaskRegistry::new(McpTaskPolicy::default());
    let task = task_reg.register_task("diag-1", "meter-diag", "operator", "read_register", 30_000)?;

    // 6. Transactional Undo/Redo register write verification.
    let reg = Arc::new(AtomicU32::new(0x0010));
    app.undo.execute(RegisterWriteAction {
        reg_value: Arc::clone(&reg),
        prev: 0x0010,
        next: 0x00FF,
    })?;
    app.undo.undo()?;

    println!(
        "[hardware-console-demo v2.0] menus={} | sync_ops={} | mcp={} ({}) | task={} | modbus_bytes={} | reg=0x{:04X}",
        menu.sections.len(),
        sync_batch.entries.len(),
        srv.server_name,
        diag_out.content[0]["text"],
        task.task_id,
        mb_bytes.len(),
        reg.load(Ordering::SeqCst)
    );
    app.run()
}
