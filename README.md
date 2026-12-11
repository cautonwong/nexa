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
