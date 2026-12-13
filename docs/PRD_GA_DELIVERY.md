# Nexa Flagship Desktop Suite — Production GA Delivery PRD (v1.0.0)

* **Repository**: `https://github.com/cautonwong/nexa`
* **Current Baseline**: `v16.0.0` (128/128 workspace tests, 0 warnings, `nexa-meter-studio --features gpui-host` verified with M1 + M2 complete)
* **Author**: Engineering Readiness Audit
* **Target**: Production-Ready GA (v1.0.0) Cross-Platform Native Desktop Delivery (Windows / macOS / Linux)

## 1. Executive Summary: Live GA Progress

With **M1 (Shared GPUI GA Core)** and **M2 (`nexa-meter-studio` Hardware & Continuous Polling)** now implemented and verified in `v16.0.0`, **`nexa-meter-studio`** is ready for **M3 (Cross-Platform Packaging, Signing & Release CI)**!

### Readiness Scorecard (Updated for `v16.0.0`)

| Component / App | Backend / Protocol Core | Native GPUI UX & Interaction | Real Hardware / OS Integration | Packaging, Signing & Release | Overall Distance to GA |
| :--- | :---: | :---: | :---: | :---: | :--- |
| **Shared Shell (`nexa-gpui`)** | 90% | **90%** *(M1 Done)* | **80%** *(M1 Done)* | 15% | **~1 week** (M3 installers + Win/macOS smoke) |
| **1. `nexa-meter-studio`** | **95%** *(M2 Done)* | **90%** *(M2 Done)* | **85%** *(M2 Done)* | 15% | **~1 week** (M3 packaging & real-meter smoke) |
| **2. `nexa-data-studio`** | 75% | 45% | 55% | 15% | **~2–3 weeks** (M4: SQL editor + virtual grid + schema tree) |
| **3. `nexa-binary-inspector`** | 80% | 40% | 45% | 15% | **~2.5–3 weeks** (M5: mmap paging + Hex/ASCII + Flash/RAM bar) |
| **4. `nexa-agent-mission-control`** | 80% | 40% | 35% | 15% | **~2.5–3 weeks** (M6: live HTTP/SSE sync + persistent SQLite ledger) |

## 2. M1: Shared Platform GA Core (`nexa-gpui`) — ✅ Completed in `v16.0.0`

* [x] **Real Live Text Inputs (`gpui-kit` `Input` + `InputState`)**: Wired live editable `Target`, `Filter`, and `⌘K` Command Palette search inputs with instant `InputEvent::Change` filtering and `InputEvent::PressEnter` execution.
* [x] **True 100k+ Row Virtualized Scrolling (`uniform_list`)**: Replaced static `.take(14)` rendering in `render_live_data_view` with GPUI `uniform_list` for O(viewport) 120fps scrolling.
* [x] **One-Click OS Clipboard Copy (`Clipboard`)**: Added native `Copy CLI` button inside `ContextualInspectorModel` (*"UI on top, CLI underneath"*).
* [x] **Native OS File Picker (`cx.prompt_for_paths`)**: Added topbar `Open File...` button dispatching `"open-file:<path>"` cleanly into the active app.
* [x] **Non-Blocking Async Background Task Loop (`cx.spawn`)**: Wired `Auto-Poll: ON/OFF (1s)` continuous timer loop off the UI thread.
* [x] **Live MCP 2026-07-28 Approval Modal Bridge**: Apps can raise `pending_approval_prompt` directly into the shell's Approve/Deny consent modal with audit callbacks.
* [ ] **M3 Remaining**: Cross-platform visual smoke test on Windows (DX/Vulkan) & macOS (Metal) including CJK font fallback, plus `.msi` / `.dmg` / `.AppImage` release CI.

## 3. Per-App GA Functional Requirements

### App 1: `nexa-meter-studio` (Priority 1 — Smart Meter & Industrial Fieldbus Workbench) — ✅ M2 Core Completed in `v16.0.0`

* [x] **Real Cross-Platform Serial Port Enumeration & Framed I/O (`serial_io.rs`)**: Real OS serial port discovery (`/dev/ttyUSB*`, `/dev/ttyACM*`, `/dev/cu.usb*`, `COM1..COM32`, CLI `--list-ports`), unified `ConnectionTarget::parse` (`loopback`, `tcp://host:port`, `serial:///dev/ttyUSB0@2400:E`, `COM4@9600:N`), and real POSIX/Windows framed TX/RX (`exchange_serial_frame`).
* [x] **Continuous Polling Loop & Session Telemetry**: Unified `poll-target` + `Auto-Poll: ON (1s)` non-blocking timer with `PollSessionStats` (`POLL #N · OK / ERR · RTT ms`) and live LTTB/MinMax oscilloscope streaming.
* [x] **Editable Connection Bar & MCP Calibration Write Guard**: Live `Target:` input bar in the GUI + `Write Calib (MCP)` action gated by the interactive MCP 2026-07-28 Approve/Deny modal with `FlightRecorder` audit breadcrumbs.
* [x] **GUI `.jsonl` Session Replay**: `Open File...` native OS file dialog loads and replays captured `.jsonl` fieldbus sessions directly into the virtualized telemetry table & inspector.
* [ ] **M3 Remaining**: Hardware bench verification on physical USB-RS485 adapter + signed `.msi`/`.dmg`/`.AppImage` release artifacts.

