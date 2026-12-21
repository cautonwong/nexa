# ADR-024：控制面后端内核技术栈选型（Go + Python 技能层 + PostgreSQL 16）

| 字段 | 内容 |
| --- | --- |
| 状态 | 已采纳（Accepted） |
| 日期 | 2026-12-19 |
| 关联整改 | 关闭 AUDIT-REPORT-2026-12-19.md A18 |
| 关联决策 | ADR-001、ADR-002、ADR-003、ADR-010、ADR-011、ADR-012 |

## 1. 背景（Context）

此前 23 份 ADR 定义了控制面需要承担的全部职责：PostgreSQL FSM 状态机、`SKIP LOCKED` 队列、Egress Proxy 出网白名单代理、BYOA Intercepting LLM Proxy、SSE/WebSocket 实时推送网关、Ed25519/WebAuthn 验签与资源池租约调度——但未明确控制面本身使用哪种后端语言实现。

## 2. 决策（Decision）

采用 **「Go 控制面内核 + Python 领域技能/校验层 + PostgreSQL 16 (+ pgvector)」** 的清晰双层架构：

| 模块 | 选定技术栈 | 职责范围 | 选择理由 |
| --- | --- | --- | --- |
| 控制面核心服务（Orchestrator / Gateway / Proxy / API） | Go 1.23+（单二进制编译 + pgx + chi/gRPC） | FSM 调度、Heartbeat 定时唤醒、SKIP LOCKED Worker、LLM Gateway + 密级路由、BYOA 拦截代理、Egress 白名单代理、SSE/WS 事件流、Ed25519 手机审批验签 | 天然高并发 goroutine + 极低内存占用（单机 Docker 仅 ~30MB 常驻）；单二进制零依赖易自托管；标准库 net/http + crypto/ed25519 极适合写安全代理与网关 |
| 领域技能与确定性校验层（Skills / Verifiers / Eval Runner） | Python 3.12+（仅在隔离沙箱容器内运行） | build123d / CadQuery / SKiDL / ngspice 封装、数据建模、L3 可执行脚本、verifiers/ 检查与 evals/ 断言脚本 | 开源 EDA/CAD/科学计算生态 95% 在 Python，不重复造轮子 |
| 持久化真相源与缓存 | PostgreSQL 16 + pgvector（独立 Schema + 双连接池） | 事务池承载 FSM/账本/租约；独立低优只读/增量池承载 pgvector | 满足单机 docker compose up -d 轻量自托管底线 |

### 关键备选对比

| 方案 | 结论 | 原因 |
| --- | --- | --- |
| Go 控制面 + Python 沙箱技能层 | 采纳 | 兼顾控制面代理/网关的高并发安全性与 Python 硬件/CAD 生态 |
| 全栈 Rust | 暂缓 | 并发安全性最高但 MVP 迭代速度慢于 Go；Rust 聚焦既有 Nexa GPUI 原生桌面壳 |
| 全栈 Python FastAPI | 否决 | 在写高并发 HTTP/HTTPS 拦截代理、长连接 SSE 与并发租约调度时内存开销和 GIL/依赖维护负担偏高 |

## 3. 验证标准

1. 控制面 Go 二进制空载常驻内存 ≤ 64 MB，启动至健康检查通过 ≤ 2 秒。

2. HTTP/HTTPS Egress Proxy 与 BYOA 拦截代理在 20 并发沙箱压测下零泄漏、超时熔断准确。
