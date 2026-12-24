# ADR-027：通用虚拟企业装配范式、数字员工锻造库与元级设计/训练 Bot 架构

| 字段 | 内容 |
| --- | --- |
| 状态 | 已采纳（Accepted · 落地于 `apps/nexa-autoforge`） |
| 日期 | 2026-12-22 |
| 关联决策 | 扩展 ADR-001、ADR-011、ADR-012、ADR-015、ADR-022、ADR-025、ADR-026 |
| 契约兼容 | 100% 保留 `CORE-SCHEMAS-V1` 9 态 `EnvelopeStatus` 与 `ADR-025` 5 角色冻结 RBAC |

## 1. 背景与第一性原理（Core Axiom）

前期基线以硬件研发（20 核心岗 + 95 技能包 + HIL 台架）作为最高难度的压力测试蓝图，但也容易让 `apps/nexa-autoforge` 被窄化为“硬件调试外壳”。为回归 **可编排通用虚拟企业操作系统（Universal Virtual Enterprise OS）** 的终极定位，本 ADR 确立三条不可动摇的第一性原理：

1. **员工即 Bot（First-Class Skillful Bot · 任意 Agent / 任意模型无关底座）**：每个员工是一个具备明确技能、行为准则、数据密级与能力徽章的数字生命单元，支持 **自由创建（Create）、自由复制派生（Clone/Fork，保留基因谱系）、自由定制（Customize）**；其底层运行引擎（`AgentRuntimeBinding`）可自由绑定任意外部 Agent（`Claude Code`、`Pi`、`Grok`、`Gemini`、`Codex`、自定义 MCP/A2A Agent）或任意直连 LLM 模型（含本地 Ollama/vLLM），且强制受 `L2-Confidential` 本地/ZDR 端点硬约束与 BYOA 零凭据拦截代理保护。
2. **元引擎自举（Meta-Bots）**：系统内置专门用于 **设计行业流程与锻造新员工（`MetaDesigner`）**、以及 **在隔离考场出题、消费真实世界/董事长打回反馈、多变体赛马调优员工（`MetaTrainer`）** 的元级 Bot。
3. **企业装配公式（Enterprise = Process × Bots + Governance）**：一家虚拟企业本质上由 **行业无关内核** 将 **可复用的行业流程模板（`ProcessTemplate`）** 与 **选配的数字员工阵容（`staffing: slot_id -> bot_id`）** 装配而成，再叠加双轨财务治理与按需挂载的现实世界边缘适配器。

## 2. 架构松绑与五层领域模型

| 层级 | 模块 | 核心职责 |
| --- | --- | --- |
| Layer 1 | `src/bot_foundry.rs` | 数字员工基因模型（`BotSpec`）、谱系追踪（`parent_bot_id` / `generation`）、Create / Clone / Customize、上岗证状态机（`Draft` → `InTraining` → `EvaluatedCandidate` → `CertifiedActive` / `Suspended`） |
| Layer 2 | `src/meta_forge.rs` | `BotDesignerMeta`（按能力缺口锻造新 Bot、按商业意图生成行业流程 DAG）；`BotTrainerMeta`（基于确定性校验与董事长打回样本特训、多变体赛马 Arena、产出候选晋升报告） |
| Layer 3 | `src/enterprise.rs` | `ProcessTemplate`（阶段门禁 + 岗位槽位 + DAG 边 + 无环校验 + 可复制定制）；`EnterpriseInstance`（流程与 Bots 装配、技能覆盖校验、SoD 职责分离校验、不停机热换人、双轨预算熔断、Kill-Switch 急停） |
| Layer 4 | `src/edge.rs` + `src/hil_bridge.rs` | 行业中立的 `LocalEdgeAdapter` 协议与注册中心；硬件 HIL 桥接（`HilBridgeDaemon`）下沉为一种标准边缘适配器，与本地代码接管、线下打样/履约核销等适配器平级插拔 |
| Layer 5 | `src/workspace.rs` + `src/main.rs` | 一人多企控股集团运行态 `AutoForgeWorkspace`：预置跨行业示例企业（Micro-SaaS / 跨境 DTC / 硬件实验室），接通 GPUI 实时交互动作、上下文检查器、本地状态持久化、CLI 与托盘强提醒审批 |

