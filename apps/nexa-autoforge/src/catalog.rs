//! Company definition catalog: reusable skill definitions, duty definitions, and
//! employee role templates. Catalog entries are referenced by immutable slug from
//! org positions and bot staffing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bot_foundry::{
    validate_slug, AgentRuntimeBinding, AutomationTier, DataClassification, ModelTier, SkillSlot,
};
use crate::protocol::RbacRole;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillLevel {
    pub bps: u16,
    pub label: String,
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDefinition {
    pub skill_id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub levels: Vec<SkillLevel>,
}

impl SkillDefinition {
    pub fn new(
        skill_id: impl Into<String>,
        name: impl Into<String>,
        category: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            skill_id: skill_id.into(),
            name: name.into(),
            category: category.into(),
            description: description.into(),
            levels: vec![
                SkillLevel {
                    bps: 6000,
                    label: "assisted".into(),
                    evidence: "completes tasks with reviewer correction".into(),
                },
                SkillLevel {
                    bps: 8200,
                    label: "independent".into(),
                    evidence: "passes deterministic eval without correction".into(),
                },
                SkillLevel {
                    bps: 9400,
                    label: "expert".into(),
                    evidence: "coaches others and clears edge-case evals".into(),
                },
            ],
        }
    }

    pub fn level_for(&self, bps: u16) -> Option<&SkillLevel> {
        self.levels.iter().rev().find(|l| bps >= l.bps)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DutyDefinition {
    pub duty_id: String,
    pub title: String,
    pub statement: String,
    pub required_skills: Vec<String>,
    pub deliverable: String,
    pub done_when: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleDefinition {
    pub role_id: String,
    pub title: String,
    pub mission: String,
    pub default_runtime: AgentRuntimeBinding,
    pub default_model_tier: ModelTier,
    pub default_automation_tier: AutomationTier,
    pub default_rbac_role: RbacRole,
    pub max_data_classification: DataClassification,
    pub baseline_skills: Vec<SkillSlot>,
    pub persona_directives: Vec<String>,
    pub named_legal_signoff_required: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CatalogError {
    #[error("invalid catalog slug: `{0}`")]
    InvalidSlug(String),
    #[error("duplicate skill `{0}`")]
    DuplicateSkill(String),
    #[error("duplicate duty `{0}`")]
    DuplicateDuty(String),
    #[error("duplicate role `{0}`")]
    DuplicateRole(String),
    #[error("skill `{0}` not found")]
    SkillNotFound(String),
    #[error("duty `{0}` not found")]
    DutyNotFound(String),
    #[error("role `{0}` not found")]
    RoleNotFound(String),
    #[error("skill `{0}` must define at least one level")]
    EmptySkillLevels(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    skills: BTreeMap<String, SkillDefinition>,
    duties: BTreeMap<String, DutyDefinition>,
    roles: BTreeMap<String, RoleDefinition>,
}

impl Catalog {
    pub fn new() -> Self {
        Self::default()
    }

    fn check_slug(id: &str) -> Result<(), CatalogError> {
        validate_slug(id).map_err(|_| CatalogError::InvalidSlug(id.to_string()))
    }

    pub fn add_skill(&mut self, mut skill: SkillDefinition) -> Result<(), CatalogError> {
        Self::check_slug(&skill.skill_id)?;
        if skill.levels.is_empty() {
            return Err(CatalogError::EmptySkillLevels(skill.skill_id));
        }
        if self.skills.contains_key(&skill.skill_id) {
            return Err(CatalogError::DuplicateSkill(skill.skill_id));
        }
        skill.levels.sort_by_key(|l| l.bps);
        self.skills.insert(skill.skill_id.clone(), skill);
        Ok(())
    }

    pub fn add_duty(&mut self, duty: DutyDefinition) -> Result<(), CatalogError> {
        Self::check_slug(&duty.duty_id)?;
        for skill in &duty.required_skills {
            if !self.skills.contains_key(skill) {
                return Err(CatalogError::SkillNotFound(skill.clone()));
            }
        }
        if self.duties.contains_key(&duty.duty_id) {
            return Err(CatalogError::DuplicateDuty(duty.duty_id));
        }
        self.duties.insert(duty.duty_id.clone(), duty);
        Ok(())
    }

    pub fn add_role(&mut self, role: RoleDefinition) -> Result<(), CatalogError> {
        Self::check_slug(&role.role_id)?;
        for skill in &role.baseline_skills {
            if !self.skills.contains_key(&skill.skill_id) {
                return Err(CatalogError::SkillNotFound(skill.skill_id.clone()));
            }
        }
        if self.roles.contains_key(&role.role_id) {
            return Err(CatalogError::DuplicateRole(role.role_id));
        }
        self.roles.insert(role.role_id.clone(), role);
        Ok(())
    }

    pub fn skill(&self, id: &str) -> Option<&SkillDefinition> {
        self.skills.get(id)
    }

    pub fn duty(&self, id: &str) -> Option<&DutyDefinition> {
        self.duties.get(id)
    }

    pub fn role(&self, id: &str) -> Option<&RoleDefinition> {
        self.roles.get(id)
    }

    pub fn skills(&self) -> Vec<&SkillDefinition> {
        self.skills.values().collect()
    }

    pub fn duties(&self) -> Vec<&DutyDefinition> {
        self.duties.values().collect()
    }

    pub fn roles(&self) -> Vec<&RoleDefinition> {
        self.roles.values().collect()
    }
}

fn skill(id: &str, name: &str, category: &str, desc: &str) -> SkillDefinition {
    SkillDefinition::new(id, name, category, desc)
}

fn duty(
    id: &str,
    title: &str,
    statement: &str,
    skills: &[&str],
    deliverable: &str,
    done_when: &str,
) -> DutyDefinition {
    DutyDefinition {
        duty_id: id.into(),
        title: title.into(),
        statement: statement.into(),
        required_skills: skills.iter().map(|s| (*s).to_string()).collect(),
        deliverable: deliverable.into(),
        done_when: done_when.into(),
    }
}

fn role(
    id: &str,
    title: &str,
    mission: &str,
    runtime: AgentRuntimeBinding,
    rbac: RbacRole,
    skills: &[(&str, u16)],
) -> RoleDefinition {
    RoleDefinition {
        role_id: id.into(),
        title: title.into(),
        mission: mission.into(),
        default_runtime: runtime,
        default_model_tier: ModelTier::T2,
        default_automation_tier: AutomationTier::L1HeadlessAuto,
        default_rbac_role: rbac,
        max_data_classification: DataClassification::L1BuInternal,
        baseline_skills: skills
            .iter()
            .map(|(s, bps)| SkillSlot::new(*s, "core", *bps))
            .collect(),
        persona_directives: vec![
            "Emit structured handoff envelopes with SHA-256 artifacts".into(),
        ],
        named_legal_signoff_required: false,
    }
}

pub fn seed_catalog() -> Result<Catalog, CatalogError> {
    let mut c = Catalog::new();
    let skills = [
        skill("product-spec", "Product Specification", "product", "Turn market intent into testable product requirements."),
        skill("fullstack-build", "Fullstack Build", "engineering", "Deliver verifiable fullstack increments with tests."),
        skill("growth-copywriting", "Growth Copywriting", "growth", "Write conversion copy grounded in measured CAC."),
        skill("market-research", "Market Research", "commerce", "Validate unit economics including duties and shipping."),
        skill("supplier-qa", "Supplier Quality Assurance", "supply-chain", "Audit lots against signed sample manifests."),
        skill("embedded-bringup", "Embedded Bring-up", "hardware", "Bring up firmware and board support on real silicon."),
        skill("compliance-audit", "Compliance Audit", "compliance", "Enforce SoD and named human signoff on regulated gates."),
        skill("org-architecture", "Organization Architecture", "meta", "Design industry-agnostic process DAGs and org charts."),
        skill("bot-synthesis", "Bot Synthesis", "meta", "Forge specialist bot drafts for capability gaps."),
        skill("eval-coaching", "Eval Coaching", "meta", "Coach bots against deterministic evals and Chairman feedback."),
        skill("evolutionary-arena", "Evolutionary Arena", "meta", "Run cross-model variants in a shared eval arena."),
        skill("market-analysis", "Market Analysis", "ipd", "Segment, size, and price target markets."),
        skill("requirement-management", "Requirement Management", "ipd", "Own the product requirement baseline and change control."),
        skill("system-architecture", "System Architecture", "ipd", "Define the system interface baseline across disciplines."),
        skill("verification-testing", "Verification & Testing", "ipd", "Independently verify integration and regression evidence."),
        skill("manufacturing-process", "Manufacturing Process", "ipd", "Prepare DFM, process flow, and pilot production readiness."),
        skill("cost-accounting", "Cost Accounting", "ipd", "Model landed cost, budget burn, and business case."),
        skill("service-readiness", "Service Readiness", "ipd", "Prepare support, spares, and field service deliverables."),
        skill("ipd-integration", "IPD Integration", "ipd", "Lead the cross-functional PDT and own checkpoint readiness."),
    ];
    for s in skills {
        c.add_skill(s)?;
    }

    let duties = [
        duty("duty-spec-author", "Specify product", "Own the product requirement baseline for the release.", &["product-spec", "requirement-management"], "requirements baseline", "all requirements traceable to tests"),
        duty("duty-build-deliver", "Deliver working increment", "Implement and self-verify the scoped increment.", &["fullstack-build"], "mergeable change", "automated tests pass"),
        duty("duty-growth-launch", "Own go-to-market", "Run launch messaging grounded in measured funnel data.", &["growth-copywriting"], "launch plan", "conversion experiment recorded"),
        duty("duty-market-scan", "Scan market and margins", "Validate niche, pricing, and landed unit economics.", &["market-research"], "margin model", "unit economics signed off"),
        duty("duty-sample-verify", "Verify physical sample", "Inspect supplier lot against signed photo manifest.", &["supplier-qa"], "sample QA report", "lot checklist complete"),
        duty("duty-firmware-bringup", "Bring up firmware", "Flash, self-test, and sign firmware evidence on the bench.", &["embedded-bringup"], "signed HIL evidence", "loopback and power telemetry recorded"),
        duty("duty-risk-audit", "Audit risk gate", "Independently review compliance and separation of duties.", &["compliance-audit"], "audit finding", "regulated gate has named signoff"),
        duty("duty-org-design", "Design organization", "Synthesize process templates, roles, and org positions.", &["org-architecture", "bot-synthesis"], "process and role drafts", "DAG acyclic and roles covered"),
        duty("duty-bot-train", "Train and evaluate bots", "Train candidates on evals and Chairman rejection feedback.", &["eval-coaching", "evolutionary-arena"], "training report", "candidate reaches pass threshold"),
        duty("duty-ipd-charter", "Charter the product", "Lead concept stage, market sizing, and DCP1 readiness.", &["ipd-integration", "market-analysis"], "concept charter", "DCP1 signoff recorded"),
        duty("duty-ipd-plan", "Baseline the plan", "Own requirement and architecture baselines across functions.", &["requirement-management", "system-architecture"], "plan baseline", "TR1/TR2 reviews passed"),
        duty("duty-ipd-develop", "Develop the solution", "Execute design and development per the baseline.", &["system-architecture", "embedded-bringup"], "design baseline", "TR3/TR4 reviews passed"),
        duty("duty-ipd-verify", "Verify the solution", "Run independent verification and regression evidence.", &["verification-testing"], "verification report", "all blocking defects closed"),
        duty("duty-ipd-mfg", "Industrialize", "Prepare manufacturing process and pilot run readiness.", &["manufacturing-process", "supplier-qa"], "pilot readiness plan", "pilot run accepted"),
        duty("duty-ipd-finance", "Guard the business case", "Track cost, budget, and DCP business case.", &["cost-accounting"], "business case update", "DCP financial gate cleared"),
        duty("duty-ipd-service", "Prepare service", "Prepare support, spares, and lifecycle deliverables.", &["service-readiness"], "service readiness plan", "service handoff accepted"),
    ];
    for d in duties {
        c.add_duty(d)?;
    }

    let roles = [
        role("fullstack-architect", "Fullstack Product Architect", "Design product increments from market intent.", AgentRuntimeBinding::claude_code("claude-sonnet-4.6"), RbacRole::DomainEngineer, &[("product-spec", 9100), ("fullstack-build", 9200)]),
        role("growth-operator", "Growth & Launch Operator", "Own launch messaging and funnel measurement.", AgentRuntimeBinding::grok("grok-3-mini"), RbacRole::DomainEngineer, &[("growth-copywriting", 8900)]),
        role("merch-scout", "Cross-Border Merch Scout", "Validate niche and landed unit economics.", AgentRuntimeBinding::claude_code("claude-sonnet-4.6"), RbacRole::DomainEngineer, &[("market-research", 8800)]),
        role("supplier-qa", "Supplier & Sample QA", "Verify physical samples against manifests.", AgentRuntimeBinding::pi("pi-2.5"), RbacRole::FieldOps, &[("supplier-qa", 8700)]),
        role("ee-firmware", "EE & Firmware Engineer", "Bring up embedded hardware and firmware.", AgentRuntimeBinding::local("qwen3-coder-30b"), RbacRole::DomainEngineer, &[("embedded-bringup", 9000)]),
        role("risk-auditor", "Risk & Compliance Auditor", "Independently audit gates and separation of duties.", AgentRuntimeBinding::gemini("gemini-2.5-pro"), RbacRole::DomainEngineer, &[("compliance-audit", 9400)]),
        role("meta-designer", "Meta Org & Bot Designer", "Design industry-agnostic process DAGs and forge bots.", AgentRuntimeBinding::claude_code("claude-opus-4.6"), RbacRole::DomainEngineer, &[("org-architecture", 9600), ("bot-synthesis", 9500)]),
        role("meta-trainer", "Meta Bot Trainer", "Coach and race bot variants against evals.", AgentRuntimeBinding::gemini("gemini-2.5-pro"), RbacRole::DomainEngineer, &[("eval-coaching", 9600), ("evolutionary-arena", 9400)]),
        role("ipd-pdt-manager", "PDT Manager", "Lead the cross-functional product development team.", AgentRuntimeBinding::claude_code("claude-opus-4.6"), RbacRole::DomainEngineer, &[("ipd-integration", 9000), ("product-spec", 8800), ("requirement-management", 8900)]),
        role("ipd-marketing-rep", "Marketing Representative", "Represent market and customer voice in the PDT.", AgentRuntimeBinding::grok("grok-3-mini"), RbacRole::DomainEngineer, &[("market-analysis", 8800), ("market-research", 8500)]),
        role("ipd-rd-rep", "R&D Representative", "Own architecture and design baseline.", AgentRuntimeBinding::claude_code("claude-sonnet-4.6"), RbacRole::DomainEngineer, &[("system-architecture", 9000), ("embedded-bringup", 8600)]),
        role("ipd-test-rep", "Test Representative", "Independently verify the integrated system.", AgentRuntimeBinding::gemini("gemini-2.5-pro"), RbacRole::DomainEngineer, &[("verification-testing", 9000)]),
        role("ipd-mfg-rep", "Manufacturing Representative", "Own DFM and pilot production readiness.", AgentRuntimeBinding::local("qwen3-coder-30b"), RbacRole::DomainEngineer, &[("manufacturing-process", 8800), ("supplier-qa", 8500)]),
        role("ipd-finance-rep", "Finance Representative", "Own cost model and DCP business case.", AgentRuntimeBinding::grok("grok-3-mini"), RbacRole::DomainEngineer, &[("cost-accounting", 9000)]),
        role("ipd-service-rep", "Service Representative", "Own service and lifecycle readiness.", AgentRuntimeBinding::pi("pi-2.5"), RbacRole::DomainEngineer, &[("service-readiness", 8700)]),
    ];
    for mut r in roles {
        let is_meta = r.role_id.starts_with("meta-");
        if is_meta {
            r.persona_directives.push("Never self-certify forged bots".into());
        }
        if r.role_id == "risk-auditor" {
            r.persona_directives
                .push("Enforce SoD and named human legal signoff on regulated gates".into());
            r.named_legal_signoff_required = true;
            r.default_automation_tier = AutomationTier::L2ScriptEstimateHitl;
        }
        if matches!(r.role_id.as_str(), "ipd-test-rep" | "risk-auditor") {
            r.default_automation_tier = AutomationTier::L2ScriptEstimateHitl;
            r.default_model_tier = ModelTier::T3;
        }
        c.add_role(r)?;
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_catalog_defines_skills_duties_and_roles() {
        let c = seed_catalog().expect("seed catalog");
        assert!(c.skills().len() >= 19);
        assert!(c.duties().len() >= 16);
        assert!(c.roles().len() >= 15);
        let role = c.role("ipd-pdt-manager").expect("ipd role");
        assert!(role
            .baseline_skills
            .iter()
            .any(|s| s.skill_id == "ipd-integration"));
        let skill = c.skill("compliance-audit").expect("skill");
        assert_eq!(
            skill.level_for(8300).map(|l| l.label.as_str()),
            Some("independent")
        );
    }

    #[test]
    fn catalog_rejects_unknown_skill_references() {
        let mut c = Catalog::new();
        let mut r = role(
            "widget",
            "Widget",
            "Does widget things",
            AgentRuntimeBinding::default(),
            RbacRole::DomainEngineer,
            &[],
        );
        r.baseline_skills = vec![SkillSlot::new("ghost-skill", "core", 8000)];
        assert_eq!(
            c.add_role(r),
            Err(CatalogError::SkillNotFound("ghost-skill".into()))
        );
    }
}
