# ADR-001：全生命周期状态机编排与人机协同审批门禁架构

| 字段 | 内容 |
| --- | --- |
| 状态 | 已提议（Proposed） |
| 日期 | 2026-12-19 |
| 关联需求 | PRD 第 3 节（全生命周期状态机与门禁）、第 4.3 节（DAG 编排与断点续跑） |

## 1. 背景（Context）

AutoForge 的一次完整迭代跨越数小时乃至数天，且同时包含**长时等待的人工审批门禁**（PRD 锁板、ADR 锁板、发布确认）与**高并发、易失败的自动化研发循环**（DAG 任务拆解、沙箱编码、测试、对抗式 Review、修 Bug）。

如果采用普通的内存异步任务或无状态 HTTP 回调串联流程，一旦宿主机重启、模型 API 超时或沙箱崩溃，会导致进度丢失、重复消耗大量 Token，甚至出现未锁板需求被意外执行的状态错乱。我们需要一种**轻量自托管友好、强一致持久化、天然支持挂起/唤醒（Human-in-the-Loop）**的编排引擎方案。

## 2. 决策（Decision）

我们决定在 MVP 与 V1 阶段采用 **PostgreSQL 驱动的持久化状态机 + DAG 作业队列（基于 Transactional Outbox 与 Lease 租约锁）** 作为核心编排引擎，而不在初期引入重量级分布式工作流集群（如 Temporal Server 全家桶）；同时在代码层严格封装 `WorkflowEngine` 接口以便后续按需平滑切换。

具体架构设计如下：

1. **显式有限状态机（Explicit FSM）**：迭代（`iterations`）与原子任务（`tasks`）的状态转换全部收口在单一领域服务 `StateTransitionService` 中，通过数据库唯一约束与乐观锁（`version` 字段）保证状态迁移的原子性与幂等性。

2. **门禁即强约束（Hard Gate Enforcement）**：

3. `PRD_LOCKED` 与 `ADR_LOCKED` 锁板时，系统计算文档内容的 `SHA-256` 哈希并写入只读快照表 `spec_snapshots`。

4. 下游 `TASK_PLANNING` 与 `AUTO_DEV_LOOP` 启动前强制校验对应 `snapshot_hash` 与审批人审计记录，从数据库与代码双层杜绝“未锁板即编码”。

5. **Checkpoint 断点续跑**：

6. 研发闭环的每一轮（Coding → Testing → Reviewing → Fixing）结束后，将结构化事件（改动 Diff、测试日志摘要、Review 意见、累计成本）写入 `task_checkpoints` 表。

7. 当 Worker 崩溃、预算熔断或进入 `HUMAN_INTERVENTION` 后，重新唤醒时直接从最新 Checkpoint 恢复，零重复消耗历史 Token。

8. **并发租约与死信恢复**：Worker 领取就绪的 DAG 叶子节点时获取带 `lease_expires_at` 的数据库行锁（`SELECT ... FOR UPDATE SKIP LOCKED`）并定期续租；心跳超时自动释放重调度。

## 3. 备选方案对比（Alternatives Considered）

| 方案 | 优点 | 缺点 | 结论 |
| --- | --- | --- | --- |
| 方案 A：PostgreSQL 持久化状态机 + SKIP LOCKED 队列（本次采纳） | 零额外中间件依赖，单机 docker compose 极简部署；强事务一致性（业务数据与状态变更同库提交）；极易实现人工挂起与 Checkpoint 恢复 | 超大规模（数万并发任务）时需分库或迁移专用队列 | 采纳，最契合轻量自托管优先定位 |
| 方案 B：Temporal / Cadence 持久化执行引擎 | 工业级 Durable Execution，原生支持长时 Signal 审批与海量并发 | 需额外维护 Temporal Server、Cassandra/PG 独立集群与复杂运维，显著抬高个人/小团队自托管门槛 | 暂不采纳，保留接口作为 V2 规模化演进选项 |
| 方案 C：Redis + Celery / BullMQ 纯内存队列 | 社区成熟、高吞吐 | 任务状态与业务数据库分离易产生双写不一致；Redis 持久化语义弱于关系型事务，长时人工审批挂起与复杂 DAG 查询不便 | 不采纳 |

## 4. 影响与权衡（Consequences）

### 正面影响

- **极简运维**：整套控制面仅需一个 PostgreSQL 实例即可同时承载业务数据、状态机、队列调度与审计日志。

- **强一致防呆**：PRD/ADR 锁板快照与任务派发在同一事务内完成，不会出现“文档改了但旧任务还在跑”的脏状态。

- **优雅人工介入**：人工在 Web 看板补充提示或追加预算后，仅需更新状态并释放租约即可无缝续跑。

### 负面影响与缓解措施

- **数据库轮询压力**：Worker 定期拉取队列会带来少量 DB 负载。缓解：结合 PostgreSQL `LISTEN/NOTIFY` 事件唤醒机制 + 3 秒兜底轮询，空载 CPU 占用趋近于 0。

- **状态机复杂度上升**：随着阶段增多，手写 `if/else` 易出错。缓解：使用声明式转换表（Transition Table）定义合法边，并在 CI 中对所有非法状态跳转编写单元测试。

## 5. 验证标准（Validation）

1. 模拟在 `AUTO_DEV_LOOP` 第 2 轮测试阶段强制 `kill -9` 编排进程，重启后 30 秒内任务自动从 Checkpoint 恢复且不重跑第 1 轮编码。

2. 尝试通过 API 直接绕过 `ADR_LOCKED` 触发任务拆解，系统必须返回 `409 Conflict` 并记录安全审计日志。
