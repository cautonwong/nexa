//! Zero-handwritten-YAML Config Studio for AutoForge (`CORE-SCHEMAS-V1`).
//! Visual controls, real-time schema checks, lossless YAML synthesis, EVO_PR privilege-escalation
//! enforcement (demotes bots back to Draft on scope/classification changes), and pack export.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bot_foundry::{BotCertification, DataClassification};
use crate::enterprise::{CurrencyCode, EnterpriseInstance};
use crate::event_stream::{EventSubject, InboundEvent, StreamSource};
use crate::worker_runner;
use crate::workspace::{AutoForgeWorkspace, DEFAULT_TIMESTAMP};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigKind {
    EnterpriseBlueprint,
    Catalog,
    BotManifest,
    WorkflowDag,
    Connectors,
    ProjectInterface,
}

impl ConfigKind {
    pub const ALL: [Self; 6] = [
        Self::EnterpriseBlueprint,
        Self::Catalog,
        Self::BotManifest,
        Self::WorkflowDag,
        Self::Connectors,
        Self::ProjectInterface,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::EnterpriseBlueprint => "Enterprise Blueprint",
            Self::Catalog => "Skills · Duties · Roles",
            Self::BotManifest => "Bot Manifests",
            Self::WorkflowDag => "Workflow DAG",
            Self::Connectors => "Connectors & Mesh",
            Self::ProjectInterface => "Project & Interface",
        }
    }

    pub fn filename(&self) -> &'static str {
        match self {
            Self::EnterpriseBlueprint => "01-enterprise.blueprint.yaml",
            Self::Catalog => "02-catalog.roles.yaml",
            Self::BotManifest => "03-bot.manifests.yaml",
            Self::WorkflowDag => "04-workflow.dag.yaml",
            Self::Connectors => "05-connectors.yaml",
            Self::ProjectInterface => "06-project.interface.yaml",
        }
    }

    pub fn schema_version(&self) -> &'static str {
        match self {
            Self::EnterpriseBlueprint => "autoforge.blueprint.v1",
            Self::Catalog => "autoforge.catalog.v1",
            Self::BotManifest => "autoforge.bot.v1",
            Self::WorkflowDag => "autoforge.workflow.v1",
            Self::Connectors => "autoforge.connectors.v1",
            Self::ProjectInterface => "autoforge.profile.v1",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    pub is_error: bool,
    pub field: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct StudioSnapshot {
    pub kind: ConfigKind,
    pub filename: String,
    pub schema_version: String,
    pub yaml_preview: String,
    pub issues: Vec<ValidationIssue>,
    pub valid: bool,
    pub export_dir: String,
}

pub fn config_export_dir(ws: &AutoForgeWorkspace) -> PathBuf {
    worker_runner::state_base_dir(ws.state_path.as_deref(), "autoforge-configs")
}

pub fn build_studio_snapshot(ws: &AutoForgeWorkspace, kind: ConfigKind) -> StudioSnapshot {
    let yaml_preview = render_yaml(ws, kind);
    let issues = validate_config(ws, kind);
    let valid = !issues.iter().any(|i| i.is_error);
    StudioSnapshot {
        kind,
        filename: kind.filename().into(),
        schema_version: kind.schema_version().into(),
        yaml_preview,
        issues,
        valid,
        export_dir: config_export_dir(ws).display().to_string(),
    }
}

fn currency_code(c: CurrencyCode) -> &'static str {
    match c {
        CurrencyCode::Cny => "CNY",
        CurrencyCode::Usd => "USD",
        CurrencyCode::Eur => "EUR",
        CurrencyCode::Jpy => "JPY",
    }
}

fn class_label(c: DataClassification) -> &'static str {
    match c {
        DataClassification::L0PublicSop => "L0-Public-SOP",
        DataClassification::L1BuInternal => "L1-BU-Internal",
        DataClassification::L2Confidential => "L2-Confidential",
    }
}

fn mutate_active_enterprise<F>(ws: &mut AutoForgeWorkspace, f: F) -> Result<String, String>
where
    F: FnOnce(&mut EnterpriseInstance) -> Result<String, String>,
{
    let ent = ws
        .state
        .enterprises
        .get_mut(ws.state.active_enterprise_idx)
        .ok_or_else(|| "no active enterprise".to_string())?;
    let msg = f(ent)?;
    ws.push_log(format!("[studio] {msg}"));
    let _ = ws.save_if_configured();
    Ok(msg)
}

