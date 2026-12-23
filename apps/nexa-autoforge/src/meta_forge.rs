//! Meta-Bots recursive engine:
//! - `BotDesignerMeta`: designs industry process templates & forges new Bots for capability gaps.
//! - `BotTrainerMeta`: evaluates, trains with grounded real-world/Chairman feedback, and runs
//!   cross-agent / cross-model evolutionary horse races (Arena), strictly obeying No-Self-Certification.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bot_foundry::{
    validate_slug, AgentRuntimeBinding, AutomationTier, BotCertification, BotCustomization,
    BotFoundry, BotKind, BotSpec, DataClassification, FoundryError, ModelTier, SkillSlot,
};
use crate::enterprise::{
    EnterpriseError, EnterpriseType, ProcessEdge, ProcessSlot, ProcessTemplate, SlotRoleKind,
    StageGateSpec,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FeedbackSource {
    DeterministicVerifier,
    ChairmanRejection,
    ProductionMetric,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundingFeedback {
    pub feedback_id: String,
    pub bot_id: String,
    pub source: FeedbackSource,
    pub summary: String,
    pub missing_skill: Option<String>,
    pub corrective_directive: String,
    pub severity_weight: u16,
}

impl GroundingFeedback {
    pub fn from_chairman_rejection(
        feedback_id: impl Into<String>,
        bot_id: impl Into<String>,
        summary: impl Into<String>,
        corrective_directive: impl Into<String>,
        missing_skill: Option<String>,
    ) -> Self {
        Self {
            feedback_id: feedback_id.into(),
            bot_id: bot_id.into(),
            source: FeedbackSource::ChairmanRejection,
            summary: summary.into(),
            missing_skill,
            corrective_directive: corrective_directive.into(),
            severity_weight: 100,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalCase {
    pub case_id: String,
    pub description: String,
    pub required_skill: String,
    pub min_proficiency_bps: u16,
    pub requires_legal_guard: bool,
    pub required_directive_keyword: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalSuite {
    pub suite_id: String,
    pub domain: String,
    pub pass_threshold_bps: u16,
    pub cases: Vec<EvalCase>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainingReport {
    pub eval_run_id: String,
    pub trainer_bot_id: String,
    pub target_bot_id: String,
    pub before_score_bps: u16,
    pub after_score_bps: u16,
    pub passed_cases: usize,
    pub total_cases: usize,
    pub applied_directives: Vec<String>,
    pub added_skills: Vec<String>,
    pub feedback_consumed: usize,
    pub ready_for_chairman_signoff: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ArenaPosture {
    Balanced,
    ConservativeCompliance,
    HighThroughputLowCost,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaEntry {
    pub variant_bot_id: String,
    pub posture: ArenaPosture,
    pub runtime: AgentRuntimeBinding,
    pub score_bps: u16,
    pub model_tier: ModelTier,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaResult {
    pub arena_id: String,
    pub source_bot_id: String,
    pub winner_bot_id: String,
    pub entries: Vec<ArenaEntry>,
}

#[derive(Debug, Error, PartialEq)]
pub enum MetaForgeError {
    #[error(transparent)]
    Foundry(#[from] FoundryError),
    #[error(transparent)]
    Enterprise(#[from] EnterpriseError),
    #[error("bot `{bot_id}` is not an active certified {expected:?}")]
    UnauthorizedMetaBot { bot_id: String, expected: BotKind },
    #[error("eval suite `{0}` must contain at least one deterministic case")]
    EmptyEvalSuite(String),
}

fn verify_meta_authority(
    foundry: &BotFoundry,
    bot_id: &str,
    expected: BotKind,
) -> Result<(), MetaForgeError> {
    let Some(bot) = foundry.get(bot_id) else {
        return Err(MetaForgeError::UnauthorizedMetaBot {
            bot_id: bot_id.to_string(),
            expected,
        });
    };
    if bot.kind != expected || !bot.is_certified_active() {
        return Err(MetaForgeError::UnauthorizedMetaBot {
            bot_id: bot_id.to_string(),
            expected,
        });
    }
    Ok(())
}

fn is_high_risk_domain(domain: &str, skills: &[String]) -> bool {
    let keywords = [
        "legal", "privacy", "patent", "customs", "safety", "battery", "finance", "medical",
        "compliance", "audit",
    ];
    let d_low = domain.to_ascii_lowercase();
    keywords.iter().any(|k| d_low.contains(k))
        || skills
            .iter()
            .any(|s| keywords.iter().any(|k| s.to_ascii_lowercase().contains(k)))
}

pub struct BotDesignerMeta {
    pub designer_bot_id: String,
}

impl BotDesignerMeta {
    pub fn new(designer_bot_id: impl Into<String>) -> Self {
        Self {
            designer_bot_id: designer_bot_id.into(),
        }
    }

    /// Designs a new Draft employee Bot and its starter deterministic EvalSuite for a capability gap.
    pub fn design_bot_for_gap(
        &self,
        foundry: &mut BotFoundry,
        bot_id: &str,
        display_name: &str,
        domain: &str,
        required_skills: &[String],
    ) -> Result<(BotSpec, EvalSuite), MetaForgeError> {
        verify_meta_authority(foundry, &self.designer_bot_id, BotKind::MetaDesigner)?;
        validate_slug(bot_id)?;

        let high_risk = is_high_risk_domain(domain, required_skills);
        let skills: Vec<SkillSlot> = if required_skills.is_empty() {
            vec![SkillSlot::new(format!("{domain}-core"), domain, 7200)]
        } else {
            required_skills
                .iter()
                .map(|s| SkillSlot::new(s.clone(), domain, 7400))
                .collect()
        };

        let mut directives = vec![
            format!("Domain specialist forged by {} for {domain}", self.designer_bot_id),
            "Emit structured handoff envelopes with verifiable SHA-256 artifacts".into(),
        ];
        if high_risk {
            directives.push(
                "High-risk compliance domain: produce advisory draft only; require named human signoff"
                    .into(),
            );
        }

        let runtime = if high_risk {
            AgentRuntimeBinding::gemini("gemini-2.5-pro")
        } else {
            AgentRuntimeBinding::claude_code("claude-sonnet-4.6")
        };

        let spec = BotSpec {
            bot_id: bot_id.to_string(),
            display_name: display_name.to_string(),
            version: "1.0.0".into(),
            kind: BotKind::Worker,
            domain: domain.to_string(),
            parent_bot_id: Some(self.designer_bot_id.clone()),
            generation: 1,
            skills: skills.clone(),
            persona_directives: directives,
            runtime,
            automation_tier: if high_risk {
                AutomationTier::L2ScriptEstimateHitl
            } else {
                AutomationTier::L1HeadlessAuto
            },
            default_model_tier: if high_risk { ModelTier::T3 } else { ModelTier::T2 },
            max_data_classification: DataClassification::L1BuInternal,
            write_allowlist: vec![format!("artifacts/{domain}/")],
            named_legal_signoff_required: high_risk,
            certification: BotCertification::Draft,
        };

        let created = foundry.create_bot(spec)?.clone();
        let cases: Vec<EvalCase> = skills
            .iter()
            .enumerate()
            .map(|(idx, sk)| EvalCase {
                case_id: format!("eval-{bot_id}-{:02}", idx + 1),
                description: format!("Verify proficiency in skill `{}`", sk.skill_id),
                required_skill: sk.skill_id.clone(),
                min_proficiency_bps: 8200,
                requires_legal_guard: high_risk,
                required_directive_keyword: Some("SHA-256".into()),
            })
            .collect();

        let suite = EvalSuite {
            suite_id: format!("suite-{bot_id}"),
            domain: domain.to_string(),
            pass_threshold_bps: 8000,
            cases,
        };
        Ok((created, suite))
    }

    /// Synthesizes a valid DAG ProcessTemplate for any arbitrary custom industry.
    pub fn design_process_for_mission(
        &self,
        foundry: &BotFoundry,
        process_id: &str,
        name: &str,
        enterprise_type: EnterpriseType,
        core_skill: &str,
        needs_physical_edge: Option<String>,
    ) -> Result<ProcessTemplate, MetaForgeError> {
        verify_meta_authority(foundry, &self.designer_bot_id, BotKind::MetaDesigner)?;
        validate_slug(process_id)?;

        let template = ProcessTemplate {
            process_id: process_id.to_string(),
            name: name.to_string(),
            version: "1.0.0".into(),
            enterprise_type,
            family: crate::enterprise::ProcessFamily::Custom,
            stage_gates: vec![
                StageGateSpec {
                    gate_id: "G0_CHARTER".into(),
                    label: "Mission & Budget Charter".into(),
                    requires_human_signoff: true,
                    named_legal_signoff_required: false,
                },
                StageGateSpec {
                    gate_id: "G1_EXEC".into(),
                    label: "Core Production & Delivery".into(),
                    requires_human_signoff: false,
                    named_legal_signoff_required: false,
                },
                StageGateSpec {
                    gate_id: "G2_GOVERNANCE".into(),
                    label: "Audit & Release Signoff".into(),
                    requires_human_signoff: true,
                    named_legal_signoff_required: true,
                },
            ],
            slots: vec![
                ProcessSlot {
                    slot_id: "slot-mission-exec".into(),
                    title: "Primary Domain Execution".into(),
                    gate_id: "G1_EXEC".into(),
                    role_kind: SlotRoleKind::Execution,
                    required_skills: vec![core_skill.to_string()],
                    requires_edge_adapter: needs_physical_edge,
                    explore_k_candidates: 2,
                },
                ProcessSlot {
                    slot_id: "slot-mission-audit".into(),
                    title: "Independent Risk & Quality Gate".into(),
                    gate_id: "G2_GOVERNANCE".into(),
                    role_kind: SlotRoleKind::RiskCompliance,
                    required_skills: vec!["compliance-audit".into()],
                    requires_edge_adapter: None,
                    explore_k_candidates: 1,
                },
            ],
            edges: vec![ProcessEdge {
                from_slot: "slot-mission-exec".into(),
                to_slot: "slot-mission-audit".into(),
            }],
        };
        template.validate_dag()?;
        Ok(template)
    }
}

pub struct BotTrainerMeta {
    pub trainer_bot_id: String,
}

impl BotTrainerMeta {
    pub fn new(trainer_bot_id: impl Into<String>) -> Self {
        Self {
            trainer_bot_id: trainer_bot_id.into(),
        }
    }

    pub fn evaluate_bot(bot: &BotSpec, suite: &EvalSuite) -> (u16, usize, usize) {
        if suite.cases.is_empty() {
            return (0, 0, 0);
        }
        let mut total_points: u32 = 0;
        let mut passed = 0usize;
        for case in &suite.cases {
            let prof = bot.skill_proficiency(&case.required_skill);
            let skill_ok = prof >= case.min_proficiency_bps;
            let legal_ok = !case.requires_legal_guard || bot.named_legal_signoff_required;
            let dir_ok = case.required_directive_keyword.as_ref().is_none_or(|kw| {
                let kw_low = kw.to_ascii_lowercase();
                bot.persona_directives
                    .iter()
                    .any(|d| d.to_ascii_lowercase().contains(&kw_low))
            });

            let mut case_score: u32 = 0;
            if prof > 0 {
                let scaled = (u32::from(prof) * 6000) / u32::from(case.min_proficiency_bps.max(1));
                case_score += scaled.min(6000);
            }
            if legal_ok {
                case_score += 2000;
            }
            if dir_ok {
                case_score += 2000;
            }
            total_points += case_score;
            if skill_ok && legal_ok && dir_ok {
                passed += 1;
            }
        }
        let avg = (total_points / (suite.cases.len() as u32)).min(10_000) as u16;
        (avg, passed, suite.cases.len())
    }

    /// Trains `target_bot_id` using deterministic EvalSuite gaps + grounded real-world/Chairman feedback.
    /// Strictly promotes only to `EvaluatedCandidate` — human Chairman signoff is required for `CertifiedActive`.
    pub fn train_and_evaluate(
        &self,
        foundry: &mut BotFoundry,
        target_bot_id: &str,
        suite: &EvalSuite,
        feedback: &[GroundingFeedback],
        eval_run_id: &str,
    ) -> Result<TrainingReport, MetaForgeError> {
        verify_meta_authority(foundry, &self.trainer_bot_id, BotKind::MetaTrainer)?;
        if suite.cases.is_empty() {
            return Err(MetaForgeError::EmptyEvalSuite(suite.suite_id.clone()));
        }

        let before_bot = foundry
            .get(target_bot_id)
            .cloned()
            .ok_or_else(|| FoundryError::BotNotFound(target_bot_id.to_string()))?;
        let (before_score_bps, _, _) = Self::evaluate_bot(&before_bot, suite);
        foundry.mark_in_training(target_bot_id, &self.trainer_bot_id)?;

        let mut add_skills = Vec::new();
        let mut added_skill_names = Vec::new();
        let mut add_directives = Vec::new();
        let mut force_legal_guard: Option<bool> = None;

        for case in &suite.cases {
            let current_prof = before_bot.skill_proficiency(&case.required_skill);
            if current_prof < case.min_proficiency_bps {
                let boosted = case.min_proficiency_bps.saturating_add(450).min(9600);
                add_skills.push(SkillSlot::new(
                    case.required_skill.clone(),
                    suite.domain.clone(),
                    boosted,
                ));
                added_skill_names.push(case.required_skill.clone());
            }
            if case.requires_legal_guard && !before_bot.named_legal_signoff_required {
                force_legal_guard = Some(true);
            }
            if let Some(kw) = &case.required_directive_keyword {
                let kw_low = kw.to_ascii_lowercase();
                let has_kw = before_bot
                    .persona_directives
                    .iter()
                    .any(|d| d.to_ascii_lowercase().contains(&kw_low));
                if !has_kw {
                    add_directives.push(format!("Enforce rubric requirement: {kw}"));
                }
            }
        }

        let relevant_fb: Vec<&GroundingFeedback> = feedback
            .iter()
            .filter(|f| f.bot_id == target_bot_id)
            .collect();
        for fb in &relevant_fb {
            if !fb.corrective_directive.trim().is_empty() {
                add_directives.push(format!(
                    "[Grounded {:?}] {}",
                    fb.source, fb.corrective_directive
                ));
            }
            if let Some(sk) = &fb.missing_skill {
                add_skills.push(SkillSlot::new(sk.clone(), suite.domain.clone(), 8800));
                if !added_skill_names.contains(sk) {
                    added_skill_names.push(sk.clone());
                }
            }
        }

        if !add_skills.is_empty() || !add_directives.is_empty() || force_legal_guard.is_some() {
            foundry.customize_bot(
                target_bot_id,
                BotCustomization {
                    add_skills,
                    add_directives: add_directives.clone(),
                    named_legal_signoff_required: force_legal_guard,
                    ..Default::default()
                },
            )?;
        }

        let after_bot = foundry
            .get(target_bot_id)
            .cloned()
            .ok_or_else(|| FoundryError::BotNotFound(target_bot_id.to_string()))?;
        let (after_score_bps, passed_cases, total_cases) = Self::evaluate_bot(&after_bot, suite);
        foundry.record_eval_candidate(
            target_bot_id,
            after_score_bps,
            eval_run_id,
            &self.trainer_bot_id,
        )?;

        Ok(TrainingReport {
            eval_run_id: eval_run_id.to_string(),
            trainer_bot_id: self.trainer_bot_id.clone(),
            target_bot_id: target_bot_id.to_string(),
            before_score_bps,
            after_score_bps,
            passed_cases,
            total_cases,
            applied_directives: add_directives,
            added_skills: added_skill_names,
            feedback_consumed: relevant_fb.len(),
            ready_for_chairman_signoff: after_score_bps >= suite.pass_threshold_bps,
        })
    }

    /// Clones 3 competing variants across distinct Agent/Model backends (Claude / Gemini / Grok or Pi),
    /// trains and scores them against `suite`, and nominates the winner for Chairman review.
    pub fn run_evolutionary_arena(
        &self,
        foundry: &mut BotFoundry,
        source_bot_id: &str,
        suite: &EvalSuite,
        feedback: &[GroundingFeedback],
        arena_id: &str,
    ) -> Result<ArenaResult, MetaForgeError> {
        verify_meta_authority(foundry, &self.trainer_bot_id, BotKind::MetaTrainer)?;
        let postures = [
            (
                "claude",
                ArenaPosture::Balanced,
                ModelTier::T2,
                AgentRuntimeBinding::claude_code("claude-sonnet-4.6"),
                "Balance speed, cost, and deterministic rubric accuracy",
            ),
            (
                "gemini",
                ArenaPosture::ConservativeCompliance,
                ModelTier::T3,
                AgentRuntimeBinding::gemini("gemini-2.5-pro"),
                "Prioritize strict compliance, audit trails, and zero regressions",
            ),
            (
                "grok",
                ArenaPosture::HighThroughputLowCost,
                ModelTier::T1,
                AgentRuntimeBinding::grok("grok-3-mini"),
                "Optimize low token cost and fast parallel iteration",
            ),
        ];

        let mut entries = Vec::with_capacity(postures.len());
        for (suffix, posture, tier, runtime, directive) in postures {
            let var_id = format!("{source_bot_id}-{arena_id}-{suffix}");
            let var_name = format!("{source_bot_id} [{:?} · {}]", posture, runtime.driver.short_badge());
            foundry.clone_bot(
                source_bot_id,
                &var_id,
                &var_name,
                Some(BotCustomization {
                    runtime: Some(runtime.clone()),
                    model_tier: Some(tier),
                    add_directives: vec![directive.to_string()],
                    ..Default::default()
                }),
            )?;
            let mapped_fb: Vec<GroundingFeedback> = feedback
                .iter()
                .filter(|f| f.bot_id == source_bot_id)
                .map(|f| {
                    let mut c = f.clone();
                    c.bot_id = var_id.clone();
                    c
                })
                .collect();
            let report = self.train_and_evaluate(
                foundry,
                &var_id,
                suite,
                &mapped_fb,
                &format!("eval-{arena_id}-{suffix}"),
            )?;
            entries.push(ArenaEntry {
                variant_bot_id: var_id,
                posture,
                runtime,
                score_bps: report.after_score_bps,
                model_tier: tier,
            });
        }

        entries.sort_by(|a, b| {
            b.score_bps
                .cmp(&a.score_bps)
                .then_with(|| a.variant_bot_id.cmp(&b.variant_bot_id))
        });
        let winner_bot_id = entries
            .first()
            .map(|e| e.variant_bot_id.clone())
            .unwrap_or_else(|| source_bot_id.to_string());

        Ok(ArenaResult {
            arena_id: arena_id.to_string(),
            source_bot_id: source_bot_id.to_string(),
            winner_bot_id,
            entries,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot_foundry::AgentDriver;
    use crate::ed25519_rfc8032::Ed25519Keypair;
    use crate::protocol::RbacRole;

    fn bootstrap_meta_foundry() -> (BotFoundry, Ed25519Keypair) {
        let mut f = BotFoundry::new();
        let kp = Ed25519Keypair::from_seed([77u8; 32]);
        for (id, kind, skill, rt) in [
            (
                "meta-org-designer",
                BotKind::MetaDesigner,
                "org-architecture",
                AgentRuntimeBinding::claude_code("claude-opus-4.6"),
            ),
            (
                "meta-bot-trainer",
                BotKind::MetaTrainer,
                "eval-coaching",
                AgentRuntimeBinding::gemini("gemini-2.5-pro"),
            ),
        ] {
            f.create_bot(BotSpec {
                bot_id: id.into(),
                display_name: id.into(),
                version: "1.0.0".into(),
                kind,
                domain: "meta".into(),
                parent_bot_id: None,
                generation: 0,
                skills: vec![SkillSlot::new(skill, "meta", 9500)],
                persona_directives: vec!["Obey AutoForge constitution".into()],
                runtime: rt.clone(),
                automation_tier: AutomationTier::L1HeadlessAuto,
                default_model_tier: ModelTier::T3,
                max_data_classification: DataClassification::L1BuInternal,
                write_allowlist: vec!["foundry/".into()],
                named_legal_signoff_required: false,
                certification: BotCertification::Draft,
            })
            .unwrap();
            f.record_eval_candidate(id, 9600, "eval-bootstrap", "chairman-seed")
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
        (f, kp)
    }

    #[test]
    fn meta_designer_and_trainer_forge_train_cross_agent_arena_and_never_self_certify() {
        let (mut f, kp) = bootstrap_meta_foundry();
        let designer = BotDesignerMeta::new("meta-org-designer");
        let trainer = BotTrainerMeta::new("meta-bot-trainer");

        let (forged, suite) = designer
            .design_bot_for_gap(
                &mut f,
                "de-lucid-compliance",
                "Germany LUCID Packaging Specialist",
                "eu-legal-compliance",
                &["lucid-filing".into(), "compliance-audit".into()],
            )
            .unwrap();
        assert!(forged.named_legal_signoff_required);
        assert_eq!(forged.runtime.driver, AgentDriver::Gemini);
        assert_eq!(forged.certification, BotCertification::Draft);

        let fb = vec![GroundingFeedback::from_chairman_rejection(
            "fb-chair-01",
            "de-lucid-compliance",
            "Missing EPR registration number cross-check",
            "Always attach EPR registry verification receipt",
            Some("epr-verification".into()),
        )];
        let report = trainer
            .train_and_evaluate(&mut f, "de-lucid-compliance", &suite, &fb, "eval-run-01")
            .unwrap();
        assert!(report.after_score_bps > report.before_score_bps);
        assert!(report.ready_for_chairman_signoff);
        assert_eq!(report.feedback_consumed, 1);

        let trained = f.get("de-lucid-compliance").unwrap();
        assert!(!trained.is_certified_active());
        assert!(trained.has_skill("epr-verification"));
        assert!(matches!(
            trained.certification,
            BotCertification::EvaluatedCandidate { .. }
        ));

        f.certify_bot_with_signoff(
            "de-lucid-compliance",
            RbacRole::ChairmanCeo,
            8000,
            "2026-12-22T01:00:00Z",
            &kp,
        )
        .unwrap();
        assert!(f
            .get("de-lucid-compliance")
            .unwrap()
            .verify_certification_signature());

        let arena = trainer
            .run_evolutionary_arena(&mut f, "de-lucid-compliance", &suite, &[], "r1")
            .unwrap();
        assert_eq!(arena.entries.len(), 3);
        let drivers: Vec<AgentDriver> = arena.entries.iter().map(|e| e.runtime.driver.clone()).collect();
        assert!(drivers.contains(&AgentDriver::ClaudeCode));
        assert!(drivers.contains(&AgentDriver::Gemini));
        assert!(drivers.contains(&AgentDriver::Grok));
        assert!(!f.get(&arena.winner_bot_id).unwrap().is_certified_active());
    }

    #[test]
    fn meta_designer_synthesizes_valid_custom_enterprise_process() {
        let (f, _) = bootstrap_meta_foundry();
        let designer = BotDesignerMeta::new("meta-org-designer");
        let proc = designer
            .design_process_for_mission(
                &f,
                "proc-ai-podcast-studio",
                "AI Media & Podcast Studio",
                EnterpriseType::MediaPublisher,
                "audio-script-production",
                None,
            )
            .unwrap();
        assert_eq!(proc.stage_gates.len(), 3);
        assert!(proc.validate_dag().is_ok());
    }
}
