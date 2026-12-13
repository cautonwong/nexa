# Nexa Flagship Desktop Suite — Production GA Delivery PRD (v1.0.0)

* **Repository**: `https://github.com/cautonwong/nexa`
* **Current Baseline**: `v18.0.0` (132/132 workspace tests, 0 warnings, **M1 – M6 All Complete**)
* **Author**: Engineering Readiness Audit
* **Target**: Production-Ready GA (v1.0.0) Cross-Platform Native Desktop Delivery (Windows / macOS / Linux)

## 1. Executive Summary: Full 4-App Suite GA Ready

All six GA delivery milestones (**M1 – M6**) are now implemented, compiled with `--features gpui-host`, and verified in `v18.0.0` (0 errors, 0 warnings, 132/132 tests passing, `ux-audit` 100/100). Every flagship app in the Nexa suite is ready for tagged cross-platform GitHub Release (`v18.0.0`) and production sign-off.

### Readiness Scorecard (Updated for `v18.0.0`)

| Component / App | Backend / Protocol Core | Native GPUI UX & Interaction | Real Hardware / OS Integration | Packaging, Signing & Release | Overall Status |
| ----- | ----- | ----- | ----- | ----- | ----- |
| **Shared Shell (`nexa-gpui`)** | 95% | **95%** *(M1 Done)* | **90%** *(M1 Done)* | **95%** *(M3 Done)* | **GA Ready** |
| **1. `nexa-meter-studio`** | **95%** *(M2 Done)* | **95%** *(M2 Done)* | **90%** *(M2 Done)* | **95%** *(M3 Done)* | **GA Ready** |
| **2. `nexa-data-studio`** | **95%** *(M4 Done)* | **90%** *(M4 Done)* | **90%** *(M4 Done)* | **90%** *(M3+M4)* | **GA Ready** |
| **3. `nexa-binary-inspector`** | **95%** *(M5 Done)* | **90%** *(M5 Done)* | **95%** *(M5 mmap)* | **90%** *(M3+M5)* | **GA Ready** |
| **4. `nexa-agent-mission-control`** | **95%** *(M6 Done)* | **90%** *(M6 Done)* | **90%** *(M6 SQLite+SSE)* | **90%** *(M3+M6)* | **GA Ready** |

## 2. Completed Milestones (`M1` – `M6` in `v18.0.0`)

### M1: Shared Platform GA Core (`nexa-gpui`) — ✅ Completed
* [x] **Real Live Text Inputs (`Input` / `InputState`)**: Live editable `Target`, `Filter`, and `⌘K` Command Palette search inputs with `InputEvent::Change` & `PressEnter`.
* [x] **True 100k+ Row Virtualized Scrolling (`uniform_list`)**: O(viewport) 120fps scrolling in `render_live_data_view`.
* [x] **One-Click OS Clipboard Copy (`Clipboard`)**: Native `Copy CLI` button inside `ContextualInspectorModel`.
* [x] **Native OS File Picker (`cx.prompt_for_paths`)**: Topbar `Open File...` dispatching `open-file:<path>`.
* [x] **Non-Blocking Async Background Task Loop (`cx.spawn`)**: `Auto-Poll: ON/OFF (1s)` timer off the UI thread.
* [x] **Live MCP 2026-07-28 Approval Modal Bridge**: Interactive Approve/Deny consent modal with audit callbacks.

### M2: `nexa-meter-studio` Hardware & Fieldbus Core — ✅ Completed
* [x] **Real Cross-Platform Serial Port I/O (`serial_io.rs`)**: Real OS serial port discovery (`/dev/ttyUSB*`, `/dev/cu.usb*`, `COM1..32`, CLI `--list-ports`), unified `ConnectionTarget::parse`, and real POSIX/Windows framed TX/RX.
* [x] **Continuous Polling & Telemetry**: Unified `poll-target` + `Auto-Poll (1s)` with `PollSessionStats` (`OK / ERR / RTT ms`) and live LTTB/MinMax oscilloscope streaming.
* [x] **MCP-Guarded Calibration Write & GUI `.jsonl` Replay**: `Write Calib (MCP)` gated by Approve/Deny modal; `Open File...` replays `.jsonl` captures directly into the live table.

