# nexa-autoforge 设计文档

本目录收录 `apps/nexa-autoforge` 依赖的 AutoForge 产品与契约文档（Markdown 版）。来源为本地文档库
`AutoForge-全自动研发工厂/*.md.docx`（由 Markdown 导出的 Word 文件）。原始 `.docx` 因内嵌中文字体（单文件最高 13 MB、全目录约 107 MB）未入库，仅提交纯文本 Markdown。

## 目录

| 文档 | 说明 |
| --- | --- |
| [`VISION-AND-NORTH-STAR.md`](VISION-AND-NORTH-STAR.md) | **最高愿景与野望白皮书**（通用虚拟企业 OS、`流程 × Bots`、多 Agent/多模型员工、元级造人/训人 Bot、高仿 Orca 交互北极星） |
| [`INDEX.md`](INDEX.md) | 源文档库总索引、ADR 修订矩阵与配置真源层级 |
| [`PRD-autonomous-rd-factory-v2.3.md`](PRD-autonomous-rd-factory-v2.3.md) | 产品需求文档 v2.3（现行唯一基线） |
| [`MASTER-ROADMAP-M0-M3.md`](MASTER-ROADMAP-M0-M3.md) | M0–M3 演进路线图 |
| [`CORE-SCHEMAS-V1.md`](CORE-SCHEMAS-V1.md) | 核心契约 JSON Schema（`src/protocol.rs` 的 9 个冻结 `EnvelopeStatus` 来源） |
| [`ADR-001-lifecycle-orchestration-and-hitl-gates.md`](ADR-001-lifecycle-orchestration-and-hitl-gates.md) | 生命周期状态机与 HITL 审批门禁 |
| [`ADR-009-hardware-and-firmware-toolchain-and-subdomains.md`](ADR-009-hardware-and-firmware-toolchain-and-subdomains.md) | 硬件/固件子域与工具链（HIL 串口/烧录/自检边界） |
| [`ADR-011-inter-bot-workflow-and-event-bus.md`](ADR-011-inter-bot-workflow-and-event-bus.md) | Bot 流转编排、事件总线与契约交接 |
| [`ADR-012-desktop-client-and-realtime-canvas-architecture.md`](ADR-012-desktop-client-and-realtime-canvas-architecture.md) | 桌面端选型（Nexa GPUI 主壳）与实时看板架构 |
| [`ADR-024-control-plane-backend-stack.md`](ADR-024-control-plane-backend-stack.md) | 控制面后端技术栈与实时推送网关 |
| [`ADR-025-rbac-and-legal-signoff.md`](ADR-025-rbac-and-legal-signoff.md) | 5 角色冻结 RBAC 权限矩阵与具名人类签核（`src/protocol.rs`、`src/tray.rs`） |
| [`ADR-026-remediation-patch-a04-a20.md`](ADR-026-remediation-patch-a04-a20.md) | 架构审核整改补丁，修订上述多份 ADR |
| [`ADR-027-universal-virtual-enterprise-bot-foundry-and-meta-bots.md`](ADR-027-universal-virtual-enterprise-bot-foundry-and-meta-bots.md) | 通用虚拟企业装配范式（流程 × Bots）、员工创/复/改基因库、元级设计/训练 Bot 与可插拔边缘架构 |
| [`M3-PR1-DELIVERY-REPORT.md`](M3-PR1-DELIVERY-REPORT.md) | M3-PR1 交付报告快照（对应提交 `233cffc`；后续警告清理与登记见 `783cc3f`、`f6a00c2`） |

## 未收录

以下文档仍保留在本地源目录，未纳入本仓库：

- `archive/` 下被取代的历史版本。
- 与桌面壳实现无关的 ADR（002–008、010、013–023）与 `BOT-CATALOG-*`、`COMPETITOR-RESEARCH-2026`、`NON-HARDWARE-BLUEPRINT-MICRO-SAAS`、`STAGE-GATES-AND-PRUNING-MATRIX`、`IPD-BOT-ALIGNMENT-DRAFT`。
- `AUDIT-*` 过程记录与 M0–M2 交付报告（属 autoforge 控制面仓库历史）。
- `autoforge-desktop-prototype` 原型文档。

## 更新方式

源文档更新后，将对应 `.md.docx` 转为 UTF-8 Markdown 覆盖本目录同名文件，保持纯文本、不提交 `.docx`。
