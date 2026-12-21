# AutoForge 可编排通用虚拟企业操作系统 产品需求文档（PRD v2.3）

| 字段 | 内容 |
| --- | --- |
| 版本 | v2.3（现行唯一基线 · 完成 AUDIT-REPORT-2026-12-19 A01–A23 全量整改） |
| 状态 | 待复审通过后进入 M0 最小纵切面编码 |
| 更新日期 | 2026-12-19 |
| 历史版本 | v1.2 → v2.0 → v2.1 → v2.2（均已移入 archive/）→ v2.3 |
| 配套现行文档 | INDEX.md、BOT-CATALOG-v5-95-domains.md、BOT-CATALOG-v5.1-automation-tiers.md、CORE-SCHEMAS-V1.md、NON-HARDWARE-BLUEPRINT-MICRO-SAAS.md、STAGE-GATES-AND-PRUNING-MATRIX.md、ADR-001 ~ ADR-026 |

**细粒度交互需求继承声明**：`New Enterprise Wizard`、`Bot Studio`、画布 ✎ 编排流程 及移动端 5 类审批卡片等细粒度交互验收标准，完整沿用 `ADR-012` / `ADR-021` / `ADR-022` / `ADR-023` 及归档版 `PRD-autonomous-rd-factory-v2.2.md`。

## 1. 产品定位与降维核心原则

**AutoForge** 是一套 **24×7 运转的「可编排通用虚拟企业操作系统（Virtual Enterprise OS）」**：

- **人类 = 董事长 / CEO**：通过多角色 RBAC（`ADR-025`）协同内部工程师、外勤与外部供应商，聚焦立项、双轨预算审批、强法规具名签核与死锁仲裁。

- **架构降维（****`A12`** **/** **`A13`****）**：运行态采用 **「20 个核心调度岗（Role）+ 95 个按需挂载的专业技能包（Skill Pack）」**，既完整保留 95 域专业知识、脚本与确定性校验器，又将 DAG 协调税压缩 ~75%；95 域全部显式标注 `automation_tier`（48 L1 无头闭环 / 29 L2 估算人审 / 18 L3 物理/闭源依赖）。

- **控制面技术栈（****`ADR-024`****）**：**Go 1.23+**（高并发 FSM、LLM Gateway、BYOA 拦截代理、Egress Proxy、SSE/WS、Ed25519 验签）+ **Python 3.12+**（隔离沙箱内技能/校验/Eval）+ **PostgreSQL 16 +** **`pgvector`**（双连接池隔离，`NOTIFY` 仅传 `event_id` 指针）。

- **唯一配置真源层级（****`A09`** **/** **`CORE-SCHEMAS-V1.md`****）**：`enterprise.blueprint.yaml` → `project.profile.yaml` → 不可变锁文件（`system-interface.yaml` / `workflow.lock.yaml` / `bot-lock.yaml` / `cbb-lock.yaml`）；主键一律使用不可变 **`slug`**，禁用顺位号 `Bxx` 做外键。

## 2. 全量 ADR 索引（ADR-001 ~ ADR-026 · 全部 Accepted）

详见 `INDEX.md` 完整双向修订链。新增核心决议：

- **ADR-024**：控制面后端选型（Go + Python 技能层 + PostgreSQL 16 双连接池）。

- **ADR-025**：5 角色最小权限 RBAC 矩阵 + 5 类强法规/人身安全岗位具名人类责任签核条款。

- **ADR-026**：全量审核整改补丁——`B24→B95` 勘误与 11 旧名映射、唯一 `stage_gates[]` 抽象、**Envelope v2 唯一状态枚举**、单一本位币+日终汇率源、**BYOA 拦截代理**、**L2-Confidential 本地/ZDR 强绑定**、20 核心岗降维、沙箱 `sparse-checkout` 物理隔离、`PG NOTIFY` 指针化、**iOS P0 告警与 PWA 解耦 + 中继 E2EE**、**API-First 双阶段桌面交付**、跨阶段回滚与三端原子快照备份。

## 3. 安全红线与非功能底线

1. **零凭据注入与 BYOA 代理拦截（****`ADR-003`** **+** **`ADR-026`****）**：所有内置与外部 BYOA CLI 均通过宿主机 Go **Intercepting LLM Proxy** 转发，沙箱零 API Key；订阅制 CLI 强制叠加最大轮次与超时硬熔断；`git sparse-checkout` 与只读映射隔离 `.git/` 与 `verifiers/`。

2. **L2 机密不出境（****`ADR-020`** **+** **`ADR-026`****）**：`L2-Confidential` 上下文在网关层强绑定本地私有化或 `zdr_verified: true` 端点，禁止发往普通公有云 API。

3. **职责分离（SoD）与具名法律责任（****`ADR-014`** **+** **`ADR-025`****）**：执行岗永不兼任 `reviewer-role` 与风控岗；涉及专利/隐私/海关/安规/锂电安全强制绑定具名责任人与 `disclaimer_ack: true`。

4. **成本硬约束**：`base_currency` 单一本位币阈值 + 日终汇率折算；Token 三级硬熔断 + 真实法币零自动扣款。

5. **桌面双阶段策略（****`ADR-012`** **+** **`ADR-026`****）**：MVP–M2 用 Web/Canvas（React Flow + Three.js）快速交付可拖拽编排与 3D 预览；自有 **Nexa Rust GPUI** 承担轻量桌面指挥壳与本地串口/HIL 桥接。

## 4. 锁定的 M0 最小纵切面（冻结 ADR 扩张，准备开工）

1. **1 条全自动数字企业首跑线**：按 `NON-HARDWARE-BLUEPRINT-MICRO-SAAS.md` 跑通 `G0–G4` 闭环 + 手机端一次性配对审批 + `evals/` Tier S/R 回归门禁。

2. **2 个硬件标杆岗位技能包样板**：完成 `part-lib-footprint-bot`（L1-Headless-Auto）与 `low-power-bot`（L2-Script-Estimate-HITL）的完整 `bot.manifest.yaml`、`ROLE.md`、`knowledge/`、`skills/`、`verifiers/`、`evals/` 种子考题。

3. **6 份正式 JSON Schema**：按 `CORE-SCHEMAS-V1.md` 落盘 `schemas/` 目录并接入 Go 启动校验。
