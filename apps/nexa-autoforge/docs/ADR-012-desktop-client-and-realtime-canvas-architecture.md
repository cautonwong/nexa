# ADR-012：最终产品形态选型（自研 vs Orca 二开）与实时动效全局看板架构

| 字段 | 内容 |
| --- | --- |
| 状态 | 已采纳并修订（Accepted · Amended by ADR-026, ADR-027） |
| 日期 | 2026-12-19（2026-12-22 经 ADR-027 修订：GPUI 确立为主力驾驶舱，Web 收敛为移动端轻量审批与只读看板） |
| 关联决策 | ADR-001、ADR-003、ADR-011、ADR-026、ADR-027 |
| 外部参考 | stablyai/orca（MIT 开源 AI Coding Agent 桌面 IDE） |

## 1. 背景（Context）

随着 AutoForge 扩展至 12 大域 / 95 个 Bot 并覆盖结构/电子/固件/软件/制造全生命周期，团队需要一个**高信息密度、带实时动效的全局指挥台（Mission Control）**。同时需要回答两个核心技术问题：

1. 最终形态是**桌面软件**还是纯 Web 平台？

2. 桌面端是**基于** **`stablyai/orca`** **二开**，还是**完全自研**？

## 2. 形态决策：控制面与执行面分离（本地原生桌面 + 远程/云端 Daemon）

最终形态为 **「原生桌面指挥台（主入口）+ 自托管/云端 Runner 守护进程（执行面）」**：

- 桌面软件关机或合盖后，云端/Docker/服务器上的 95 个 Bot 仍通过后端 Daemon 持续运行；

- 桌面端作为零延迟、可直连本地 **HIL 真机测试台 / 串口烧录器 / 本地 Windows SolidWorks Worker** 的主力操作台；同时保留轻量 Web 只读/审批端供手机端签核 HITL Gate。

## 3. 桌面端选型：否决 Orca 分支二开，采纳「自研主壳（优先基于 Nexa Rust GPUI）+ 可选挂载 Orca Worker」

### 3.1 `stablyai/orca` 能力与边界评估

`stablyai/orca`（MIT）是一款优秀的开源桌面 ADE（Agent Development Environment），核心强项在于：并行隔离 `git worktree` 运行 `Claude Code` / `Codex` 等 CLI 编程 Agent、分屏终端、内置浏览器/Design Mode、GitHub/Linear 集成与手机伴侣端。

但它**不适合作为 AutoForge 核心进行 Fork 二开**：

- **定位不同**：Orca 面向「开发者手工并行开几个 Coding Agent 终端」，默认甚至以跳过权限确认模式（如 `--dangerously-skip-permissions`）启动 CLI；AutoForge 是「带 G0–G6 阶段门禁、预算熔断、确定性验证器与硬件/CAD 工具链的工业级研发工厂」。

- **缺少核心引擎**：Orca 不内置 PostgreSQL FSM 编排、`system-interface.yaml` 契约锁、ECN 波及传播、三级 Token 熔断、`pgvector` 知识分层及 KiCad/STEP/HIL 校验流。

- **二开维护成本极高**：Orca 官方高频日更迭代，长期 Fork 会陷入无休止的合并冲突。

### 3.2 三方案对比

| 方案 | 优点 | 缺点 | 结论 |
| --- | --- | --- | --- |
| 方案 A：基于自有 Rust GPUI 桌面平台 Nexa（nexa-autoforge）自研原生壳，保留 Web 端作备选 | 零 Electron/WebView 内存开销；与既有 nexa-agent-mission-control（MCP/OAuth2/Token 计量）与 nexa-how-why（Git 考古/缓存）直接复用；本地直连串口/HIL/Git 极快 | 复杂 2D 节点连线粒子动画与 3D STEP/KiCad 预览需自建 GPU Canvas 或内嵌轻量预览器 | 主推采纳（MVP 可先 Web/Canvas 快速验证动效） |
| 方案 B：Fork stablyai/orca 深度二开 | 现成 worktree 终端分屏与 diff 批注 UI | 架构基因冲突、缺少工业门禁/预算/硬件沙箱、日更合并债务沉重 | 否决（改为外部适配挂载） |
| 方案 C：纯 Web 前端 + Electron 打包 | React Flow / WebGL 生态成熟，实时动效看板开发最快 | 桌面内存占用高、本地硬件设备/串口桥接仍需额外 Local Agent | 作为过渡期 看板原型 / 远程审批端 保留 |

**关键集成策略（不重复造轮子）**：当人类在某个具体软件/固件任务上想“亲自下场接管终端、对比两个 Coding Agent 的 diff”时，AutoForge 桌面端提供 **「Open in Orca」一键拉起适配器**，直接复用 Orca 的 `git worktree` + 分屏终端能力，改完合回主分支继续走 AutoForge 的确定性验证与 Gate。

## 4. 带实时动效的全局看板（Global Mission Control）设计

桌面客户端主视图采用 **「三栏可折叠 + 全屏实时拓扑画布」**，由后端 `SSE/WebSocket` 事件流实时驱动（60 FPS GPU 渲染）：

1. **中央：12 大域 / 95-Bot 实时拓扑画布（Animated DAG Canvas）**

2. **分层缩放（Semantic Zoom）**：全局视角显示 12 个域簇节点与阶段进度环；放大后展开到具体 95 个 Bot 节点（按 `project.profile.yaml` 灰显被裁剪的 Bot，视觉降噪）。

3. **节点实时状态光环**：

4. `RUNNING`：呼吸脉冲环 + 当前耗时/模型档位角标（T1/T2/T3）；

5. `VERIFYING`：旋转进度环（执行 DRC/单测/HIL）；

6. `BLOCKED / ARBITRATION`：琥珀/红色闪烁徽章；

7. `PASSED`：常亮翡翠绿。

8. **跨 Bot 粒子流（Handoff Flow）**：每当产生 `Artifact Handoff Envelope` 或触发 `ECN` 事件，对应有向边上**流光粒子沿贝塞尔曲线从源 Bot 飞向目标 Bot**，点击粒子即可查看该次交接的 `SHA-256` 产物摘要。

9. **ECN 爆炸半径高亮**：悬停任意 `system-interface.yaml` 字段修改时，画布瞬间高亮所有受波及的下游 Bot 子图并淡化无关节点。

10. **顶部：全局 HUD 遥测条**

11. 当前阶段门禁条（`G0 → G1 → G2 EVT → G3 DVT → G4 PVT → G5 MP`）、活跃并发沙箱数、**三级 Token 预算燃烧仪表盘**（80% 变黄预警、100% 红锁熔断）。

12. **右侧：上下文检查器与 HITL 审批抽屉**

13. 点击任意 Bot 节点，实时滑出：终端日志流、Git Diff、确定性校验结果、**结构** **`STEP`** **预览 / KiCad PCB 缩略图**、`evals/` 进化趋势曲线；

14. 出现 `Gate` 审批或 `ArbitratorBot` 冲突仲裁时，抽屉弹出量化 Trade-off 卡片供一键 `Approve / Reject / Open in Orca`。

## 5. 验证标准（Validation）

1. 模拟 10 个 Bot 并行运行并高频推送 `handoff` / `verify` / `budget` 事件，确认全局看板维持 ≥ 55 FPS 无掉帧、无事件丢失。

2. 验证在桌面端点击任一 `BLOCKED` 代码类 Bot 可直接触发 `git worktree` 接管（或拉起 Orca CLI），且审批拒绝/预算 100% 时界面实时锁死调度按钮。
