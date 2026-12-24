# ADR-026：全量架构审核整改补丁与跨文档契约收敛（关闭 A04–A17, A20）

| 字段 | 内容 |
| --- | --- |
| 状态 | 已采纳（Accepted） |
| 日期 | 2026-12-19 |
| 关联整改 | 关闭 AUDIT-REPORT-2026-12-19.md A04–A17、A20 |
| 覆盖修订 | ADR-001~013、ADR-015、ADR-016、ADR-020~023（含 ADR-005 旧门禁映射） |

## 1. 跨文档硬冲突清零（A04–A08）

### 1.1 `B24 → B95` 与 11 个已拆分旧 Bot 名映射勘误表（A04, A05）

- **勘误**：`ADR-007` 第 2.3 节中的 `B24 EvolutionBot` 正式勘误为 **`B95 evolution-bot`**（v5 中 `B24` 为 `harness-cable-bot`）。

- **主键铁律**：代码、数据库、DAG、信封与 YAML 一律使用不可变 `slug`，禁止用 `Bxx` 顺位号做外键。

| 旧名（ADR-006~009 遗留） | 现行 v5 映射岗位（slug） |
| --- | --- |
| EEBot | schematic-mcu-bot, power-tree-bot, sensor-afe-bot |
| FWBot | bsp-bringup-bot, rtos-core-bot, low-power-bot, proto-storage-bot |
| MechBot / EnclosureDFMBot | layout-stackup-bot, injection-molding-bot, sheet-metal-bot, die-cast-cnc-bot |
| ToolingCMFBot | cmf-material-bot, tooling-bot |
| SWBot | backend-bot, frontend-web-bot, mobile-ble-bot |
| PCBBot | pcb-layout-si-bot, pcb-dfm-fab-bot |
| RFBot | rf-antenna-bot |
| AlgoBot | dsp-algo-bot, edge-ml-bot |
| QAHILBot | sim-qa-bot, hil-bench-bot |
| DFMTestBot | dft-test-bot, fixture-jig-bot |

### 1.2 门禁统一抽象与旧称映射（A06）

- 内核唯一抽象为蓝图可配置 **`stage_gates[]`**；硬件 NPI（`G0–G6`）与跨境 DTC（`G0_SELECT–G4_EOL`）均是实例配置。

- 旧称废弃映射：`Gate 1 → G1`、`Gate 2 → G1(Contract Lock)`、Gate 2.5 → G2/G3 投板签核子门禁、`Gate 3 → G4(PVT/Release)`、Gate 4/Gate 5(进化PR) → 独立进化门禁 EVO_PR_GATE。

### 1.3 Envelope v2 唯一不可变状态枚举（A07）

```text
同步收敛 ADR-011、ADR-021、ADR-022，全系统唯一合法状态枚举： PENDING | RUNNING | VERIFYING | PASSED | REQUEST_CHANGES | BLOCKED | NEEDS_ARBITRATION | WAITING_PHYSICAL_INPUT | ROLLED_BACK （废弃 READY、READY_FOR_VERIFY 作为终态值；校验阶段统一用 VERIFYING）。
```

### 1.4 预算默认底线与法币单一本位币口径（A08）

- **Token 轨道（USD）**：全局默认底线 `per_task: $2 / per_iteration: $25 / monthly_total: $200`；`project.profile.yaml` 可向上/向下覆写但不得突破全局月度硬上限。

- **法币轨道（Track B）**：每家企业在 `enterprise.blueprint.yaml` 声明唯一本位币 `base_currency`（默认 `CNY`）与单一阈值（如 `cash_approval_threshold: 500` CNY）；外币报价按控制面日终缓存汇率表（`fx_rates_daily`，来源声明为央行/ECB 日终中间价或手工覆写）折算本位币判阈。

## 2. 八大工程硬伤补丁（A10–A17）

- **A10（BYOA 零凭据与硬熔断补丁）**：所有外部 CLI（Claude Code / Codex / Gemini CLI）强制通过宿主机 Go 实现的 **Intercepting LLM Proxy** 转发；API Key 永不入沙箱，沙箱仅持短效一次性 Proxy Token；对包月订阅制 CLI 强制叠加 **`max_turns`** **+** **`wall_clock_timeout_sec`** 双兜底硬熔断。

