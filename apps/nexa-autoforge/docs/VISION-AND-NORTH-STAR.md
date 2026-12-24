# AutoForge & `nexa-autoforge` 愿景与野望白皮书（Vision & North Star）

| 字段 | 内容 |
| --- | --- |
| 状态 | Active（最高愿景北极星文档） |
| 日期 | 2026-12-22 |
| 适用范围 | AutoForge 通用虚拟企业操作系统 & `apps/nexa-autoforge` 原生桌面主权控制台 |
| 上位公理 | `企业 = 行业流程 × Bots 选择`；`员工 = 可创/复/改、任意 Agent/模型驱动的技能 Bot`；`自举 = 专门设计与训练 Bot 的元级 Bot` |

---

## 1. 文明尺度的野望：把「公司」本身做成操作系统（Company-as-an-OS）

过去一百年，人类用“有限责任公司”作为组织协作容器，靠招人、开会、口头制度与层级汇报运转业务，承担着极高的科斯交易与协调成本。过去二十年，SaaS 把工具数字化了，但驱动工具的仍是几十上百个全职人类。过去两年，AI Agent 把单个任务自动化了，但行业普遍困在“多 Agent 微信群聊”或“多开编程终端”的局部范式里。

**AutoForge 的终极野望，是把「任意形态的一家企业」操作系统化、代码化、可自举化：**

- **不绑定单一行业**：硬件研发、Micro-SaaS、跨境 DTC 品牌、投研/咨询机构、内容传媒工作室、贸易供应链、法务财税服务所、独立游戏团队……一切商业组织都是同一套确定性内核上的可编排实例，硬件研发只是其中最具挑战性的压力测试蓝图，绝非边界。
- **从“单家企业”到“一人控股集团 OS（Holding OS）”**：一个人类坐在 `nexa-autoforge` 桌面前，以董事长/企业主身份，同时孵化、编排、监控、治理并持有 N 家不同赛道的虚拟企业——独立蓝图、独立本位币账本、独立 `L2-Confidential` 机密域，但共享同一套主权审批、资金总闸、P0 急停与跨企业人才库。
- **重塑商业资产形态（Enterprise Blueprint Economy）**：未来人们共享和交易的不只是代码片段或 Prompt，而是可一键实例化、自带行业流程门禁、风控内控、确定性校验器与 `evals/` 能力徽章的**完整企业蓝图**与**身经百战的数字员工基因**。

---

## 2. 三大第一性原理公理

### 公理一：`一家企业 = 一定的（行业）流程 × Bots 的选择`
- **行业流程（Process Template）** 与 **数字员工（Bots）** 彻底正交解耦。
- **流程** 定义阶段门禁（`stage_gates[]`）、岗位槽位（`slots`）、有向无环交接契约（DAG `edges`）、职责分离（SoD）与财务/合规红线；流程本身可创建、复制、裁剪、版本化。
- **Bots 的选择（Staffing）** 像排兵布阵一样将持证上岗的数字员工装配到对应槽位，支持业务运行期间**不停机热替换（Hot-Swap）**与跨企业复用。

### 公理二：`每个员工是具备特定技能、可自由创建/复制/定制、且可由任意 Agent 或任意模型驱动的 Bot`
- **一等公民数字人才**：每个 Bot 拥有不可变 `bot_id`、版本号、技能槽（`skills`）、行为准则（`persona_directives`）、写路径白名单、数据密级与能力徽章。
- **自由创建（Create）**：从零定义任意新工种与新技能组合。
- **自由复制与谱系继承（Clone / Fork）**：一键把满级老员工“细胞分裂”成 N 个分身，完整保留基因谱系（`parent_bot_id` / `generation`）并自动剥离跨 BU `L2-Confidential` 机密权限，让新开的子公司第一天就拥有资深团队。
- **自由定制（Customize）**：按需增减技能包、调节风格/风险偏好、切换底层执行引擎与模型，升版后自动进入待复检态确保安全。
- **任意 Agent + 任意模型无关底座（Agent & Model Agnostic Substrate）**：
  - 单个 Bot 的底层大脑与执行手脚**完全自由插拔**：
    - **外部 Agent 运行时**：`Claude Code`、`Pi`、`Grok Agent`、`Gemini CLI`、`Codex`、`OpenCode`、自定义 MCP / A2A Agent 等；
    - **任意直连模型**：Anthropic Claude、Google Gemini、xAI Grok、OpenAI GPT、DeepSeek、本地私有化 Ollama / vLLM 等。
  - **跨模型对抗式职责分离（Cross-Model SoD）**：例如执行岗绑定 Claude Code 或 Pi，独立审查/风控岗强制绑定 Gemini 或 Grok，从底层消灭单一模型家族的同源盲区。
  - **安全红线穿透一切 Agent/模型**：无论绑定哪家 Agent/模型，所有请求必须穿透宿主机 BYOA Intercepting Proxy（沙箱零 API Key 注入），且 `L2-Confidential` 数据强制拦截普通公有云端点，仅允许本地私有化或 `zdr_verified: true` 端点。

