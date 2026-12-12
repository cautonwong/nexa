# Nexa 四阶段进化路线图（v0.2 → v1.0）

本文档定义了 `nexa`（基于 Rust + GPUI + GPUI Kit 的通用 PC 软件微内核平台）从当前原型验证阶段（M1–M9 / v0.1）向生产级通用桌面底座演进的四个阶段。

---

## 核心定位与设计原则

1. **防腐层隔离上游波动**：所有业务应用与 Demo 仅依赖 `nexa-sdk`，绝不直接依赖裸 `gpui`，隔离 Zed 上游社区暂停或 API 破坏性变更的风险，并支持 `gpui-host` / `gpui-fast` 双后端平滑切换。
2. **微内核 + 强边界**：内核只提供稳定抽象（事件、命令、工作区、主题、插件生命周期、持久化、MCP、OS 集成），业务领域逻辑按插件或宿主应用装配。
3. **不盲写、强验证**：每个阶段必须通过 `cargo test --workspace`（零告警、100% 通过）以及真实 GPUI 窗口渲染截图验收。

---

## Phase 1（v0.2）：原生工作台与 GPUI 深度融合

**目标**：让外壳从"静态布局"升级为真正可交互的现代桌面工作台。

- **真实可拖拽分屏与多标签页 (`nexa-gpui`)**：
  - 将 `ShellViewModel` 与 `gpui-component` 的 `h_resizable` / `v_resizable` / `resizable_panel` 绑定，支持鼠标拖拽调整侧边栏、主工作区、右侧检查器与底部抽屉比例。
  - 集成 `gpui-component::tab::{TabBar, Tab}`，支持多文档/多面板标签页打开、切换与关闭。
  - 状态栏展示当前渲染后端标识（`GPUI-Fast` vs `GPUI-Upstream`），支持一键启用 `gpui-fast` 特性。
- **原生菜单与系统钥匙串 (`nexa-os`)**：
  - 新增 `AppMenuSpec` / `MenuSection` / `MenuEntry` 跨平台原生菜单抽象，并在 GPUI 启动时通过 `cx.set_menus(...)` 注册。
  - 新增 `OsKeyringBridge`（探测 macOS Keychain / Linux Secret Service / Windows Credential Manager，无守护进程环境自动回退到 `0600` 加密文件库 `EncryptedFileSecretStore`）。

**验收标准**：
- `nexa-os` 与 `nexa-gpui` 新增单元测试 100% 通过。
- `hardware-console-demo --features gpui-host` 在 headless Wayland 下真实渲染可拖拽分屏句柄与 TabBar 并通过视觉检查。

---

## Phase 2（v0.3）：AI Native（MCP Host）与安全插件边界

**目标**：成为首批原生支持 Model Context Protocol（MCP）与标准化 WASM Component 插件契约的 Rust PC 平台。

- **MCP Host 协议层 (`crates/nexa-mcp`)**：
  - 实现 MCP JSON-RPC 2.0 协议模型：`initialize`、`tools/list`、`tools/call`、`resources/list`、`resources/read`、`prompts/list`。
  - 实现真实子进程 `StdioMcpTransport`（标准输入/输出行分隔 JSON-RPC 2.0）及远程 `StreamableHttpConfig` 传输描述。
  - 实现 `McpHost`：多 Server 注册与健康状态、命名空间工具路由（`server/tool`）、可编程 `ConsentPolicy`（`AllowAll` / `AllowList` / `DenyList` / `RequireApproval` 人工确认回调）与全量审计记录 `McpAuditRecord`。
- **WASM Component 插件契约 (`crates/nexa-plugin` + `wit/nexa-plugin.wit`)**：
  - 定义标准 WIT 接口 `nexa:plugin/lifecycle@0.3.0` 与 `nexa:plugin/host@0.3.0`。
  - 新增 `PluginRuntimeKind::WasmComponent`、`WasmSandboxPolicy`（内存上限、fuel 限额、能力白名单）与 `WasmComponentHost` 抽象，按特性门控接入 `wasmtime` 以避免默认构建膨胀。

**验收标准**：
- 通过真实本地子进程 Mock MCP Server 跑通 `StdioMcpTransport` 端到端集成测试（握手 → 列举工具 → 调用工具 → 权限拒绝审计）。
- `nexa-plugin` 通过 WASM Component 契约与沙箱策略校验测试。

---

## Phase 3（v0.5）：Local-First 离线同步与多端协作内核

**目标**：基于现有 SQLite WAL + FTS5，提供开箱即用的离线优先数据同步引擎。

- **混合逻辑时钟与变更日志 (`crates/nexa-storage::sync`)**：
  - 实现 `HlcTimestamp` 与 `HlcClock`（物理毫秒 + 逻辑计数器 + 节点 ID，单调全序）。
  - 在 SQLite 内维护 `_nexa_changelog`（append-only 增量操作日志）、`_nexa_applied_ops`（幂等去重表）与 `_nexa_sync_peers`（对端游标表）。
- **增量同步与冲突合并引擎 (`LocalFirstStore`)**：
  - 每次 `put`/`delete` 自动原子写入文档表 + FTS5 索引 + 变更日志。
  - 支持 `pull_changes_since(cursor)` 导出 `SyncBatch` 与 `apply_remote_batch(batch, MergeStrategy)`（支持 `LastWriteWins` 及 JSON 对象级字段合并 `JsonObjectFieldMerge`）。
  - 删除采用 Tombstone 墓碑机制，保证断网重连与重复投递幂等收敛。

**验收标准**：
- 双独立 SQLite 节点离线并发编辑同一文档、互相交换 `SyncBatch` 后状态 100% 一致收敛，重复重放幂等。

---

## Phase 4（v1.0）：旗舰参考应用闭环与生产发布体系

**目标**：以垂直旗舰场景验证全栈能力闭环，达到可对外交付的 v1.0 稳定基线。

- **旗舰应用闭环 (`examples/hardware-console-demo`)**：
  - 面向嵌入式 / 智能电表上位机场景，打通 `nexa-gpui`（可拖拽分屏 + 多标签页 + 原生菜单）+ `nexa-storage`（SQLite WAL + FTS5 + Local-First 报文与标定同步）+ `nexa-mcp`（AI 诊断工具桥接 + 写寄存器审批策略）+ `nexa-os`（单实例 IPC + 钥匙串 + 更新校验）。
- **版本与分发体系**：
  - 全工作区统一升级至 `1.0.0`，补齐三端打包脚本（`.dmg` / `.msi` / `.AppImage`）与 Matrix CI 校验。
  - 所有核心模块保持零告警、`cargo test --workspace` 100% 通过，并产出真实 GPUI 运行截图归档。
