# Nexa 夜间自主研发推进计划（Overnight Autonomous Roadmap）

本文件作为夜间每小时自主研发任务的唯一进度真源（Single Source of Truth）。每次定时运行按顺序认领下一个未完成（`[ ]`）的里程碑，完成编码、单元测试与本地 `git commit`，并更新下方复选框与执行日志。

## 里程碑清单

- [x] **M1 — 5 层微内核 MVP**：`nexa-core`、`nexa-command`、`nexa-settings`、`nexa-workspace`、`nexa-theme`、`nexa-plugin`、`nexa-gpui`、`nexa-sdk`、`nexa-cli`、`workbench-demo` 与 CI。
- [x] **M2 — 桌面系统层与异步运行时**：新增 `nexa-os`（跨平台标准目录、单实例文件锁、系统托盘描述符、DeepLink 路由、Keyring 凭据抽象、自动更新检查器）与 `nexa-runtime`（后台任务池与取消令牌桥接），接入 `nexa-sdk`。
- [x] **M3 — 工作区动态布局操作引擎**：在 `nexa-workspace` 中实现面板动态打开/关闭/移动/分屏、Perspective 切换与 JSON 持久化读写，并补齐完整单元测试。
- [x] **M4 — 真实 GPUI Kit v0.13.0 桌面壳增强**：在 `nexa-gpui` 的 `gpui-host` 特性下完善 Workbench/Dashboard/Sidebar 壳层组件（侧边栏折叠、状态栏、命令面板视图模型、主题色板映射），确保 `--no-default-features` 与单元测试全绿。
- [x] **M5 — 双模插件磁盘加载与 Dock 桥接**：在 `nexa-plugin` 中实现 `plugin.manifest.json` 目录扫描发现、`DockPanelBridge` 面板绑定、权限审计日志与故障降级（Faulted）隔离。
- [x] **M6 — 撤销/重做栈与本地持久化存储**：在 `nexa-command` 中新增 `UndoStack`（撤销/重做事务）；新增 `nexa-storage` 提供轻量级 KV/文档存储与版本迁移框架。
- [x] **M7 — 五大软件形态完整示例与 CLI 端到端验证**：新增 `examples/dashboard-demo`、`examples/ai-workspace-demo`、`examples/hardware-console-demo`、`examples/enterprise-app-demo`，并在测试中端到端验证 `nexa-cli new` 生成的工程结构。
- [x] **M8 — 跨平台发布打包脚本与夜间总验收**：补齐 `scripts/` 打包脚本、完善 `.github/workflows/ci.yml`、执行全量 `cargo test --workspace` 与最终交付报告汇总。

## 执行日志

- **M1**：完成基础 10 个 workspace 成员初始化与 11 项单元测试通过，已推送至 `main`。
- **M2**：新增 `nexa-os` 与 `nexa-runtime` 并接入 `nexa-sdk`（16 项测试通过）。
- **M3**：在 `nexa-workspace` 实现 `WorkspaceManager`（动态 open/close/move/split/focus 面板、多 Perspective 切换、布局合法性校验与 JSON 持久化）并接入 `nexa-sdk` 侧边栏切换命令（19 项测试通过）。
- **M4**：在 `nexa-gpui` 实现 `ShellViewModel`、`CommandPaletteState`、`StatusBarItem`、`ThemeColorPalette` 及 `gpui-kit` v0.13.0 侧边栏/主区桌面壳布局（21 项测试通过）。
- **M5**：在 `nexa-plugin` 实现磁盘 `plugin.manifest.json` 自动发现、`DockPanelBridge` 面板挂载/卸载、权限审计日志与 `Faulted` 故障隔离（22 项测试通过）。
- **M6**：在 `nexa-command` 实现 `UndoableAction` 与有界 `UndoStack`；新增 `nexa-storage`（原子化 `DocumentStore` 与幂等 `MigrationRunner`）并接入 `nexa-sdk`（25 项测试通过）。
- **M7**：补齐五大 PC 软件形态全部 5 个可运行示例（`workbench-demo`、`dashboard-demo`、`ai-workspace-demo`、`hardware-console-demo`、`enterprise-app-demo`），并在 `nexa-cli` 补齐五大形态端到端脚手架生成测试（26 项测试通过）。
- **M8**：补齐 macOS/Linux/Windows 跨平台打包脚本、三端矩阵 CI、更新 `README.md`，全量 26 项测试 0 告警通过并生成 `nexa-overnight.bundle`，全部里程碑收官。