### App 2: `nexa-data-studio` (M4 — Local-First SQLite & CSV Explorer)

* [ ] **P0 — Multi-Line SQL Editor & Execution**: Editable SQL pane (`Cmd/Ctrl+Enter`), query history, syntax/error feedback.
* [ ] **P0 — Virtualized Multi-Column Result Grid**: Column headers, sorting, sizing, NULL/BLOB display over `uniform_list`.
* [ ] **P0 — Schema Tree + Native File Open**: Sidebar listing Tables/Views/Indexes/Triggers + `open-file:` wiring for `.db`/`.csv`.
* [ ] **P1 — Visual Query Advisor & Schema Diff UI**: Surface `--advise` and `--schema-diff` inside `ContextualInspectorModel`.

### App 3: `nexa-binary-inspector` (M5 — Firmware ELF / Cortex-M / PCAPng / Hex Inspector)

* [ ] **P0 — Zero-Copy `mmap` Paging**: Replace `fs::read` with `memmap2` for <50ms opening of 2GB+ firmware/PCAP files.
* [ ] **P0 — Interactive Hex + ASCII + Symbol Split View**: Offset-aligned virtualized Hex/ASCII canvas, `Cmd+G` jump, byte search, clickable ELF/Cortex-M symbols.
* [ ] **P0 — Visual Flash/RAM Memory Map Bar**: Render `mem_map` region budgets natively in GPUI.
* [ ] **P1 — PCAPng Packet List & Protocol Dissector**: Filter packets and inspect payloads in `ContextualInspectorModel`.

### App 4: `nexa-agent-mission-control` (M6 — Multi-Agent MCP Security & Audit Console)

* [ ] **P0 — Live GUI ↔ HTTP/SSE Backend Sync**: Subscribe to live `--serve` stream instead of in-memory mock actions.
* [ ] **P0 — Interactive Approval Queue & Elicitation Forms**: Live Approve/Deny with rationale, dynamic fields, and TTL countdowns.
* [ ] **P0 — Persistent SQLite Audit & Budget Ledger**: Persist approvals, SHA-256 chain, and team budgets across restarts.
* [ ] **P1 — Local MCP Server Process Manager**: Start/stop stdio/HTTP MCP servers and inspect live JSON-RPC traffic.

## 4. Phased Delivery Roadmap & Milestones

| Milestone | Status | Scope | Target Effort |
| :--- | :---: | :--- | :---: |
| **M1: Shared GPUI GA Core** | ✅ **Done (`v16.0.0`)** | `Input`, `uniform_list`, `Clipboard`, `prompt_for_paths`, async `cx.spawn` auto-poll, MCP modal bridge | Completed |
| **M2: `nexa-meter-studio` v1.0 Core** | ✅ **Done (`v16.0.0`)** | `serial_io.rs` real port discovery & framing, unified target bar, continuous poller, MCP write guard, `.jsonl` GUI replay | Completed |
| **M3: Packaging & Release CI** | 🔜 **Next** | GitHub Actions matrix (Win/macOS/Linux), `.msi`/`.dmg`/`.AppImage`, icons, Win/macOS CJK font smoke test | 1 week |
| **M4: `nexa-data-studio` v1.0 GA** | Pending | Multi-line SQL editor, multi-column virtual grid, schema tree, advisor/diff UI | 2 weeks |
| **M5: `nexa-binary-inspector` v1.0 GA** | Pending | `mmap` paging, Hex/ASCII canvas, visual Flash/RAM bar, PCAPng dissector UI | 2.5 weeks |
| **M6: `nexa-agent-mission-control` v1.0 GA** | Pending | Live SSE/HTTP sync, interactive Approval/Elicitation UI, persistent SQLite ledger | 2.5 weeks |

## 5. Non-Functional Acceptance Gates (GA Release Checklist)

* [x] **Non-Blocking Auto-Poll & Virtualized Table**: `uniform_list` O(viewport) rendering + `cx.spawn` background timer verified in `v16.0.0`.
* [x] **Zero Warnings Dual-Track Build (Linux)**: `cargo check -p nexa-meter-studio --features gpui-host` and `cargo test --workspace` (128/128) pass with 0 warnings.
* [ ] **Cross-Platform CI Matrix**: Pass dual-track build on `windows-latest`, `macos-latest`, and `ubuntu-latest`.
* [ ] **Real Hardware / Release Installer Smoke Suite**: Verify `.msi`/`.dmg`/`.AppImage` on physical USB-RS485 meter, 50MB SQLite DB, ARM Cortex-M `.elf`, and live MCP HTTP server.