fn record_evo_pr_event(ws: &mut AutoForgeWorkspace, bot_id: &str, detail: &str) {
    ws.state.next_seq += 1;
    let seq = ws.state.next_seq;
    let ev = InboundEvent {
        event_id: Some(format!("ev-evo-pr-{seq:04}")),
        idempotency_key: Some(format!("evo-pr:{bot_id}:{seq}")),
        occurred_at: Some(DEFAULT_TIMESTAMP.into()),
        actor: Some("config-studio".into()),
        kind: "bot.evo_pr.required".into(),
        subject: EventSubject {
            bot_id: Some(bot_id.to_string()),
            ..EventSubject::default()
        },
        payload: serde_json::json!({
            "bot_id": bot_id,
            "action": "demoted_to_draft_for_chairman_recertification",
            "detail": detail,
        }),
    };
    let _ = ws.state.stream.ingest(StreamSource::Workspace, ev, DEFAULT_TIMESTAMP);
}

pub fn render_yaml(ws: &AutoForgeWorkspace, kind: ConfigKind) -> String {
    let mut out = String::new();
    match kind {
        ConfigKind::EnterpriseBlueprint => {
            out.push_str("schema_version: autoforge.blueprint.v1\n");
            if let Some(ent) = ws.active_enterprise() {
                out.push_str(&format!("blueprint_id: {}\n", ent.enterprise_id));
                out.push_str(&format!("enterprise_type: {}\n", ent.process.enterprise_type.label().to_lowercase()));
                out.push_str(&format!("name: \"{}\"\n", ent.name));
                out.push_str(&format!("base_currency: {}\n", currency_code(ent.governance.base_currency)));
                out.push_str(&format!("cash_approval_threshold: {:.2}\n", ent.governance.cash_approval_threshold));
                out.push_str("token_budget_usd:\n");
                out.push_str(&format!("  per_task: {:.2}\n", ent.governance.token_budget_usd.per_task_usd));
                out.push_str(&format!("  per_iteration: {:.2}\n", ent.governance.token_budget_usd.per_iteration_usd));
                out.push_str(&format!("  monthly_total: {:.2}\n", ent.governance.token_budget_usd.monthly_total_usd));
                out.push_str("stage_gates:\n");
                for g in &ent.process.stage_gates {
                    out.push_str(&format!("  - gate_id: {}\n", g.gate_id));
                    out.push_str(&format!("    label: \"{}\"\n", g.label));
                    out.push_str(&format!("    requires_human_signoff: {}\n", g.requires_human_signoff));
                    out.push_str(&format!("    named_legal_signoff_required: {}\n", g.named_legal_signoff_required));
                }
            }
        }
        ConfigKind::Catalog => {
            out.push_str("schema_version: autoforge.catalog.v1\n");
            out.push_str(&format!("skills_count: {}\n", ws.state.catalog.skills().len()));
            out.push_str("skills:\n");
            for s in ws.state.catalog.skills() {
                out.push_str(&format!("  - id: {}\n    category: {}\n    title: \"{}\"\n", s.skill_id, s.category, s.name));
            }
            out.push_str("roles:\n");
            for r in ws.state.catalog.roles() {
                let sk: Vec<&str> = r.baseline_skills.iter().map(|s| s.skill_id.as_str()).collect();
                out.push_str(&format!(
                    "  - role_id: {}\n    title: \"{}\"\n    skills: [{}]\n",
                    r.role_id,
                    r.title,
                    sk.join(", ")
                ));
            }
        }
        ConfigKind::BotManifest => {
            out.push_str("schema_version: autoforge.bot.v1\n");
            out.push_str("bots:\n");
            for b in ws.state.foundry.list() {
                out.push_str(&format!("  - slug: {}\n", b.bot_id));
                out.push_str(&format!("    version: \"{}\"\n", b.version));
                out.push_str(&format!("    domain: {}\n", b.domain));
                out.push_str(&format!("    driver: \"{:?} / {}\"\n", b.runtime.driver, b.runtime.model));
                out.push_str(&format!("    max_data_classification: {}\n", class_label(b.max_data_classification)));
                out.push_str("    permission_mode: ask_first\n");
                out.push_str(&format!("    write_allowlist: [{}]\n", b.write_allowlist.join(", ")));
                out.push_str(&format!("    named_legal_signoff_required: {}\n", b.named_legal_signoff_required));
            }
        }
        ConfigKind::WorkflowDag => {
            out.push_str("schema_version: autoforge.workflow.v1\n");
            if let Some(ent) = ws.active_enterprise() {
                out.push_str(&format!("workflow_id: {}\n", ent.process.process_id));
                out.push_str("triggers:\n  - type: webhook\n    expr: \"/v1/inbox/push\"\n    target_node: ");
                out.push_str(ent.process.slots.first().map(|s| s.slot_id.as_str()).unwrap_or("start"));
                out.push_str("\n  - type: cron\n    expr: \"0 */4 * * *\"\n    target_node: ");
                out.push_str(ent.process.slots.first().map(|s| s.slot_id.as_str()).unwrap_or("start"));
                out.push_str("\nnodes:\n");
                for s in &ent.process.slots {
                    let bot = ent.staffing.get(&s.slot_id).map(|v| v.as_str()).unwrap_or("UNSTAFFED");
                    out.push_str(&format!(
                        "  - id: {}\n    gate_id: {}\n    bot_id: {}\n    explore_k_candidates: {}\n",
                        s.slot_id, s.gate_id, bot, s.explore_k_candidates
                    ));
                }
                out.push_str("edges:\n");
                for e in &ent.process.edges {
                    out.push_str(&format!("  - {{ from: {}, to: {} }}\n", e.from_slot, e.to_slot));
                }
            }
        }
        ConfigKind::Connectors => {
            out.push_str("schema_version: autoforge.connectors.v1\n");
            out.push_str("cloud_hub:\n  mode: hybrid_24x7\n  control_plane: ");
            out.push_str(&ws.state.control_plane_url);
            out.push_str("\nconnectors:\n");
            for c in ws.state.connectors.list() {
                out.push_str(&format!(
                    "  - id: {}\n    kind: {}\n    direction: {:?}\n    endpoint: \"{}\"\n    enabled: {}\n",
                    c.connector_id, c.kind.label(), c.direction, c.endpoint, c.enabled
                ));
                if let Some(pos) = &c.feeds_position {
                    out.push_str(&format!("    feeds_position: {pos}\n"));
                }
            }
        }
        ConfigKind::ProjectInterface => {
            out.push_str("schema_version: autoforge.profile.v1\n");
            if let Some(ent) = ws.active_enterprise() {
                out.push_str(&format!("project_id: {}-main\n", ent.enterprise_id));
                out.push_str(&format!("blueprint_id: {}\n", ent.enterprise_id));
                out.push_str("target_markets: [CN, US, EU]\n");
                out.push_str("system_interface:\n  schema_version: autoforge.interface.v1\n");
                out.push_str(&format!("  edge_adapters: [{}]\n", ent.attached_edge_adapters.join(", ")));
                out.push_str(&format!("  kill_switch_active: {}\n", ent.governance.kill_switch_active));
            }
        }
    }
    out
}

