//! Universal Virtual Enterprise assembly engine:
//! `Enterprise = Industry Process Template x Bots Selection + Governance`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bot_foundry::{validate_slug, BotFoundry};
use crate::protocol::{EnvelopeStatus, EnvelopeSummary};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnterpriseType {
    SaasStudio,
    DtcEcommerce,
    ResearchAgency,
    MediaPublisher,
    HardwareOem,
    Custom(String),
}

impl EnterpriseType {
    pub fn label(&self) -> String {
        match self {
            Self::SaasStudio => "SAAS_STUDIO".into(),
            Self::DtcEcommerce => "DTC_ECOMMERCE".into(),
            Self::ResearchAgency => "RESEARCH_AGENCY".into(),
            Self::MediaPublisher => "MEDIA_PUBLISHER".into(),
            Self::HardwareOem => "HARDWARE_OEM".into(),
            Self::Custom(name) => format!("CUSTOM:{}", name.to_uppercase()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProcessFamily {
    Ipd,
    SaasDelivery,
    DtcLaunch,
    HardwareEvt,
    Custom,
}

impl ProcessFamily {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Ipd => "IPD",
            Self::SaasDelivery => "SAAS",
            Self::DtcLaunch => "DTC",
            Self::HardwareEvt => "HW-EVT",
            Self::Custom => "CUSTOM",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum CurrencyCode {
    Cny,
    Usd,
    Eur,
    Jpy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenBudget {
    pub per_task_usd: f64,
    pub per_iteration_usd: f64,
    pub monthly_total_usd: f64,
}

impl Default for TokenBudget {
    fn default() -> Self {
        Self {
            per_task_usd: 2.0,
            per_iteration_usd: 25.0,
            monthly_total_usd: 200.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageGateSpec {
    pub gate_id: String,
    pub label: String,
    pub requires_human_signoff: bool,
    pub named_legal_signoff_required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SlotRoleKind {
    Execution,
    Review,
    RiskCompliance,
    Arbitration,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessSlot {
    pub slot_id: String,
    pub title: String,
    pub gate_id: String,
    pub role_kind: SlotRoleKind,
    pub required_skills: Vec<String>,
    pub requires_edge_adapter: Option<String>,
    pub explore_k_candidates: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessEdge {
    pub from_slot: String,
    pub to_slot: String,
}

fn default_process_family() -> ProcessFamily {
    ProcessFamily::Custom
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessTemplate {
    pub process_id: String,
    pub name: String,
    pub version: String,
    pub enterprise_type: EnterpriseType,
    #[serde(default = "default_process_family")]
    pub family: ProcessFamily,
    pub stage_gates: Vec<StageGateSpec>,
    pub slots: Vec<ProcessSlot>,
    pub edges: Vec<ProcessEdge>,
}

#[derive(Debug, Error, PartialEq)]
pub enum EnterpriseError {
    #[error("invalid enterprise or process slug: `{0}`")]
    InvalidSlug(String),
    #[error("invalid process DAG: {0}")]
    InvalidProcessDag(String),
    #[error("missing bot staffing for process slot `{slot_id}`")]
    MissingSlotStaffing { slot_id: String },
    #[error("slot `{slot_id}` references unknown bot `{bot_id}`")]
    BotNotFound { slot_id: String, bot_id: String },
    #[error("slot `{slot_id}` cannot staff uncertified bot `{bot_id}` (must be CertifiedActive)")]
    BotNotCertified { slot_id: String, bot_id: String },
    #[error("bot `{bot_id}` lacks required skill `{skill_id}` for slot `{slot_id}`")]
    BotMissingRequiredSkill {
        slot_id: String,
        bot_id: String,
        skill_id: String,
    },
    #[error("SoD violation: bot `{bot_id}` cannot staff both execution slot `{exec_slot}` and oversight slot `{review_slot}`")]
    SeparationOfDutiesViolation {
        exec_slot: String,
        review_slot: String,
        bot_id: String,
    },
    #[error("unknown slot `{0}` in enterprise process")]
    UnknownSlot(String),
    #[error("kill switch is engaged for enterprise `{0}`")]
    KillSwitchEngaged(String),
    #[error("token budget exceeded: attempted ${attempted:.2} > limit ${limit:.2}")]
    TokenBudgetExceeded { attempted: f64, limit: f64 },
    #[error("cash spend {amount:.2} {currency:?} exceeds threshold {threshold:.2} and requires Chairman PO signoff")]
    CashApprovalRequired {
        amount: f64,
        threshold: f64,
        currency: CurrencyCode,
    },
    #[error("gate `{gate_id}` requires human signoff")]
    HumanSignoffRequired { gate_id: String },
    #[error("gate `{gate_id}` requires named legal signoff with disclaimer_ack=true")]
    LegalSignoffRequired { gate_id: String },
    #[error("gate `{gate_id}` has {pending_envelopes} unfinished envelope(s)")]
    GateNotReady {
        gate_id: String,
        pending_envelopes: usize,
    },
}

impl ProcessTemplate {
    pub fn clone_as(&self, new_process_id: &str, new_name: &str) -> Result<Self, EnterpriseError> {
        validate_slug(new_process_id)
            .map_err(|_| EnterpriseError::InvalidSlug(new_process_id.to_string()))?;
        let mut cloned = self.clone();
        cloned.process_id = new_process_id.to_string();
        cloned.name = new_name.to_string();
        cloned.version = "1.0.0".into();
        Ok(cloned)
    }

    /// Validates gate bindings, slot uniqueness, edge endpoints, and Kahn DAG acyclicity.
    pub fn validate_dag(&self) -> Result<(), EnterpriseError> {
        if self.stage_gates.len() < 2 {
            return Err(EnterpriseError::InvalidProcessDag(
                "process must define at least 2 stage_gates".into(),
            ));
        }
        if self.slots.is_empty() {
            return Err(EnterpriseError::InvalidProcessDag(
                "process must define at least 1 slot".into(),
            ));
        }
        let gate_ids: BTreeSet<&str> = self.stage_gates.iter().map(|g| g.gate_id.as_str()).collect();
        let mut slot_ids = BTreeSet::new();
        let mut indegree: BTreeMap<&str, usize> = BTreeMap::new();
        let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();

        for slot in &self.slots {
            if !gate_ids.contains(slot.gate_id.as_str()) {
                return Err(EnterpriseError::InvalidProcessDag(format!(
                    "slot `{}` references unknown gate `{}`",
                    slot.slot_id, slot.gate_id
                )));
            }
            if !slot_ids.insert(slot.slot_id.as_str()) {
                return Err(EnterpriseError::InvalidProcessDag(format!(
                    "duplicate slot_id `{}`",
                    slot.slot_id
                )));
            }
            indegree.insert(slot.slot_id.as_str(), 0);
            adj.insert(slot.slot_id.as_str(), Vec::new());
        }

        for edge in &self.edges {
            if !slot_ids.contains(edge.from_slot.as_str())
                || !slot_ids.contains(edge.to_slot.as_str())
            {
                return Err(EnterpriseError::InvalidProcessDag(format!(
                    "edge `{} -> {}` references unknown slot",
                    edge.from_slot, edge.to_slot
                )));
            }
            if edge.from_slot == edge.to_slot {
                return Err(EnterpriseError::InvalidProcessDag(format!(
                    "self-loop on slot `{}`",
                    edge.from_slot
                )));
            }
            if let Some(list) = adj.get_mut(edge.from_slot.as_str()) {
                list.push(edge.to_slot.as_str());
            }
            if let Some(deg) = indegree.get_mut(edge.to_slot.as_str()) {
                *deg += 1;
            }
        }

        let mut queue: VecDeque<&str> = indegree
            .iter()
            .filter_map(|(&id, &deg)| if deg == 0 { Some(id) } else { None })
            .collect();
        let mut visited = 0usize;
        while let Some(node) = queue.pop_front() {
            visited += 1;
            if let Some(neighbors) = adj.get(node) {
                for &next in neighbors {
                    if let Some(deg) = indegree.get_mut(next) {
                        *deg = deg.saturating_sub(1);
                        if *deg == 0 {
                            queue.push_back(next);
                        }
                    }
                }
            }
        }
        if visited != slot_ids.len() {
            return Err(EnterpriseError::InvalidProcessDag(
                "cycle detected in workflow DAG".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GovernanceConfig {
    pub base_currency: CurrencyCode,
    pub cash_approval_threshold: f64,
    pub token_budget_usd: TokenBudget,
    pub spent_token_usd: f64,
    pub spent_cash: f64,
    pub kill_switch_active: bool,
}

impl Default for GovernanceConfig {
    fn default() -> Self {
        Self {
            base_currency: CurrencyCode::Cny,
            cash_approval_threshold: 500.0,
            token_budget_usd: TokenBudget::default(),
            spent_token_usd: 0.0,
            spent_cash: 0.0,
            kill_switch_active: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnterpriseInstance {
    pub enterprise_id: String,
    pub name: String,
    pub process: ProcessTemplate,
    /// `slot_id -> bot_id`: the explicit Bots selection staffed onto the process.
    pub staffing: BTreeMap<String, String>,
    pub governance: GovernanceConfig,
    pub attached_edge_adapters: Vec<String>,
    pub active_gate_index: usize,
    pub envelopes: Vec<EnvelopeSummary>,
}

impl EnterpriseInstance {
    pub fn assemble(
        enterprise_id: impl Into<String>,
        name: impl Into<String>,
        process: ProcessTemplate,
        staffing: BTreeMap<String, String>,
        governance: GovernanceConfig,
        attached_edge_adapters: Vec<String>,
        foundry: &BotFoundry,
    ) -> Result<Self, EnterpriseError> {
        let enterprise_id = enterprise_id.into();
        validate_slug(&enterprise_id)
            .map_err(|_| EnterpriseError::InvalidSlug(enterprise_id.clone()))?;
        process.validate_dag()?;
        validate_staffing(&process, &staffing, foundry)?;

        let envelopes: Vec<EnvelopeSummary> = process
            .slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let bot_id = staffing
                    .get(&slot.slot_id)
                    .cloned()
                    .unwrap_or_else(|| slot.slot_id.clone());
                let status = if slot.requires_edge_adapter.is_some() {
                    EnvelopeStatus::WaitingPhysicalInput
                } else if i == 0 {
                    EnvelopeStatus::Running
                } else {
                    EnvelopeStatus::Pending
                };
                EnvelopeSummary {
                    envelope_id: format!("env-{enterprise_id}-{:02}", i + 1),
                    gate_id: slot.gate_id.clone(),
                    from_role: bot_id,
                    status,
                }
            })
            .collect();

        Ok(Self {
            enterprise_id,
            name: name.into(),
            process,
            staffing,
            governance,
            attached_edge_adapters,
            active_gate_index: 0,
            envelopes,
        })
    }

    /// Hot-swaps the Bot staffed on `slot_id` without rebuilding the enterprise process.
    pub fn swap_bot(
        &mut self,
        slot_id: &str,
        new_bot_id: &str,
        foundry: &BotFoundry,
    ) -> Result<(), EnterpriseError> {
        if !self.process.slots.iter().any(|s| s.slot_id == slot_id) {
            return Err(EnterpriseError::UnknownSlot(slot_id.to_string()));
        }
        let mut candidate = self.staffing.clone();
        candidate.insert(slot_id.to_string(), new_bot_id.to_string());
        validate_staffing(&self.process, &candidate, foundry)?;
        self.staffing = candidate;

        if let Some(pos) = self.process.slots.iter().position(|s| s.slot_id == slot_id) {
            if let Some(env) = self.envelopes.get_mut(pos) {
                env.from_role = new_bot_id.to_string();
            }
        }
        Ok(())
    }

    pub fn active_gate(&self) -> Option<&StageGateSpec> {
        self.process.stage_gates.get(self.active_gate_index)
    }

    pub fn set_kill_switch(&mut self, engaged: bool) {
        self.governance.kill_switch_active = engaged;
    }

    pub fn record_token_spend(&mut self, delta_usd: f64) -> Result<(), EnterpriseError> {
        if self.governance.kill_switch_active {
            return Err(EnterpriseError::KillSwitchEngaged(
                self.enterprise_id.clone(),
            ));
        }
        if delta_usd > self.governance.token_budget_usd.per_task_usd {
            return Err(EnterpriseError::TokenBudgetExceeded {
                attempted: delta_usd,
                limit: self.governance.token_budget_usd.per_task_usd,
            });
        }
        let next = self.governance.spent_token_usd + delta_usd;
        if next > self.governance.token_budget_usd.monthly_total_usd {
            return Err(EnterpriseError::TokenBudgetExceeded {
                attempted: next,
                limit: self.governance.token_budget_usd.monthly_total_usd,
            });
        }
        self.governance.spent_token_usd = next;
        Ok(())
    }

    pub fn request_cash_spend(
        &mut self,
        amount: f64,
        chairman_approved: bool,
    ) -> Result<(), EnterpriseError> {
        if self.governance.kill_switch_active {
            return Err(EnterpriseError::KillSwitchEngaged(
                self.enterprise_id.clone(),
            ));
        }
        if amount > self.governance.cash_approval_threshold && !chairman_approved {
            return Err(EnterpriseError::CashApprovalRequired {
                amount,
                threshold: self.governance.cash_approval_threshold,
                currency: self.governance.base_currency,
            });
        }
        self.governance.spent_cash += amount;
        Ok(())
    }

    pub fn advance_gate(
        &mut self,
        human_signed: bool,
        disclaimer_ack: bool,
    ) -> Result<String, EnterpriseError> {
        if self.governance.kill_switch_active {
            return Err(EnterpriseError::KillSwitchEngaged(
                self.enterprise_id.clone(),
            ));
        }
        let Some(gate) = self.active_gate().cloned() else {
            return Ok("COMPLETED".into());
        };
        let unfinished = self
            .envelopes
            .iter()
            .filter(|e| e.gate_id == gate.gate_id && e.status != EnvelopeStatus::Passed)
            .count();
        if unfinished > 0 {
            return Err(EnterpriseError::GateNotReady {
                gate_id: gate.gate_id,
                pending_envelopes: unfinished,
            });
        }
        if gate.requires_human_signoff && !human_signed {
            return Err(EnterpriseError::HumanSignoffRequired {
                gate_id: gate.gate_id,
            });
        }
        if gate.named_legal_signoff_required && (!human_signed || !disclaimer_ack) {
            return Err(EnterpriseError::LegalSignoffRequired {
                gate_id: gate.gate_id,
            });
        }
        if self.active_gate_index + 1 < self.process.stage_gates.len() {
            self.active_gate_index += 1;
        }
        Ok(self
            .active_gate()
            .map(|g| g.gate_id.clone())
            .unwrap_or_else(|| gate.gate_id))
    }
}

fn validate_staffing(
    process: &ProcessTemplate,
    staffing: &BTreeMap<String, String>,
    foundry: &BotFoundry,
) -> Result<(), EnterpriseError> {
    for slot in &process.slots {
        let bot_id = staffing
            .get(&slot.slot_id)
            .ok_or_else(|| EnterpriseError::MissingSlotStaffing {
                slot_id: slot.slot_id.clone(),
            })?;
        let bot = foundry.get(bot_id).ok_or_else(|| EnterpriseError::BotNotFound {
            slot_id: slot.slot_id.clone(),
            bot_id: bot_id.clone(),
        })?;
        if !bot.is_certified_active() {
            return Err(EnterpriseError::BotNotCertified {
                slot_id: slot.slot_id.clone(),
                bot_id: bot_id.clone(),
            });
        }
        for req in &slot.required_skills {
            if !bot.has_skill(req) {
                return Err(EnterpriseError::BotMissingRequiredSkill {
                    slot_id: slot.slot_id.clone(),
                    bot_id: bot_id.clone(),
                    skill_id: req.clone(),
                });
            }
        }
    }

    // Separation of Duties (SoD): an execution slot and a review/risk slot must never
    // be staffed by the same Bot.
    for exec_slot in process
        .slots
        .iter()
        .filter(|s| s.role_kind == SlotRoleKind::Execution)
    {
        let Some(exec_bot) = staffing.get(&exec_slot.slot_id) else {
            continue;
        };
        for review_slot in process.slots.iter().filter(|s| {
            matches!(
                s.role_kind,
                SlotRoleKind::Review | SlotRoleKind::RiskCompliance
            )
        }) {
            if let Some(review_bot) = staffing.get(&review_slot.slot_id) {
                if exec_bot == review_bot {
                    return Err(EnterpriseError::SeparationOfDutiesViolation {
                        exec_slot: exec_slot.slot_id.clone(),
                        review_slot: review_slot.slot_id.clone(),
                        bot_id: exec_bot.clone(),
                    });
                }
            }
        }
    }
    Ok(())
}

pub fn template_saas_studio() -> ProcessTemplate {
    ProcessTemplate {
        process_id: "proc-saas-studio-v1".into(),
        name: "Micro-SaaS Digital Studio Pipeline".into(),
        version: "1.0.0".into(),
        enterprise_type: EnterpriseType::SaasStudio,
        family: ProcessFamily::SaasDelivery,
        stage_gates: vec![
            StageGateSpec {
                gate_id: "G0_IDEA".into(),
                label: "Opportunity & Pricing Lock".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: false,
            },
            StageGateSpec {
                gate_id: "G1_BUILD".into(),
                label: "Product Build & QA Verification".into(),
                requires_human_signoff: false,
                named_legal_signoff_required: false,
            },
            StageGateSpec {
                gate_id: "G2_LAUNCH".into(),
                label: "Compliance Review & Public Launch".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: true,
            },
        ],
        slots: vec![
            ProcessSlot {
                slot_id: "slot-product-arch".into(),
                title: "Product & Architecture".into(),
                gate_id: "G0_IDEA".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["product-spec".into(), "fullstack-build".into()],
                requires_edge_adapter: Some("local-worktree".into()),
                explore_k_candidates: 2,
            },
            ProcessSlot {
                slot_id: "slot-growth-launch".into(),
                title: "Growth & Go-To-Market".into(),
                gate_id: "G1_BUILD".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["growth-copywriting".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 3,
            },
            ProcessSlot {
                slot_id: "slot-compliance-review".into(),
                title: "Privacy & Risk Reviewer".into(),
                gate_id: "G2_LAUNCH".into(),
                role_kind: SlotRoleKind::RiskCompliance,
                required_skills: vec!["compliance-audit".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 1,
            },
        ],
        edges: vec![
            ProcessEdge {
                from_slot: "slot-product-arch".into(),
                to_slot: "slot-growth-launch".into(),
            },
            ProcessEdge {
                from_slot: "slot-growth-launch".into(),
                to_slot: "slot-compliance-review".into(),
            },
        ],
    }
}

pub fn template_dtc_ecommerce() -> ProcessTemplate {
    ProcessTemplate {
        process_id: "proc-dtc-brand-v1".into(),
        name: "Cross-Border DTC Brand Pipeline".into(),
        version: "1.0.0".into(),
        enterprise_type: EnterpriseType::DtcEcommerce,
        family: ProcessFamily::DtcLaunch,
        stage_gates: vec![
            StageGateSpec {
                gate_id: "G0_SELECT".into(),
                label: "Niche & Unit Economics Lock".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: false,
            },
            StageGateSpec {
                gate_id: "G1_SAMPLE".into(),
                label: "Physical Sample & Supplier QA".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: false,
            },
            StageGateSpec {
                gate_id: "G2_COMPLIANCE".into(),
                label: "Customs & Regional Compliance".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: true,
            },
        ],
        slots: vec![
            ProcessSlot {
                slot_id: "slot-merch-scout".into(),
                title: "Product Scout & Margin Model".into(),
                gate_id: "G0_SELECT".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["market-research".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 2,
            },
            ProcessSlot {
                slot_id: "slot-sample-qa".into(),
                title: "Physical Sample Verification".into(),
                gate_id: "G1_SAMPLE".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["supplier-qa".into()],
                requires_edge_adapter: Some("physical-sample-verify".into()),
                explore_k_candidates: 1,
            },
            ProcessSlot {
                slot_id: "slot-trade-compliance".into(),
                title: "Customs & Legal Audit".into(),
                gate_id: "G2_COMPLIANCE".into(),
                role_kind: SlotRoleKind::RiskCompliance,
                required_skills: vec!["compliance-audit".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 1,
            },
        ],
        edges: vec![
            ProcessEdge {
                from_slot: "slot-merch-scout".into(),
                to_slot: "slot-sample-qa".into(),
            },
            ProcessEdge {
                from_slot: "slot-sample-qa".into(),
                to_slot: "slot-trade-compliance".into(),
            },
        ],
    }
}

pub fn template_hardware_lab() -> ProcessTemplate {
    ProcessTemplate {
        process_id: "proc-hardware-evt-v1".into(),
        name: "Smart Hardware EVT Lab Pipeline".into(),
        version: "1.0.0".into(),
        enterprise_type: EnterpriseType::HardwareOem,
        family: ProcessFamily::HardwareEvt,
        stage_gates: vec![
            StageGateSpec {
                gate_id: "G0_CHARTER".into(),
                label: "Hardware Charter & Interface Lock".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: false,
            },
            StageGateSpec {
                gate_id: "G1_SPEC_LOCK".into(),
                label: "Schematic & Firmware Bring-up".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: false,
            },
            StageGateSpec {
                gate_id: "G2_EVT".into(),
                label: "HIL Bench & Safety Signoff".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: true,
            },
        ],
        slots: vec![
            ProcessSlot {
                slot_id: "slot-ee-firmware".into(),
                title: "EE & Firmware Bring-up".into(),
                gate_id: "G1_SPEC_LOCK".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["embedded-bringup".into()],
                requires_edge_adapter: Some("hil-sim-bench-01".into()),
                explore_k_candidates: 1,
            },
            ProcessSlot {
                slot_id: "slot-safety-review".into(),
                title: "Safety & Compliance Gate".into(),
                gate_id: "G2_EVT".into(),
                role_kind: SlotRoleKind::RiskCompliance,
                required_skills: vec!["compliance-audit".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 1,
            },
        ],
        edges: vec![ProcessEdge {
            from_slot: "slot-ee-firmware".into(),
            to_slot: "slot-safety-review".into(),
        }],
    }
}

/// Integrated Product Development (IPD) template: a cross-functional PDT staffs
/// structured stages separated by business decision checkpoints (DCP) and technical
/// reviews (TR1-TR6).
pub fn template_ipd() -> ProcessTemplate {
    ProcessTemplate {
        process_id: "proc-ipd-v1".into(),
        name: "Integrated Product Development (IPD)".into(),
        version: "1.0.0".into(),
        enterprise_type: EnterpriseType::HardwareOem,
        family: ProcessFamily::Ipd,
        stage_gates: vec![
            StageGateSpec {
                gate_id: "DCP1_CONCEPT".into(),
                label: "Concept: DCP1 concept decision & market sizing".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: false,
            },
            StageGateSpec {
                gate_id: "DCP2_PLAN".into(),
                label: "Plan: DCP2 project charter, TR1/TR2 baselines".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: false,
            },
            StageGateSpec {
                gate_id: "DEVELOP".into(),
                label: "Develop: design & implementation, TR3/TR4 reviews".into(),
                requires_human_signoff: false,
                named_legal_signoff_required: false,
            },
            StageGateSpec {
                gate_id: "DCP3_QUALIFY".into(),
                label: "Qualify: DCP3 qualification & TR5/TR6 reviews".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: true,
            },
            StageGateSpec {
                gate_id: "DCP4_LAUNCH".into(),
                label: "Launch: DCP4 general availability & service readiness".into(),
                requires_human_signoff: true,
                named_legal_signoff_required: false,
            },
        ],
        slots: vec![
            ProcessSlot {
                slot_id: "slot-pdt-manager".into(),
                title: "PDT Manager / Product Definition".into(),
                gate_id: "DCP1_CONCEPT".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec![
                    "ipd-integration".into(),
                    "product-spec".into(),
                    "requirement-management".into(),
                ],
                requires_edge_adapter: None,
                explore_k_candidates: 2,
            },
            ProcessSlot {
                slot_id: "slot-ipd-marketing".into(),
                title: "Marketing Representative".into(),
                gate_id: "DCP1_CONCEPT".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["market-analysis".into(), "market-research".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 2,
            },
            ProcessSlot {
                slot_id: "slot-ipd-rd".into(),
                title: "R&D Representative / Architecture".into(),
                gate_id: "DCP2_PLAN".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["system-architecture".into(), "embedded-bringup".into()],
                requires_edge_adapter: Some("local-worktree".into()),
                explore_k_candidates: 2,
            },
            ProcessSlot {
                slot_id: "slot-ipd-mfg".into(),
                title: "Manufacturing Representative".into(),
                gate_id: "DEVELOP".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["manufacturing-process".into(), "supplier-qa".into()],
                requires_edge_adapter: Some("physical-sample-verify".into()),
                explore_k_candidates: 1,
            },
            ProcessSlot {
                slot_id: "slot-ipd-test".into(),
                title: "Test Representative / Independent Verification".into(),
                gate_id: "DCP3_QUALIFY".into(),
                role_kind: SlotRoleKind::Review,
                required_skills: vec!["verification-testing".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 1,
            },
            ProcessSlot {
                slot_id: "slot-ipd-risk".into(),
                title: "Quality & Compliance Gate".into(),
                gate_id: "DCP3_QUALIFY".into(),
                role_kind: SlotRoleKind::RiskCompliance,
                required_skills: vec!["compliance-audit".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 1,
            },
            ProcessSlot {
                slot_id: "slot-ipd-service".into(),
                title: "Service Representative / Launch Readiness".into(),
                gate_id: "DCP4_LAUNCH".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["service-readiness".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 1,
            },
        ],
        edges: vec![
            ProcessEdge {
                from_slot: "slot-pdt-manager".into(),
                to_slot: "slot-ipd-rd".into(),
            },
            ProcessEdge {
                from_slot: "slot-ipd-marketing".into(),
                to_slot: "slot-ipd-rd".into(),
            },
            ProcessEdge {
                from_slot: "slot-ipd-rd".into(),
                to_slot: "slot-ipd-mfg".into(),
            },
            ProcessEdge {
                from_slot: "slot-ipd-mfg".into(),
                to_slot: "slot-ipd-test".into(),
            },
            ProcessEdge {
                from_slot: "slot-ipd-test".into(),
                to_slot: "slot-ipd-risk".into(),
            },
            ProcessEdge {
                from_slot: "slot-ipd-risk".into(),
                to_slot: "slot-ipd-service".into(),
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot_foundry::{
        AutomationTier, BotCertification, BotKind, BotSpec, DataClassification, ModelTier,
        SkillSlot,
    };
    use crate::ed25519_rfc8032::Ed25519Keypair;
    use crate::protocol::RbacRole;

    fn certified_foundry() -> BotFoundry {
        let mut f = BotFoundry::new();
        let kp = Ed25519Keypair::from_seed([55u8; 32]);
        let defs = [
            ("builder-bot", vec!["product-spec", "fullstack-build", "compliance-audit"]),
            ("growth-bot", vec!["growth-copywriting"]),
            ("auditor-bot", vec!["compliance-audit"]),
            ("growth-bot-v2", vec!["growth-copywriting", "seo-ops"]),
        ];
        for (id, skills) in defs {
            f.create_bot(BotSpec {
                bot_id: id.into(),
                display_name: id.into(),
                version: "1.0.0".into(),
                kind: BotKind::Worker,
                domain: "general".into(),
                parent_bot_id: None,
                generation: 0,
                skills: skills
                    .into_iter()
                    .map(|s| SkillSlot::new(s, "general", 8500))
                    .collect(),
                persona_directives: vec!["Follow contract".into()],
                runtime: crate::bot_foundry::AgentRuntimeBinding::claude_code("claude-sonnet-4.6"),
                automation_tier: AutomationTier::L1HeadlessAuto,
                default_model_tier: ModelTier::T2,
                max_data_classification: DataClassification::L1BuInternal,
                write_allowlist: vec!["src/".into()],
                named_legal_signoff_required: false,
                certification: BotCertification::Draft,
            })
            .unwrap();
            f.record_eval_candidate(id, 9000, "eval-seed", "meta-trainer")
                .unwrap();
            f.certify_bot_with_signoff(
                id,
                RbacRole::ChairmanCeo,
                8000,
                "2026-12-22T00:00:00Z",
                &kp,
            )
            .unwrap();
        }
        f
    }

    #[test]
    fn assemble_hot_swap_and_budget_governance() {
        let f = certified_foundry();
        let proc = template_saas_studio();
        let staffing = BTreeMap::from([
            ("slot-product-arch".into(), "builder-bot".into()),
            ("slot-growth-launch".into(), "growth-bot".into()),
            ("slot-compliance-review".into(), "auditor-bot".into()),
        ]);
        let mut ent = EnterpriseInstance::assemble(
            "alpha-saas",
            "Alpha Micro-SaaS",
            proc,
            staffing,
            GovernanceConfig::default(),
            vec!["local-worktree".into()],
            &f,
        )
        .unwrap();

        ent.swap_bot("slot-growth-launch", "growth-bot-v2", &f)
            .unwrap();
        assert_eq!(
            ent.staffing.get("slot-growth-launch").map(String::as_str),
            Some("growth-bot-v2")
        );

        assert!(ent.record_token_spend(1.5).is_ok());
        assert!(matches!(
            ent.request_cash_spend(800.0, false),
            Err(EnterpriseError::CashApprovalRequired { .. })
        ));
        assert!(ent.request_cash_spend(800.0, true).is_ok());

        ent.set_kill_switch(true);
        assert!(matches!(
            ent.record_token_spend(0.1),
            Err(EnterpriseError::KillSwitchEngaged(_))
        ));
    }

    #[test]
    fn rejects_cycle_sod_violation_and_uncertified_bot() {
        let mut f = certified_foundry();
        // Cycle detection
        let mut cyclic = template_saas_studio();
        cyclic.edges.push(ProcessEdge {
            from_slot: "slot-compliance-review".into(),
            to_slot: "slot-product-arch".into(),
        });
        assert!(matches!(
            cyclic.validate_dag(),
            Err(EnterpriseError::InvalidProcessDag(_))
        ));

        // SoD violation: builder-bot tries to both execute and audit
        let bad_sod = BTreeMap::from([
            ("slot-product-arch".into(), "builder-bot".into()),
            ("slot-growth-launch".into(), "growth-bot".into()),
            ("slot-compliance-review".into(), "builder-bot".into()),
        ]);
        assert!(matches!(
            EnterpriseInstance::assemble(
                "bad-sod",
                "Bad SoD",
                template_saas_studio(),
                bad_sod,
                GovernanceConfig::default(),
                vec![],
                &f,
            ),
            Err(EnterpriseError::SeparationOfDutiesViolation { .. })
        ));

        // Uncertified draft bot rejected
        f.clone_bot("growth-bot", "growth-draft", "Draft Growth", None)
            .unwrap();
        let bad_cert = BTreeMap::from([
            ("slot-product-arch".into(), "builder-bot".into()),
            ("slot-growth-launch".into(), "growth-draft".into()),
            ("slot-compliance-review".into(), "auditor-bot".into()),
        ]);
        assert!(matches!(
            EnterpriseInstance::assemble(
                "bad-cert",
                "Bad Cert",
                template_saas_studio(),
                bad_cert,
                GovernanceConfig::default(),
                vec![],
                &f,
            ),
            Err(EnterpriseError::BotNotCertified { .. })
        ));
    }
}
