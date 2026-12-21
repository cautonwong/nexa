# ADR-011：95 个 Bot 之间的流转编排、事件总线与契约交接机制

| 字段 | 内容 |
| --- | --- |
| 状态 | 已提议（Proposed） |
| 日期 | 2026-12-19 |
| 关联决策 | 扩展 ADR-001（FSM 调度）、ADR-006（域隔离），对齐 STAGE-GATES-AND-PRUNING-MATRIX.md |

## 1. 背景（Context）

当系统拥有 **95 个独立 Bot** 时，绝对不能让它们像人类微信群一样"自由对话互相 @ 讨论"。自由群聊会导致三个灾难：

1. **Token 指数爆炸与幻觉传染**：一个上游错误假设会在几十个 Bot 之间来回复述扩散。

2. **状态不可复现**：无法说清到底是哪一版外壳 `STEP` 配哪一版 `PCB`。

3. **死循环互打回**：例如 `IDBot` 缩外壳 → `RFAntennaBot` 报错净空不足 → 改完 `CostPricingBot` 拒加屏蔽罩 → 无限乒乓。

## 2. 决策（Decision）

所有跨 Bot 流转严格遵守三条铁律：**「DAG 驱动并行、契约文件交接、事件总线解耦」**。Bot 之间**零自由聊天**。

### 2.1 三种标准流转原语

1. **顺序与并行 DAG（由 PostgreSQL FSM 调度）**：

2. 项目启动时读取 `project.profile.yaml` 与 `STAGE-GATES-AND-PRUNING-MATRIX.md`，动态裁剪生成当前阶段的可执行 DAG（例如 `G2 EVT` 期间，结构堆叠 `B16`、原理图 `B29`、电源树 `B30`、后端 API `B55` 在契约冻结后可完全并行跑）。

3. **结构化交接信封（Artifact Handoff Envelope）**：

4. 每个 Bot 完工后**不把长段聊天发给下一个 Bot**，而是写入 Git/S3 产物并向总线投递一个强类型 JSON 信封：

```text
envelope_id: env_01JXYZ
project_id: pet-health-monitor-v1
stage: G2_EVT
from_bot: pcb-layout-si-bot@v1.2.0
to_bots: [pcb-dfm-fab-bot, rf-antenna-bot, layout-stackup-bot]
```

artifact_ref: git://hw/pcb/rev-b@a3f91c2   # 强制带 Commit / SHA-256

interface_snapshot: sha256:9f86d08...      # 绑定的 system-interface.yaml 版本

```text
status: READY_FOR_VERIFY                   # READY | BLOCKED | NEEDS_ARBITRATION
summary_metrics:
  board_size_mm: [42.0, 28.5]
  max_height_mm: 6.4
```

1. **变更波及局部重跑（ECN Blast-Radius Propagation）**：

2. 任何 Bot 试图修改 `system-interface.yaml` 中的跨学科硬边界（板框、安装孔、Pinmux、电池容量、BLE GATT、BOM 版本），必须先发 `interface.change_proposed` 事件给 **`ECNChangeBot`****（B70）**；

3. `ECNChangeBot` 基于依赖图算出**最小受影响子图**（例如改了板框高度，仅重触发 `LayoutStackupBot`、`InjectionMoldingBot`、`WaterproofSealBot`），无需全厂 95 个 Bot 重跑。

### 2.2 冲突与死锁熔断（乒乓打回防线）

- 任意两个 Bot 对同一接口字段发生 **连续 ≥ 2 次** **`REQUEST_CHANGES`** **互打回**，调度器立即暂停该子图边（Edge），将双方的量化约束与错误指纹投递给 **`ArbitratorBot`****（B06）**。

- `ArbitratorBot` 输出 2–3 套带量化代价的 Trade-off 方案（如“加厚 1.5mm 保天线 / 改用 FPC 天线成本 +$0.42”），推送至全局看板的 **HITL 仲裁抽屉** 由人类一锤定音。

### 2.3 事件总线实现（轻量可扩展）

- **MVP 阶段**：直接使用 PostgreSQL `events` 表 + `NOTIFY/LISTEN` + `FOR UPDATE SKIP LOCKED` 队列，零额外中间件运维成本（满足自托管 `docker compose up -d`）。

- **实时前端推送**：控制面 API 将 `events` 表变化通过 **SSE / WebSocket** 实时广播至桌面客户端全局看板，驱动连线粒子动效与节点状态切换。

## 3. 验证标准（Validation）

1. 模拟 `RFAntennaBot` 与 `IDBot` 围绕天线净空连续互打回 2 次，验证系统自动停止无限循环并触发 `ArbitratorBot` 仲裁事件。

2. 模拟修改 `system-interface.yaml` 中的电池容量，验证 `ECNChangeBot` 仅重触发 `BatteryBMSBot`、`LowPowerBot`、`LayoutStackupBot`、`ComplianceBot`，而非全量重跑。
