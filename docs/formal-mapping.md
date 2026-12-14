# Formal Models to Rust Implementation Mapping

| TLA+ Model | Verified Invariants | Concrete Rust Implementation & Tests |
| :--- | :--- | :--- |
| `formal/MeterWriteGate.tla` | `NoWriteWhileDisconnected`, `ApprovedNeverReused`, `ExecutedMatchesConsumed` | `apps/nexa-meter-studio/src/main.rs` (`write-calib` / `mcp-approved` / `mcp-denied` / `meter/write_calibration`), `crates/nexa-mcp/src/stdio_server.rs` |
| `formal/McpTrifectaGate.tla` | `NoTrifectaExfiltration` | `crates/nexa-mcp/src/trifecta.rs` (`severs_lethal_trifecta_on_third_leg_and_hides_blocked_tools`, `dynamic_kill_switch_blocks_and_hides_tool_immediately`) |