- **A11（L2-Confidential 密级-模型强绑定）**：LLM Gateway 新增硬路由策略——含 `L2-Confidential` 标签的请求**仅允许路由至本地私有化端点（vLLM/Ollama）或已配置** **`zdr_verified: true`****（零数据留存）的企业端点**，命中普通公有云 API 直接返回 `403 ERR_L2_EGRESS_DENIED`。

- **A12（95 岗位降维：「20 核心调度岗 + 95 技能包」）**：为避免协调税爆炸与 950+ 考题冷启动负担，运行时调度层收敛为 **20 个核心 Role 节点**（详见 `BOT-CATALOG-v5.1-automation-tiers.md`），其余 95 个细分子领域作为可按需挂载的 **Skill Pack（知识卡 + 脚本 + Verifier）**，DAG 节点与跨岗交接开销压缩 **~75%**，同时完整保留 95 域专业深度。

- **A13（无头能力诚实分级）**：全部 95 域强制标注 `automation_tier`：`L1-Headless-Auto`（48 域，50.5%）/ `L2-Script-Estimate-HITL`（29 域，30.5%）/ `L3-External-Lab-Or-Commercial`（18 域，18.9%）；涉及 `MoldFlow`、`PCB SI/PI`、跌落/热流 CFD 等明确降级为参数估算或外部工具链适配器，严禁夸大无头能力。

- **A14（沙箱运行期物理目录隔离）**：通过 `git sparse-checkout` 或只读 bind-mount 隔离非授权子目录；`.git/` 与 `verifiers/` 由宿主机只读映射；路径写白名单与「防删单测」校验全部在**宿主机控制面 Go 确定性代码**中强制执行，不交由 LLM 判断。

- **A15（PostgreSQL 负载与** **`NOTIFY`** **8KB 防截断）**：`NOTIFY` 载荷严格只传 `event_id` 指针（< 128 bytes），消费者回表读完整 Envelope；`pgvector` 独立 Schema + 独立连接池 + 增量 Upsert，严禁全表删建索引。

- **A16（iOS P0 告警解耦与中继 E2EE）**：强触达告警（P0）通过 **短信/电话/Bark/飞书加急** 下发，PWA 专注零信任 **Ed25519 + WebAuthn 签核**（规避 iOS PWA 无 Critical Alerts 限制）；无公网 IP 中继通道强制采用 **客户端端到端加密（Noise/X25519 + AES-256-GCM）**，中继节点无法窥探明文 PO 金额与源码摘要。

- **A17（桌面端 API-First 双阶段交付 · 2026-12-22 经 ADR-027 修订）**：已由 `ADR-027` 修订——自有 **Nexa Rust GPUI（`apps/nexa-autoforge` via `CustomRootView`）** 确立为唯一主力董事长驾驶舱（高仿 Orca 多窗/状态树 + n8n 事件/Pin Data 调试 + 本地边缘桥接），Web 端收敛为“移动端轻量审批 + 外部只读看板”。

## 3. 跨阶段回滚与三端灾备一致性（A20）

- **跨阶段回滚原语（****`STAGE_ROLLBACK`****）**：在 G2/G3 发现上游 G1 规格错误时，由 CEO 或 `ECNChangeBot` 发起回滚事务：将受影响下游产物标记 `ROLLED_BACK`（保留 Git 分支历史、不物理删除），重置关联门禁状态至目标阶段，释放无效资源租约并重新锁定新 `spec_snapshot_hash`。

- **PG + Git + MinIO 三端原子快照备份**：每日/重大门禁签核后执行协调快照：

- 暂停新任务派发 10 秒进入 quiesce；

```text
记录当前 git_head_sha + minio_manifest_sha256；
```

- 执行 `pg_dump --format=custom` 并写入 `backup_index.json` 绑定三端指纹；

- 恢复时强制校验三端 `SHA-256` 一致，防止「库新文件旧」状态撕裂。
