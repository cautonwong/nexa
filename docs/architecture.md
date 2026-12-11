# Nexa 平台架构设计文档

## 1. 设计目标

Nexa 旨在将 `zed-industries/gpui` 的 120 FPS 原生 GPU 渲染能力与 `longbridge/gpui-kit` 的生产级组件/脚本生态封装为一个**稳定、可扩展、隔离底层演进风险**的通用 PC 软件底座：

1. **防腐隔离**：业务应用仅依赖 `nexa-sdk`，由 `nexa-gpui` 统一吸收 GPUI pre-1.0 版本的 API 变更与双后端（`gpui-pre` / `gpui-fast`）差异。
2. **微内核解耦**：所有功能模块以 `PlatformModule` 形式挂载，通过 `ServiceRegistry`、`EventBus`、`CommandRegistry`、`PanelRegistry` 和 `SettingsSchemaRegistry` 协作。
3. **声明式工作区**：统一抽象 Dock 分屏、Tab 组与自由 Grid 网格布局，支持 JSON 序列化与多 Perspective 视角切换。
4. **最小权限双模扩展**：Rust Native Module 提供零开销核心能力；JS/TS 插件通过 `PluginManifest` 与 `Capability` 门控在沙箱内按需授权运行。

## 2. 分层依赖规则

```text
L4: 应用与行业模板 (examples/*, user apps)
        │
        ▼
L3: 双模扩展运行时 (nexa-plugin)
        │
        ▼
L2: 平台微内核 (nexa-core, nexa-command, nexa-settings, nexa-workspace)
        │
        ▼
L1: 设计系统与基础交互 (nexa-theme, gpui-component, gpui-base)
        │
        ▼
L0: 渲染防腐层 (nexa-gpui -> gpui-kit -> gpui / gpui-fast)
```

严禁下层 crate 反向依赖上层 crate；所有内核 crate 在默认 feature 下均为纯 Rust 实现，可在无 GPU 的 CI 环境中秒级编译与执行完整单元测试。

## 3. 演进路线

- **Phase 1（当前已落地）**：完成 8 个核心 crate、脚手架 CLI 与综合示例的 MVP 内核与单元测试闭环，接入 `gpui-kit` v0.13.0 启动入口。
- **Phase 2**：补齐 `nexa-os`（系统托盘、单实例 IPC、Keyring、签名自动更新）与 `tokio` 异步运行时桥接。
- **Phase 3**：集成 `gpui-shell` QuickJS 运行时完成 `DockPanelBridge` 与插件热重载，并在 `gpui-fast` 下开放 `nexa-webview` 逃生舱。