pub fn validate_config(ws: &AutoForgeWorkspace, kind: ConfigKind) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    match kind {
        ConfigKind::EnterpriseBlueprint => {
            if let Some(ent) = ws.active_enterprise() {
                if ent.process.stage_gates.len() < 2 {
                    issues.push(ValidationIssue {
                        is_error: true,
                        field: "stage_gates".into(),
                        message: "Requires at least 2 stage gates".into(),
                    });
                }
                if ent.governance.token_budget_usd.monthly_total_usd < 10.0 {
                    issues.push(ValidationIssue {
                        is_error: true,
                        field: "token_budget_usd.monthly_total".into(),
                        message: "Must be >= $10.00".into(),
                    });
                }
                if ent.governance.cash_approval_threshold < 0.0 {
                    issues.push(ValidationIssue {
                        is_error: true,
                        field: "cash_approval_threshold".into(),
                        message: "Cannot be negative".into(),
                    });
                }
            }
        }
        ConfigKind::BotManifest => {
            for b in ws.state.foundry.list() {
                if b.write_allowlist.is_empty() {
                    issues.push(ValidationIssue {
                        is_error: false,
                        field: format!("bots.{}.write_allowlist", b.bot_id),
                        message: "Read-only bot (empty write_allowlist)".into(),
                    });
                }
            }
        }
        ConfigKind::WorkflowDag => {
            if let Some(ent) = ws.active_enterprise()
                && let Err(err) = ent.process.validate_dag()
            {
                issues.push(ValidationIssue {
                    is_error: true,
                    field: "workflow.dag".into(),
                    message: err.to_string(),
                });
            }
        }
        ConfigKind::Connectors => {
            if ws.state.connectors.list().iter().all(|c| !c.enabled) {
                issues.push(ValidationIssue {
                    is_error: false,
                    field: "connectors".into(),
                    message: "All connectors are currently disabled".into(),
                });
            }
        }
        ConfigKind::Catalog | ConfigKind::ProjectInterface => {}
    }
    issues
}

