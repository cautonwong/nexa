# AutoForge 文档总索引与唯一现行真相源（Canonical Baseline）

更新日期：2026-12-22（已完成 `VISION-AND-NORTH-STAR.md` 与 `ADR-027` 对齐收敛，消除旧硬件窄化与 Web/GPUI 主次冲突）

## 1. 唯一现行基线（Canonical Baseline · 阅读顺序）

| 顺序 | 文档名称 | 角色 | 状态 |
| --- | --- | --- | --- |
| 0 | VISION-AND-NORTH-STAR.md | 最高愿景北极星：Company-as-an-OS、混合网状拓扑、防越权自我进化、n8n × Orca 借鉴边界 | Active (North Star) |
| 1 | INDEX.md | 根目录总索引、ADR 修订矩阵、配置真源层级与旧名映射表 | Active (SSOT) |
| 2 | PRD-autonomous-rd-factory-v2.3.md | 唯一现行 PRD（对齐 ADR-001 ~ ADR-026、A01–A23 全量整改） | Active (v2.3) |
| 3 | BOT-CATALOG-v5-95-domains.md | 12 部门 / 95 域专业明细定义 | Active (v5) |
| 4 | BOT-CATALOG-v5.1-automation-tiers.md | 95 域 automation_tier 分级（48/29/18）+ 20 核心调度岗降维映射 | Active (v5.1) |
| 5 | STAGE-GATES-AND-PRUNING-MATRIX.md | 硬件 NPI 实例化门禁（G0–G6）与 4 类项目动态裁剪规则 | Active |
| 6 | NON-HARDWARE-BLUEPRINT-MICRO-SAAS.md | 非硬件标杆蓝图（Micro-SaaS）定量门禁、校验器与考题示例 | Active |
| 7 | CORE-SCHEMAS-V1.md | 6 份核心 YAML/JSON Schema（Draft 2020-12）与迁移规范 | Active |
| 8 | COMPETITOR-RESEARCH-2026.md | 2026 竞品深度调研与护城河分析底稿 | Reference |
| 9 | AUDIT-REPORT-2026-12-19.md & AUDIT-RESPONSE-2026-12-19.md | 全量架构审核意见与 A01–A23 逐项闭环答复 | Audit Trail |
| 10 | M0-IMPLEMENTATION-PLAN.md | M0 最小纵切面工程实施计划（目录树 / DDL / API / 安全防作弊 / 6 PR 切片 / 3 道种子考题） | Active (M0 Plan) |
| 11 | MASTER-ROADMAP-M0-M3.md | 全局四阶段演进路线图（M0→M3 目标、契约不变量与 Go/No-Go 标准） | Active (Roadmap) |
| 12 | autoforge-desktop-prototype | 视觉交互原型（已同步 PRD v2.3 / 12 部门；仅作交互参考，非后端技术栈约束） | Reference (Prototype) |
| 13 | archive/ | 已废弃历史版本（PRD v1.2/v2.0/v2.1/v2.2、Bot Catalog v1–v4），禁止作为开发依据 | Archived |

## 2. 全部 ADR 状态与双向修订链（ADR-001 ~ ADR-026）

