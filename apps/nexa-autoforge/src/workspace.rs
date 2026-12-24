//! Holding-OS workspace state for `nexa-autoforge`:
//! Manages multiple arbitrary virtual enterprises (`Process x Bots`), the shared `BotFoundry`,
//! `BotDesignerMeta` / `BotTrainerMeta`, sovereign tray alerts, pluggable local edge adapters,
//! local JSON persistence, and interactive GPUI `LiveShellData` rendering.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use nexa_sdk::core::InspectorCardData;
use nexa_sdk::gpui_host::{
    ContextualInspectorModel, InspectorField, InspectorFieldKind, InspectorSection, LiveActionSpec,
    LiveChartPoint, LiveDataRow, LiveShellData, StatusBarJobCapsule,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::bot_foundry::{
    AutomationTier, BotCertification, BotCustomization, BotFoundry, BotKind, BotSpec,
    DataClassification, ModelTier, SkillSlot,
};
use crate::catalog::{seed_catalog, Catalog};
use crate::connector::{
    ConnectorDirection, ConnectorKind, ConnectorRegistry, ConnectorSpec,
};
use crate::edge::{
    default_adapter_descriptors, run_edge_adapter, EdgeAdapterDescriptor, EdgeEvidenceEnvelope,
};
use crate::event_stream::{
    EventKind, EventRouting, EventStream, EventSubject, InboundEvent, StreamSource,
};
use crate::org::OrgChart;
use crate::ed25519_rfc8032::Ed25519Keypair;
use crate::enterprise::{
    template_dtc_ecommerce, template_hardware_lab, template_saas_studio, CurrencyCode,
    EnterpriseInstance, EnterpriseType, GovernanceConfig, TokenBudget,
};
use crate::meta_forge::{
    ArenaResult, BotDesignerMeta, BotTrainerMeta, EvalCase, EvalSuite, GroundingFeedback,
    TrainingReport,
};
use crate::protocol::{
    ControlPlaneEvent, ControlPlaneEventKind, EnvelopeStatus, QuickApprovalDecision, RbacRole,
};
use crate::tray::TrayNotifier;

pub(crate) const DEFAULT_TIMESTAMP: &str = "2026-12-22T04:00:00Z";
const DESIGNER_BOT_ID: &str = "meta-org-designer";
const TRAINER_BOT_ID: &str = "meta-bot-trainer";
const MIN_CERTIFY_BPS: u16 = 8000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceView {
    Enterprises,
    BotFoundry,
    AlertsAndEdge,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoForgeSnapshot {
    pub schema_version: String,
    pub control_plane_url: String,
    pub foundry: BotFoundry,
    pub enterprises: Vec<EnterpriseInstance>,
    pub active_enterprise_idx: usize,
    pub eval_suites: BTreeMap<String, EvalSuite>,
    pub feedback_queue: Vec<GroundingFeedback>,
    pub training_reports: Vec<TrainingReport>,
    pub arena_results: Vec<ArenaResult>,
    pub edge_evidences: Vec<EdgeEvidenceEnvelope>,
    pub next_seq: u64,
    #[serde(default)]
    pub missions: Vec<crate::mission_engine::MissionRun>,
    #[serde(default)]
    pub catalog: Catalog,
    #[serde(default)]
    pub org_charts: BTreeMap<String, OrgChart>,
    #[serde(default)]
    pub connectors: ConnectorRegistry,
    #[serde(default)]
    pub stream: EventStream,
}

pub struct AutoForgeWorkspace {
    pub state_path: Option<PathBuf>,
    pub state: AutoForgeSnapshot,
    pub view: WorkspaceView,
    pub selected_row: usize,
    pub notifier: TrayNotifier,
    pub adapters: Vec<EdgeAdapterDescriptor>,
    pub logs: Vec<String>,
    keypair: Ed25519Keypair,
}

impl AutoForgeWorkspace {
    pub fn open_or_seed(control_plane_url: &str, state_path: Option<PathBuf>) -> Result<Self> {
        let keypair = Ed25519Keypair::from_seed([42u8; 32]);
        let state = if let Some(path) = &state_path {
            if path.is_file() {
                let raw = fs::read_to_string(path)
                    .with_context(|| format!("read state {}", path.display()))?;
                serde_json::from_str::<AutoForgeSnapshot>(&raw)
                    .with_context(|| format!("parse state {}", path.display()))?
            } else {
                build_seed_snapshot(control_plane_url, &keypair)?
            }
        } else {
            build_seed_snapshot(control_plane_url, &keypair)?
        };

        let mut notifier = TrayNotifier::new(&state.control_plane_url);
        notifier.ingest_event(ControlPlaneEvent {
            event_id: "evt-signoff-001".into(),
            envelope_id: "env-nordic-dtc-brand-03".into(),
            gate_id: "G2_COMPLIANCE".into(),
            kind: ControlPlaneEventKind::PendingLegalSignoff,
            title: "Nordic DTC customs/legal signoff pending".into(),
            timestamp_utc: DEFAULT_TIMESTAMP.into(),
        });
        notifier.ingest_event(ControlPlaneEvent {
            event_id: "evt-gate-002".into(),
            envelope_id: "env-micro-saas-studio-01".into(),
            gate_id: "G0_IDEA".into(),
            kind: ControlPlaneEventKind::PendingGateSignoff,
            title: "Micro-SaaS G0 charter & pricing lock".into(),
            timestamp_utc: DEFAULT_TIMESTAMP.into(),
        });

        let ws = Self {
            state_path,
            state,
            view: WorkspaceView::Enterprises,
            selected_row: 0,
            notifier,
            adapters: default_adapter_descriptors(),
            logs: vec![format!(
                "[nexa-autoforge] Holding OS ready | {} enterprises | {} bots ({} certified)",
                3, 8, 7
            )],
            keypair,
        };
        let mut ws = ws;
        ws.logs = vec![format!(
            "[nexa-autoforge] Holding OS ready | {} enterprises | {} bots ({} certified) | ws={}",
            ws.state.enterprises.len(),
            ws.state.foundry.list().len(),
            ws.state.foundry.count_certified(),
            ws.notifier.ws_endpoint()
        )];
        ws.hydrate_definition();
        ws.save_if_configured()?;
        Ok(ws)
    }

    pub fn save_if_configured(&self) -> Result<()> {
        let Some(path) = &self.state_path else {
            return Ok(());
        };
        save_snapshot(path, &self.state)
    }

    pub fn active_enterprise(&self) -> Option<&EnterpriseInstance> {
        self.state.enterprises.get(self.state.active_enterprise_idx)
    }

    pub fn set_active_company(&mut self, company_id: &str) -> bool {
        if let Some(idx) = self
            .state
            .enterprises
            .iter()
            .position(|e| e.enterprise_id == company_id)
        {
            self.state.active_enterprise_idx = idx;
            self.selected_row = 0;
            let _ = self.save_if_configured();
            return true;
        }
        false
    }

    pub fn toggle_connector(&mut self, connector_id: &str) -> std::result::Result<bool, String> {
        let next = self
            .state
            .connectors
            .get(connector_id)
            .map(|c| !c.enabled)
            .ok_or_else(|| format!("connector `{connector_id}` not found"))?;
        self.state
            .connectors
            .set_enabled(connector_id, next)
            .map_err(|e| e.to_string())?;
        self.push_log(format!("[connector] `{connector_id}` enabled={next}"));
        let _ = self.save_if_configured();
        Ok(next)
    }

    pub fn reload_from_disk(&mut self) -> std::result::Result<String, String> {
        let Some(path) = self.state_path.clone() else {
            return Ok("Ephemeral memory mode (no --state file)".into());
        };
        if !path.is_file() {
            return Ok(format!("State file not yet on disk: {}", path.display()));
        }
        let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let snap: AutoForgeSnapshot = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        self.state = snap;
        self.hydrate_definition();
        self.push_log(format!("[holding-os] reloaded {}", path.display()));
        Ok(format!("Reloaded {} ({} events)", path.display(), self.state.stream.events().len()))
    }

    fn next_id(&mut self) -> u64 {
        self.state.next_seq = self.state.next_seq.saturating_add(1);
        self.state.next_seq
    }

    pub(crate) fn push_log(&mut self, msg: impl Into<String>) {
        let line = msg.into();
        self.logs.push(line);
        if self.logs.len() > 24 {
            let drop_n = self.logs.len() - 24;
            self.logs.drain(0..drop_n);
        }
    }

    pub fn clone_bot_cli(
        &mut self,
        source_id: &str,
        new_id: &str,
        display_name: &str,
    ) -> Result<BotSpec> {
        let cloned = self
            .state
            .foundry
            .clone_bot(source_id, new_id, display_name, None)?
            .clone();
        self.push_log(format!(
            "[foundry] cloned `{source_id}` -> `{new_id}` (gen={}, state=DRAFT)",
            cloned.generation
        ));
        self.save_if_configured()?;
        Ok(cloned)
    }

    pub fn meta_design_bot_cli(
        &mut self,
        bot_id: &str,
        display_name: &str,
        domain: &str,
        skills: &[String],
    ) -> Result<BotSpec> {
        let designer = BotDesignerMeta::new(DESIGNER_BOT_ID);
        let (spec, suite) = designer.design_bot_for_gap(
            &mut self.state.foundry,
            bot_id,
            display_name,
            domain,
            skills,
        )?;
        self.state.eval_suites.insert(bot_id.to_string(), suite);
        self.push_log(format!(
            "[meta-designer] forged `{}` (domain={}, legal_guard={}, state=DRAFT)",
            spec.bot_id, spec.domain, spec.named_legal_signoff_required
        ));
        self.save_if_configured()?;
        Ok(spec)
    }

    pub fn meta_train_bot_cli(&mut self, bot_id: &str) -> Result<TrainingReport> {
        let suite = self.ensure_suite_for(bot_id)?;
        let trainer = BotTrainerMeta::new(TRAINER_BOT_ID);
        let seq = self.next_id();
        let run_id = format!("eval-run-{seq:03}");
        let report = trainer.train_and_evaluate(
            &mut self.state.foundry,
            bot_id,
            &suite,
            &self.state.feedback_queue,
            &run_id,
        )?;
        self.state.feedback_queue.retain(|f| f.bot_id != bot_id);
        self.state.training_reports.push(report.clone());
        self.push_log(format!(
            "[meta-trainer] trained `{bot_id}`: {:.1}% -> {:.1}% (feedback={}, candidate ready={})",
            f64::from(report.before_score_bps) / 100.0,
            f64::from(report.after_score_bps) / 100.0,
            report.feedback_consumed,
            report.ready_for_chairman_signoff
        ));
        self.save_if_configured()?;
        Ok(report)
    }

    pub fn run_arena_cli(&mut self, source_bot_id: &str) -> Result<ArenaResult> {
        let suite = self.ensure_suite_for(source_bot_id)?;
        let trainer = BotTrainerMeta::new(TRAINER_BOT_ID);
        let seq = self.next_id();
        let arena_id = format!("a{seq}");
        let res = trainer.run_evolutionary_arena(
            &mut self.state.foundry,
            source_bot_id,
            &suite,
            &self.state.feedback_queue,
            &arena_id,
        )?;
        self.state.arena_results.push(res.clone());
        self.push_log(format!(
            "[meta-arena] `{source_bot_id}` 3-variant race -> winner `{}`",
            res.winner_bot_id
        ));
        self.save_if_configured()?;
        Ok(res)
    }

    pub fn certify_bot_as_chairman(&mut self, bot_id: &str) -> Result<BotSpec> {
        let bot = self
            .state
            .foundry
            .certify_bot_with_signoff(
                bot_id,
                RbacRole::ChairmanCeo,
                MIN_CERTIFY_BPS,
                DEFAULT_TIMESTAMP,
                &self.keypair,
            )?
            .clone();
        self.push_log(format!(
            "[chairman-signoff] CERTIFIED `{}` v{} (Ed25519 verified={})",
            bot.bot_id,
            bot.version,
            bot.verify_certification_signature()
        ));
        self.save_if_configured()?;
        Ok(bot)
    }

    pub fn forge_custom_enterprise_demo(&mut self) -> Result<EnterpriseInstance> {
        let seq = self.next_id();
        let bot_id = format!("media-producer-{seq}");
        self.meta_design_bot_cli(
            &bot_id,
            &format!("Media Producer #{seq}"),
            "media",
            &["content-production".into()],
        )?;
        let _ = self.meta_train_bot_cli(&bot_id)?;
        let _ = self.certify_bot_as_chairman(&bot_id)?;

        let designer = BotDesignerMeta::new(DESIGNER_BOT_ID);
        let proc_id = format!("proc-media-studio-{seq}");
        let process = designer.design_process_for_mission(
            &self.state.foundry,
            &proc_id,
            &format!("AI Media Studio #{seq} Pipeline"),
            EnterpriseType::MediaPublisher,
            "content-production",
            None,
        )?;
        let staffing = BTreeMap::from([
            ("slot-mission-exec".into(), bot_id),
            ("slot-mission-audit".into(), "risk-compliance-auditor".into()),
        ]);
        let ent_id = format!("media-studio-{seq}");
        let ent = EnterpriseInstance::assemble(
            &ent_id,
            format!("AI Media Publisher #{seq}"),
            process,
            staffing,
            GovernanceConfig::default(),
            vec!["local-worktree".into()],
            &self.state.foundry,
        )?;
        self.state.enterprises.push(ent.clone());
        self.state.active_enterprise_idx = self.state.enterprises.len() - 1;
        self.push_log(format!(
            "[enterprise-forge] assembled `{}` (Process x Certified Bots, SoD=OK)",
            ent.enterprise_id
        ));
        self.save_if_configured()?;
        Ok(ent)
    }

    fn ensure_suite_for(&mut self, bot_id: &str) -> Result<EvalSuite> {
        if let Some(existing) = self.state.eval_suites.get(bot_id) {
            return Ok(existing.clone());
        }
        let bot = self
            .state
            .foundry
            .get(bot_id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("bot `{bot_id}` not found"))?;
        let cases: Vec<EvalCase> = bot
            .skills
            .iter()
            .enumerate()
            .map(|(i, sk)| EvalCase {
                case_id: format!("eval-{}-{:02}", bot.bot_id, i + 1),
                description: format!("Verify proficiency in `{}`", sk.skill_id),
                required_skill: sk.skill_id.clone(),
                min_proficiency_bps: 8200,
                requires_legal_guard: bot.named_legal_signoff_required,
                required_directive_keyword: None,
            })
            .collect();
        let suite = EvalSuite {
            suite_id: format!("suite-{}", bot.bot_id),
            domain: bot.domain,
            pass_threshold_bps: MIN_CERTIFY_BPS,
            cases,
        };
        self.state
            .eval_suites
            .insert(bot_id.to_string(), suite.clone());
        Ok(suite)
    }

    fn selected_bot_id(&self) -> Option<String> {
        let bots = self.state.foundry.list();
        if self.view == WorkspaceView::BotFoundry {
            bots.get(self.selected_row).map(|b| b.bot_id.clone())
        } else {
            bots.iter()
                .find(|b| matches!(b.certification, BotCertification::Draft | BotCertification::EvaluatedCandidate { .. }))
                .or_else(|| bots.iter().find(|b| b.kind == BotKind::Worker))
                .map(|b| b.bot_id.clone())
        }
    }

    pub fn handle_action(&mut self, action_id: &str) -> std::result::Result<String, String> {
        if let Some(idx_s) = action_id.strip_prefix("select-row:") {
            if let Ok(idx) = idx_s.parse::<usize>() {
                self.selected_row = idx;
                return Ok(format!("Selected row #{idx}"));
            }
            return Err("invalid row index".into());
        }

        match action_id {
            "view-enterprises" => {
                self.view = WorkspaceView::Enterprises;
                self.selected_row = 0;
                Ok("Switched to Enterprise Deck (Process x Bots)".into())
            }
            "view-foundry" => {
                self.view = WorkspaceView::BotFoundry;
                self.selected_row = 0;
                Ok("Switched to Bot Foundry & Meta-Training Camp".into())
            }
            "view-alerts" => {
                self.view = WorkspaceView::AlertsAndEdge;
                self.selected_row = 0;
                Ok("Switched to Sovereign Alerts & Local Edge Adapters".into())
            }
            "next-enterprise" => {
                if !self.state.enterprises.is_empty() {
                    self.state.active_enterprise_idx =
                        (self.state.active_enterprise_idx + 1) % self.state.enterprises.len();
                    self.selected_row = 0;
                }
                let name = self
                    .active_enterprise()
                    .map(|e| format!("{} ({})", e.name, e.process.enterprise_type.label()))
                    .unwrap_or_else(|| "none".into());
                self.push_log(format!("[holding-os] active enterprise -> {name}"));
                let _ = self.save_if_configured();
                Ok(format!("Active enterprise: {name}"))
            }
            "clone-selected-bot" => {
                let src = self
                    .selected_bot_id()
                    .ok_or_else(|| "no bot available to clone".to_string())?;
                let seq = self.next_id();
                let dst = format!("{src}-fork-{seq}");
                let bot = self
                    .clone_bot_cli(&src, &dst, &format!("{src} Fork #{seq}"))
                    .map_err(|e| e.to_string())?;
                self.view = WorkspaceView::BotFoundry;
                Ok(format!(
                    "Cloned `{src}` -> `{}` (gen={}, DRAFT)",
                    bot.bot_id, bot.generation
                ))
            }
            "meta-forge-bot" => {
                let seq = self.next_id();
                let bot_id = format!("specialist-bot-{seq}");
                let spec = self
                    .meta_design_bot_cli(
                        &bot_id,
                        &format!("Forged Specialist #{seq}"),
                        "growth-compliance",
                        &["market-research".into(), "compliance-audit".into()],
                    )
                    .map_err(|e| e.to_string())?;
                self.view = WorkspaceView::BotFoundry;
                Ok(format!(
                    "MetaDesigner forged `{}` (DRAFT, legal_guard={})",
                    spec.bot_id, spec.named_legal_signoff_required
                ))
            }
            "meta-train-bot" => {
                let target = self
                    .selected_bot_id()
                    .ok_or_else(|| "no bot selected to train".to_string())?;
                let report = self
                    .meta_train_bot_cli(&target)
                    .map_err(|e| e.to_string())?;
                self.view = WorkspaceView::BotFoundry;
                Ok(format!(
                    "MetaTrainer trained `{target}`: {:.1}% -> {:.1}% (awaiting Chairman signoff)",
                    f64::from(report.before_score_bps) / 100.0,
                    f64::from(report.after_score_bps) / 100.0
                ))
            }
            "meta-arena" => {
                let target = self
                    .selected_bot_id()
                    .ok_or_else(|| "no bot selected for arena".to_string())?;
                let res = self.run_arena_cli(&target).map_err(|e| e.to_string())?;
                self.view = WorkspaceView::BotFoundry;
                Ok(format!(
                    "Evolutionary Arena complete: winner `{}` ({} variants)",
                    res.winner_bot_id,
                    res.entries.len()
                ))
            }
            "certify-bot" => {
                let target = self
                    .selected_bot_id()
                    .ok_or_else(|| "no candidate bot selected".to_string())?;
                let bot = self
                    .certify_bot_as_chairman(&target)
                    .map_err(|e| e.to_string())?;
                Ok(format!(
                    "Chairman Ed25519 certified `{}` v{}",
                    bot.bot_id, bot.version
                ))
            }
            "forge-enterprise" => {
                let ent = self
                    .forge_custom_enterprise_demo()
                    .map_err(|e| e.to_string())?;
                self.view = WorkspaceView::Enterprises;
                self.selected_row = 0;
                Ok(format!(
                    "Forged enterprise `{}` ({})",
                    ent.name,
                    ent.process.enterprise_type.label()
                ))
            }
            "toggle-kill-switch" => {
                let Some(ent) = self.state.enterprises.get_mut(self.state.active_enterprise_idx) else {
                    return Err("no active enterprise".into());
                };
                let next = !ent.governance.kill_switch_active;
                ent.set_kill_switch(next);
                let id = ent.enterprise_id.clone();
                self.push_log(format!("[sovereign] kill_switch({id}) = {next}"));
                let _ = self.save_if_configured();
                Ok(format!("Kill-switch for `{id}` set to {next}"))
            }
            "run-edge-adapter" | "run-sim-hil" => {
                let (ent_id, adapter_id) = match self.active_enterprise() {
                    Some(ent) => (
                        ent.enterprise_id.clone(),
                        ent.attached_edge_adapters
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "local-worktree".into()),
                    ),
                    None => ("holding-root".into(), "hil-sim-bench-01".into()),
                };
                let seq = self.next_id();
                let ev_id = format!("EDGE-{seq:03}");
                let env = run_edge_adapter(
                    &adapter_id,
                    &ent_id,
                    &ev_id,
                    format!("autoforge-edge-payload-{ent_id}-{seq}").as_bytes(),
                    DEFAULT_TIMESTAMP,
                    &self.keypair,
                )
                .map_err(|e| e.to_string())?;
                let summary = env.summary.clone();
                self.state.edge_evidences.push(env);
                self.push_log(format!("[edge:{adapter_id}] signed {ev_id}: {summary}"));
                let _ = self.save_if_configured();
                Ok(format!("Signed edge evidence {ev_id} ({adapter_id})"))
            }
            "mcp-approved" | "quick-approve" => {
                let Some(ev_id) = self.notifier.first_pending_event_id() else {
                    return Ok("No pending signoff events".into());
                };
                let req = self
                    .notifier
                    .submit_quick_approval(
                        &ev_id,
                        "chair-desktop-01",
                        RbacRole::ChairmanCeo,
                        QuickApprovalDecision::Approve,
                        "sha256:enterprise-snapshot-v1",
                        true,
                        &self.keypair,
                    )
                    .map_err(|e| e.to_string())?;
                self.push_log(format!(
                    "[tray-approve] Chairman signed {} ({})",
                    req.event_id, req.gate_id
                ));
                Ok(format!("Approved {} with Ed25519 signoff", req.event_id))
            }
            "mcp-denied" | "reject-with-feedback" => {
                let Some(ev_id) = self.notifier.first_pending_event_id() else {
                    return Ok("No pending event to reject".into());
                };
                let req = self
                    .notifier
                    .submit_quick_approval(
                        &ev_id,
                        "chair-desktop-01",
                        RbacRole::ChairmanCeo,
                        QuickApprovalDecision::RequestChanges,
                        "sha256:enterprise-snapshot-v1",
                        false,
                        &self.keypair,
                    )
                    .map_err(|e| e.to_string())?;
                let target_bot = self
                    .active_enterprise()
                    .and_then(|e| e.staffing.values().next().cloned())
                    .unwrap_or_else(|| "merch-scout-bot".into());
                let seq = self.next_id();
                self.state
                    .feedback_queue
                    .push(GroundingFeedback::from_chairman_rejection(
                        format!("fb-chair-{seq:03}"),
                        &target_bot,
                        format!("Chairman requested changes on {}", req.gate_id),
                        format!("Tighten verification before gate {}", req.gate_id),
                        None,
                    ));
                self.push_log(format!(
                    "[feedback-loop] Rejection on {} queued training feedback for `{target_bot}`",
                    req.gate_id
                ));
                let _ = self.save_if_configured();
                Ok(format!(
                    "Rejected {} & queued MetaTrainer feedback for `{target_bot}`",
                    req.event_id
                ))
            }
            "refresh-state" => {
                self.push_log(format!(
                    "[sync] {} enterprises | {} bots | {} pending alerts",
                    self.state.enterprises.len(),
                    self.state.foundry.list().len(),
                    self.notifier.badge_state().unread_count
                ));
                Ok("State synchronized".into())
            }
            other => Err(format!("unknown action: {other}")),
        }
    }
}

fn save_snapshot(path: &Path, snapshot: &AutoForgeSnapshot) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create dir {}", parent.display()))?;
    }
    let payload = serde_json::to_string_pretty(snapshot)?;
    fs::write(path, payload).with_context(|| format!("write state {}", path.display()))?;
    Ok(())
}