## 3. 两条递归防失控宪法（Constitutional Invariants）

当系统具备“Bot 设计 Bot、Bot 训练 Bot、Bot 复制 Bot”的递归能力后，必须以代码级硬不变量阻断 AI 自嗨与越权失控：

1. **Meta-Bot 严禁自授上岗证（No Self-Certification）**：
   - `BotDesignerMeta` 锻造的新员工与 `BotTrainerMeta` 训练后的候选版本，最高只能达到 `EvaluatedCandidate`；
   - 任何被 `clone` 或 `customize` 修改过的员工自动回到 `Draft`（剥离跨 BU 机密绑定），禁止绕过复检；
   - 晋升 `CertifiedActive` 必须同时满足：**客观考场评分 ≥ 门槛（`score_bps >= pass_threshold_bps`）+ 冻结 RBAC 权限放行（仅 `CHAIRMAN_CEO` / `DOMAIN_ENGINEER`）+ Ed25519 密码学签核**。
2. **真实反馈锚定 + 职责分离（Grounded Training & SoD）**：
   - 董事长对任意企业交付点下的 `REQUEST_CHANGES` / `REJECT` 批注自动转化为高权重 `GroundingFeedback`，驱动 `BotTrainerMeta` 定向修正对应员工基因；
   - 企业装配与岗位热换人强制校验：**DAG 无环**、**在岗员工必须 `CertifiedActive`**、**具备槽位所需技能**、且 **审查/风控槽位与被审查执行槽位禁止绑定同一个 `bot_id`（SoD）**。

3. **7×24 云端无人值守与分布式异构员工网状拓扑**：
   - 本地 PC 允许随时关机或离线；云端无人值守控制面（`ADR-024`）负责 7×24 定时调度、接收外部入站事件与缓冲待签核/P0 告警，本地 `nexa-autoforge` 开机即增量同步。
   - 所有员工 Bot 可分布在不同 PC、云服务器或外部网页 Agent（如 Gemini 网页版执行的市场调研，通过 Webhook / Google Drive / Git / FileSpool 推送带签名/幂等键的 `InboundEvent` 与 `Artifact Handoff Envelope`）。
4. **岗位角色防越权与不扩权自我进化（Role Containment & Bounded Self-Evolution）**：
   - 每个岗位绑定确定性权限契约（工具白名单、连接器白名单、写路径白名单、数据密级）；跨岗仅允许发送 `Artifact Handoff Envelope`，任何越权调用当场 `DENY`、写入 SHA-256 审计链并触发 P0 告警。
   - 员工 Bot 联合 `MetaTrainer` 可持续自我进化（沉淀 Skill Patch / 知识卡 / 校验脚本 / Pin Data 单步重放特训），但进化提案强制通过历史考场回归与**静态权限 Diff 检查**——严禁自我扩权（新增工具、扩大写路径、提高预算或降低密级）。
5. **GPUI `CustomRootView` 架构豁免与防腐纪律**：
   - 正式批准 `apps/nexa-autoforge` 通过 `nexa_sdk::gpui_host::CustomRootView` 渲染独立的 Orca × n8n 高密度驾驶舱（修订 `ADR-012` / `ADR-026 A17`），但必须复用 `nexa-theme` 主题与 `xtask` 质量门禁，并清理旧版 `LiveShellData` 残留。

## 4. 验证标准

1. 覆盖 Create / Clone（谱系保留与降级待审）/ Customize / Meta-Design / Meta-Train / 多变体赛马 / Chairman Ed25519 签核上岗全链路单测。
2. 负向安全测试：未持证 `Draft` Bot 禁止入企；`FIELD_OPS` / `EXTERNAL_VENDOR` / `AUDITOR_READONLY` 禁止签发上岗证；低分未达门槛候选者禁止签发；DAG 环路与 SoD 同体自审被装配器硬拒绝；RFC 8032 Ed25519 Test Vector 1 完整 64 字节签名断言通过。
3. `cargo test -p nexa-autoforge`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo run -q -p xtask -- check-all` 全绿零警告。