| ADR | 标题 | 状态 | 修订关联（Amended by / Amends） |
| --- | --- | --- | --- |
| ADR-001 | 生命周期编排与 HITL 门禁 | Accepted | Amended by ADR-011, ADR-021, ADR-026（跨阶段回滚） |
| ADR-002 | 多模型混合路由与预算熔断 | Accepted | Amended by ADR-016, ADR-026（BYOA 代理 / L2 ZDR / 汇率口径） |
| ADR-003 | Docker 沙箱与执行器隔离 | Accepted | Amended by ADR-026（sparse-checkout / RO .git/ 与 verifiers/） |
| ADR-004 | 自动开发-校验-审查闭环 | Accepted | Amended by ADR-022, ADR-026（宿主机确定性路径与防删单测） |
| ADR-005 | Git 集成、发布与运维回流 | Accepted | Amended by ADR-026（旧 Gate 3/4 映射废弃） |
| ADR-006 | 细分领域独立 Bot 架构 | Accepted (Amended) | Amended by ADR-015, ADR-026（旧名映射、20 核心岗+95 技能包） |
| ADR-007 | Bot 知识、技能与持续进化 | Accepted (Amended) | Amended by ADR-010, ADR-013, ADR-022, ADR-026（B24→B95） |
| ADR-008 | 结构/CAD 工具链选型 | Accepted (Amended) | Amended by ADR-026（automation_tier L1/L2/L3 诚实标注） |
| ADR-009 | 硬件与固件工具链选型 | Accepted (Amended) | Amended by ADR-026（旧名映射 + automation_tier 诚实标注） |
| ADR-010 | 知识与技能四层混合存储 | Accepted | Amended by ADR-026（pgvector 独立池/增量 Upsert + 三端原子备份） |
| ADR-011 | 跨 Bot 流转与事件总线 | Accepted (Amended) | Amended by ADR-021, ADR-026（Envelope v2 唯一枚举 / NOTIFY 仅传 event_id） |
| ADR-012 | 桌面端选型与实时动效看板 | Accepted (Amended) | Amended by ADR-026, ADR-027（GPUI 确立为主力驾驶舱，Web 退回移动端审批与只读看板） |
| ADR-013 | 角色来源、能力自知与进化 | Accepted | Amended by ADR-022, ADR-026, ADR-027（20 核心岗承载 95 域技能包 + 不扩权自我进化） |
| ADR-014 | 虚拟企业组织与 KPI 治理 | Accepted | Amended by ADR-015, ADR-025, ADR-027 |
| ADR-015 | 可编排通用虚拟企业 OS | Accepted | Amends ADR-006/014；Amended by ADR-026, ADR-027（stage_gates[] + Process × Bots 正交装配） |
| ADR-016 | 双轨财务账本与支出审批 | Accepted | Amends ADR-002；Amended by ADR-026（单一本位币 + 日终汇率源） |
| ADR-017 | 物理世界最后一公里 | Accepted | Amended by ADR-025, ADR-027（外勤最小权限 RBAC + 可插拔 LocalEdgeAdapter） |
| ADR-018 | 跨项目公共平台货架（CBB） | Accepted | Amended by ADR-026（配置真源层级与 cbb-lock.yaml） |
| ADR-019 | 共享资源池与抢占排期 | Accepted | — |
| ADR-020 | 脱敏进化网关与 BU 机密隔离 | Accepted | Amended by ADR-026（L2 强制本地/ZDR 端点） |
| ADR-021 | 竞品精华吸收矩阵 | Accepted | Amended by ADR-026, ADR-027（n8n 事件/Pin Data × Orca 多窗驾驶舱边界） |
| ADR-022 | evals/ 自动化考场与徽章 | Accepted | Amends ADR-007/013；Amended by ADR-026, ADR-027（不扩权进化回归门禁） |
| ADR-023 | 手机端一次性配对与审批 UX | Accepted | Amended by ADR-026（P0 告警与 PWA 解耦 + 中继 E2EE） |
| ADR-024 | 控制面后端内核技术栈选型 | Accepted | 关闭 A18：7×24 云端无人值守控制面（Go + Python + PG 16） |
| ADR-025 | 多角色 RBAC 与强合规具名签核 | Accepted | 关闭 A21 / A23：5 角色权限矩阵与法务/安全具名责任 |
| ADR-026 | 全量审核整改补丁与契约收敛 | Accepted (Amended) | 关闭 A04–A17 / A20；其中 A17 已由 ADR-027 修订为 GPUI 主力驾驶舱 |
| ADR-027 | 通用虚拟企业 OS、混合网状拓扑与不扩权自我进化 | Accepted (Active) | Amends ADR-012, ADR-026(A17)；确立 Holding OS、7×24 云端+分布式异构员工、防越权契约、n8n×Orca 边界与 `CustomRootView` |

## 3. 核心配置真源层级图（A09）

1. enterprise.blueprint.yaml   (企业级：挂载哪些核心岗/技能包、stage_gates[]、双轨本位币阈值、默认模型档位)

↓ 实例化为项目时被裁剪/覆写

2. project.profile.yaml        (项目级：产品形态 archetype、硬件开关、目标市场、覆盖预算上限)

↓ 与公共仓库解析并冻结生成不可变锁文件（Git 提交 + SHA-256）

3. system-interface.yaml       (跨学科单一事实源：板框/Pinmux/协议/合规约束，改必走 ECNChangeBot)

workflow.lock.yaml          (本次项目裁剪并冻结后的可执行 DAG 与 Trigger 清单)

bot-lock.yaml               (锁定的核心岗与技能包语义化版本 + Eval Badge 哈希)

cbb-lock.yaml               (锁定的公共货架模块版本 + SHA-256)

- **覆盖优先级**：`project.profile.yaml`（不可放宽安全/L2/SoD 红线） > `enterprise.blueprint.yaml` > 系统全局默认底线。

- **主键铁律（A04）**：代码、数据库外键、DAG 边、交接信封与 YAML 一律使用不可变 **`slug`**（如 `evolution-bot`、`pcb-layout-si-bot`）作为唯一主键；表格中的 `B01–B95` 仅作文档阅读索引，严禁作为外键。
