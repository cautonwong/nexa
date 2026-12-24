//! Live Company-as-an-OS Mission Execution Engine:
//! - Fail-Closed Role Containment: unstaffed, Draft/uncertified, or read-only bots are DENIED
//!   on write stages, logged to SHA-256 EventStream, and escalated as P0 Alerts.
//! - Enterprise-scoped cost accounting + monthly budget circuit breaker.
//! - Structured `ArtifactHandoffEnvelope` between stages (zero raw prompt chaining).
//! - Strict HITL guard (status == WaitingHitl + Chairman RBAC check).
//! - Real on-disk signed artifacts, Unified Diffs, Live CLI execution, Pin Data, and FileSpool inbox.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bot_foundry::BotCertification;
use crate::event_stream::{EventSubject, InboundEvent, StreamSource};
use crate::meta_forge::GroundingFeedback;
use crate::protocol::{authorize_quick_approval, ControlPlaneEvent, ControlPlaneEventKind, RbacRole};
use crate::worker_runner::{self, StageArtifactRequest, DEFAULT_CLI_TIMEOUT_SECS};
use crate::workspace::{AutoForgeWorkspace, DEFAULT_TIMESTAMP};

const STAGE_COST_USD: f64 = 0.42;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeStatus {
    Pending,
    Passed,
    WaitingHitl,
    ChangesRequested,
    Pinned,
    Aborted,
}

impl NodeStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Passed => "PASSED",
            Self::WaitingHitl => "AWAITING HITL",
            Self::ChangesRequested => "CHANGES REQ",
            Self::Pinned => "PINNED",
            Self::Aborted => "ABORTED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissionStatus {
    Running,
    AwaitingHitl,
    ChangesRequested,
    Completed,
    Aborted,
}

