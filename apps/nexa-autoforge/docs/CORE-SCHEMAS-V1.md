# AutoForge 核心契约与配置 JSON Schema（v1.0 · Draft 2020-12）

| 字段 | 内容 |
| --- | --- |
| 状态 | 已采纳（Accepted） |
| 日期 | 2026-12-19 |
| 关联整改 | 关闭 AUDIT-REPORT-2026-12-19.md A07、A09、A19 |

所有 6 份核心配置在控制面启动与 CI 合并前均由 Go 校验器（`santhosh-tekuri/jsonschema`）强制校验，拒绝非法字段或旧枚举。迁移规则：遵循 `schema_version` 主版本号兼容，破坏性变更需提供 `migrate_vX_to_vY.py` 脚本。

## 1. `enterprise.blueprint` Schema

```text
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "EnterpriseBlueprint",
  "type": "object",
  "required": ["schema_version", "blueprint_id", "enterprise_type", "name", "base_currency", "cash_approval_threshold", "roles", "stage_gates"],
  "properties": {
    "schema_version": { "const": "autoforge.blueprint.v1" },
    "blueprint_id": { "type": "string", "pattern": "^[a-z0-9-]+$" },
    "enterprise_type": { "enum": ["hardware_oem", "dtc_ecommerce", "saas_studio", "research_agency", "media_publisher", "custom"] },
    "name": { "type": "string", "minLength": 2 },
    "base_currency": { "type": "string", "enum": ["CNY", "USD", "EUR", "JPY"] },
    "cash_approval_threshold": { "type": "number", "minimum": 0 },
    "token_budget_usd": {
      "type": "object",
      "required": ["per_task", "per_iteration", "monthly_total"],
      "properties": {
        "per_task": { "type": "number", "minimum": 0.1 },
        "per_iteration": { "type": "number", "minimum": 1 },
        "monthly_total": { "type": "number", "minimum": 10 }
      }
    },
    "roles": {
      "type": "array",
      "minItems": 1,
      "items": {
        "type": "object",
        "required": ["role_slug", "skill_packs"],
        "properties": {
          "role_slug": { "type": "string", "pattern": "^[a-z0-9-]+$" },
          "skill_packs": { "type": "array", "items": { "type": "string" } }
        }
      }
    },
    "stage_gates": {
      "type": "array",
      "minItems": 2,
      "items": {
        "type": "object",
        "required": ["gate_id", "label", "requires_human_signoff"],
        "properties": {
          "gate_id": { "type": "string", "pattern": "^G[0-9]+(_[A-Z0-9_]+)?$" },
          "label": { "type": "string" },
          "requires_human_signoff": { "type": "boolean" },
          "named_legal_signoff_required": { "type": "boolean", "default": false }
        }
      }
    }
  }
}
```

## 2. `project.profile` Schema

```text
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "ProjectProfile",
  "type": "object",
  "required": ["schema_version", "project_id", "blueprint_id", "archetype", "target_markets"],
  "properties": {
    "schema_version": { "const": "autoforge.profile.v1" },
    "project_id": { "type": "string", "pattern": "^[a-z0-9-]+$" },
    "blueprint_id": { "type": "string" },
    "archetype": { "enum": ["smart_hardware_connected", "physical_non_electric", "saas_web", "digital_product", "research_report"] },
    "target_markets": { "type": "array", "items": { "type": "string", "pattern": "^[A-Z]{2}$" } },
    "hardware_flags": { "type": "object" },
    "budget_override_usd": { "type": "object" }
  }
}
```

## 3. `workflow` Schema

