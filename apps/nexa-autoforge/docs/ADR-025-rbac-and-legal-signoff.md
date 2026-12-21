# ADR-025：多角色 RBAC 权限模型与强法规/安全具名人类签核

| 字段 | 内容 |
| --- | --- |
| 状态 | 已采纳（Accepted） |
| 日期 | 2026-12-19 |
| 关联整改 | 关闭 AUDIT-REPORT-2026-12-19.md A21、A23 |
| 关联决策 | ADR-014、ADR-016、ADR-017、ADR-020、ADR-023 |

## 1. 多角色 RBAC 权限矩阵（关闭 A21）

一旦接入外勤拍照核销、实验室助理接 HIL 或工程师桌面复核，严禁所有绑定设备共享同一超级管理员权限。定义 5 类最小权限角色：

| 角色 | 典型成员 | 阶段门禁签核 | 轨道 B 法币 PO | 脱敏进化晋升 L0 | 外勤拍照/HIL 核销 | 读取 L2-Confidential | 设备管理/吊销 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| CHAIRMAN_CEO | 董事长/创始人 | 全权批准/打回 | 全额审批（超阈值需 WebAuthn） | 终审批准 | 可代核销 | 允许（仅本地/ZDR） | 全权 |
| DOMAIN_ENGINEER | 内部结构/电子/固件工程师 | 仅限所属域 C/A 会签 | 禁止（仅发起申请） | 仅评审（Review） | 允许 | 按 BU 授权 | 禁止 |
| FIELD_OPS | 外勤/产线/实验室助理 | 禁止 | 禁止 | 禁止 | 仅核销被指派工单 | 禁止 | 禁止 |
| EXTERNAL_VENDOR | 板厂/模具厂/认证实验室 | 禁止 | 禁止 | 禁止 | 仅回传对应 RFQ 报价与物流 | 禁止 | 禁止 |
| AUDITOR_READONLY | 内审/财务/顾问 | 只读 | 只读 | 只读 | 只读 | 脱敏视图 | 禁止 |

**手机端强约束**：绑定时桌面端必须显式选择该设备的 `role`（默认为 `FIELD_OPS` 或 `CHAIRMAN_CEO` 显式勾选），`FIELD_OPS` 手机端永远不渲染法币 PO 审批按钮，服务端 API 强制校验 JWT/Ed25519 绑定的 `role`。

## 2. 强法规与人身安全岗位的具名人类责任签核（关闭 A23）

以下 5 个高法律/人身安全风险领域，**AI 产出在法律与工程上严格定义为「预审辅助草案」，严禁自动化放行**：

| 岗位 slug | 风险领域 | 强制具名人类签核要求 | 审计留痕字段 |
| --- | --- | --- | --- |
| patent-ip-bot | 专利 FTO 侵权比对与商标查重 | G0/G3 放行前须由具名责任人确认（建议外部执业专利代理人复核） | signer_name, role, license_ref_optional, disclaimer_ack: true, snapshot_hash |
| privacy-legal-bot | GDPR/CCPA/PIPL 隐私出境合规 | 上线前须由具名责任人确认数据处理协议与跨境声明 | 同上 |
| customs-trade-bot | 海关 HS Code 归类与危险品报关 | 发货前须由具名责任人或合作货代报关员确认 | 同上 |
| emc-safety-bot | 高压隔离爬电距离与电气间隙 | 涉及市电（AC ≥ 60V DC / 30V RMS）必须由具名安规工程师签字 | 同上 |
| battery-bms-bot | 锂电池充放电与热失控防护 | G2/G3 放行前须绑定电芯规格书与 UN38.3 测试报告核验人签名 | 同上 |

**免责与阻断机制**：当上述岗位的 `stage_gates[]` 处于待放行态而缺少具名签名或 `disclaimer_ack != true` 时，状态机返回 `409 Conflict` 并保持门禁锁定。

## 3. 验证标准

1. 使用 `FIELD_OPS` 角色手机私钥尝试调用 `POST /api/v1/po/{id}/approve`，服务端必须返回 `403 Forbidden` 并记录越权审计日志。

2. 尝试在缺少 `disclaimer_ack: true` 与 `signer_name` 的情况下放行包含 `emc-safety-bot` 高压检查项的 G3 门禁，验证状态机拦截。