impl MissionStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Running => "RUNNING",
            Self::AwaitingHitl => "AWAITING HITL",
            Self::ChangesRequested => "CHANGES REQ",
            Self::Completed => "COMPLETED",
            Self::Aborted => "ABORTED",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactHandoffEnvelope {
    pub enterprise_id: String,
    pub mission_id: String,
    pub from_gate: String,
    pub from_bot: String,
    pub artifact_path: String,
    pub artifact_sha256: String,
    pub ed25519_sig_short: String,
    pub revision: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageExecution {
    pub stage_index: usize,
    pub gate_id: String,
    pub gate_label: String,
    pub slot_id: String,
    pub bot_id: String,
    pub status: NodeStatus,
    pub requires_hitl: bool,
    pub requires_legal: bool,
    pub role_check: String,
    pub input_payload: String,
    pub output_payload: String,
    pub pinned_data: Option<String>,
    pub chairman_note: Option<String>,
    pub cost_usd: f64,
    #[serde(default)]
    pub artifact_path: String,
    #[serde(default)]
    pub artifact_sha256: String,
    #[serde(default)]
    pub ed25519_sig_short: String,
    #[serde(default)]
    pub unified_diff: String,
    #[serde(default)]
    pub runner_kind: String,
    #[serde(default)]
    pub revision: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissionRun {
    pub mission_id: String,
    pub enterprise_id: String,
    pub directive: String,
    pub source: String,
    pub status: MissionStatus,
    pub active_stage: usize,
    pub stages: Vec<StageExecution>,
}

struct RoleCheckResult {
    allowed: bool,
    summary: String,
}

pub fn inbox_dir(ws: &AutoForgeWorkspace) -> PathBuf {
    worker_runner::state_base_dir(ws.state_path.as_deref(), "autoforge-inbox")
}

fn check_role_containment(ws: &AutoForgeWorkspace, bot_id: &str) -> RoleCheckResult {
    let Some(bot) = ws.state.foundry.get(bot_id) else {
        return RoleCheckResult {
            allowed: false,
            summary: format!("DENY · Unstaffed seat (`{bot_id}` not found in BotFoundry)"),
        };
    };
    if !matches!(bot.certification, BotCertification::CertifiedActive { .. }) {
        return RoleCheckResult {
            allowed: false,
            summary: format!("DENY · Bot `{bot_id}` is not CertifiedActive (requires Chairman RBAC + Ed25519)"),
        };
    }
    if bot.write_allowlist.is_empty() {
        return RoleCheckResult {
            allowed: false,
            summary: format!("DENY · Bot `{bot_id}` has empty write_allowlist (read-only contract)"),
        };
    }
    RoleCheckResult {
        allowed: true,
        summary: format!("PASS · CertifiedActive · allowlist=[{}]", bot.write_allowlist.join(", ")),
    }
}

fn emit_p0_security_deny(
    ws: &mut AutoForgeWorkspace,
    enterprise_id: &str,
    mission_id: &str,
    gate_id: &str,
    bot_id: &str,
    reason: &str,
) {
    ws.state.next_seq += 1;
    let seq = ws.state.next_seq;
    let event_id = format!("ev-deny-{seq:04}");
    let ev = InboundEvent {
        event_id: Some(event_id.clone()),
        idempotency_key: Some(format!("deny:{mission_id}:{gate_id}:{seq}")),
        occurred_at: Some(DEFAULT_TIMESTAMP.into()),
        actor: Some(bot_id.into()),
        kind: "security.role_containment_denied".into(),
        subject: EventSubject {
            company_id: Some(enterprise_id.into()),
            bot_id: Some(bot_id.into()),
            gate_id: Some(gate_id.into()),
            ..EventSubject::default()
        },
        payload: serde_json::json!({
            "mission_id": mission_id,
            "gate_id": gate_id,
            "bot_id": bot_id,
            "decision": "DENY",
            "reason": reason,
        }),
    };
    let _ = ws.state.stream.ingest(StreamSource::Workspace, ev, DEFAULT_TIMESTAMP);
    ws.notifier.ingest_event(ControlPlaneEvent {
        event_id,
        envelope_id: mission_id.into(),
        gate_id: gate_id.into(),
        kind: ControlPlaneEventKind::PendingGateSignoff,
        title: format!("P0 DENY: {reason}"),
        timestamp_utc: DEFAULT_TIMESTAMP.into(),
    });
    ws.push_log(format!("[SECURITY DENY] {mission_id}/{gate_id} ({bot_id}): {reason}"));
}

fn check_and_record_cost(
    ws: &mut AutoForgeWorkspace,
    enterprise_id: &str,
    delta_usd: f64,
) -> Result<(), String> {
    if delta_usd <= 0.0 {
        return Ok(());
    }
    let ent = ws
        .state
        .enterprises
        .iter_mut()
        .find(|e| e.enterprise_id == enterprise_id)
        .ok_or_else(|| format!("enterprise `{enterprise_id}` not found for billing"))?;
    let limit = ent.governance.token_budget_usd.monthly_total_usd;
    if ent.governance.spent_token_usd + delta_usd > limit {
        return Err(format!(
            "budget circuit breaker tripped on `{enterprise_id}`: ${:.2} + ${delta_usd:.2} > ${limit:.2}",
            ent.governance.spent_token_usd
        ));
    }
    ent.governance.spent_token_usd += delta_usd;
    Ok(())
}

pub fn dispatch_mission(
    ws: &mut AutoForgeWorkspace,
    directive: &str,
    source: &str,
) -> Result<String, String> {
    dispatch_mission_with_key(ws, directive, source, None)
}

pub fn dispatch_mission_with_key(
    ws: &mut AutoForgeWorkspace,
    directive: &str,
    source: &str,
    idempotency_key: Option<&str>,
) -> Result<String, String> {
    let directive = directive.trim();
    if directive.is_empty() {
        return Err("directive cannot be empty".into());
    }
    let ent = ws
        .active_enterprise()
        .ok_or_else(|| "no active enterprise".to_string())?
        .clone();
    if ent.governance.kill_switch_active {
        return Err(format!(
            "kill-switch is active on `{}` — release before dispatching",
            ent.enterprise_id
        ));
    }

    ws.state.next_seq += 1;
    let seq = ws.state.next_seq;
    let mission_id = format!("msn-{seq:04}");

    let mut stages = Vec::new();
    for (idx, gate) in ent.process.stage_gates.iter().enumerate() {
        let slot = ent.process.slots.iter().find(|s| s.gate_id == gate.gate_id);
        let slot_id = slot.map(|s| s.slot_id.clone()).unwrap_or_else(|| format!("slot-{idx}"));
        let bot_id = ent
            .staffing
            .get(&slot_id)
            .cloned()
            .unwrap_or_else(|| "UNSTAFFED".into());
        let rc = check_role_containment(ws, &bot_id);
        stages.push(StageExecution {
            stage_index: idx,
            gate_id: gate.gate_id.clone(),
            gate_label: gate.label.clone(),
            slot_id,
            bot_id,
            status: NodeStatus::Pending,
            requires_hitl: gate.requires_human_signoff,
            requires_legal: gate.named_legal_signoff_required,
            role_check: rc.summary,
            input_payload: String::new(),
            output_payload: String::new(),
            pinned_data: None,
            chairman_note: None,
            cost_usd: 0.0,
            artifact_path: String::new(),
            artifact_sha256: String::new(),
            ed25519_sig_short: String::new(),
            unified_diff: String::new(),
            runner_kind: String::new(),
            revision: 0,
        });
    }

    let mut run = MissionRun {
        mission_id: mission_id.clone(),
        enterprise_id: ent.enterprise_id.clone(),
        directive: directive.to_string(),
        source: source.to_string(),
        status: MissionStatus::Running,
        active_stage: 0,
        stages,
    };

    let advance_res = advance_until_gate(ws, &mut run, 0);

    let ev = InboundEvent {
        event_id: Some(format!("ev-{mission_id}")),
        idempotency_key: Some(
            idempotency_key
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("mission:{mission_id}")),
        ),
        occurred_at: Some(DEFAULT_TIMESTAMP.into()),
        actor: Some(source.into()),
        kind: "envelope.updated".into(),
        subject: EventSubject {
            company_id: Some(ent.enterprise_id.clone()),
            ..EventSubject::default()
        },
        payload: serde_json::json!({
            "mission_id": mission_id,
            "directive": directive,
            "status": run.status.label(),
        }),
    };
    let _ = ws.state.stream.ingest(StreamSource::Workspace, ev, DEFAULT_TIMESTAMP);
    let status_lbl = run.status.label();
    ws.state.missions.insert(0, run);
    ws.push_log(format!("[mission] dispatched {mission_id} ({status_lbl}): {directive}"));
    let _ = ws.save_if_configured();
    advance_res.map(|_| format!("Dispatched {mission_id} -> {status_lbl}"))
}

fn build_handoff_envelope(run: &MissionRun, prev_stage_idx: Option<usize>) -> String {
    match prev_stage_idx.and_then(|i| run.stages.get(i)) {
        Some(prev) => {
            let env = ArtifactHandoffEnvelope {
                enterprise_id: run.enterprise_id.clone(),
                mission_id: run.mission_id.clone(),
                from_gate: prev.gate_id.clone(),
                from_bot: prev.bot_id.clone(),
                artifact_path: prev.artifact_path.clone(),
                artifact_sha256: prev.artifact_sha256.clone(),
                ed25519_sig_short: prev.ed25519_sig_short.clone(),
                revision: prev.revision,
            };
            serde_json::to_string(&env).unwrap_or_default()
        }
        None => serde_json::json!({
            "envelope_type": "MissionTriggerEnvelope",
            "enterprise_id": run.enterprise_id,
            "mission_id": run.mission_id,
            "directive": run.directive,
        })
        .to_string(),
    }
}

fn advance_until_gate(
    ws: &mut AutoForgeWorkspace,
    run: &mut MissionRun,
    start_idx: usize,
) -> Result<(), String> {
    let state_path = ws.state_path.clone();
    let mut prev_idx = start_idx.checked_sub(1);

    for idx in start_idx..run.stages.len() {
        run.active_stage = idx;
        let handoff = build_handoff_envelope(run, prev_idx);
        let (bot_id, gate_id, gate_label, pinned_opt) = {
            let st = &mut run.stages[idx];
            st.input_payload = handoff.clone();
            (
                st.bot_id.clone(),
                st.gate_id.clone(),
                st.gate_label.clone(),
                st.pinned_data.clone(),
            )
        };

        // Fail-Closed Role Containment check before execution
        let rc = check_role_containment(ws, &bot_id);
        run.stages[idx].role_check = rc.summary.clone();
        if !rc.allowed {
            run.stages[idx].status = NodeStatus::Aborted;
            run.status = MissionStatus::Aborted;
            emit_p0_security_deny(ws, &run.enterprise_id, &run.mission_id, &gate_id, &bot_id, &rc.summary);
            return Err(rc.summary);
        }

        if let Some(pinned) = pinned_opt {
            let st = &mut run.stages[idx];
            st.output_payload = pinned;
            st.status = NodeStatus::Pinned;
            prev_idx = Some(idx);
            continue;
        }

        // Budget circuit breaker + enterprise-scoped billing
        if let Err(err) = check_and_record_cost(ws, &run.enterprise_id, STAGE_COST_USD) {
            run.stages[idx].status = NodeStatus::Aborted;
            run.status = MissionStatus::Aborted;
            emit_p0_security_deny(ws, &run.enterprise_id, &run.mission_id, &gate_id, &bot_id, &err);
            return Err(err);
        }

        let st = &mut run.stages[idx];
        st.revision += 1;
        let outcome = worker_runner::materialize_stage_artifact(StageArtifactRequest {
            state_path: state_path.as_deref(),
            enterprise_id: &run.enterprise_id,
            mission_id: &run.mission_id,
            directive: &run.directive,
            gate_id: &gate_id,
            gate_label: &gate_label,
            bot_id: &bot_id,
            role_check: &st.role_check,
            upstream_envelope: &handoff,
            revision: st.revision,
            live_cli_body: None,
        })?;
        st.artifact_path = outcome.artifact_path.display().to_string();
        st.artifact_sha256 = outcome.artifact_sha256;
        st.ed25519_sig_short = outcome.ed25519_sig_short;
        st.unified_diff = outcome.unified_diff;
        st.runner_kind = outcome.runner_kind;
        st.output_payload = outcome.output_json;
        st.cost_usd = STAGE_COST_USD;

        if st.requires_hitl || st.requires_legal {
            st.status = NodeStatus::WaitingHitl;
            run.status = MissionStatus::AwaitingHitl;
            return Ok(());
        }
        st.status = NodeStatus::Passed;
        prev_idx = Some(idx);
    }
    run.status = MissionStatus::Completed;
    Ok(())
}

pub fn run_stage_live_cli(
    ws: &mut AutoForgeWorkspace,
    mission_idx: usize,
    stage_idx: usize,
) -> Result<String, String> {
    let cli_bin = worker_runner::detect_available_cli()
        .ok_or_else(|| "no local `claude` or `codex` CLI detected on PATH".to_string())?;
    let (enterprise_id, mission_id, directive, gate_id, gate_label, bot_id, input_payload, revision) = {
        let run = ws.state.missions.get(mission_idx).ok_or_else(|| "no active mission".to_string())?;
        let st = run.stages.get(stage_idx).ok_or_else(|| "stage out of range".to_string())?;
        (
            run.enterprise_id.clone(),
            run.mission_id.clone(),
            run.directive.clone(),
            st.gate_id.clone(),
            st.gate_label.clone(),
            st.bot_id.clone(),
            st.input_payload.clone(),
            st.revision + 1,
        )
    };
    let rc = check_role_containment(ws, &bot_id);
    if !rc.allowed {
        emit_p0_security_deny(ws, &enterprise_id, &mission_id, &gate_id, &bot_id, &rc.summary);
        return Err(rc.summary);
    }
    let state_path = ws.state_path.clone();
    let workdir = worker_runner::mission_dir(state_path.as_deref(), &mission_id);
    let cli_out = worker_runner::invoke_live_cli_worker(
        cli_bin,
        &workdir,
        &directive,
        &gate_id,
        &bot_id,
        DEFAULT_CLI_TIMEOUT_SECS,
    )?;
    let outcome = worker_runner::materialize_stage_artifact(StageArtifactRequest {
        state_path: state_path.as_deref(),
        enterprise_id: &enterprise_id,
        mission_id: &mission_id,
        directive: &directive,
        gate_id: &gate_id,
        gate_label: &gate_label,
        bot_id: &bot_id,
        role_check: &rc.summary,
        upstream_envelope: &input_payload,
        revision,
        live_cli_body: Some((cli_bin, cli_out)),
    })?;
    if let Some(st) = ws
        .state
        .missions
        .get_mut(mission_idx)
        .and_then(|r| r.stages.get_mut(stage_idx))
    {
        st.revision = revision;
        st.role_check = rc.summary;
        st.artifact_path = outcome.artifact_path.display().to_string();
        st.artifact_sha256 = outcome.artifact_sha256;
        st.ed25519_sig_short = outcome.ed25519_sig_short;
        st.unified_diff = outcome.unified_diff;
        st.runner_kind = outcome.runner_kind;
        st.output_payload = outcome.output_json;
    }
    let msg = format!("Live CLI `{cli_bin}` updated {mission_id}/{gate_id} (rev {revision})");
    ws.push_log(format!("[live-cli] {msg}"));
    let _ = ws.save_if_configured();
    Ok(msg)
}

pub fn open_mission_workspace(ws: &AutoForgeWorkspace, mission_idx: usize) -> Result<String, String> {
    let run = ws.state.missions.get(mission_idx).ok_or_else(|| "no active mission".to_string())?;
    let dir = worker_runner::mission_dir(ws.state_path.as_deref(), &run.mission_id);
    worker_runner::open_folder_in_os(&dir)
}

pub fn pin_stage_output(ws: &mut AutoForgeWorkspace, mission_idx: usize, stage_idx: usize) -> Result<String, String> {
    let run = ws.state.missions.get_mut(mission_idx).ok_or_else(|| "no active mission".to_string())?;
    let st = run.stages.get_mut(stage_idx).ok_or_else(|| "stage out of range".to_string())?;
    if st.output_payload.is_empty() {
        return Err("stage has no output to pin yet".into());
    }
    st.pinned_data = Some(st.output_payload.clone());
    st.status = NodeStatus::Pinned;
    let msg = format!("Pinned output of {} ({}) for deterministic replay", st.gate_id, st.bot_id);
    ws.push_log(format!("[pin-data] {msg}"));
    let _ = ws.save_if_configured();
    Ok(msg)
}

pub fn rerun_downstream(ws: &mut AutoForgeWorkspace, mission_idx: usize, from_stage: usize) -> Result<String, String> {
    let mut run = ws
        .state
        .missions
        .get(mission_idx)
        .cloned()
        .ok_or_else(|| "no active mission".to_string())?;
    if from_stage >= run.stages.len() {
        return Err("stage index out of range".into());
    }
    for idx in from_stage..run.stages.len() {
        if run.stages[idx].pinned_data.is_none() {
            run.stages[idx].status = NodeStatus::Pending;
        }
    }
    let res = advance_until_gate(ws, &mut run, from_stage);
    let status_lbl = run.status.label();
    let mid = run.mission_id.clone();
    ws.state.missions[mission_idx] = run;
    let msg = format!("Replayed {mid} from stage #{from_stage} -> {status_lbl}");
    ws.push_log(format!("[replay] {msg}"));
    let _ = ws.save_if_configured();
    res.map(|_| msg)
}

pub fn hitl_approve_stage(
    ws: &mut AutoForgeWorkspace,
    mission_idx: usize,
    stage_idx: usize,
    note: &str,
) -> Result<String, String> {
    authorize_quick_approval(RbacRole::ChairmanCeo).map_err(|e| e.to_string())?;
    let mut run = ws
        .state
        .missions
        .get(mission_idx)
        .cloned()
        .ok_or_else(|| "no active mission".to_string())?;
    let st = run
        .stages
        .get_mut(stage_idx)
        .ok_or_else(|| "stage out of range".to_string())?;
    if st.status != NodeStatus::WaitingHitl {
        return Err(format!(
            "stage `{}` is `{}`, not `AWAITING HITL`",
            st.gate_id,
            st.status.label()
        ));
    }
    st.status = NodeStatus::Passed;
    if !note.trim().is_empty() {
        st.chairman_note = Some(note.trim().to_string());
    }
    let gate_id = st.gate_id.clone();
    let res = if stage_idx + 1 < run.stages.len() {
        advance_until_gate(ws, &mut run, stage_idx + 1)
    } else {
        run.status = MissionStatus::Completed;
        Ok(())
    };
    let status_lbl = run.status.label();
    let mid = run.mission_id.clone();
    ws.state.missions[mission_idx] = run;
    let msg = format!("Chairman APPROVED {mid}/{gate_id} -> {status_lbl}");
    ws.push_log(format!("[hitl] {msg}"));
    let _ = ws.save_if_configured();
    res.map(|_| msg)
}

pub fn hitl_request_changes(
    ws: &mut AutoForgeWorkspace,
    mission_idx: usize,
    stage_idx: usize,
    comment: &str,
) -> Result<String, String> {
    let comment = comment.trim();
    let directive = if comment.is_empty() {
        "Tighten factual grounding and stay strictly within role scope"
    } else {
        comment
    };
    let run = ws.state.missions.get_mut(mission_idx).ok_or_else(|| "no active mission".to_string())?;
    let st = run.stages.get_mut(stage_idx).ok_or_else(|| "stage out of range".to_string())?;
    st.status = NodeStatus::ChangesRequested;
    st.chairman_note = Some(directive.to_string());
    run.status = MissionStatus::ChangesRequested;
    let bot_id = st.bot_id.clone();
    let gate_id = st.gate_id.clone();
    let mid = run.mission_id.clone();

    ws.state.next_seq += 1;
    let fb_id = format!("fb-hitl-{}", ws.state.next_seq);
    ws.state.feedback_queue.push(GroundingFeedback::from_chairman_rejection(
        fb_id,
        bot_id.clone(),
        format!("HITL review on {mid}/{gate_id}"),
        directive,
        None,
    ));
    let msg = format!("Requested changes on {mid}/{gate_id} · queued GroundingFeedback for `{bot_id}`");
    ws.push_log(format!("[hitl->trainer] {msg}"));
    let _ = ws.save_if_configured();
    Ok(msg)
}

pub fn hitl_abort_mission(ws: &mut AutoForgeWorkspace, mission_idx: usize, reason: &str) -> Result<String, String> {
    let run = ws.state.missions.get_mut(mission_idx).ok_or_else(|| "no active mission".to_string())?;
    run.status = MissionStatus::Aborted;
    if let Some(st) = run.stages.get_mut(run.active_stage) {
        st.status = NodeStatus::Aborted;
        st.chairman_note = Some(if reason.trim().is_empty() {
            "Aborted by Chairman".into()
        } else {
            reason.trim().to_string()
        });
    }
    let mid = run.mission_id.clone();
    let msg = format!("Aborted mission {mid} (Fail-Closed)");
    ws.push_log(format!("[hitl] {msg}"));
    let _ = ws.save_if_configured();
    Ok(msg)
}

pub fn poll_inbox_drops(ws: &mut AutoForgeWorkspace) -> Result<String, String> {
    let dir = inbox_dir(ws);
    fs::create_dir_all(&dir).map_err(|e| format!("create inbox {}: {e}", dir.display()))?;
    let processed_dir = dir.join("processed");
    fs::create_dir_all(&processed_dir).map_err(|e| format!("create processed: {e}"))?;

    let mut count = 0usize;
    let entries = fs::read_dir(&dir).map_err(|e| format!("read inbox: {e}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext != "json" && ext != "md" {
            continue;
        }
        let raw = fs::read_to_string(&path).unwrap_or_default();
        let (source, directive, idem) = if ext == "json" {
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
            (
                v.get("source").and_then(|s| s.as_str()).unwrap_or("file-spool").to_string(),
                v.get("directive")
                    .or_else(|| v.get("title"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("")
                    .to_string(),
                v.get("idempotency_key").and_then(|s| s.as_str()).map(ToString::to_string),
            )
        } else {
            (
                "gemini-web-md".to_string(),
                raw.lines().next().unwrap_or("").trim_start_matches('#').trim().to_string(),
                None,
            )
        };
        if !directive.is_empty() {
            let _ = dispatch_mission_with_key(ws, &directive, &source, idem.as_deref());
            count += 1;
        }
        if let Some(fname) = path.file_name() {
            let _ = fs::rename(&path, processed_dir.join(fname));
        }
    }
    Ok(format!("Polled inbox -> {count} drop(s) dispatched"))
}

pub fn drop_gemini_research_sample(ws: &mut AutoForgeWorkspace) -> Result<String, String> {
    let dir = inbox_dir(ws);
    fs::create_dir_all(&dir).map_err(|e| format!("create inbox: {e}"))?;
    ws.state.next_seq += 1;
    let seq = ws.state.next_seq;
    let file = dir.join(format!("gemini-research-{seq}.json"));
    let payload = serde_json::json!({
        "source": "gemini-web-research",
        "idempotency_key": format!("gemini-drop-{seq}"),
        "directive": "2026 Smart Meter Edge AI SaaS: Launch G0-G2 validation & compliance pack",
    });
    fs::write(&file, payload.to_string()).map_err(|e| format!("write drop: {e}"))?;
    Ok(format!("Dropped sample to {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_materializes_signed_artifacts_unified_diff_and_hitl_loop() {
        let mut ws = AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", None).expect("seed");
        let msg = dispatch_mission(&mut ws, "Build AI metering compliance SaaS", "chairman").expect("dispatch");
        assert!(msg.contains("msn-"));
        assert_eq!(ws.state.missions.len(), 1);
        let st0 = &ws.state.missions[0].stages[0];
        assert!(!st0.artifact_path.is_empty());
        assert!(std::path::Path::new(&st0.artifact_path).exists());
        assert!(st0.unified_diff.contains("+++"));
        assert!(!st0.ed25519_sig_short.is_empty());
        assert_eq!(st0.status, NodeStatus::WaitingHitl);

        // Approve stage 0 and verify ArtifactHandoffEnvelope reaches stage 1
        hitl_approve_stage(&mut ws, 0, 0, "LGTM").expect("approve");
        assert_eq!(ws.state.missions[0].stages[0].status, NodeStatus::Passed);
        assert!(ws.state.missions[0].stages[1].input_payload.contains("artifact_sha256"));

        // Double-approving an already Passed stage must fail
        assert!(hitl_approve_stage(&mut ws, 0, 0, "again").is_err());

        // Request changes queues GroundingFeedback
        let fb_before = ws.state.feedback_queue.len();
        hitl_request_changes(&mut ws, 0, 1, "Add EU MID annex").expect("changes");
        assert_eq!(ws.state.feedback_queue.len(), fb_before + 1);
    }

    #[test]
    fn role_containment_denies_draft_bot_and_emits_p0_alert() {
        let mut ws = AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", None).expect("seed");
        let ent = ws.active_enterprise().expect("ent").clone();
        let slot0 = ent.process.slots[0].slot_id.clone();
        let bot0 = ent.staffing.get(&slot0).expect("bot").clone();
        // Demote bot0 to Draft
        ws.state.foundry.get_mut(&bot0).expect("bot").certification = BotCertification::Draft;
        let alerts_before = ws.notifier.pending_events().len();
        let res = dispatch_mission(&mut ws, "Should be denied", "chairman");
        assert!(res.is_err());
        assert_eq!(ws.state.missions[0].status, MissionStatus::Aborted);
        assert!(ws.notifier.pending_events().len() > alerts_before);
    }

    #[test]
    fn cost_billing_stays_pinned_to_mission_enterprise_and_enforces_budget_breaker() {
        let mut ws = AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", None).expect("seed");
        let ent0_id = ws.state.enterprises[0].enterprise_id.clone();
        let ent1_id = ws.state.enterprises[1].enterprise_id.clone();
        dispatch_mission(&mut ws, "Company 0 task", "chairman").expect("dispatch");
        let ent0_spent_after_dispatch = ws.state.enterprises[0].governance.spent_token_usd;
        let ent1_spent_before = ws.state.enterprises[1].governance.spent_token_usd;

        // Switch active company to enterprise 1, then approve company 0's mission
        assert!(ws.set_active_company(&ent1_id));
        hitl_approve_stage(&mut ws, 0, 0, "ok").expect("approve");
        assert!(ws.state.enterprises[0].governance.spent_token_usd > ent0_spent_after_dispatch);
        assert!((ws.state.enterprises[1].governance.spent_token_usd - ent1_spent_before).abs() < 1e-9);

        // Exhaust company 0 budget -> next dispatch must trip circuit breaker
        assert!(ws.set_active_company(&ent0_id));
        ws.state.enterprises[0].governance.token_budget_usd.monthly_total_usd = 0.10;
        let res = dispatch_mission(&mut ws, "Over budget", "chairman");
        assert!(res.is_err());
    }
}