### M3: Cross-Platform Packaging, Dual-Track CI & Release Pipeline — ✅ Completed
* [x] **3-OS Dual-Track CI (`.github/workflows/ci.yml`)**: Runs `cargo test --workspace`, `cargo check --features gpui-host` across **all 4 flagship apps**, `catalogue validate`, `ux-audit`, and `--headless --json` smoke tests on `ubuntu-latest`, `macos-latest`, and `windows-latest`.
* [x] **Native Desktop Installers (`packaging/`)**: Windows WiX v4 `.msi` (`build-msi.ps1` + Authenticode hook), macOS `.app`/`.dmg` (`Info.plist.template` + `build-dmg.sh` + `codesign` hook), Linux `.desktop`/`AppImage` (`build-appimage.sh` + 256×256 PNG & SVG icon).
* [x] **Automated GitHub Release (`.github/workflows/release.yml`)**: Builds `--features gpui-host --release` on all 3 OSes, packages native installers, and publishes unified `SHA256SUMS.txt` + `release-manifest.json` on `v*.*.*` tag push.

### M4: `nexa-data-studio` v1.0 GA — ✅ Completed
* [x] **Live SQL Editor Bar (`workspace.rs`)**: Interactive SQL execution on `Enter`, bounded 64-entry query history (`Prev Query`), instant syntax/error feedback, and MCP 2026-07-28 Approval Modal gating for mutating SQL (`INSERT`/`UPDATE`/`DELETE`/`DROP`).
* [x] **Multi-Column Virtualized Result Grid**: Projected over `uniform_list` with RFC-4180 CSV export (`Export CSV`) and `ContextualInspectorModel` (`SelectionTarget::SqlTable` + one-click `Copy CLI`).
* [x] **Schema Tree, Hot-Load & Live EXPLAIN Advisor**: Real-time `SCHEMA TREE` + `EXPLAIN & INDEX ADVISOR` cards, `Next Table` cycling, and `open-file:` hot-loading for `.db`/`.sqlite`/`.csv`.

### M5: `nexa-binary-inspector` v1.0 GA — ✅ Completed
* [x] **Zero-Copy `mmap` Paging (`mmap_view.rs`, `memmap2`)**: Maps 2GB+ ELF64/PE/Mach-O/PCAP/PCAPng/BIN files with zero full-file heap copies.
* [x] **Interactive Hex + ASCII + Multi-Mode Split View**: Live `Go / Find` bar (`0x1000`, `hex:7F454C46`, `str:ELF`), `Hex+ASCII`, `ELF Symbols`, `x86_64 Disasm`, `Cortex-M Vectors`, and `open-file:` hot-mapping.
* [x] **Visual Flash/RAM Memory Map Bar & PCAPng Dissector**: Monospace utilization bar (`[█████░░░░░] % Flash/SRAM`) + live Shannon Entropy `LineChart` profile + PCAP/PCAPng block & packet dissector.

### M6: `nexa-agent-mission-control` v1.0 GA — ✅ Completed
* [x] **Live GUI ↔ `--serve` HTTP/SSE Control-Plane Sync (`sync_client.rs`, `server.rs`)**: Added `GET /tasks/pending` & `GET /events` (`text/event-stream` SSE snapshot) and wired `Sync SSE Server` / `Auto-Poll (1s)` to sync live remote queues and push remote Approve/Deny decisions.
* [x] **Interactive Approval Queue with Live TTL Countdowns**: `PendingAction::remaining_ttl_ms()` surfaced in the priority queue and passed directly into the GPUI MCP 2026-07-28 Approval Modal (`Review Pending (MCP)`).
* [x] **Persistent SQLite WAL Audit & Budget Ledger + Local MCP Process Manager (`ledger.rs`)**: Persists SHA-256 hash-chained audit logs and per-team USD spend budgets in SQLite WAL, plus real `LocalMcpProcessManager` (`Start/Stop Local MCP`) with `open-file:` support for `.db`/`.json`.
