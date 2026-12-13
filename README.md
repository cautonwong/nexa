# Nexa — General-Purpose PC Application Platform on GPUI & GPUI Kit

Nexa 是一个基于 [`zed-industries/gpui`](https://github.com/zed-industries/gpui) 与 [`longbridge/gpui-kit`](https://github.com/longbridge/gpui-kit) 设计的**通用 PC 软件开发底座**，采用 **5 层微内核 + 声明式工作区 + 双模插件沙箱** 架构，用于高效构建跨平台（macOS / Windows / Linux / WebAssembly）高性能原生桌面软件。

## 支持的五大典型 PC 软件形态（Archetypes）

| 软件形态 | 对应枚举 | 示例程序 | 默认布局骨架 |
| :--- | :--- | :--- | :--- |
| **研发与调试工作台** | `AppArchetype::Workbench` | `examples/workbench-demo` | ActivityBar + Sidebar + 多标签分屏 Dock + 底部终端/日志 + StatusBar |
| **金融与监控终端** | `AppArchetype::Dashboard` | `examples/dashboard-demo` | 可拖拽 `GridLayout` 磁贴网格 + Compact 紧凑密度 + 多工作簿 |
| **AI Agent / 知识工作台** | `AppArchetype::AiWorkspace` | `examples/ai-workspace-demo` | Sidebar + 会话/文档主区 + 工具调用/上下文检查器 |
| **工业 / 硬件上位机** | `AppArchetype::HardwareConsole` | `examples/hardware-console-demo` | 设备连接侧栏 + 实时波形/寄存器视图 + 协议日志底部栏 |
| **垂直企业客户端** | `AppArchetype::EnterpriseApp` | `examples/enterprise-app-demo` | 导航侧栏 + 主从表单/数据表 + 按需原生 WebView 容器 |

## Workspace 分层结构（11 个核心 Crate + CLI + 5 大示例）

```text
nexa/
├── crates/
│   ├── nexa-gpui/        # L0/L1: GPUI & gpui-kit v0.13.0 防腐封装层、ShellViewModel、命令面板与色板映射
│   ├── nexa-theme/       # L1: 语义化主题 Token、Compact/Comfortable 密度、i18n 资源引擎
│   ├── nexa-core/        # L2: 服务容器 (ServiceRegistry)、类型化事件总线 (EventBus)、Module 生命周期
│   ├── nexa-command/     # L2: 统一命令中心、分级 Keymap、命令面板模糊检索、UndoStack 撤销/重做栈
│   ├── nexa-settings/    # L2: 分层配置存储 (Default < Workspace < User) 与 Schema 注册表
│   ├── nexa-workspace/   # L2: 声明式 Dock/Split/Grid 动态布局引擎、Perspective 切换与 JSON 持久化
│   ├── nexa-storage/     # L2: 原子化本地 JSON 文档存储与有序幂等 MigrationRunner
│   ├── nexa-os/          # L2: 跨平台标准目录、单实例锁、DeepLink、托盘、Keyring 抽象、Semver 自动更新
│   ├── nexa-runtime/     # L2: 后台任务池与协作式 CancellationToken 桥接
│   ├── nexa-plugin/      # L3: 双模插件磁盘发现、Capability 最小权限沙箱、DockPanelBridge、审计与故障隔离
│   └── nexa-sdk/         # 应用开发者唯一聚合入口 crate + NexaAppBuilder
├── tools/
│   └── nexa-cli/         # 脚手架 CLI：一键生成 5 类 PC 软件项目骨架
├── examples/             # 五大 PC 软件形态可运行示例
└── scripts/              # macOS / Linux / Windows 跨平台发布打包与 SHA256 校验脚本
```

## 快速开始

### 1. 运行全套平台单元测试（无需 GPU/窗口环境）

```bash
cargo test --workspace
```

### 2. 运行五大 PC 软件形态示例

```bash
cargo run -p workbench-demo
cargo run -p dashboard-demo
cargo run -p ai-workspace-demo
cargo run -p hardware-console-demo
cargo run -p enterprise-app-demo
```

### 3. 启用真实 GPUI + GPUI Kit 桌面窗口运行

```bash
# 默认上游 GPUI 后端
cargo run -p workbench-demo --features gpui-host

# 或启用 GPUI Fast（含原生 WebView 合成支持）
cargo run -p workbench-demo --features gpui-fast
```

### 4. 使用脚手架创建新的 PC 软件项目与打包发布

```bash
cargo run -p nexa-cli -- new my-console --archetype hardware --output ./my-console
./scripts/package-macos.sh workbench-demo NexaWorkbench 0.1.0 gpui-host
```

## 文档与进度

- 架构设计文档：[docs/architecture.md](docs/architecture.md)
- 研发里程碑记录：[OVERNIGHT_PLAN.md](OVERNIGHT_PLAN.md)

## License

Apache-2.0

## v4.0 旗舰生产级桌面套件与 CLI 工具链

除 12 个核心微内核 crate 外，`apps/` 下提供 4 款生产级原生桌面与 CLI 双模应用（支持 GPUI 实时表格筛选、选中记录检查器联动、交互工具栏与 Toast 反馈）：

- **`nexa-meter-studio`**：DL/T645-2007、Modbus RTU 与 Modbus TCP（7 字节 MBAP 头）协议编解码器，接入 `ProtocolRegistry` 接缝。
- **`nexa-binary-inspector`**：PCAP、PCAPng（SHB/EPB 流）、ELF64（含 `.shstrtab` 节表解析）与 Intel HEX 固件校验分析器。
- **`nexa-data-studio`**：SQLite WAL 引擎、只读安全 SQL 拦截、`EXPLAIN QUERY PLAN` 查询计划分析、游标分页、RFC-4180 CSV 导入/导出与 `VACUUM INTO` SHA-256 在线热备份。
- **`nexa-agent-mission-control`**：MCP `2026-07-28` 多智能体审批控制台、SHA-256 防篡改审计链、OAuth 2.1 PKCE `S256`（RFC 7636）+ 最小权限 `ScopeGuard`，以及本地 HTTP/1.1 控制面服务（`--serve 127.0.0.1:8787`）。

### 常用 CLI 命令

```bash
# 环境与 GPU/显示诊断
cargo run -p nexa-cli -- doctor

# 校验应用目录清单
cargo run -p nexa-cli -- catalogue validate catalogue/nexa-apps.json

# 插件生命周期管理（WASI 0.3 + SHA-256 + SemVer）
cargo run -p nexa-cli -- plugin list --registry ./plugins
cargo run -p nexa-cli -- plugin uninstall <plugin-id> --registry ./plugins

# 启动 Agent 控制面 HTTP 服务
cargo run -p nexa-agent-mission-control -- --serve 127.0.0.1:8787
```

## v5.0 架构演进（对标 2026 开源前沿）

- **MCP `2026-07-28` GA 完整原语**（`nexa-mcp`）：实现 `Mcp-Method` / `Mcp-Name` HTTP 网关级路由鉴权、取代 RFC 7591 的 `ClientIdMetadataDocument` 校验器，以及无状态多轮请求 `MultiRoundTripTask`（SEP-2663）。
- **上下文快捷键与解绑墓碑引擎**（`nexa-command`）：`ContextKeymap` 按焦点层级（`Editor > Workspace > Global`）与图层优先级（`User > Plugin > Default`）确定性解析，支持 `Unbind` 墓碑与同层冲突检测。
- **十万行级虚拟视口切片**（`nexa-gpui`）：`LiveShellData::virtual_window` 无过滤时 O(1) 切片可见窗口 + overscan，避免全表 UI 节点分配；支持数值优先排序与命令面板动作模糊路由。
- **三面可观测性**（CLI NDJSON + MCP 清单 + 原生 GPUI）：`nexa-meter-studio --ndjson` 输出机器可读事件流，`nexa-cli mcp-manifest` 导出全套旗舰应用 MCP `2026-07-28` 工具清单；`nexa-runtime` 提供无锁 `RuntimeMetrics` 延迟分位（`p50`/`p95`/`p99`）快照。

## v6.0 生产级桌面与安全运维闭环

- **多显示器窗口越界自愈**（`nexa-workspace`）：`clamp_window_to_displays` 防止外接显示器拔出后窗口落到屏幕外（Ghost Window），支持原子持久化恢复。
- **配置 Schema 强校验与版本化幂等迁移**（`nexa-settings`）：`SettingsSchemaValidator` + `SettingsMigrator` 保障大版本升级时配置平滑迁移、越界值即时拦截。
- **插件供应链安全**（`nexa-plugin`）：RFC 2104 HMAC-SHA256 多密钥发布者签名（通过 RFC 4231 官方向量）、吊销清单与升级提权检测。
- **三端二进制 + 工业电表 + SQLite 运维闭环**：`nexa-binary-inspector` 覆盖 Linux ELF64 / Windows PE32+ / macOS Mach-O 64；`nexa-meter-studio` 内置 DL/T645-2007 标准 DI 字典与 BCD 工程量解码；`nexa-data-studio` 集成 `--wal-stats`/`--wal-checkpoint`/`--vacuum`/`--export-ndjson`；`nexa-agent-mission-control` 接入 `POST /mcp/gateway` 网关头鉴权与实时 `RuntimeMetrics` 延迟分位遥测。

## v7.0 企业级权限体系、图标/WebView 接缝与自动发布闭环

- **企业级用户、角色与权限引擎（RBAC）**（`nexa-core::rbac`）：内置 `RbacManager`、PBKDF2-HMAC-SHA256 密码加盐哈希（RFC 2898）、连续失败暴力破解锁定、会话令牌 TTL 与吊销、`Deny` 优先于 `Allow` 的细粒度权限判定、开箱即用的 `admin` / `operator` / `auditor` / `viewer` 四大角色以及脱敏原子持久化。
- **语义化图标注册表与按需 WebView 接缝**（`nexa-gpui::icons` & `webview`）：`IconRegistry` 内置 16 个高频工程 SVG 图标并带 XSS 清洗校验；`WebViewHost` 默认零 CEF 侵入（原生系统 WebView 优先，仅按需启用独立进程 CEF 插件），严格受 `Capability::WebViewEmbed` 与 HTTPS/Loopback 白名单管控。
- **WCAG 2.1 对比度门禁与 GPUI 视觉打磨**（`nexa-gpui::verify` & `archetypes`）：新增 `wcag_contrast_ratio` / `audit_theme_contrast` 自动化主题对比度审计；实时数据表支持斑马纹、选中行左侧高亮指示条、`Showing X / Y` 过滤计数与 `⌘K` 快捷键徽章。
- **硬件串口轮询模板 + ELF64 符号与反汇编 + 自动发版 CI**：`nexa-meter-studio` 新增串口配置与 Modbus TCP 批量合并轮询告警模板（`--poll-template`）；`nexa-binary-inspector` 新增 ELF64 `.symtab`/`.dynsym` 符号检索（`--symbols`）与纯 Rust x86_64 指令反汇编器（`--disasm`）；`.github/workflows/release.yml` 配合 `nexa-cli release-manifest` 在推送 `v*.*.*` 标签时自动构建三端产物、汇总 `SHA256SUMS.txt` 并发布 GitHub Release。

## v8.0 零信任审计闭环、串口流重组、加密快照与 SQLite 索引顾问

- **内核级防篡改 SHA-256 审计链与 RBAC 守卫**（`nexa-core::audit`）：`AuditLog` 串联每条安全事件的 `prev_hash -> entry_hash` 并支持 JSONL 原子持久化与篡改检测；`authorize_and_audit` 将会话校验、Deny-overrides-Allow 鉴权与自动审计记录收敛为单一原语。
- **跨平台串口发现与 DL/T645 分片流重组**（`nexa-os::serial`）：新增 `discover_serial_ports`、`SerialTransport` 抽象与工业级 `Dlt645StreamFramer`，解决真实串口通信中粘包、拆包、`0xFE` 唤醒字节与噪声重同步问题。
- **离线加密快照封装与结构化 Diff**（`nexa-storage::snapshot_io`）：基于 Encrypt-then-MAC（`SHA256-CTR + HMAC-SHA256`）实现离线气隙环境下的配置/数据安全导出导入，并支持 `diff_snapshots` 键级差异分析。
- **Agent 控制面 RBAC HTTP 闭环**（`nexa-agent-mission-control`）：实装 `POST /auth/login`（PBKDF2 签发 Bearer 令牌）、`POST /rbac/authorize` 与 `GET /rbac/audit`（实时返回 `chain_valid` 校验结果与防篡改日志）。
- **SQLite 索引建议器与双库 Schema Diff**（`nexa-data-studio`）：新增 `--advise <db> <sql>`（解析 `EXPLAIN QUERY PLAN`，识别全表扫描与临时 B-Tree 排序并生成 `CREATE INDEX` 建议）和 `--schema-diff <db_a> <db_b>`（输出表/列/类型/索引差异与迁移 SQL 提示）。

## v9.0 无障碍键盘焦点环、W3C 分布式追踪与国际电表 DLMS/COSEM

- **GPUI 无障碍树审计与键盘焦点环导航**（`nexa-gpui::a11y`）：对齐 2026 年 12 月独立发布的 `zed-industries/gpui` 无障碍规范，实现 `A11yNode` / `FocusRing`（`Tab`/`Shift-Tab` 循环跳转并自动跳过禁用/隐藏控件）、`A11yPreferences`（`reduced_motion` 动画归零与字号缩放）以及 CI 级 `audit_a11y_tree` 门禁。
- **零依赖 W3C TraceContext 与 OTLP JSONL 追踪**（`nexa-runtime::tracing` + `nexa-agent-mission-control`）：完整实现 W3C `traceparent` 解析/子 Span 派生与 `SpanCollector` JSONL 导出；Agent HTTP 控制面全链路透传 `traceparent` 响应头并开放 `GET /traces` 实时查询。
- **国际电表标准 IEC 62056 DLMS/COSEM**（`nexa-meter-studio::dlms`）：新增 HDLC Type-3 成帧/解帧器（内置标准 CRC-16/X.25 `0x906E` 向量校验的 HCS/FCS）与 OBIS 6 字节字典解码（`--decode-obis` / `--encode-hdlc` / `--decode-hdlc`），实现 DL/T645-2007 + Modbus RTU/TCP + DLMS/COSEM 三大工业电力协议全覆盖。

## v10.0 里程碑：100+ 测试全绿、WebView 遮挡协调、MCP 限流熔断、Cortex-M 固件分析与防变砖更新

- **GPUI + OS WebView 覆盖层遮挡协调**（`nexa-gpui::webview`）：针对真实 GPUI 桌面应用中原生 OS WebView 遮挡命令面板与模态弹窗的 Z-Order 痛点，落地引用计数 `WebViewOverlayCoordinator`，首个弹窗打开时自动隐藏 WebView，全部弹窗关闭后精准恢复。
- **MCP 网关令牌桶限流与三态熔断器**（`nexa-mcp::resilience` + `nexa-agent-mission-control`）：对标 Linux Foundation `agentgateway`，内置按调用方/工具隔离的 `TokenBucketLimiter` 与 `Closed/Open/HalfOpen` 熔断器；`POST /mcp/gateway` 超限时实时返回 HTTP `429 Too Many Requests` 与 `retry_after_ms`。
- **ARM Cortex-M 固件向量表与 Thumb-16 反汇编**（`nexa-binary-inspector::cortex_m`）：支持 `--cortex-m <bin> [--base <hex>]`，校验初始主栈指针 `MSP` SRAM 合法性、自动识别并掩码异常向量表 Thumb 位（`addr & !1`），并反汇编 `Reset_Handler` 处的 16 位 Thumb 指令。
- **防变砖事务化桌面更新器**（`nexa-os::vault::TransactionalUpdater`）：对标 Tauri v2 原子回滚机制，更新前先做 SHA-256 校验并保留 `.bak` 备份；新版本健康检查通过后 `confirm_healthy()` 提交清理，失败则 `rollback_to_previous()` 原子回退至上一可用版本。

## v11.0.0 里程碑（YouTube 架构深度调研落地）

- **`nexa-mcp::trifecta`（Archestra MCP Gateway 模式）**：确定性工具调用策略引擎（`Allow` / `RequireApproval` / `Block`）与 **Lethal Trifecta**（`PrivateData` + `UntrustedContent` + `ExternalEgress`）三腿链实时截断，自动在 `tools/list` 发现阶段隐藏被阻断工具。
- **`nexa-mcp::enterprise` + `nexa-agent-mission-control`（LiteLLM Enterprise MCP 模式）**：双层资源治理（`AccessGroup` 服务器白名单 + 跨服务器 `CrossServerToolset` 风险分级）、微美元级精确计费账本（服务器默认单价 + 单工具覆盖单价）、团队 `soft_budget_microusd` 软告警与 `max_budget_microusd` 硬熔断（HTTP `402 Payment Required` / `403 Forbidden`），开放 `POST /mcp/enterprise/evaluate` 与 `GET /mcp/enterprise/budgets`。
- **`nexa-gpui::chrome`（gpui-kit & Better Stack 性能实测洞察）**：Wayland 客户端装饰（CSD）`WindowChromeSpec` 指针命中分类（拖拽/缩放边框/最小化/最大化/关闭）、`BootstrapGuard` 强制主题与组件注册顺序防启动 Panic，以及 `FrameBudgetProfiler`（60fps/120fps 帧预算 P50/P95/P99 + 未变更子树缓存命中率诊断）。
- **`nexa-gpui::sandbox`（gpui-shell QuickJS 能力边界模式）**：默认拒绝的嵌入式脚本/插件能力沙箱（`ExtensionSandbox`），强制路径遍历（`..`）拦截、工作区前缀白名单与 SSRF 回环/云元数据地址防护（`127.*` / `169.254.*` / `localhost`）。

## v12.0.0 里程碑（顶流 PC 软件 UI/UX 深度调研 Wave 1 落地）

- **`nexa-command::frecency`（Raycast / Linear 模式）**：模糊子序列高亮匹配 + 指数衰减 Frecency 排序 + 工作区上下文加权（Context Boost）+ 内联快捷键教练与快捷键掌握率统计。
- **`nexa-gpui::ux_audit`（Raycast 2.0 Native-Feel Audit + WCAG 2.2 SC 2.4.12）**：原生质感发布门禁（拦截 `cursor: pointer` 列表行、切页淡入动画、阻塞弹窗、缺少 `tabular-nums`、冷启动 `>150ms` 与 RAIL `>100ms` 延迟）与几何级键盘焦点防遮挡校验。
- **`nexa-runtime::optimistic`（Linear 乐观 UI + 慢任务体验准则）**：`OptimisticStore` 本地瞬时响应并在服务端拒绝时精准回滚重放后续编辑；`SlowJobTracker` 支持分片流式结果、吞吐率诚实 ETA 与无阻塞取消。
- **`TODAY_TODO.md`**：沉淀三波桌面 UI/UX 专业化路线图（Wave 1 已完成，Wave 2 `v12.5.0` / Wave 3 `v13.0.0` 就绪）。

## v15.0.0 里程碑（跨平台稳定性、高频示波器、固件内存预算与隐私混合路由）

- **`nexa-core::flight_recorder`（Zed / Sentry 跨平台稳定性模式）**：有界环形 `FlightRecorder`（零后台静默上报）、`scrub_pii` 确定性脱敏（Bearer/API Key/password/邮箱/IPv4）与 `compute_crash_fingerprint` 跨平台 SHA-256 崩溃聚类指纹。
- **`nexa-gpui::waveform`（Rerun.io / Saleae Logic 2 高频波形引擎）**：精确 LTTB（Largest-Triangle-Three-Buckets）降采样 + 像素列极值包络（`downsample_minmax_envelope`，单点尖峰绝不丢失）+ 带噪声滞回的示波器上升/下降沿触发器（`find_edge_trigger`）。
- **`nexa-binary-inspector::mem_map`（STM32CubeIDE Build Analyzer 模式）**：ELF64 `SHF_ALLOC` 节区 Flash/SRAM 内存预算分析器（`--mem-map --flash-kb <N> --sram-kb <N>`），精准识别 `.text`/`.rodata`/`.data`/`.bss` 溢出与 Top-N 最大节区。
- **`nexa-mcp::router`（企业隐私混合模型路由）**：`HybridModelRouter` 强制 `Restricted` 涉密数据仅路由至本地健康模型（本地不可用即 Fail-Closed 绝不泄露到云端）；云端回退前执行确定性密钥脱敏并按上下文与微美元单价择优路由。


### v15.0.0 — `nexa-meter-studio` Real Native GPUI Desktop GUI (`--features gpui-host`)
- **Zero-Placeholder Real GPUI Window**: Fixed `launch_desktop_host` live-data binding and wired `nexa-meter-studio` end-to-end into `gpui-kit` v0.13.0 with zero warnings under `--features gpui-host`.
- **Interactive Telemetry Table + Contextual Inspector**: Click any register/frame row to dynamically update the right-hand Figma/Xcode-style `ContextualInspectorModel` with `NumericTabular` readings, alarm badges, and `"UI on top, CLI underneath"` copyable CLI equivalents.
- **Live LTTB + MinMax Oscilloscope**: Real `LineChart` fed by 2,000-sample `downsample_lttb` + `downsample_minmax_envelope` + `find_edge_trigger` with one-click **Inject 385V Spike** & **Undo** toast recovery.
- **Interactive Frecency `⌘K` Palette, Workspace Presets & Non-Blocking Toasts**: Clickable `FrecencyPaletteRanker` command palette, `WorkspacePresetManager` switcher (`Meter Debug` / `Stress` / `Capture` / `Reset`), Blender-style floating toast stack with Undo/Dismiss, `StatusBarJobCapsule` progress bar, and live 120Hz `FrameBudgetProfiler` readout.
- **Launch Locally**: `cargo run -p nexa-meter-studio --features gpui-host`
