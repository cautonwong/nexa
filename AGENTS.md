# AGENTS.md — Nexa Native Desktop Engineering Suite

Guidance for AI coding agents and human contributors working on `cautonwong/nexa`.

## 1. Architecture & Crate Boundaries

- **Anti-Corruption GPUI Facade (`crates/nexa-gpui`)**: App crates must NEVER depend on `gpui` or `gpui-kit` directly. Always import via `nexa_sdk::gpui_host`.
- **7 Flagship Native Desktop Apps (`apps/`)**:
  - `nexa-meter-studio`: Smart meter & fieldbus workbench (DL/T645-2007, Modbus RTU/TCP, DLMS/COSEM, 2-CH GPU `LineChart` oscilloscope, MCAP v0 forensic capture, WASM protocol hot-plug, `--mcp-stdio`).
  - `nexa-binary-inspector`: Zero-copy `mmap` ELF64 / Cortex-M / Intel HEX / PCAPng inspector with 3-pane Symbol ↔ 16B Hex+ASCII ↔ Disassembly + Shannon Entropy sync (`--mcp-stdio`).
  - `nexa-data-studio`: SQLite + RFC-4180 CSV explorer with AI SQL Safety Gate, EXPLAIN QUERY PLAN advisor & schema diff (`--mcp-stdio`).
  - `nexa-agent-mission-control`: Multi-agent control plane speaking **MCP `2026-07-28` Streamable HTTP** (`POST /mcp`), **A2A v1** (`GET /.well-known/agent-card.json`, `POST /a2a`), and SSE (`/events`) backed by SHA-256 WAL audit ledger.
  - `nexa-mail`: Zero-WebView ultra-low-RAM native Rust Mail, Calendar & Contacts client (IMAP4rev1, SMTP, MIME, iCalendar, vCard).
  - `nexa-how-why`: Codebase mental model & Git archaeology explorer with interactive architecture graphs, LLM rationale synthesis, and `--mcp-stdio`.
  - `nexa-desk`: Self-hosted customer support desk in a single native GPUI binary (omnichannel shared inbox, embedded live chat widget & help center, SLA/macros/webhooks, dual-protocol AI copilot, `--mcp-stdio`).
- **Core Platform Crates (`crates/`)**: `nexa-core`, `nexa-command`, `nexa-workspace`, `nexa-theme`, `nexa-settings`, `nexa-storage` (SQLite WAL + MCAP v0), `nexa-runtime`, `nexa-os` (IPC + `ReleaseManifestClient` + `TransactionalUpdater`), `nexa-plugin` (`nexa:protocol@1.0` WASM host), `nexa-mcp` (MCP `2026-07-28` + A2A v1), `nexa-sdk`.

## 2. Mandatory Cross-Platform Invariants

1. **SQLite**: Always use `rusqlite = { version = "0.32", features = ["bundled"] }` so Windows MSVC runners compile without external `sqlite3.lib`.
2. **Unix IPC (`crates/nexa-os/src/ipc.rs`)**: macOS `sun_path` is limited to 104 bytes; keep short-path `/tmp` fallback and explicitly call `stream.set_nonblocking(false)` on accepted sockets.
3. **Zero New Heavy Dependencies**: Prefer zero-dependency pure Rust (`mcap.rs`, `wasm_host.rs`, `stdio_server.rs`, `a2a.rs`) to keep CI builds fast and 100% deterministic across Linux, Windows, and macOS.
4. **Zero Compiler Warnings**: Every PR/commit must pass `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` with 0 warnings and 0 failures.

## 3. Verification Commands

```bash
cargo xtask check-all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p nexa-meter-studio -p nexa-data-studio -p nexa-binary-inspector -p nexa-agent-mission-control -p nexa-mail -p nexa-how-why -p nexa-desk --features gpui-host
cargo run -p nexa-cli -- catalogue validate catalogue/nexa-apps.json
cargo run -p nexa-cli -- ux-audit
```