```text
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "WorkflowDAG",
  "type": "object",
  "required": ["schema_version", "workflow_id", "nodes", "edges"],
  "properties": {
    "schema_version": { "const": "autoforge.workflow.v1" },
    "workflow_id": { "type": "string" },
    "triggers": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["type", "target_node"],
        "properties": {
          "type": { "enum": ["manual", "cron", "webhook", "heartbeat"] },
          "expr": { "type": "string" },
          "target_node": { "type": "string" }
        }
      }
    },
    "nodes": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["id", "role_slug", "gate_id"],
        "properties": {
          "id": { "type": "string" },
          "role_slug": { "type": "string" },
          "gate_id": { "type": "string" },
          "explore_k_candidates": { "type": "integer", "minimum": 1, "maximum": 5, "default": 1 }
        }
      }
    },
    "edges": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["from", "to"],
        "properties": { "from": { "type": "string" }, "to": { "type": "string" } }
      }
    }
  }
}
```

## 4. `system-interface` Schema

```text
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "SystemInterface",
  "type": "object",
  "required": ["schema_version", "project_id", "snapshot_hash", "contracts"],
  "properties": {
    "schema_version": { "const": "autoforge.interface.v1" },
    "project_id": { "type": "string" },
    "snapshot_hash": { "type": "string", "pattern": "^sha256:[a-f0-9]{64}$" },
    "contracts": {
      "type": "object",
      "properties": {
        "mechanical_envelope": { "type": "object" },
        "hardware_pinmap": { "type": "object" },
        "protocol_schema": { "type": "object" },
        "compliance_constraints": { "type": "object" },
        "api_openapi_ref": { "type": "string" }
      }
    }
  }
}
```

## 5. `envelope-v2` Schema（唯一状态枚举）

```text
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "HandoffEnvelopeV2",
  "type": "object",
  "required": ["schema_version", "envelope_id", "lineage", "from_role", "to_roles", "status", "artifact_ref", "interface_snapshot"],
  "properties": {
    "schema_version": { "const": "autoforge.envelope.v2" },
    "envelope_id": { "type": "string" },
    "lineage": {
      "type": "object",
      "required": ["mission_ref", "goal_ref", "gate_id"],
      "properties": {
        "mission_ref": { "type": "string" },
        "goal_ref": { "type": "string" },
        "gate_id": { "type": "string" }
      }
    },
    "from_role": { "type": "string" },
    "to_roles": { "type": "array", "items": { "type": "string" } },
    "status": {
      "enum": ["PENDING", "RUNNING", "VERIFYING", "PASSED", "REQUEST_CHANGES", "BLOCKED", "NEEDS_ARBITRATION", "WAITING_PHYSICAL_INPUT", "ROLLED_BACK"]
    },
    "fault_hint": { "type": ["string", "null"], "enum": [null, "L1_PLATFORM", "L2_ORCHESTRATION", "L3_SKILL", "L4_EXTERNAL"] },
    "artifact_ref": { "type": "string" },
    "interface_snapshot": { "type": "string", "pattern": "^sha256:[a-f0-9]{64}$" },
    "summary_metrics": { "type": "object" }
  }
}
```

## 6. `bot.manifest` Schema

```text
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "BotManifest",
  "type": "object",
  "required": ["schema_version", "slug", "version", "domain", "automation_tier", "default_model_tier", "max_data_classification", "write_allowlist", "permission_mode"],
  "properties": {
    "schema_version": { "const": "autoforge.bot.v1" },
    "slug": { "type": "string", "pattern": "^[a-z0-9-]+$" },
    "version": { "type": "string", "pattern": "^[0-9]+\\.[0-9]+\\.[0-9]+$" },
    "domain": { "type": "string" },
    "automation_tier": { "enum": ["L1-Headless-Auto", "L2-Script-Estimate-HITL", "L3-External-Lab-Or-Commercial"] },
    "default_model_tier": { "enum": ["T1", "T2", "T3", "BYOA"] },
    "max_data_classification": { "enum": ["L0-Public-SOP", "L1-BU-Internal", "L2-Confidential"] },
    "permission_mode": { "const": "ask_first" },
    "write_allowlist": { "type": "array", "items": { "type": "string" } },
    "named_legal_signoff_required": { "type": "boolean", "default": false }
  }
}
```