fn build_seed_snapshot(control_plane_url: &str, kp: &Ed25519Keypair) -> Result<AutoForgeSnapshot> {
    let mut foundry = BotFoundry::new();
    let seeds: Vec<BotSpec> = vec![
        BotSpec {
            bot_id: DESIGNER_BOT_ID.into(),
            display_name: "Meta Org & Bot Designer".into(),
            version: "1.0.0".into(),
            kind: BotKind::MetaDesigner,
            domain: "meta".into(),
            parent_bot_id: None,
            generation: 0,
            skills: vec![
                SkillSlot::new("org-architecture", "meta", 9600),
                SkillSlot::new("bot-synthesis", "meta", 9500),
            ],
            persona_directives: vec![
                "Design industry-agnostic process DAGs and specialist bot drafts".into(),
                "Never self-certify newly forged bots".into(),
            ],
            runtime: crate::bot_foundry::AgentRuntimeBinding::claude_code("claude-opus-4.6"),
            automation_tier: AutomationTier::L1HeadlessAuto,
            default_model_tier: ModelTier::T3,
            max_data_classification: DataClassification::L1BuInternal,
            write_allowlist: vec!["foundry/".into(), "blueprints/".into()],
            named_legal_signoff_required: false,
            certification: BotCertification::Draft,
        },
        BotSpec {
            bot_id: TRAINER_BOT_ID.into(),
            display_name: "Meta Bot Trainer & Eval Coach".into(),
            version: "1.0.0".into(),
            kind: BotKind::MetaTrainer,
            domain: "meta".into(),
            parent_bot_id: None,
            generation: 0,
            skills: vec![
                SkillSlot::new("eval-coaching", "meta", 9600),
                SkillSlot::new("evolutionary-arena", "meta", 9400),
            ],
            persona_directives: vec![
                "Ground all bot training on deterministic rubrics and Chairman rejections".into(),
                "Never self-certify trained candidates".into(),
            ],
            runtime: crate::bot_foundry::AgentRuntimeBinding::gemini("gemini-2.5-pro"),
            automation_tier: AutomationTier::L1HeadlessAuto,
            default_model_tier: ModelTier::T3,
            max_data_classification: DataClassification::L1BuInternal,
            write_allowlist: vec!["evals/".into(), "foundry/".into()],
            named_legal_signoff_required: false,
            certification: BotCertification::Draft,
        },
        BotSpec {
            bot_id: "fullstack-architect-bot".into(),
            display_name: "Fullstack Product Architect".into(),
            version: "1.2.0".into(),
            kind: BotKind::Worker,
            domain: "saas".into(),
            parent_bot_id: None,
            generation: 0,
            skills: vec![
                SkillSlot::new("product-spec", "saas", 9100),
                SkillSlot::new("fullstack-build", "saas", 9200),
            ],
            persona_directives: vec!["Ship minimal verifiable SaaS increments with tests".into()],
            runtime: crate::bot_foundry::AgentRuntimeBinding::claude_code("claude-sonnet-4.6"),
            automation_tier: AutomationTier::L1HeadlessAuto,
            default_model_tier: ModelTier::T2,
            max_data_classification: DataClassification::L1BuInternal,
            write_allowlist: vec!["apps/".into(), "src/".into()],
            named_legal_signoff_required: false,
            certification: BotCertification::Draft,
        },
        BotSpec {
            bot_id: "growth-operator-bot".into(),
            display_name: "Growth & Launch Operator".into(),
            version: "1.1.0".into(),
            kind: BotKind::Worker,
            domain: "growth".into(),
            parent_bot_id: None,
            generation: 0,
            skills: vec![SkillSlot::new("growth-copywriting", "growth", 8900)],
            persona_directives: vec!["Measure real conversion and CAC before scaling spend".into()],
            runtime: crate::bot_foundry::AgentRuntimeBinding::grok("grok-3-mini"),
            automation_tier: AutomationTier::L1HeadlessAuto,
            default_model_tier: ModelTier::T2,
            max_data_classification: DataClassification::L0PublicSop,
            write_allowlist: vec!["marketing/".into()],
            named_legal_signoff_required: false,
            certification: BotCertification::Draft,
        },
        BotSpec {
            bot_id: "merch-scout-bot".into(),
            display_name: "Cross-Border Merch Scout".into(),
            version: "1.0.0".into(),
            kind: BotKind::Worker,
            domain: "commerce".into(),
            parent_bot_id: None,
            generation: 0,
            skills: vec![SkillSlot::new("market-research", "commerce", 8800)],
            persona_directives: vec!["Validate landed unit economics including duties".into()],
            runtime: crate::bot_foundry::AgentRuntimeBinding::claude_code("claude-sonnet-4.6"),
            automation_tier: AutomationTier::L1HeadlessAuto,
            default_model_tier: ModelTier::T2,
            max_data_classification: DataClassification::L1BuInternal,
            write_allowlist: vec!["commerce/".into()],
            named_legal_signoff_required: false,
            certification: BotCertification::Draft,
        },
        BotSpec {
            bot_id: "supplier-qa-bot".into(),
            display_name: "Supplier & Physical Sample QA".into(),
            version: "1.0.0".into(),
            kind: BotKind::Worker,
            domain: "supply-chain".into(),
            parent_bot_id: None,
            generation: 0,
            skills: vec![SkillSlot::new("supplier-qa", "supply-chain", 8700)],
            persona_directives: vec!["Require signed photo manifest before lot release".into()],
            runtime: crate::bot_foundry::AgentRuntimeBinding::pi("pi-2.5"),
            automation_tier: AutomationTier::L2ScriptEstimateHitl,
            default_model_tier: ModelTier::T2,
            max_data_classification: DataClassification::L1BuInternal,
            write_allowlist: vec!["qa/".into()],
            named_legal_signoff_required: false,
            certification: BotCertification::Draft,
        },
        BotSpec {
            bot_id: "ee-firmware-bot".into(),
            display_name: "EE & Firmware Bring-up Engineer".into(),
            version: "1.0.0".into(),
            kind: BotKind::Worker,
            domain: "hardware".into(),
            parent_bot_id: None,
            generation: 0,
            skills: vec![SkillSlot::new("embedded-bringup", "hardware", 9000)],
            persona_directives: vec!["Verify firmware via signed HIL bench cycle".into()],
            runtime: crate::bot_foundry::AgentRuntimeBinding::local("qwen3-coder-30b"),
            automation_tier: AutomationTier::L2ScriptEstimateHitl,
            default_model_tier: ModelTier::T3,
            max_data_classification: DataClassification::L2Confidential,
            write_allowlist: vec!["firmware/".into(), "hw/".into()],
            named_legal_signoff_required: false,
            certification: BotCertification::Draft,
        },
        BotSpec {
            bot_id: "risk-compliance-auditor".into(),
            display_name: "Independent Risk & Compliance Auditor".into(),
            version: "2.0.0".into(),
            kind: BotKind::Worker,
            domain: "compliance".into(),
            parent_bot_id: None,
            generation: 0,
            skills: vec![SkillSlot::new("compliance-audit", "compliance", 9400)],
            persona_directives: vec![
                "Enforce SoD and named human legal signoff on regulated gates".into(),
            ],
            runtime: crate::bot_foundry::AgentRuntimeBinding::gemini("gemini-2.5-pro"),
            automation_tier: AutomationTier::L2ScriptEstimateHitl,
            default_model_tier: ModelTier::T3,
            max_data_classification: DataClassification::L1BuInternal,
            write_allowlist: vec!["audit/".into()],
            named_legal_signoff_required: true,
            certification: BotCertification::Draft,
        },
    ];

    for spec in seeds {
        let id = spec.bot_id.clone();
        foundry.create_bot(spec)?;
        foundry.record_eval_candidate(&id, 9100, "eval-seed-000", "chairman-bootstrap")?;
        foundry.certify_bot_with_signoff(
            &id,
            RbacRole::ChairmanCeo,
            MIN_CERTIFY_BPS,
            DEFAULT_TIMESTAMP,
            kp,
        )?;
    }

    // Seed one cloned Draft employee so the user immediately sees Bot lineage & training flow.
    foundry.clone_bot(
        "merch-scout-bot",
        "merch-scout-nordic",
        "Nordic Outdoor Merch Scout (Draft Fork)",
        Some(BotCustomization {
            add_skills: vec![SkillSlot::new("eu-vat-pricing", "commerce", 7600)],
            add_directives: vec!["Target Nordic outdoor niches with >= 38% net margin".into()],
            ..Default::default()
        }),
    )?;

    let saas = EnterpriseInstance::assemble(
        "micro-saas-studio",
        "Micro-SaaS Studio",
        template_saas_studio(),
        BTreeMap::from([
            ("slot-product-arch".into(), "fullstack-architect-bot".into()),
            ("slot-growth-launch".into(), "growth-operator-bot".into()),
            ("slot-compliance-review".into(), "risk-compliance-auditor".into()),
        ]),
        GovernanceConfig {
            base_currency: CurrencyCode::Usd,
            cash_approval_threshold: 100.0,
            token_budget_usd: TokenBudget::default(),
            spent_token_usd: 14.20,
            spent_cash: 29.0,
            kill_switch_active: false,
        },
        vec!["local-worktree".into()],
        &foundry,
    )?;

    let dtc = EnterpriseInstance::assemble(
        "nordic-dtc-brand",
        "Nordic Outdoor DTC Brand",
        template_dtc_ecommerce(),
        BTreeMap::from([
            ("slot-merch-scout".into(), "merch-scout-bot".into()),
            ("slot-sample-qa".into(), "supplier-qa-bot".into()),
            ("slot-trade-compliance".into(), "risk-compliance-auditor".into()),
        ]),
        GovernanceConfig {
            base_currency: CurrencyCode::Eur,
            cash_approval_threshold: 500.0,
            token_budget_usd: TokenBudget::default(),
            spent_token_usd: 22.80,
            spent_cash: 320.0,
            kill_switch_active: false,
        },
        vec!["physical-sample-verify".into()],
        &foundry,
    )?;

    let hw = EnterpriseInstance::assemble(
        "iot-hardware-lab",
        "IoT Hardware EVT Lab",
        template_hardware_lab(),
        BTreeMap::from([
            ("slot-ee-firmware".into(), "ee-firmware-bot".into()),
            ("slot-safety-review".into(), "risk-compliance-auditor".into()),
        ]),
        GovernanceConfig::default(),
        vec!["hil-sim-bench-01".into()],
        &foundry,
    )?;

    Ok(AutoForgeSnapshot {
        schema_version: "autoforge.holding.v2".into(),
        control_plane_url: control_plane_url.to_string(),
        foundry,
        enterprises: vec![saas, dtc, hw],
        active_enterprise_idx: 0,
        eval_suites: BTreeMap::new(),
        feedback_queue: vec![],
        training_reports: vec![],
        arena_results: vec![],
        edge_evidences: vec![],
        next_seq: 1,
        catalog: seed_catalog().unwrap_or_default(),
        org_charts: BTreeMap::new(),
        connectors: ConnectorRegistry::new(),
        stream: EventStream::new(),
        missions: Vec::new(),
    })
}


