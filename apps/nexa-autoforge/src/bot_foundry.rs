//! First-class digital employee (Bot) registry: Create, Clone/Fork with lineage,
//! Customize skills/directives, and enforce RBAC + Ed25519 human certification.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ed25519_rfc8032::{b64_decode, b64_encode, sha256_hex, verify, Ed25519Keypair};
use crate::protocol::{authorize_quick_approval, ProtocolError, RbacRole};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BotKind {
    Worker,
    MetaDesigner,
    MetaTrainer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutomationTier {
    #[serde(rename = "L1-Headless-Auto")]
    L1HeadlessAuto,
    #[serde(rename = "L2-Script-Estimate-HITL")]
    L2ScriptEstimateHitl,
    #[serde(rename = "L3-External-Lab-Or-Commercial")]
    L3ExternalLabOrCommercial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelTier {
    #[serde(rename = "T1")]
    T1,
    #[serde(rename = "T2")]
    T2,
    #[serde(rename = "T3")]
    T3,
    #[serde(rename = "BYOA")]
    Byoa,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataClassification {
    #[serde(rename = "L0-Public-SOP")]
    L0PublicSop,
    #[serde(rename = "L1-BU-Internal")]
    L1BuInternal,
    #[serde(rename = "L2-Confidential")]
    L2Confidential,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentDriver {
    ClaudeCode,
    Gemini,
    Grok,
    Codex,
    Pi,
    Custom,
    DirectModel,
}

impl AgentDriver {
    pub fn short_badge(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude",
            Self::Gemini => "Gemini",
            Self::Grok => "Grok",
            Self::Codex => "Codex",
            Self::Pi => "Pi",
            Self::Custom => "MCP",
            Self::DirectModel => "Model",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RuntimeEndpoint {
    Local,
    ZeroDataRetention,
    PublicCloud,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRuntimeBinding {
    pub driver: AgentDriver,
    pub model: String,
    pub endpoint: RuntimeEndpoint,
}

impl Default for AgentRuntimeBinding {
    fn default() -> Self {
        Self::claude_code("claude-sonnet-4.6")
    }
}

impl AgentRuntimeBinding {
    fn base(driver: AgentDriver, model: impl Into<String>, endpoint: RuntimeEndpoint) -> Self {
        Self {
            driver,
            model: model.into(),
            endpoint,
        }
    }

    pub fn claude_code(model: impl Into<String>) -> Self {
        Self::base(AgentDriver::ClaudeCode, model, RuntimeEndpoint::PublicCloud)
    }

    pub fn gemini(model: impl Into<String>) -> Self {
        Self::base(AgentDriver::Gemini, model, RuntimeEndpoint::PublicCloud)
    }

    pub fn grok(model: impl Into<String>) -> Self {
        Self::base(AgentDriver::Grok, model, RuntimeEndpoint::PublicCloud)
    }

    pub fn codex(model: impl Into<String>) -> Self {
        Self::base(AgentDriver::Codex, model, RuntimeEndpoint::PublicCloud)
    }

    pub fn pi(model: impl Into<String>) -> Self {
        Self::base(AgentDriver::Pi, model, RuntimeEndpoint::PublicCloud)
    }

    pub fn local(model: impl Into<String>) -> Self {
        Self::base(AgentDriver::DirectModel, model, RuntimeEndpoint::Local)
    }

    /// L2-Confidential work must stay on local or zero-data-retention endpoints.
    pub fn allows_classification(&self, class: DataClassification) -> bool {
        match class {
            DataClassification::L2Confidential => self.endpoint != RuntimeEndpoint::PublicCloud,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSlot {
    pub skill_id: String,
    pub category: String,
    /// Proficiency in basis points (0..=10000).
    pub proficiency_bps: u16,
}

impl SkillSlot {
    pub fn new(skill_id: impl Into<String>, category: impl Into<String>, proficiency_bps: u16) -> Self {
        Self {
            skill_id: skill_id.into(),
            category: category.into(),
            proficiency_bps: proficiency_bps.min(10_000),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BotCertification {
    Draft,
    InTraining {
        trainer_bot_id: String,
    },
    EvaluatedCandidate {
        score_bps: u16,
        eval_run_id: String,
        evaluator_bot_id: String,
    },
    CertifiedActive {
        approved_by_role: RbacRole,
        score_bps: u16,
        eval_run_id: String,
        signer_pubkey_b64: String,
        signature_ed25519_b64: String,
        certified_at_utc: String,
    },
    Suspended {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSpec {
    pub bot_id: String,
    pub display_name: String,
    pub version: String,
    pub kind: BotKind,
    pub domain: String,
    pub parent_bot_id: Option<String>,
    pub generation: u32,
    pub skills: Vec<SkillSlot>,
    pub persona_directives: Vec<String>,
    #[serde(default)]
    pub runtime: AgentRuntimeBinding,
    pub automation_tier: AutomationTier,
    pub default_model_tier: ModelTier,
    pub max_data_classification: DataClassification,
    pub write_allowlist: Vec<String>,
    pub named_legal_signoff_required: bool,
    pub certification: BotCertification,
}

#[derive(Serialize)]
struct CertificationSigningPayload<'a> {
    bot_id: &'a str,
    version: &'a str,
    kind: BotKind,
    eval_run_id: &'a str,
    score_bps: u16,
    approved_by_role: RbacRole,
    certified_at_utc: &'a str,
    skills_digest_sha256: String,
}

impl BotSpec {
    pub fn has_skill(&self, skill_id: &str) -> bool {
        self.skills.iter().any(|s| s.skill_id == skill_id)
    }

    pub fn skill_proficiency(&self, skill_id: &str) -> u16 {
        self.skills
            .iter()
            .find(|s| s.skill_id == skill_id)
            .map(|s| s.proficiency_bps)
            .unwrap_or(0)
    }

    pub fn is_certified_active(&self) -> bool {
        matches!(self.certification, BotCertification::CertifiedActive { .. })
    }

    pub fn certification_label(&self) -> String {
        match &self.certification {
            BotCertification::Draft => "DRAFT".into(),
            BotCertification::InTraining { .. } => "IN_TRAINING".into(),
            BotCertification::EvaluatedCandidate { score_bps, .. } => {
                format!("CANDIDATE ({:.1}%)", f64::from(*score_bps) / 100.0)
            }
            BotCertification::CertifiedActive { score_bps, .. } => {
                format!("CERTIFIED ({:.1}%)", f64::from(*score_bps) / 100.0)
            }
            BotCertification::Suspended { .. } => "SUSPENDED".into(),
        }
    }

    fn skills_digest(&self) -> String {
        let mut sorted: Vec<(&str, &str, u16)> = self
            .skills
            .iter()
            .map(|s| (s.skill_id.as_str(), s.category.as_str(), s.proficiency_bps))
            .collect();
        sorted.sort_unstable();
        let bytes = serde_json::to_vec(&sorted).unwrap_or_default();
        sha256_hex(&bytes)
    }

    fn certification_signing_bytes(
        &self,
        eval_run_id: &str,
        score_bps: u16,
        approved_by_role: RbacRole,
        certified_at_utc: &str,
    ) -> Vec<u8> {
        let payload = CertificationSigningPayload {
            bot_id: &self.bot_id,
            version: &self.version,
            kind: self.kind,
            eval_run_id,
            score_bps,
            approved_by_role,
            certified_at_utc,
            skills_digest_sha256: self.skills_digest(),
        };
        serde_json::to_vec(&payload).unwrap_or_default()
    }

    pub fn verify_certification_signature(&self) -> bool {
        let BotCertification::CertifiedActive {
            approved_by_role,
            score_bps,
            eval_run_id,
            signer_pubkey_b64,
            signature_ed25519_b64,
            certified_at_utc,
        } = &self.certification
        else {
            return false;
        };
        let Some(pk_vec) = b64_decode(signer_pubkey_b64) else {
            return false;
        };
        let Some(sig_vec) = b64_decode(signature_ed25519_b64) else {
            return false;
        };
        let Ok(pk): Result<[u8; 32], _> = pk_vec.try_into() else {
            return false;
        };
        let Ok(sig): Result<[u8; 64], _> = sig_vec.try_into() else {
            return false;
        };
        let msg = self.certification_signing_bytes(
            eval_run_id,
            *score_bps,
            *approved_by_role,
            certified_at_utc,
        );
        verify(&pk, &msg, &sig)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BotCustomization {
    pub display_name: Option<String>,
    pub add_skills: Vec<SkillSlot>,
    pub remove_skill_ids: Vec<String>,
    pub add_directives: Vec<String>,
    pub runtime: Option<AgentRuntimeBinding>,
    pub model_tier: Option<ModelTier>,
    pub automation_tier: Option<AutomationTier>,
    pub max_data_classification: Option<DataClassification>,
    pub write_allowlist: Option<Vec<String>>,
    pub named_legal_signoff_required: Option<bool>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FoundryError {
    #[error("invalid kebab-case slug: `{0}`")]
    InvalidSlug(String),
    #[error("bot `{0}` already exists")]
    DuplicateBot(String),
    #[error("bot `{0}` not found")]
    BotNotFound(String),
    #[error("bot `{0}` must retain at least one skill")]
    EmptySkills(String),
    #[error("bot `{0}` must pass MetaTrainer evaluation before human certification")]
    NotEvaluatedCandidate(String),
    #[error("bot `{bot_id}` eval score {score_bps} bps is below threshold {required_bps} bps")]
    ScoreBelowThreshold {
        bot_id: String,
        score_bps: u16,
        required_bps: u16,
    },
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
}

pub fn validate_slug(slug: &str) -> Result<(), FoundryError> {
    let ok = !slug.is_empty()
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(FoundryError::InvalidSlug(slug.to_string()))
    }
}

fn bump_minor_version(version: &str) -> String {
    let mut parts = version.split('.');
    let major = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(1);
    let minor = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    format!("{major}.{}.0", minor.saturating_add(1))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BotFoundry {
    bots: BTreeMap<String, BotSpec>,
}

impl BotFoundry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create_bot(&mut self, mut spec: BotSpec) -> Result<&BotSpec, FoundryError> {
        validate_slug(&spec.bot_id)?;
        if self.bots.contains_key(&spec.bot_id) {
            return Err(FoundryError::DuplicateBot(spec.bot_id));
        }
        if spec.skills.is_empty() {
            return Err(FoundryError::EmptySkills(spec.bot_id));
        }
        for skill in &spec.skills {
            validate_slug(&skill.skill_id)?;
        }
        if spec.version.trim().is_empty() {
            spec.version = "1.0.0".into();
        }
        let id = spec.bot_id.clone();
        self.bots.insert(id.clone(), spec);
        self.bots
            .get(&id)
            .ok_or(FoundryError::BotNotFound(id))
    }

    /// Clones (forks) an existing employee Bot into a new Bot with preserved lineage.
    /// Cross-enterprise safety: L2-Confidential clearance is downgraded to L1-BU-Internal
    /// unless explicitly re-authorized in `patch`, and certification resets to `Draft`.
    pub fn clone_bot(
        &mut self,
        source_bot_id: &str,
        new_bot_id: &str,
        new_display_name: &str,
        patch: Option<BotCustomization>,
    ) -> Result<&BotSpec, FoundryError> {
        validate_slug(new_bot_id)?;
        if self.bots.contains_key(new_bot_id) {
            return Err(FoundryError::DuplicateBot(new_bot_id.to_string()));
        }
        let source = self
            .bots
            .get(source_bot_id)
            .cloned()
            .ok_or_else(|| FoundryError::BotNotFound(source_bot_id.to_string()))?;

        let sanitized_classification = match source.max_data_classification {
            DataClassification::L2Confidential => DataClassification::L1BuInternal,
            other => other,
        };

        let mut cloned = BotSpec {
            bot_id: new_bot_id.to_string(),
            display_name: if new_display_name.trim().is_empty() {
                format!("{} (Fork)", source.display_name)
            } else {
                new_display_name.to_string()
            },
            version: "1.0.0".into(),
            kind: source.kind,
            domain: source.domain,
            parent_bot_id: Some(source.bot_id),
            generation: source.generation.saturating_add(1),
            skills: source.skills,
            persona_directives: source.persona_directives,
            runtime: source.runtime,
            automation_tier: source.automation_tier,
            default_model_tier: source.default_model_tier,
            max_data_classification: sanitized_classification,
            write_allowlist: source.write_allowlist,
            named_legal_signoff_required: source.named_legal_signoff_required,
            certification: BotCertification::Draft,
        };

        if let Some(p) = patch {
            apply_customization(&mut cloned, p)?;
        }

        let id = cloned.bot_id.clone();
        self.bots.insert(id.clone(), cloned);
        self.bots
            .get(&id)
            .ok_or(FoundryError::BotNotFound(id))
    }

    /// Customizes an existing Bot, bumps minor SemVer, and resets certification to `Draft`.
    pub fn customize_bot(
        &mut self,
        bot_id: &str,
        patch: BotCustomization,
    ) -> Result<&BotSpec, FoundryError> {
        let bot = self
            .bots
            .get_mut(bot_id)
            .ok_or_else(|| FoundryError::BotNotFound(bot_id.to_string()))?;
        apply_customization(bot, patch)?;
        bot.version = bump_minor_version(&bot.version);
        bot.certification = BotCertification::Draft;
        Ok(bot)
    }

    pub fn mark_in_training(
        &mut self,
        bot_id: &str,
        trainer_bot_id: &str,
    ) -> Result<(), FoundryError> {
        let bot = self
            .bots
            .get_mut(bot_id)
            .ok_or_else(|| FoundryError::BotNotFound(bot_id.to_string()))?;
        bot.certification = BotCertification::InTraining {
            trainer_bot_id: trainer_bot_id.to_string(),
        };
        Ok(())
    }

    pub fn record_eval_candidate(
        &mut self,
        bot_id: &str,
        score_bps: u16,
        eval_run_id: &str,
        evaluator_bot_id: &str,
    ) -> Result<(), FoundryError> {
        let bot = self
            .bots
            .get_mut(bot_id)
            .ok_or_else(|| FoundryError::BotNotFound(bot_id.to_string()))?;
        bot.certification = BotCertification::EvaluatedCandidate {
            score_bps: score_bps.min(10_000),
            eval_run_id: eval_run_id.to_string(),
            evaluator_bot_id: evaluator_bot_id.to_string(),
        };
        Ok(())
    }

    /// Constitutional gate: only privileged human roles (`CHAIRMAN_CEO` / `DOMAIN_ENGINEER`)
    /// may promote an `EvaluatedCandidate` above `min_pass_bps` to `CertifiedActive`.
    pub fn certify_bot_with_signoff(
        &mut self,
        bot_id: &str,
        actor_role: RbacRole,
        min_pass_bps: u16,
        certified_at_utc: &str,
        keypair: &Ed25519Keypair,
    ) -> Result<&BotSpec, FoundryError> {
        authorize_quick_approval(actor_role)?;
        let bot = self
            .bots
            .get_mut(bot_id)
            .ok_or_else(|| FoundryError::BotNotFound(bot_id.to_string()))?;
        let (score_bps, eval_run_id) = match &bot.certification {
            BotCertification::EvaluatedCandidate {
                score_bps,
                eval_run_id,
                ..
            } => (*score_bps, eval_run_id.clone()),
            _ => return Err(FoundryError::NotEvaluatedCandidate(bot_id.to_string())),
        };
        if score_bps < min_pass_bps {
            return Err(FoundryError::ScoreBelowThreshold {
                bot_id: bot_id.to_string(),
                score_bps,
                required_bps: min_pass_bps,
            });
        }
        let msg = bot.certification_signing_bytes(
            &eval_run_id,
            score_bps,
            actor_role,
            certified_at_utc,
        );
        let sig = keypair.sign(&msg);
        bot.certification = BotCertification::CertifiedActive {
            approved_by_role: actor_role,
            score_bps,
            eval_run_id,
            signer_pubkey_b64: keypair.public_key_b64(),
            signature_ed25519_b64: b64_encode(&sig),
            certified_at_utc: certified_at_utc.to_string(),
        };
        Ok(bot)
    }

    pub fn suspend_bot(&mut self, bot_id: &str, reason: &str) -> Result<(), FoundryError> {
        let bot = self
            .bots
            .get_mut(bot_id)
            .ok_or_else(|| FoundryError::BotNotFound(bot_id.to_string()))?;
        bot.certification = BotCertification::Suspended {
            reason: reason.to_string(),
        };
        Ok(())
    }

    pub fn get(&self, bot_id: &str) -> Option<&BotSpec> {
        self.bots.get(bot_id)
    }

    pub fn get_mut(&mut self, bot_id: &str) -> Option<&mut BotSpec> {
        self.bots.get_mut(bot_id)
    }

    pub fn list(&self) -> Vec<&BotSpec> {
        self.bots.values().collect()
    }

    pub fn count_certified(&self) -> usize {
        self.bots.values().filter(|b| b.is_certified_active()).count()
    }

    pub fn lineage_chain(&self, bot_id: &str) -> Vec<String> {
        let mut chain = Vec::new();
        let mut cursor = Some(bot_id.to_string());
        let mut guard = 0usize;
        while let Some(id) = cursor {
            if guard > 64 {
                break;
            }
            guard += 1;
            let Some(bot) = self.bots.get(&id) else {
                break;
            };
            chain.push(bot.bot_id.clone());
            cursor = bot.parent_bot_id.clone();
        }
        chain.reverse();
        chain
    }
}

fn apply_customization(bot: &mut BotSpec, patch: BotCustomization) -> Result<(), FoundryError> {
    if let Some(name) = patch.display_name
        && !name.trim().is_empty()
    {
        bot.display_name = name;
    }
    if !patch.remove_skill_ids.is_empty() {
        bot.skills
            .retain(|s| !patch.remove_skill_ids.iter().any(|r| r == &s.skill_id));
    }
    for incoming in patch.add_skills {
        validate_slug(&incoming.skill_id)?;
        if let Some(existing) = bot
            .skills
            .iter_mut()
            .find(|s| s.skill_id == incoming.skill_id)
        {
            existing.proficiency_bps = incoming.proficiency_bps.min(10_000);
            existing.category = incoming.category;
        } else {
            bot.skills.push(incoming);
        }
    }
    if bot.skills.is_empty() {
        return Err(FoundryError::EmptySkills(bot.bot_id.clone()));
    }
    for directive in patch.add_directives {
        if !directive.trim().is_empty() && !bot.persona_directives.contains(&directive) {
            bot.persona_directives.push(directive);
        }
    }
    if let Some(runtime) = patch.runtime {
        bot.runtime = runtime;
    }
    if let Some(tier) = patch.model_tier {
        bot.default_model_tier = tier;
    }
    if let Some(auto) = patch.automation_tier {
        bot.automation_tier = auto;
    }
    if let Some(cls) = patch.max_data_classification {
        bot.max_data_classification = cls;
    }
    if let Some(allowlist) = patch.write_allowlist {
        bot.write_allowlist = allowlist;
    }
    if let Some(legal) = patch.named_legal_signoff_required {
        bot.named_legal_signoff_required = legal;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_worker(id: &str) -> BotSpec {
        BotSpec {
            bot_id: id.into(),
            display_name: "Global Product Scout".into(),
            version: "1.0.0".into(),
            kind: BotKind::Worker,
            domain: "commerce".into(),
            parent_bot_id: None,
            generation: 0,
            skills: vec![SkillSlot::new("market-research", "commerce", 8200)],
            persona_directives: vec!["Always verify margin after shipping".into()],
            runtime: AgentRuntimeBinding::claude_code("claude-sonnet-4.6"),
            automation_tier: AutomationTier::L1HeadlessAuto,
            default_model_tier: ModelTier::T2,
            max_data_classification: DataClassification::L2Confidential,
            write_allowlist: vec!["reports/".into()],
            named_legal_signoff_required: false,
            certification: BotCertification::Draft,
        }
    }

    #[test]
    fn create_clone_lineage_sanitize_and_customize_roundtrip() {
        let mut foundry = BotFoundry::new();
        let kp = Ed25519Keypair::from_seed([21u8; 32]);
        foundry.create_bot(seed_worker("scout-base")).unwrap();
        foundry
            .record_eval_candidate("scout-base", 8800, "eval-001", "meta-trainer")
            .unwrap();
        foundry
            .certify_bot_with_signoff(
                "scout-base",
                RbacRole::ChairmanCeo,
                8000,
                "2026-12-22T00:00:00Z",
                &kp,
            )
            .unwrap();
        assert!(foundry.get("scout-base").unwrap().verify_certification_signature());

        let fork = foundry
            .clone_bot(
                "scout-base",
                "scout-jp-outdoor",
                "Japan Outdoor Scout",
                Some(BotCustomization {
                    add_skills: vec![SkillSlot::new("rakuten-pricing", "commerce", 7600)],
                    add_directives: vec!["Target JPY retail margins >= 35%".into()],
                    ..Default::default()
                }),
            )
            .unwrap()
            .clone();

        assert_eq!(fork.parent_bot_id.as_deref(), Some("scout-base"));
        assert_eq!(fork.generation, 1);
        assert_eq!(fork.max_data_classification, DataClassification::L1BuInternal);
        assert_eq!(fork.certification, BotCertification::Draft);
        assert!(fork.has_skill("market-research"));
        assert!(fork.has_skill("rakuten-pricing"));
        assert_eq!(
            foundry.lineage_chain("scout-jp-outdoor"),
            vec!["scout-base", "scout-jp-outdoor"]
        );

        let updated = foundry
            .customize_bot(
                "scout-base",
                BotCustomization {
                    add_directives: vec!["Cross-check tariff HS code".into()],
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.version, "1.1.0");
        assert_eq!(updated.certification, BotCertification::Draft);
    }

    #[test]
    fn certification_enforces_rbac_and_eval_threshold() {
        let mut foundry = BotFoundry::new();
        let kp = Ed25519Keypair::from_seed([33u8; 32]);
        foundry.create_bot(seed_worker("analyst-01")).unwrap();

        assert_eq!(
            foundry.certify_bot_with_signoff(
                "analyst-01",
                RbacRole::ChairmanCeo,
                8000,
                "2026-12-22T00:00:00Z",
                &kp,
            ),
            Err(FoundryError::NotEvaluatedCandidate("analyst-01".into()))
        );

        foundry
            .record_eval_candidate("analyst-01", 7200, "eval-low", "meta-trainer")
            .unwrap();

        assert_eq!(
            foundry.certify_bot_with_signoff(
                "analyst-01",
                RbacRole::FieldOps,
                7000,
                "2026-12-22T00:00:00Z",
                &kp,
            ),
            Err(FoundryError::Protocol(
                ProtocolError::ForbiddenQuickApprovalRole(RbacRole::FieldOps)
            ))
        );

        assert_eq!(
            foundry.certify_bot_with_signoff(
                "analyst-01",
                RbacRole::ChairmanCeo,
                8000,
                "2026-12-22T00:00:00Z",
                &kp,
            ),
            Err(FoundryError::ScoreBelowThreshold {
                bot_id: "analyst-01".into(),
                score_bps: 7200,
                required_bps: 8000,
            })
        );
    }
}
