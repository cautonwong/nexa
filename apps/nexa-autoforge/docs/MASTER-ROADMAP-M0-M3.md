# AutoForge 全局演进路线图（M0 → M3）

| 字段 | 内容 |
| --- | --- |
| 状态 | Active (Roadmap SSOT) |
| 日期 | 2026-12-19 |
| 上位基线 | INDEX.md、PRD-autonomous-rd-factory-v2.3.md、ADR-024、ADR-025、ADR-026 |
| 原则 | 先数字闭环，后物理闭环；控制面独立演进，客户端复用 cautonwong/nexa |

## 1. 四阶段里程碑总览

| 阶段 | 核心定位 | 关键交付物 | 依赖与客户端边界 | Go / No-Go 准出标准 |
| --- | --- | --- | --- | --- |
| M0 | 控制面最小纵切面 | Go 1.23+ 控制面、PG 16+pgvector 双连接池、RBAC 5 角色与 legal_signoff_audit、purchase_orders、fx_rates_daily、LLM Intercepting Proxy（L2 403 / 熔断）、Docker internal: true 只读沙箱、ci_gate_1_validate.py、micro-saas-studio-v1 G0–G2 + 3 道种子 evals/ | Web 最小看板 + 本仓 crates/autoforge-client/；cautonwong/nexa 的 apps/nexa-autoforge 仅做 WS 连通验证；Orca 零 Fork | CI Gate 1–3 全绿；单二进制内存 ≤ 64 MB；SAAS-SMK-001 / SAAS-BND-002 / SAAS-ADV-003 全 PASS |
| M1 | 强触达告警、可视化编排与移动伴侣 | P0 告警解耦渠道（短信 / 电话 / Bark / 飞书加急）、无公网 IP Noise/X25519 + AES-256-GCM E2EE 中继、React Flow 完整拖拽编排画布（实时同步 workflow.yaml + 无环/SoD 校验）、手机端一次性配对审批 PWA（Ed25519 + WebAuthn） | 所有拖拽与 Diff 审查收敛在 apps/web-console；apps/nexa-autoforge 增加系统托盘强提醒与快捷审批入口 | 拔掉公网 IP 环境下 E2EE 端到端审批通过；FIELD_OPS 越权 PO 审批被 403 拦截并触发告警；拖拽画布导出 YAML 零人工修改即过 CI Gate 1 |
| M2 | 数字企业全链路 G0–G4 与进化闭环 | micro-saas-studio-v1 全自动跑通 G0 → G1 → G2 → G3（Mock/Sandbox 支付压测）→ G4（埋点验收 + evolution-bot 自动提脱敏复盘与新考题 PR）；启用 evals/ Tier R 回归门禁与 cbb-lock.yaml 货架复用 | 在 micro-saas-studio-v1 稳定后开放第 2 套非硬件蓝图（如 research_agency）验证跨蓝图零改内核 | 至少 1 个 Micro-SaaS 样本完成 G0–G4 端到端闭环且人工介入仅限门禁签核；evolution-bot 自动产出 1 份通过脱敏网关与审核合入的 L0 进化 PR |
| M3 | 硬件桥接与首款带电硬件 EVT 闭环 | 在 cautonwong/nexa 的 apps/nexa-autoforge 落地本地串口 / 电源 / HIL 台架桥接守护；接入 KiCad / Code-CAD（build123d / CadQuery）与固件无头编译/仿真工具链；补齐 part-lib-footprint-bot（L1）与 low-power-bot（L2）实机/脚本验证；跑通首款带电硬件 G0 → EVT 闭环 | 强法规/安全岗（emc-safety-bot、battery-bms-bot、patent-ip-bot）强制具名人类签核与 disclaimer_ack: true | 无头脚本产出合法 Gerber/BOM 与功耗估算报告；HIL 台架自动完成固件烧录与回环测试并回传签名证据；EVT 放行审计链完整可追溯 |

## 2. 跨里程碑契约不变量（严禁破坏）

1. **6 份核心 Schema（****`CORE-SCHEMAS-V1.md`****）向后兼容**：任何字段新增必须遵循 `schema_version` 主版本兼容；破坏性变更须附带 `migrate_vX_to_vY.py` 迁移脚本。

```text
唯一 9 态状态机枚举不变：PENDING | RUNNING | VERIFYING | PASSED | REQUEST_CHANGES | BLOCKED | NEEDS_ARBITRATION | WAITING_PHYSICAL_INPUT | ROLLED_BACK；禁止私增终态枚举。
```

2. **主键铁律不变**：数据库、API、DAG、YAML 一律使用 `BOT-CATALOG-v5.1` 冻结的 20 `role_slug` / 95 `skill_pack` kebab-case slug 或 UUID，严禁使用 `Bxx` 作外键。

3. **安全与责任红线不变**：API Key 永不入沙箱；`L2-Confidential` 强制本地/ZDR 端点；`af-sandbox-net` 保持 `internal: true`；`legal_signoff_audit` 保持数据库级只追加不可篡改；Orca 保持零 Fork。

4. **仓库职责不变量**：`autoforge/` 只维护控制面、Runner、Schema、蓝图、Web 控制台与纯协议 `crates/autoforge-client/`；桌面 GPUI 壳与本地硬件桥接始终在 `cautonwong/nexa` 内演进并复用其 `xtask` 门禁。

## 3. 阶段门控与止损原则

- 上一里程碑的 Go / No-Go 准出标准未全部转绿前，**禁止提前启动下一里程碑的并行编码**。

- M0→M2 期间严格以单机 `docker compose up -d` 自托管为默认目标，不引入 Kubernetes 或多租户 SaaS 复杂度。