### 公理三：`存在专门设计和训练 Bot 的元级 Bot（Meta-Bots 递归自举引擎）`
- **元级架构与造人 Bot（`MetaDesigner`）**：人类只需表达商业意图，它能自动推演行业流程 DAG、拆解岗位槽位，并在人才库出现缺口时自动锻造新员工草案与配套确定性考卷（`EvalSuite`）。
- **元级驯化与考评 Bot（`MetaTrainer`）**：虚拟企业的“企业大学与炼丹师”。消费确定性校验器报错、真实业务指标滑坡、以及**董事长本人的每一次打回批注（Chairman Rejection Grounding）**，对员工定向特训、补齐技能与防呆准则。
- **跨 Agent / 跨模型进化赛马场（Evolutionary Arena）**：针对关键岗位一键 Fork 出多个变体（不同风险策略，甚至分别绑定 Claude / Pi / Grok / Gemini 等不同引擎）在统一考场同台竞技，客观跑分胜出者提名给董事长拍板换装。

---

## 3. 递归自举下的防失控宪法（护城河核心）

大模型能力终将商品化，真正让虚拟企业能够花真钱、对外履约、承担法律责任的护城河是**“AI 自治与人类问责之间的信任宪法”**：

1. **Meta-Bot 严禁自授上岗证**：造人 Bot 与训练 Bot 最高产出 `EvaluatedCandidate`；任何新造、克隆、定制或训练后的 Bot 要正式上岗，必须通过客观考场门槛 + 5 角色 RBAC 校验（仅 `CHAIRMAN_CEO` / `DOMAIN_ENGINEER`）+ Ed25519 密码学签核。
2. **真实世界硬反馈锚定**：严禁训练 Bot 自己出主观题给自己打满分导致“AI 自嗨闭环”；评估必须锚定确定性 Verifier、真实商业结果与董事长打回反馈。
3. **现代公司内控代码化**：9 态不可变状态机、SoD 执行与审查永不同体、双轨预算（Token 三级熔断 + 法币 PO 超阈值必经董事长签核）、5 类强法规/安全岗具名人类签核（`disclaimer_ack: true`）、一键全局急停（Kill-Switch）。
4. **现实世界可插拔边缘代理（Pluggable Local Edge）**：`nexa-autoforge` 内核 100% 行业中立；现实世界交互（硬件 HIL 台架、跨境实体打样核销、本地代码 Worktree、本地涉密保险库等）统一抽象为带 Ed25519 签名证据的 `LocalEdgeAdapter` 插件，互不耦合。

---

## 4. `apps/nexa-autoforge` 定位与「高仿 Orca」桌面界面北极星

### 4.1 架构边界：与同仓其他应用解耦，仅借力 Nexa 原生底座
- `apps/nexa-autoforge` 与同仓其他 Nexa 应用彼此独立，不强行捆绑；它借用 `cautonwong/nexa` 提供的零 Electron/WebView、120 FPS 原生 Rust GPUI 底座与工程质量门禁。
- 它在 AutoForge 中的定位是：**虚拟企业董事长的主权指挥台（Sovereign Chair Console）+ 员工锻造训练营（Bot Foundry）+ 行业中立本地边缘宿主（Local Edge Host）**。

### 4.2 界面交互北极星：高仿 Orca 的“皮相与效率”，超越 Orca 的“内核维度”

`stablyai/orca` 是目前桌面端多开 AI Agent 交互体验的标杆（极高信息密度、深色冷峻质感、左侧状态树、中央多分屏实时观察、内联 Diff 批注、极致键盘流）。**在 UI/UX 形态上，`nexa-autoforge` 明确采取「高仿 Orca 交互范式」策略，用原生 Rust GPUI 做出比 Electron 版 Orca 更轻、更快、更稳的董事长驾驶舱；同时内核彻底超越“纯代码仓库多开”，升级为虚拟企业操作系统：**

