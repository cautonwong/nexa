# Nexa Feature Map & Verification Evidence

| Capability | Status | Implementation & Reproducible Evidence |
| :--- | :--- | :--- |
| Native GPUI Shell & 120FPS Oscilloscope | implemented | `crates/nexa-gpui/src/archetypes.rs`, `crates/nexa-view-model/src/domain_views.rs`, `crates/nexa-view-model/src/waveform.rs` — `cargo check -p nexa-meter-studio --features gpui-host`, `cargo test -p nexa-gpui` |
| DL/T645-2007, DLMS/COSEM & Modbus Fieldbus | implemented | `apps/nexa-meter-studio/src/codecs.rs`, `apps/nexa-meter-studio/src/dlms.rs`, `apps/nexa-meter-studio/src/dlt645_dict.rs`, `apps/nexa-meter-studio/src/polling.rs` — `cargo test -p nexa-meter-studio` |
| Zero-Copy Binary Inspector (ELF64 PT_LOAD / Cortex-M / PCAPng) | implemented | `apps/nexa-binary-inspector/src/symbols.rs`, `apps/nexa-binary-inspector/src/mmap_view.rs`, `apps/nexa-binary-inspector/src/cortex_m.rs`, `apps/nexa-binary-inspector/src/mem_map.rs` — `cargo test -p nexa-binary-inspector` |
| Local-First SQLite WAL + FTS5 & AI SQL Safety Gate | implemented | `crates/nexa-storage/src/sqlite.rs`, `apps/nexa-data-studio/src/engine.rs`, `apps/nexa-data-studio/src/workspace.rs` — `cargo test -p nexa-storage -p nexa-data-studio` |
| MCAP v0 Forensic Telemetry Writer & Reader | implemented | `crates/nexa-storage/src/mcap.rs`, `apps/nexa-meter-studio/src/main.rs` — `cargo run -p nexa-meter-studio -- --record-mcap /tmp/cap.mcap` |
| WASM Protocol Hot-Plug Linear-Memory VM (`nexa:protocol@1.0`) | implemented | `crates/nexa-plugin/src/wasm_host.rs`, `crates/nexa-plugin/src/protocol_plugin.rs` — `cargo test -p nexa-plugin` |
| MCP 2026-07-28 (Stdio + Streamable HTTP) & MCP Apps `ui://` | implemented | `crates/nexa-mcp/src/stdio_server.rs`, `crates/nexa-mcp/src/http.rs`, `crates/nexa-gpui/src/mcp_apps.rs`, `apps/nexa-agent-mission-control/src/server.rs` — `cargo test -p nexa-mcp -p nexa-agent-mission-control` |
| A2A v1 Agent Card & Task Delegation | implemented | `crates/nexa-mcp/src/a2a.rs`, `apps/nexa-agent-mission-control/src/server.rs` — `cargo test -p nexa-mcp -- a2a` |
| SHA-256 Auto-Updater & Transactional Rollback | implemented | `crates/nexa-os/src/updater_client.rs`, `crates/nexa-os/src/vault.rs`, `tools/nexa-cli/src/main.rs` — `cargo test -p nexa-os` |
| Deterministic Architecture & Resource Gates (`xtask`) | implemented | `xtask/src/deps.rs`, `xtask/src/resources.rs`, `xtask/src/no_unwrap.rs`, `xtask/src/feature_map.rs`, `xtask/src/manifests.rs` — `cargo xtask check-all` |
| Release Idle CPU/RSS & Windows UIA Verification | implemented | `scripts/idle-sample.ps1`, `scripts/uia-dump.ps1`, `scripts/verify-pr.sh`, `catalogue/nexa-apps.json` — `bash scripts/verify-pr.sh` |
| UI-Framework-Free ViewModel Layer (`nexa-view-model`) | implemented | `crates/nexa-view-model/src/lib.rs`, `crates/nexa-view-model/src/live_data.rs`, `crates/nexa-view-model/src/inspector.rs` — `cargo test -p nexa-view-model` |
| Resilient `.bak` Settings Store & Forward-Schema Guard | implemented | `crates/nexa-settings/src/persistence.rs`, `crates/nexa-os/src/settings_fs.rs` — `cargo test -p nexa-settings -p nexa-os` |
| Formal TLA+ Safety Specifications | implemented | `formal/MeterWriteGate.tla`, `formal/McpTrifectaGate.tla`, `docs/formal-mapping.md` — TLC model checking |
| Ultra-Low-RAM Zero-WebView Mail, Calendar & Contacts (`nexa-mail`) | implemented | `apps/nexa-mail/src/main.rs`, `apps/nexa-mail/src/mime.rs`, `apps/nexa-mail/src/html_render.rs`, `apps/nexa-mail/src/protocols.rs`, `apps/nexa-mail/src/store.rs` — `cargo test -p nexa-mail` |
| AutoForge Tray Strong-Reminder, RBAC Quick Approval & Signed HIL Evidence (`nexa-autoforge`) | implemented | `apps/nexa-autoforge/src/tray.rs`, `apps/nexa-autoforge/src/hil_bridge.rs`, `apps/nexa-autoforge/src/ed25519_rfc8032.rs`, `apps/nexa-autoforge/src/protocol.rs` — `cargo test -p nexa-autoforge` |
