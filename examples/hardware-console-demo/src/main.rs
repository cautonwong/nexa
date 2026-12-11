use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nexa_sdk::command::UndoableAction;
use nexa_sdk::core::{AppArchetype, KernelContext, PlatformModule};
use nexa_sdk::NexaAppBuilder;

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
        "Nexa Embedded & IoT Console",
        AppArchetype::HardwareConsole,
    )
    .with_module(SerialTelemetryModule)
    .build()?;

    let reg = Arc::new(AtomicU32::new(0x0010));
    app.undo.execute(RegisterWriteAction {
        reg_value: Arc::clone(&reg),
        prev: 0x0010,
        next: 0x00FF,
    })?;
    println!(
        "[hardware-console-demo] register after write: 0x{:04X}",
        reg.load(Ordering::SeqCst)
    );
    app.undo.undo()?;
    println!(
        "[hardware-console-demo] register after undo:  0x{:04X}",
        reg.load(Ordering::SeqCst)
    );
    app.run()
}