| 界面区域 | Orca 经典交互范式 | `nexa-autoforge` 高仿映射与升维 |
| --- | --- | --- |
| **左侧导航树** | Repo → Worktrees（附带运行态呼吸绿点/等待态黄点/错误红点） | **控股集团 → 旗下各虚拟企业 → 流程槽位与在岗 Bots**（每行直接显示呼吸状态点 + 绑定引擎徽章 `[Claude]` / `[Pi]` / `[Grok]` / `[Gemini]`），下方折叠挂接 **Bot Foundry 员工库与 Meta-Bots** |
| **顶部全局条** | 分支状态 + 快速操作按钮 + `Cmd+K` | **当前企业切换 + 阶段门禁步进条（`G0 → G1 → G2`）+ 双轨预算燃烧表（Token / 法币）+ 醒目红色 Kill-Switch 急停键** |
| **中央多窗主画布** | 多分屏 Agent 终端 + 并排 Diff 审阅 + 内联评论 | **模式 1（多 Bot 并行分屏监视）**：同屏实时观看 2–4 个不同 Agent（Claude / Pi / Grok / Gemini）并行推进不同岗位；**模式 2（流程 × Bots 装配图）**：可视化换人/热插拔；**模式 3（交付物 Diff & 门禁审阅）**：仿 Orca 内联批注，且**董事长每一条打回批注直接回流为 `MetaTrainer` 的训练样本** |
| **右侧上下文抽屉** | 当前任务详情 / PR 面板 | **员工基因检查器 + 引擎/模型热切换器 + 谱系树 + Eval 赛马对比 + 一键签核/克隆/特训/发证** |
| **底部抽屉 & 托盘** | 折叠终端 / 日志输出 | **全局事件流 + 边缘适配器取证终端 + 系统托盘 P0 强提醒与快捷签核** |

### 4.3 混合网状拓扑：7×24 云端无人值守 + 分布式异构员工 + 本地主权驾驶舱

本地 PC 存在关机/离线的常态，且不同岗位员工天然分布在不同机器与运行形态上。AutoForge 采用 **「Cloud Hub + Distributed Workers + Local Sovereign Console」** 三元混合架构，统一以带签名与幂等键的 `InboundEvent` / `Artifact Handoff Envelope` 协同：

1. **云端无人值守控制面（7×24 Cloud Hub）**：本地关机后继续执行定时调度、接收外部 Webhook/邮件/调研推送、编排云端员工，并缓冲待董事长签核的门禁与 P0 告警；本地桌面端开机即增量同步。
2. **分布式异构员工节点（Distributed Bot Workers）**：
   - **云端/网页端异步员工**：如 Gemini 网页版执行的市场调研、竞品跟踪、行业研报等，产出结果通过 Webhook / Google Drive / Git / FileSpool 推送至 AutoForge 入站网关；
   - **云端常驻沙箱员工**：Docker/服务器上的 7×24 研发、运营、数据监控 Bot；
   - **多台本地专职 PC 节点**：不同 PC 分别承载 SolidWorks/HIL 烧录台、编译/仿真、本地涉密库与董事长主权驾驶舱。
3. **本地主权驾驶舱（`apps/nexa-autoforge` GPUI）**：确立为**唯一主力桌面操作台**（正式修订 `ADR-012` 与 `ADR-026 A17`），通过经批准的 `CustomRootView` 独立承载高密度驾驶舱（复用 `nexa-theme` 与 `xtask` 门禁）；Web 端收敛为“移动端轻量审批 + 外部只读看板”。

### 4.4 岗位角色防越权与不扩权自我进化（Role Containment & Bounded Self-Evolution）

1. **岗位角色硬围栏（确定性强制，不靠 Prompt 承诺）**：每个岗位绑定不可在运行期自扩的权限契约（工具白名单、连接器白名单、写路径白名单、`L0/L1/L2` 密级边界）。跨岗只能发送 `Artifact Handoff Envelope`，严禁越俎代庖；任何越权调用当场 `DENY`、写入 SHA-256 审计链并触发 P0 告警。
2. **不扩权自我进化（Bounded Self-Evolution）**：员工 Bot 每次交付、校验失败或被董事长内联打回后，联合 `MetaTrainer` 产出 Skill Patch / 知识卡 / 校验脚本提案（`EVO_PR`），经历史考场回归验证 + **静态权限 Diff 检查（严禁自我新增工具、扩大写路径、提预算或降密级）**后进入 `EVO_PR_GATE` 由董事长签核晋升，并支持一键回滚。

### 4.5 n8n × Orca 双向借鉴边界

- **借鉴 n8n（流程与外部世界骨架）**：`Trigger → Bot/Verifier → Wait(HITL Gate)` 节点契约、**Pin Data & 单步重放**（钉住真实入参反复特训单个 Bot）、Credential Vault 凭证解耦、可导入导出的 JSON 企业蓝图；**不学**低代码手工连线地狱。
- **借鉴 Orca（人机协同与多 Agent 驾驶舱）**：左侧呼吸灯状态树（`公司 → 岗位 → Bot` + 引擎徽章）、中央多分屏实时监视与人工接管、并排 Diff 内联批注（直接回流 `GroundingFeedback`）、极致键盘流与 `⌘K`；**不学**无门禁裸奔（`--dangerously-skip-permissions`）与纯 Git Worktree 窄视角。