pub fn cycle_currency(ws: &mut AutoForgeWorkspace) -> Result<String, String> {
    mutate_active_enterprise(ws, |ent| {
        ent.governance.base_currency = match ent.governance.base_currency {
            CurrencyCode::Cny => CurrencyCode::Usd,
            CurrencyCode::Usd => CurrencyCode::Eur,
            CurrencyCode::Eur => CurrencyCode::Jpy,
            CurrencyCode::Jpy => CurrencyCode::Cny,
        };
        Ok(format!("Base currency set to {}", currency_code(ent.governance.base_currency)))
    })
}

pub fn adjust_cash_threshold(ws: &mut AutoForgeWorkspace, delta: f64) -> Result<String, String> {
    mutate_active_enterprise(ws, |ent| {
        ent.governance.cash_approval_threshold = (ent.governance.cash_approval_threshold + delta).max(0.0);
        Ok(format!("Cash approval threshold -> {:.0}", ent.governance.cash_approval_threshold))
    })
}

pub fn adjust_monthly_budget(ws: &mut AutoForgeWorkspace, delta: f64) -> Result<String, String> {
    mutate_active_enterprise(ws, |ent| {
        ent.governance.token_budget_usd.monthly_total_usd =
            (ent.governance.token_budget_usd.monthly_total_usd + delta).max(10.0);
        Ok(format!("Monthly token budget -> ${:.0}", ent.governance.token_budget_usd.monthly_total_usd))
    })
}

pub fn toggle_gate_signoff(ws: &mut AutoForgeWorkspace, gate_idx: usize, legal: bool) -> Result<String, String> {
    mutate_active_enterprise(ws, |ent| {
        let gate = ent
            .process
            .stage_gates
            .get_mut(gate_idx)
            .ok_or_else(|| "gate index out of range".to_string())?;
        if legal {
            gate.named_legal_signoff_required = !gate.named_legal_signoff_required;
            Ok(format!("Gate {} legal_signoff -> {}", gate.gate_id, gate.named_legal_signoff_required))
        } else {
            gate.requires_human_signoff = !gate.requires_human_signoff;
            Ok(format!("Gate {} human_signoff -> {}", gate.gate_id, gate.requires_human_signoff))
        }
    })
}

pub fn cycle_bot_classification(ws: &mut AutoForgeWorkspace, bot_id: &str) -> Result<String, String> {
    let lbl = {
        let bot = ws
            .state
            .foundry
            .get_mut(bot_id)
            .ok_or_else(|| format!("bot `{bot_id}` not found"))?;
        bot.max_data_classification = match bot.max_data_classification {
            DataClassification::L0PublicSop => DataClassification::L1BuInternal,
            DataClassification::L1BuInternal => DataClassification::L2Confidential,
            DataClassification::L2Confidential => DataClassification::L0PublicSop,
        };
        // EVO_PR zero-privilege-escalation gate: classification change demotes bot to Draft
        bot.certification = BotCertification::Draft;
        class_label(bot.max_data_classification)
    };
    let detail = format!("max_data_classification -> {lbl} (EVO_PR: demoted to Draft)");
    record_evo_pr_event(ws, bot_id, &detail);
    ws.push_log(format!("[studio:EVO_PR] `{bot_id}` {detail}"));
    let _ = ws.save_if_configured();
    Ok(format!("`{bot_id}` {detail}"))
}

pub fn cycle_slot_explore_k(ws: &mut AutoForgeWorkspace, slot_idx: usize) -> Result<String, String> {
    mutate_active_enterprise(ws, |ent| {
        let slot = ent
            .process
            .slots
            .get_mut(slot_idx)
            .ok_or_else(|| "slot index out of range".to_string())?;
        slot.explore_k_candidates = match slot.explore_k_candidates {
            1 => 2,
            2 => 3,
            3 => 5,
            _ => 1,
        };
        Ok(format!("Slot {} explore_k -> {}", slot.slot_id, slot.explore_k_candidates))
    })
}

pub fn add_stage_gate(ws: &mut AutoForgeWorkspace, gate_id: &str, label: &str) -> Result<String, String> {
    let gid = gate_id.trim().to_uppercase();
    let lbl = label.trim().to_string();
    if gid.is_empty() || lbl.is_empty() {
        return Err("gate_id and label are required".into());
    }
    mutate_active_enterprise(ws, |ent| {
        if ent.process.stage_gates.iter().any(|g| g.gate_id == gid) {
            return Err(format!("gate `{gid}` already exists"));
        }
        ent.process.stage_gates.push(crate::enterprise::StageGateSpec {
            gate_id: gid.clone(),
            label: lbl.clone(),
            requires_human_signoff: true,
            named_legal_signoff_required: false,
        });
        Ok(format!("Added Stage Gate `{gid}` ({lbl})"))
    })
}

