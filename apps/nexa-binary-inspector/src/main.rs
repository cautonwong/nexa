mod parsers;

use nexa_sdk::core::AppArchetype;
use nexa_sdk::NexaAppBuilder;
use parsers::{format_hex_window, parse_intel_hex};

fn main() -> anyhow::Result<()> {
    let sample_ihex = ":020000040800F2\n:04010000DEADBEEFC3\n:00000001FF\n";
    let segments = parse_intel_hex(sample_ihex)?;
    if let Some(first) = segments.first() {
        let rows = format_hex_window(&first.bytes, 0, 4);
        eprintln!(
            "[nexa-binary-inspector] loaded firmware @ 0x{:08X} ({} row)",
            first.address,
            rows.len()
        );
    }

    let app = NexaAppBuilder::new(
        "com.nexa.binary-inspector",
        "Nexa Binary & Packet Inspector v3.0",
        AppArchetype::Workbench,
    )
    .build()?;
    app.run()
}
