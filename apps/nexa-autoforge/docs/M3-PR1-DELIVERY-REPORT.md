# AutoForge M3-PR1 交付报告（`apps/nexa-autoforge` 桌面托盘强提醒/快捷审批 + 本地硬件/串口/电源/HIL 桥接守护）

| 属性 | 详情 |
| --- | --- |
| 状态 | 待审签核（请求签发 M3-PR1 PASS） |
| 日期 | 2026-12-20 |
| 开发仓与分支 | D:\worktrees\nexa-autoforge（feat/nexa-autoforge @ 233cffc，基于 a3867fc，未 git push，无远端 PR） |
| 改动规模 | 7 个文件（+1446/-28），工作区仅保留既有未跟踪 _run_audit_nexa.bat（临时 _m3_pr1_msg.txt 已清理） |
| 跨仓边界声明 | autoforge/main 严格保持 04094ed 零改动（services/control-plane/ 与 cmd/ 均未改动）；IPD-BOT-ALIGNMENT-DRAFT.md 继续保持冻结不动。 |

## 1. 相关文档与前置基线

- MASTER-ROADMAP-M0-M3.md

- M2-PR3-DELIVERY-REPORT.md（**M2-PR3 PASS / M2 整体结项 PASS**，合入 `autoforge/main` @ `04094ed`）

- IPD-BOT-ALIGNMENT-DRAFT.md（冻结未改动）

## 2. 变更文件清单（7 个文件，`+1446/-28`）

| 变更文件 | 变更类型与核心内容说明 |
| --- | --- |
| apps/nexa-autoforge/Cargo.toml | 仅引入工作区既有依赖 sha2 与 thiserror，无新增外部 crate |
| Cargo.lock | 同步 nexa-autoforge 依赖关系 |
| apps/nexa-autoforge/src/ed25519_rfc8032.rs | 新增：基于 sha2::Sha512 的纯 Rust RFC 8032 Ed25519 签名/验签 + sha256_hex + base64 编解码；Debug 输出强制将私钥 seed 脱敏为 [REDACTED]，已通过 RFC 8032 Test Vector 1 验证 |
| apps/nexa-autoforge/src/protocol.rs | 扩展：严格保留 9 个 EnvelopeStatus 与 5 个冻结 RbacRole 枚举；新增 /api/v1/ws/events 事件模型 ControlPlaneEvent / ControlPlaneEventKind、QuickApprovalRequest、authorize_quick_approval 权限校验 |
| apps/nexa-autoforge/src/tray.rs | 新增：系统托盘强提醒徽标与快捷审批状态机 TrayNotifier，订阅 P0 越权告警、NEEDS_ARBITRATION/BLOCKED 与待签核法务/门禁事件，拦截 FIELD_OPS / EXTERNAL_VENDOR / AUDITOR_READONLY 越权提交 |
| apps/nexa-autoforge/src/hil_bridge.rs | 新增：SerialPortDriver、PowerSupplyDriver、HilBenchDriver 三大抽象 trait；确定性虚拟 CI 仿真驱动 SimHilDriver；预留真实串口/SCPI 电源后端插槽 SerialBackendSlot / ScpiPsuBackendSlot；HilBridgeDaemon 编排与安全不变量——过流保护立即断电且严禁签发 PASSED，回环失败严禁签发 PASSED |
| apps/nexa-autoforge/src/main.rs | 接入上述模块，更新 LiveShellData 托盘/HIL 状态卡片与 --headless --sim-hil-evidence CLI 输出 |

## 3. 验收门禁结果

### 3.1 `cargo test -p nexa-autoforge`（0 warnings，10/10 PASS）

t
Compiling nexa-autoforge v18.0.0 (D:\worktrees\nexa-autoforge\apps\nexa-autoforge)
Finished test profile [unoptimized + debuginfo] target(s) in 8.29s
Running unittests src\main.rs (nexa_autoforge-71fc6eceb0292ba7.exe)

running 10 tests
test hil_bridge::tests::reserved_physical_backends_fail_closed ... ok
test protocol::tests::hardware_bridge_stub_disconnected ... ok
test protocol::tests::envelope_status_serde_roundtrip ... ok
test protocol::tests::rbac_quick_approval_allows_only_privileged_roles ... ok
test protocol::tests::rbac_role_serde_roundtrip ... ok
test tray::tests::tray_strong_reminder_transitions_and_quick_approval_rbac ... ok
test hil_bridge::tests::sim_hil_overcurrent_cuts_power_and_refuses_passed ... ok
test hil_bridge::tests::sim_hil_loopback_failure_refuses_passed ... ok
test ed25519_rfc8032::tests::rfc8032_test_vector_1_sign_and_verify ... ok
test hil_bridge::tests::sim_hil_full_cycle_passes_and_verifies_ed25519 ... ok

test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 6.98s

### 3.2 `cargo run -q -p xtask -- check-all`（8/8 `[ok]`）

```text
[ok] check-deps
[ok] check-resources
[ok] check-no-unwrap
[ok] check-feature-map
[ok] check-manifests
[ok] check-file-size
[ok] check-unsafe-boundary
[ok] check-dialog-sizes
```

### 3.3 负向安全测试覆盖

- **RBAC 越权拦截**：`FIELD_OPS` / `EXTERNAL_VENDOR` / `AUDITOR_READONLY` 调用快捷审批均被 `ForbiddenQuickApprovalRole` 拒绝，待签核事件保持未清除。

- **过流保护断电**：`simulated_current_ma=820 > limit=500` 时立即调用 `power_off()`（断言 `!daemon.is_powered()`），输出 `overcurrent_tripped=true`、`status=FAILED` 且签名可验。

- **回环失败拒签** **`PASSED`**：`force_loopback_fail=true` 时输出 `loopback_passed=false`、`status=FAILED` 且签名可验。

- **证据篡改检测**：篡改 `current_ma`（`145 → 999`）后 `verify_signature()` 返回 `false`。

- **私钥日志脱敏**：`format!("{kp:?}")` 不含私钥 seed 且包含 `[REDACTED]`。

- **未连接物理后端 fail-closed**：`SerialBackendSlot` 与 `ScpiPsuBackendSlot` 均返回 `Err(HilError::BackendNotConnected(_))`。

## 4. Ed25519 签名 `HilEvidenceReport` JSON 样本（`--headless --sim-hil-evidence`）

```text
{
  "evidence_id": "HIL-SAMPLE-001",
  "bench_id": "sim-hil-bench-01",
  "firmware_sha256": "9938d1fac9eaf2b57d3de655c7f6fafa0f9024b8a7949670fbf95194a0b81f45",
  "serial_log_sha256": "57c484ca7382855848e4a37dca66ba29163a44d4de759704214e88a9a2a983c4",
  "voltage_mv": 3300,
  "current_ma": 145,
  "loopback_passed": true,
  "overcurrent_tripped": false,
  "status": "PASSED",
  "timestamp_utc": "2026-12-20T14:00:00Z",
  "signer_pubkey_b64": "GX9rI+FshTLGq8g4+s1ep4m+DHaykgM0A5v6iz02jWE=",
  "signature_ed25519_b64": "B2r0K5CIRvdRaEteb3AeNGwHeJMS6cr9zKdtznMwPzsnc8Homk8IXNbb7DuiJA+GC/vvQnNVzvvuJl1V3KV9Dg=="
}
```

## 5. 签核请求

请审阅上述证据并回复 **M3-PR1 PASS**，确认后我将本报告标记为 `M3-PR1 PASS` 并等待启动 M3-PR2（KiCad/Code-CAD/固件无头工具链与首款带电硬件蓝图）。
