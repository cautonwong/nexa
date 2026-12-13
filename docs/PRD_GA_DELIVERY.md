# Nexa Flagship Desktop Suite — Production GA Delivery PRD (v1.0.0)

* **Repository**: `https://github.com/cautonwong/nexa`
* **Current Baseline**: `v17.0.0` (128/128 workspace tests, 0 warnings, **M1 + M2 + M3 Complete**)
* **Author**: Engineering Readiness Audit
* **Target**: Production-Ready GA (v1.0.0) Cross-Platform Native Desktop Delivery (Windows / macOS / Linux)

## 1. Executive Summary: Live GA Progress

With **M1 (Shared GPUI GA Core)**, **M2 (`nexa-meter-studio` Hardware & Continuous Polling)**, and **M3 (Cross-Platform Native GUI Packaging & Dual-Track CI/Release)** now implemented and verified in `v17.0.0`, **`nexa-meter-studio`** is ready for tagged GitHub Release (`v17.0.0`) and real-hardware bench sign-off!

### Readiness Scorecard (Updated for `v17.0.0`)

| Component / App | Backend / Protocol Core | Native GPUI UX & Interaction | Real Hardware / OS Integration | Packaging, Signing & Release | Overall Distance to GA |
| :--- | :---: | :---: | :---: | :---: | :--- |
| **Shared Shell (`nexa-gpui`)** | 90% | **90%** *(M1 Done)* | **80%** *(M1 Done)* | **90%** *(M3 Done)* | **Ready for Release Tag** |
| **1. `nexa-meter-studio`** | **95%** *(M2 Done)* | **90%** *(M2 Done)* | **85%** *(M2 Done)* | **90%** *(M3 Done)* | **Ready for v1.0 RC Tag** |
| **2. `nexa-data-studio`** | 75% | 45% | 55% | 50% | **~2 weeks** (M4: SQL editor + virtual grid + schema tree) |
| **3. `nexa-binary-inspector`** | 80% | 40% | 45% | 50% | **~2.5 weeks** (M5: mmap paging + Hex/ASCII + Flash/RAM bar) |
| **4. `nexa-agent-mission-control`** | 80% | 40% | 35% | 50% | **~2.5 weeks** (M6: live HTTP/SSE sync + persistent SQLite ledger) |

## 2. Completed Milestones (`M1` + `M2` + `M3` in `v17.0.0`)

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
* [x] **3-OS Dual-Track CI (`.github/workflows/ci.yml`)**: Runs `cargo test --workspace`, `cargo check -p nexa-meter-studio --features gpui-host`, `catalogue validate`, `ux-audit`, and `--list-ports` on `ubuntu-latest`, `macos-latest`, and `windows-latest`.
* [x] **Native Desktop Installers (`packaging/`)**:
  * **Windows**: WiX v4 `packaging/windows/nexa-meter-studio.wxs` + `build-msi.ps1` (`.msi` + Start Menu shortcut + optional `signtool` Authenticode signing hook).
  * **macOS**: `packaging/macos/Info.plist.template` + `build-dmg.sh` (`.app` bundle + `.dmg` + optional `codesign` hook).
  * **Linux**: `packaging/linux/nexa-meter-studio.desktop` + `build-appimage.sh` (`.AppImage` / portable `AppDir` + 256×256 PNG & SVG desktop icon).
* [x] **Automated GitHub Release (`.github/workflows/release.yml`)**: Builds `--features gpui-host` release binaries on all 3 OSes, packages native installers, generates unified `SHA256SUMS.txt` + `release-manifest.json`, and publishes on `v*.*.*` tag push.

## 3. Remaining Milestones (`M4` – `M6`)

### M4: `nexa-data-studio` v1.0 GA (Next)
* [ ] Multi-line SQL editor (`Cmd/Ctrl+Enter`), query history, syntax/error feedback.
* [ ] Multi-column virtualized result grid over `uniform_list`.
* [ ] Left schema tree + `open-file:` wiring for `.db`/`.csv` + visual `--advise`/`--schema-diff` inspector.

### M5: `nexa-binary-inspector` v1.0 GA
* [ ] Zero-copy `mmap` paging (`memmap2`) for 2GB+ firmware/PCAP files.
* [ ] Interactive Hex + ASCII + clickable ELF/Cortex-M symbol split view (`Cmd+G`, byte search).
* [ ] Visual Flash/RAM memory map bar + PCAPng protocol dissector tree.

### M6: `nexa-agent-mission-control` v1.0 GA
* [ ] Live GUI ↔ `--serve` HTTP/SSE control-plane sync.
* [ ] Interactive Approval Queue & Elicitation forms with TTL countdowns.
* [ ] Persistent SQLite audit & budget ledger + local MCP Server process manager.