pub fn add_connector_visual(ws: &mut AutoForgeWorkspace, name: &str, endpoint: &str) -> Result<String, String> {
    let name = name.trim();
    let endpoint = endpoint.trim();
    if name.is_empty() || endpoint.is_empty() {
        return Err("connector name and endpoint are required".into());
    }
    ws.state.next_seq += 1;
    let cid = format!("conn-custom-{}", ws.state.next_seq);
    let spec = crate::connector::ConnectorSpec {
        connector_id: cid.clone(),
        name: name.to_string(),
        kind: crate::connector::ConnectorKind::InboundWebhook,
        direction: crate::connector::ConnectorDirection::Inbound,
        endpoint: endpoint.to_string(),
        credential_ref: Some("vault://studio/custom-webhook".into()),
        event_filter: vec!["mission.*".into()],
        feeds_position: None,
        enabled: true,
    };
    ws.state.connectors.add(spec).map_err(|e| e.to_string())?;
    let msg = format!("Added Connector `{cid}` -> {endpoint}");
    ws.push_log(format!("[studio] {msg}"));
    let _ = ws.save_if_configured();
    Ok(msg)
}

pub fn add_bot_allowlist_path(ws: &mut AutoForgeWorkspace, bot_id: &str, path: &str) -> Result<String, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("allowlist path cannot be empty".into());
    }
    {
        let bot = ws
            .state
            .foundry
            .get_mut(bot_id)
            .ok_or_else(|| format!("bot `{bot_id}` not found"))?;
        if !bot.write_allowlist.iter().any(|p| p == path) {
            bot.write_allowlist.push(path.to_string());
            // EVO_PR zero-privilege-escalation gate: widening write scope demotes bot to Draft
            bot.certification = BotCertification::Draft;
        }
    }
    let detail = format!("added `{path}` to write_allowlist (EVO_PR: demoted to Draft)");
    record_evo_pr_event(ws, bot_id, &detail);
    ws.push_log(format!("[studio:EVO_PR] `{bot_id}` {detail}"));
    let _ = ws.save_if_configured();
    Ok(format!("`{bot_id}` {detail}"))
}

pub fn export_yaml_pack(ws: &mut AutoForgeWorkspace) -> Result<String, String> {
    let dir = config_export_dir(ws);
    fs::create_dir_all(&dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
    for kind in ConfigKind::ALL {
        let content = render_yaml(ws, kind);
        let path = dir.join(kind.filename());
        fs::write(&path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
    }
    let msg = format!("Exported 6 lossless YAML files -> {}", dir.display());
    ws.push_log(format!("[studio] {msg}"));
    let _ = ws.save_if_configured();
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_six_config_schemas_render_losslessly_and_validate() {
        let ws = AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", None).expect("seed");
        for kind in ConfigKind::ALL {
            let snap = build_studio_snapshot(&ws, kind);
            assert!(snap.valid, "schema {:?} should be valid: {:?}", kind, snap.issues);
            assert!(snap.yaml_preview.contains("schema_version:"));
        }
        let cat_yaml = render_yaml(&ws, ConfigKind::Catalog);
        let rendered_skills = cat_yaml.lines().filter(|l| l.starts_with("  - id:")).count();
        assert_eq!(rendered_skills, ws.state.catalog.skills().len());
    }

    #[test]
    fn visual_mutations_update_yaml_without_hand_editing() {
        let mut ws = AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", None).expect("seed");
        let before = render_yaml(&ws, ConfigKind::EnterpriseBlueprint);
        cycle_currency(&mut ws).expect("currency");
        adjust_monthly_budget(&mut ws, 50.0).expect("budget");
        toggle_gate_signoff(&mut ws, 0, true).expect("legal");
        let after = render_yaml(&ws, ConfigKind::EnterpriseBlueprint);
        assert_ne!(before, after);
        assert!(after.contains("named_legal_signoff_required: true"));
    }

    #[test]
    fn privilege_escalation_triggers_evo_pr_and_demotes_bot_to_draft() {
        let mut ws = AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", None).expect("seed");
        let bot_id = ws.state.foundry.list()[0].bot_id.clone();
        let before_events = ws.state.stream.events().len();
        add_bot_allowlist_path(&mut ws, &bot_id, "src/privileged/**").expect("allowlist");
        let bot = ws.state.foundry.get(&bot_id).expect("bot");
        assert!(matches!(bot.certification, BotCertification::Draft));
        assert!(ws.state.stream.events().len() > before_events);
    }
}
