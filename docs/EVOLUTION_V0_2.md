# Nexa v0.2.0 Evolution & Acceptance Guide

**Baseline**: `v0.1.3` (`01cb07e`, 3/3 CI green, 5/5 Release green, 20 native installers/assets)
**Target**: `v0.2.0` — 3-Phase / 4-Core-Direction Evolution Sprint

---

## 1. Phase 1 — Domain-Native GPUI Views & Offline Interactive HTML5 Report Export

- **`crates/nexa-gpui/src/domain_views.rs`**:
  - `MultiChannelOscilloscope` + `OscilloscopeChannel` + `OscilloscopeCursor`: multi-channel overlay (e.g. Phase-A Voltage `Ua` + Current `Ia`), time-window zoom `[t_start, t_end]`, and dual-cursor measurement ($\Delta t$, $f = 1/\Delta t$, per-channel $\Delta V$).
  - `HexDisasmLinkView` + `LinkedSectionEntry`: 3-pane synchronized Section/Symbol <-> File Offset Hex+ASCII <-> Disassembly model.
  - `export_shareable_html_report()`: zero-dependency self-contained HTML5 + Canvas interactive diagnostic report (bridging native GPUI sessions to instant browser sharing and future GPUI-WASM webviews).
- **GPUI Shell & App Integration**:
  - `LiveShellData` extended with optional `oscilloscope` and `hex_disasm_link` fields (backward-compatible `#[serde(default)]`).
  - `nexa-gpui/src/archetypes.rs` renders live multi-channel cursor HUD and 3-pane sync HUD natively.
  - `nexa-meter-studio` wired with 2-channel `Ua`/`Ia` oscilloscope + `Export HTML Report` action.
  - `nexa-binary-inspector` wired with 3-pane `HexDisasmLinkView` + `Export HTML Report` action.

## 2. Phase 2 — AI × Hardware MCP 2026-07-28 Bus (`stdio` + Streamable HTTP)

- **`crates/nexa-mcp/src/stdio_server.rs`**:
  - Standard newline-delimited JSON-RPC 2.0 MCP `2026-07-28` server (`initialize`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`, `resources/list`) with strict `stdout` JSON-RPC hygiene and destructive tool consent gating.
- **Native Hardware & Binary MCP Servers**:
  - `nexa-meter-studio --mcp-stdio`: exposes `meter/list_ports`, `meter/decode_frame`, `meter/decode_obis`, `meter/decode_dlt645_di`, `meter/probe_tcp`, and gated destructive `meter/write_calibration`.
  - `nexa-binary-inspector --mcp-stdio`: exposes `binary/inspect_header`, `binary/entropy_scan`, `binary/memory_map`, `binary/diff_files`.
- **Control Plane Streamable HTTP (`POST /mcp`)**:
  - `nexa-agent-mission-control` serves `POST /mcp` (`MCP-Protocol-Version: 2026-07-28`, `Mcp-Session-Id` header) while preserving `/events` SSE compatibility.
  - Read-only queries (`mission/status`, `mission/list_pending`) execute immediately; destructive hardware/write calls auto-enqueue into `MissionControl` for human approval + SHA-256 WAL audit.

### Ready-to-Use MCP Client Config (Claude Desktop / Cursor / Zed)

```json
{
  "mcpServers": {
    "nexa-meter-studio": {
      "command": "nexa-meter-studio",
      "args": ["--mcp-stdio"]
    },
    "nexa-binary-inspector": {
      "command": "nexa-binary-inspector",
      "args": ["--mcp-stdio"]
    },
    "nexa-data-studio": {
      "command": "nexa-data-studio",
      "args": ["--mcp-stdio"]
    }
  }
}
```

## 3. Phase 3 — WASM Protocol Hot-Plug + Auto-Updater + Commercial Signing & Package Managers

- **WASM Protocol Hot-Plug (`crates/nexa-plugin/src/protocol_plugin.rs`)**:
  - `WasmProtocolRegistry` implementing `nexa:protocol@1.0`: validates `protocol.manifest.json`, verifies `.wasm` magic & SHA-256 digest, enforces `WasmSandboxPolicy` + fuel metering via `PureRustWasmExecutor`, and supports atomic hot-reload.
- **Auto-Updater Loop (`crates/nexa-os/src/updater_client.rs`)**:
  - `ReleaseManifestClient` parses `nexa-release-manifest-v1` (`release-manifest.json`), compares SemVer, selects current OS/arch asset, verifies SHA-256, and hands off to `TransactionalUpdater` for atomic apply + rollback protection.
- **Commercial Signing & Distribution**:
  - `packaging/windows/build-msi.ps1`: supports **Azure Artifact Signing** (`AZURE_SIGN_ENDPOINT`, `AZURE_SIGN_ACCOUNT`, `AZURE_SIGN_PROFILE`, `AZURE_SIGN_DLIB`, timestamp `http://timestamp.acs.microsoft.com`) with PFX fallback.
  - `packaging/macos/build-dmg.sh`: supports `codesign --timestamp --options runtime` + `xcrun notarytool submit --wait` + `xcrun stapler staple`.
  - `packaging/homebrew/nexa-suite.rb` (Homebrew Cask) & `packaging/winget/Cautonwong.NexaMeterStudio.yaml` (WinGet manifest).

## 4. Acceptance Checklist

1. `cargo test --workspace` — 100% pass, 0 compiler warnings.
2. `cargo check -p nexa-meter-studio -p nexa-data-studio -p nexa-binary-inspector -p nexa-agent-mission-control --features gpui-host` — 0 warnings.
3. Live JSON-RPC pipe test on `nexa-meter-studio --mcp-stdio` and `nexa-binary-inspector --mcp-stdio` (`initialize` + `tools/list` + `tools/call` + destructive consent block).
4. `nexa-cli catalogue validate catalogue/nexa-apps.json` and `nexa-cli ux-audit`.