#[path = "workspace_ops.rs"]
mod workspace_ops;


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holding_os_workspace_runs_end_to_end_vision_workflow() {
        let tmp = std::env::temp_dir().join("nexa-autoforge-test-state.json");
        let _ = fs::remove_file(&tmp);
        let mut ws = AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", Some(tmp.clone()))
            .expect("seed workspace");
        assert_eq!(ws.state.enterprises.len(), 3);
        assert!(tmp.is_file());

        // Switch enterprises across industries
        assert!(ws.handle_action("next-enterprise").is_ok());
        assert_eq!(ws.active_enterprise().unwrap().enterprise_id, "nordic-dtc-brand");

        // Chairman rejection feeds back into MetaTrainer queue
        assert!(ws.handle_action("reject-with-feedback").is_ok());
        assert_eq!(ws.state.feedback_queue.len(), 1);

        // Meta-design, train, and Chairman-certify a brand new custom enterprise
        let forged = ws.forge_custom_enterprise_demo().unwrap();
        assert_eq!(ws.state.enterprises.len(), 4);
        assert_eq!(forged.process.enterprise_type, EnterpriseType::MediaPublisher);

        // Run pluggable edge adapter & verify live shell builds cleanly
        assert!(ws.handle_action("run-edge-adapter").is_ok());
        assert_eq!(ws.state.edge_evidences.len(), 1);
        assert!(ws.state.edge_evidences[0].verify_signature());

        let live = ws.build_live_shell_data();
        assert!(live.is_populated());
        assert!(live.contextual_inspector.is_some());

        // Reload persisted state from disk
        let reloaded = AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", Some(tmp.clone()))
            .expect("reload persisted workspace");
        assert_eq!(reloaded.state.enterprises.len(), 4);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn definition_org_connectors_and_stream_roundtrip() {
        let tmp = std::env::temp_dir().join("nexa-autoforge-test-definition.json");
        let _ = fs::remove_file(&tmp);
        let mut ws =
            AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", Some(tmp.clone())).unwrap();
        assert!(!ws.state.catalog.roles().is_empty());
        assert_eq!(ws.state.org_charts.len(), 3);
        assert!(ws.state.connectors.list().len() >= 2);
        assert!(!ws.state.stream.events().is_empty());
        ws.state.stream.verify_chain().expect("chain intact");

        let spool = std::env::temp_dir().join("autoforge-workspace-inbox.ndjson");
        fs::write(
            &spool,
            "{\"kind\":\"mail.received\",\"idempotency_key\":\"m-1\",\"subject\":{\"position_id\":\"slot-merch-scout\"},\"payload\":{\"from\":\"buyer\"}}\n",
        )
        .unwrap();
        ws.add_connector(ConnectorSpec {
            connector_id: "inbox-test".into(),
            name: "Test inbox".into(),
            kind: ConnectorKind::FileSpool,
            direction: ConnectorDirection::Inbound,
            endpoint: spool.to_str().unwrap().into(),
            credential_ref: None,
            event_filter: vec!["mail.received".into()],
            feeds_position: Some("slot-merch-scout".into()),
            enabled: true,
        })
        .unwrap();
        let ingested = ws.tick_connectors(DEFAULT_TIMESTAMP);
        assert_eq!(ingested, 1);
        let (routed_id, routed_to_scout) = ws
            .state
            .stream
            .events()
            .iter()
            .find(|e| e.kind == EventKind::MailReceived)
            .map(|e| {
                (
                    e.event_id.clone(),
                    matches!(&e.routing, EventRouting::Routed { position_id } if position_id == "slot-merch-scout"),
                )
            })
            .expect("mail event");
        assert!(routed_to_scout);
        ws.route_event_to_position(&routed_id, "slot-product-arch")
            .unwrap();
        assert_eq!(ws.state.stream.events_for_position("slot-merch-scout").len(), 1);

        ws.assign_org_position("nordic-dtc-brand", "slot-merch-scout", "merch-scout-bot")
            .unwrap();
        assert_eq!(
            ws.state
                .org_charts
                .get("nordic-dtc-brand")
                .and_then(|c| c.assigned_bot("slot-merch-scout")),
            Some("merch-scout-bot")
        );

        let reloaded =
            AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", Some(tmp.clone())).unwrap();
        assert!(reloaded.state.stream.verify_chain().is_ok());
        assert!(reloaded.state.connectors.get("inbox-test").is_some());
        let _ = fs::remove_file(&spool);
        let _ = fs::remove_file(&tmp);
    }
}
