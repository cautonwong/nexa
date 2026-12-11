# Nexa — General-Purpose PC Application Platform on GPUI & GPUI Kit

Nexa 是一个基于 [`zed-industries/gpui`](https://github.com/zed-industries/gpui) 与 [`longbridge/gpui-kit`](https://github.com/longbridge/gpui-kit) 设计的**通用 PC 软件开发底座**，采用 **5 层微内核 + 声明式工作区 + 双模插件沙箱** 架构，用于高效构建跨平台（macOS / Windows / Linux / WebAssembly）高性能原生桌面软件。

## 支持的五大典型 PC 软件形态（Archetypes）

| 软件形态 | 对应枚举 | 典型场景 | 默认布局骨架 |
| :--- | :--- | :--- | :--- |
| **研发与调试工作台** | `AppArchetype::Workbench` | IDE、数据库客户端、API/gRPC 调试台 | ActivityBar + Sidebar + 多标签分屏 Dock + 底部终端/日志 + StatusBar |
| **金融与监控终端** | `AppArchetype::Dashboard` | 行情终端、可观测性大盘、BI 监控 | 可拖拽 `GridLayout` 磁贴网格 + Compact 紧凑密度 + 多工作簿 |
| **AI Agent / 知识工作台** | `AppArchetype::AiWorkspace` | AI 对话与技能编排、本地知识库、笔记软件 | Sidebar + 会话/文档主区 + 工具调用/上下文检查器 |
| **工业 / 硬件上位机** | `AppArchetype::HardwareConsole` | 嵌入式调试台、串口/USB 监控、实时波形分析 | 设备连接侧栏 + 实时波形/寄存器视图 + 协议日志底部栏 |
| **垂直企业客户端** | `AppArchetype::EnterpriseApp` | ERP、CRM、内部审批系统（支持 WebView 逃生舱） | 导航侧栏 + 主从表单/数据表 + 按需原生 WebView 容器 |

## Workspace 分层结构

```text
nexa/
├── crates/
│   ├── nexa-gpui/        # L0/L1: GPUI & gpui-kit v0.13.0 防腐封装层（支持 gpui-host / gpui-fast）
│   ├── nexa-theme/       # L1: 语义化主题 Token、Compact/Comfortable 密度、i18n 资源引擎
│   ├── nexa-core/        # L2: 服务容器 (ServiceRegistry)、类型化事件总线 (EventBus)、Module 生命周期
│   ├── nexa-command/     # L2: 统一命令中心、分级 Keymap、命令面板模糊检索
│   ├── nexa-settings/    # L2: 分层配置存储 (Default < Workspace < User) 与 Schema 注册表
│   ├── nexa-workspace/   # L2: 声明式 Dock/Split/Grid 布局树、Panel 注册与 Perspective 持久化
│   ├── nexa-plugin/      # L3: 双模插件 Manifest、Capability 最小权限沙箱、多插件管理器
│   └── nexa-sdk/         # 应用开发者唯一聚合入口 crate + NexaAppBuilder
├── tools/
│   └── nexa-cli/         # 脚手架 CLI：一键生成 5 类 PC 软件项目骨架
└── examples/
    └── workbench-demo/   # 综合示例：支持无头验证模式与完整 GPUI 桌面窗口模式
```

## 快速开始

### 1. 运行全套平台内核单元测试（无需 GPU/窗口环境）

```bash
cargo test --workspace
```

### 2. 运行示例应用（无头内核自检模式）

```bash
cargo run -p workbench-demo
```

### 3. 启用真实 GPUI + GPUI Kit 桌面窗口运行

```bash
# 默认上游 GPUI 后端
cargo run -p workbench-demo --features gpui-host

# 或启用 GPUI Fast（含原生 WebView 合成支持）
cargo run -p workbench-demo --features gpui-fast
```

### 4. 使用脚手架创建新的 PC 软件项目

```bash
cargo run -p nexa-cli -- new my-console --archetype hardware --output ./my-console
```

## 架构文档

完整设计方案与演进路线图见 [docs/architecture.md](docs/architecture.md)。

## License

Apache-2.0
