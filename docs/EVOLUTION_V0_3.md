# Nexa v0.3.0 — 2027-Grade Agentic & Forensic Evolution

Grounded in late-2026 ecosystem shifts:
- **Zed Standalone GPUI (`gpui.rs`, Dec 2026)**: Apache-2.0 standalone crate, GPUI-WASM browser sharing, and `AGENTS.md` agent-native engineering recipes.
- **MCP `2026-07-28` + MCP Apps + A2A v1 (AAIF, Aug 2026)**: Stateless Streamable HTTP, declarative `ui://` MCP Apps UI extensions, and standardized cross-agent discovery (`/.well-known/agent-card.json`) & task delegation (`POST /a2a`).
- **MCAP v0 Forensic Telemetry**: Self-describing binary capture containers (`\x89MCAP0\r\n`) with Schema/Channel/Message/Footer records, IEEE CRC-32, and nanosecond time-range queries (interoperable with Foxglove Studio).

## What Shipped in v0.3.0

1. **MCAP v0 Binary Forensic Telemetry (`crates/nexa-storage/src/mcap.rs`)**:
   - Pure-Rust streaming `McapWriter` + `McapCapture` reader + `crc32_ieee` + `query_time_range`.
   - Wired into `nexa-meter-studio --record-mcap <file.mcap>` and `--inspect-mcap <file.mcap>`.
2. **A2A v1 + MCP Apps Interoperability (`crates/nexa-mcp/src/a2a.rs`, `crates/nexa-gpui/src/mcp_apps.rs`, `nexa-agent-mission-control`)**:
   - `GET /.well-known/agent-card.json` advertises Nexa's 4 apps & hardware/binary/SQL skills.
   - `POST /a2a` handles A2A v1 JSON-RPC `tasks/send`, `tasks/get`, and `tasks/cancel`, automatically routing destructive hardware skills into `MissionControl` human approval + SHA-256 WAL audit.
   - `StdioMcpServer` supports `resources/read` serving `ui://nexa/meter-oscilloscope` (`text/html+mcp-app`) interactive HTML5 oscilloscope UI directly to MCP Apps-capable clients.
3. **Agent-Native Engineering (`AGENTS.md`)**:
   - Codifies GPUI facade boundaries, cross-platform Windows/macOS/Linux invariants, and verification commands.
