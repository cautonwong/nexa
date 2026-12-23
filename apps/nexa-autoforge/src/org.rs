//! Company organization structure and orchestration: units (holding/company/department/team),
//! positions (seats bound to a catalog role and duty set), reporting lines, and bot
//! assignment with certification and separation-of-duties checks.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bot_foundry::{validate_slug, BotFoundry};
use crate::catalog::{Catalog, RoleDefinition};
use crate::enterprise::{ProcessSlot, ProcessTemplate, SlotRoleKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OrgUnitKind {
    Holding,
    Company,
    Department,
    Team,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgUnit {
    pub unit_id: String,
    pub name: String,
    pub kind: OrgUnitKind,
    pub parent_unit_id: Option<String>,
    pub headcount_cap: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgPosition {
    pub position_id: String,
    pub unit_id: String,
    pub role_id: String,
    pub title: String,
    pub reports_to: Option<String>,
    pub duty_ids: Vec<String>,
    pub required_skills: Vec<String>,
    pub role_kind: SlotRoleKind,
    pub process_stage: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum OrgError {
    #[error("invalid org slug: `{0}`")]
    InvalidSlug(String),
    #[error("duplicate org unit `{0}`")]
    DuplicateUnit(String),
    #[error("duplicate position `{0}`")]
    DuplicatePosition(String),
    #[error("org unit `{0}` not found")]
    UnitNotFound(String),
    #[error("position `{0}` not found")]
    PositionNotFound(String),
    #[error("role `{0}` not found in catalog")]
    RoleNotFound(String),
    #[error("duty `{0}` not found in catalog")]
    DutyNotFound(String),
    #[error("position `{position_id}` requires skill `{skill_id}` not defined in catalog")]
    SkillNotFound { position_id: String, skill_id: String },
    #[error("org unit tree has a cycle at `{0}`")]
    UnitCycle(String),
    #[error("reporting line has a cycle at `{0}`")]
    ReportingCycle(String),
    #[error("position `{position_id}` reports to unknown position `{reports_to}`")]
    UnknownManager {
        position_id: String,
        reports_to: String,
    },
    #[error("position `{position_id}` belongs to unknown unit `{unit_id}`")]
    UnknownUnitForPosition {
        position_id: String,
        unit_id: String,
    },
    #[error("position `{position_id}` in unit `{unit_id}` exceeds headcount cap {cap}")]
    HeadcountExceeded {
        position_id: String,
        unit_id: String,
        cap: u32,
    },
    #[error("process stage `{0}` has no assigned position in org chart")]
    StageUncovered(String),
    #[error("bot `{0}` not found in foundry")]
    BotNotFound(String),
    #[error("bot `{bot_id}` cannot staff position `{position_id}`: {reason}")]
    AssignmentRejected {
        position_id: String,
        bot_id: String,
        reason: String,
    },
    #[error("SoD: bot `{bot_id}` cannot staff both `{exec_position}` and oversight position `{oversight_position}`")]
    SeparationOfDuties {
        exec_position: String,
        oversight_position: String,
        bot_id: String,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OrgChart {
    pub units: Vec<OrgUnit>,
    pub positions: Vec<OrgPosition>,
    /// position_id -> bot_id
    pub assignments: BTreeMap<String, String>,
}

impl OrgChart {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_unit(
        &mut self,
        unit_id: impl Into<String>,
        name: impl Into<String>,
        kind: OrgUnitKind,
        parent_unit_id: Option<String>,
        headcount_cap: u32,
    ) -> Result<(), OrgError> {
        let unit_id = unit_id.into();
        validate_slug(&unit_id).map_err(|_| OrgError::InvalidSlug(unit_id.clone()))?;
        if self.units.iter().any(|u| u.unit_id == unit_id) {
            return Err(OrgError::DuplicateUnit(unit_id));
        }
        self.units.push(OrgUnit {
            unit_id,
            name: name.into(),
            kind,
            parent_unit_id,
            headcount_cap,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_position(
        &mut self,
        position_id: impl Into<String>,
        unit_id: impl Into<String>,
        role_id: impl Into<String>,
        title: impl Into<String>,
        reports_to: Option<String>,
        duty_ids: Vec<String>,
        required_skills: Vec<String>,
        role_kind: SlotRoleKind,
        process_stage: Option<String>,
    ) -> Result<(), OrgError> {
        let position_id = position_id.into();
        validate_slug(&position_id).map_err(|_| OrgError::InvalidSlug(position_id.clone()))?;
        if self.positions.iter().any(|p| p.position_id == position_id) {
            return Err(OrgError::DuplicatePosition(position_id));
        }
        self.positions.push(OrgPosition {
            position_id,
            unit_id: unit_id.into(),
            role_id: role_id.into(),
            title: title.into(),
            reports_to,
            duty_ids,
            required_skills,
            role_kind,
            process_stage,
        });
        Ok(())
    }

    pub fn unit(&self, unit_id: &str) -> Option<&OrgUnit> {
        self.units.iter().find(|u| u.unit_id == unit_id)
    }

    pub fn position(&self, position_id: &str) -> Option<&OrgPosition> {
        self.positions.iter().find(|p| p.position_id == position_id)
    }

    pub fn assigned_bot(&self, position_id: &str) -> Option<&str> {
        self.assignments.get(position_id).map(String::as_str)
    }

    pub fn positions_in_unit(&self, unit_id: &str) -> Vec<&OrgPosition> {
        self.positions
            .iter()
            .filter(|p| p.unit_id == unit_id)
            .collect()
    }

    pub fn reports_of(&self, manager: &str) -> Vec<&OrgPosition> {
        self.positions
            .iter()
            .filter(|p| p.reports_to.as_deref() == Some(manager))
            .collect()
    }

    /// Validates unit tree, reporting lines, catalog references, and headcount caps.
    pub fn validate(&self, catalog: &Catalog) -> Result<(), OrgError> {
        let unit_ids: BTreeSet<String> =
            self.units.iter().map(|u| u.unit_id.clone()).collect();
        for unit in &self.units {
            if let Some(parent) = &unit.parent_unit_id {
                if !unit_ids.contains(parent) {
                    return Err(OrgError::UnitNotFound(parent.clone()));
                }
                let mut cursor = Some(parent.clone());
                let mut seen = BTreeSet::new();
                seen.insert(unit.unit_id.clone());
                while let Some(id) = cursor {
                    if id == unit.unit_id || !seen.insert(id.clone()) {
                        return Err(OrgError::UnitCycle(unit.unit_id.clone()));
                    }
                    cursor = self.unit(&id).and_then(|u| u.parent_unit_id.clone());
                }
            }
        }

        let position_ids: BTreeSet<String> =
            self.positions.iter().map(|p| p.position_id.clone()).collect();
        for pos in &self.positions {
            if !unit_ids.contains(&pos.unit_id) {
                return Err(OrgError::UnknownUnitForPosition {
                    position_id: pos.position_id.clone(),
                    unit_id: pos.unit_id.clone(),
                });
            }
            if catalog.role(&pos.role_id).is_none() {
                return Err(OrgError::RoleNotFound(pos.role_id.clone()));
            }
            for duty_id in &pos.duty_ids {
                let duty = catalog
                    .duty(duty_id)
                    .ok_or_else(|| OrgError::DutyNotFound(duty_id.clone()))?;
                for skill in &duty.required_skills {
                    if catalog.skill(skill).is_none() {
                        return Err(OrgError::SkillNotFound {
                            position_id: pos.position_id.clone(),
                            skill_id: skill.clone(),
                        });
                    }
                }
            }
            for skill in &pos.required_skills {
                if catalog.skill(skill).is_none() {
                    return Err(OrgError::SkillNotFound {
                        position_id: pos.position_id.clone(),
                        skill_id: skill.clone(),
                    });
                }
            }
            if let Some(manager) = &pos.reports_to {
                if !position_ids.contains(manager) {
                    return Err(OrgError::UnknownManager {
                        position_id: pos.position_id.clone(),
                        reports_to: manager.clone(),
                    });
                }
                let mut cursor = Some(manager.clone());
                let mut seen = BTreeSet::new();
                seen.insert(pos.position_id.clone());
                while let Some(id) = cursor {
                    if id == pos.position_id || !seen.insert(id.clone()) {
                        return Err(OrgError::ReportingCycle(pos.position_id.clone()));
                    }
                    cursor = self.position(&id).and_then(|p| p.reports_to.clone());
                }
            }
        }

        for unit in &self.units {
            let count = self
                .positions
                .iter()
                .filter(|p| p.unit_id == unit.unit_id)
                .count() as u32;
            if count > unit.headcount_cap {
                let pos = self
                    .positions
                    .iter()
                    .find(|p| p.unit_id == unit.unit_id)
                    .map(|p| p.position_id.clone())
                    .unwrap_or_default();
                return Err(OrgError::HeadcountExceeded {
                    position_id: pos,
                    unit_id: unit.unit_id.clone(),
                    cap: unit.headcount_cap,
                });
            }
        }
        Ok(())
    }

    /// Every stage gate in the process must be covered by at least one org position.
    pub fn validate_process_coverage(&self, process: &ProcessTemplate) -> Result<(), OrgError> {
        for gate in &process.stage_gates {
            let covered = self
                .positions
                .iter()
                .any(|p| p.process_stage.as_deref() == Some(gate.gate_id.as_str()));
            if !covered {
                return Err(OrgError::StageUncovered(gate.gate_id.clone()));
            }
        }
        Ok(())
    }

    /// Assigns a certified bot to a position after certification, skill, and SoD checks.
    pub fn assign(
        &mut self,
        position_id: &str,
        bot_id: &str,
        catalog: &Catalog,
        foundry: &BotFoundry,
    ) -> Result<(), OrgError> {
        let pos = self
            .position(position_id)
            .cloned()
            .ok_or_else(|| OrgError::PositionNotFound(position_id.to_string()))?;
        let _ = catalog;
        let bot = foundry
            .get(bot_id)
            .ok_or_else(|| OrgError::BotNotFound(bot_id.to_string()))?;
        if !bot.is_certified_active() {
            return Err(OrgError::AssignmentRejected {
                position_id: pos.position_id.clone(),
                bot_id: bot_id.to_string(),
                reason: "bot is not CertifiedActive".into(),
            });
        }
        for skill in &pos.required_skills {
            if !bot.has_skill(skill) {
                return Err(OrgError::AssignmentRejected {
                    position_id: pos.position_id.clone(),
                    bot_id: bot_id.to_string(),
                    reason: format!("missing required skill `{skill}`"),
                });
            }
        }
        let is_oversight = matches!(
            pos.role_kind,
            SlotRoleKind::Review | SlotRoleKind::RiskCompliance
        );
        for (other_id, other_bot) in &self.assignments {
            if other_id == position_id || other_bot != bot_id {
                continue;
            }
            let Some(other) = self.position(other_id) else {
                continue;
            };
            let other_oversight = matches!(
                other.role_kind,
                SlotRoleKind::Review | SlotRoleKind::RiskCompliance
            );
            if (pos.role_kind == SlotRoleKind::Execution && other_oversight)
                || (is_oversight && other.role_kind == SlotRoleKind::Execution)
            {
                let (exec_position, oversight_position) = if is_oversight {
                    (other.position_id.clone(), pos.position_id.clone())
                } else {
                    (pos.position_id.clone(), other.position_id.clone())
                };
                return Err(OrgError::SeparationOfDuties {
                    exec_position,
                    oversight_position,
                    bot_id: bot_id.to_string(),
                });
            }
        }
        self.assignments
            .insert(position_id.to_string(), bot_id.to_string());
        Ok(())
    }

    pub fn unassign(&mut self, position_id: &str) -> Result<Option<String>, OrgError> {
        if self.position(position_id).is_none() {
            return Err(OrgError::PositionNotFound(position_id.to_string()));
        }
        Ok(self.assignments.remove(position_id))
    }

    /// Builds a company org chart from a process template: a department per stage gate,
    /// a seat per process slot, and pre-assigns `staffing` (slot_id -> bot_id).
    pub fn from_process(
        company_id: &str,
        process: &ProcessTemplate,
        catalog: &Catalog,
        foundry: &BotFoundry,
        staffing: &BTreeMap<String, String>,
    ) -> Result<Self, OrgError> {
        let mut chart = OrgChart::new();
        chart.add_unit(
            company_id,
            &format!("{company_id} Company"),
            OrgUnitKind::Company,
            None,
            64,
        )?;
        for gate in &process.stage_gates {
            let dept_id = format!("dept-{}", gate.gate_id.to_ascii_lowercase().replace('_', "-"));
            chart.add_unit(
                &dept_id,
                &gate.label,
                OrgUnitKind::Department,
                Some(company_id.to_string()),
                32,
            )?;
        }
        let mut exec_lead: Option<String> = None;
        for slot in &process.slots {
            let dept_id = format!("dept-{}", slot.gate_id.to_ascii_lowercase().replace('_', "-"));
            let role = resolve_role(catalog, slot);
            let duty_ids = role
                .map(|r| {
                    catalog
                        .duties()
                        .iter()
                        .filter(|d| {
                            d.required_skills.iter().any(|s| {
                                slot.required_skills.contains(s)
                                    || r.baseline_skills.iter().any(|b| &b.skill_id == s)
                            })
                        })
                        .map(|d| d.duty_id.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let reports_to = if slot.role_kind == SlotRoleKind::Execution {
                let manager = exec_lead.clone();
                if exec_lead.is_none() {
                    exec_lead = Some(slot.slot_id.clone());
                }
                manager
            } else {
                exec_lead.clone()
            };
            chart.add_position(
                &slot.slot_id,
                &dept_id,
                role.map(|r| r.role_id.clone())
                    .unwrap_or_else(|| "fullstack-architect".to_string()),
                &slot.title,
                reports_to,
                duty_ids,
                slot.required_skills.clone(),
                slot.role_kind,
                Some(slot.gate_id.clone()),
            )?;
        }
        for (slot_id, bot_id) in staffing {
            chart.assign(slot_id, bot_id, catalog, foundry)?;
        }
        Ok(chart)
    }
}

fn resolve_role<'a>(catalog: &'a Catalog, slot: &ProcessSlot) -> Option<&'a RoleDefinition> {
    catalog.roles().into_iter().find(|r| {
        slot.required_skills
            .iter()
            .all(|req| r.baseline_skills.iter().any(|s| &s.skill_id == req))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot_foundry::{
        AgentRuntimeBinding, AutomationTier, BotCertification, BotKind, BotSpec,
        DataClassification, ModelTier, SkillSlot,
    };
    use crate::catalog::seed_catalog;
    use crate::ed25519_rfc8032::Ed25519Keypair;
    use crate::enterprise::{EnterpriseType, StageGateSpec, template_saas_studio};
    use crate::protocol::RbacRole;

    fn certified(foundry: &mut BotFoundry, id: &str, skills: &[&str]) {
        let kp = Ed25519Keypair::from_seed([5u8; 32]);
        foundry
            .create_bot(BotSpec {
                bot_id: id.into(),
                display_name: id.into(),
                version: "1.0.0".into(),
                kind: BotKind::Worker,
                domain: "general".into(),
                parent_bot_id: None,
                generation: 0,
                skills: skills
                    .iter()
                    .map(|s| SkillSlot::new(*s, "core", 9000))
                    .collect(),
                persona_directives: vec!["Follow contract".into()],
                runtime: AgentRuntimeBinding::claude_code("claude-sonnet-4.6"),
                automation_tier: AutomationTier::L1HeadlessAuto,
                default_model_tier: ModelTier::T2,
                max_data_classification: DataClassification::L1BuInternal,
                write_allowlist: vec!["src/".into()],
                named_legal_signoff_required: false,
                certification: BotCertification::Draft,
            })
            .unwrap();
        foundry
            .record_eval_candidate(id, 9000, "eval-seed", "meta-trainer")
            .unwrap();
        foundry
            .certify_bot_with_signoff(
                id,
                RbacRole::ChairmanCeo,
                8000,
                "2026-12-22T00:00:00Z",
                &kp,
            )
            .unwrap();
    }

    #[test]
    fn process_to_org_chart_covers_stages_and_enforces_sod() {
        let catalog = seed_catalog().unwrap();
        let mut foundry = BotFoundry::new();
        certified(
            &mut foundry,
            "builder",
            &["product-spec", "fullstack-build", "compliance-audit"],
        );
        certified(&mut foundry, "growth", &["growth-copywriting"]);
        certified(&mut foundry, "auditor", &["compliance-audit"]);

        let proc = template_saas_studio();
        let staffing = BTreeMap::from([
            ("slot-product-arch".to_string(), "builder".to_string()),
            ("slot-growth-launch".to_string(), "growth".to_string()),
            ("slot-compliance-review".to_string(), "auditor".to_string()),
        ]);
        let mut chart =
            OrgChart::from_process("alpha", &proc, &catalog, &foundry, &staffing).unwrap();
        assert!(chart.validate(&catalog).is_ok());
        assert!(chart.validate_process_coverage(&proc).is_ok());
        assert_eq!(chart.assigned_bot("slot-growth-launch"), Some("growth"));
        assert_eq!(chart.positions.len(), 3);
        assert_eq!(chart.reports_of("slot-product-arch").len(), 2);

        let err = chart.assign("slot-compliance-review", "builder", &catalog, &foundry);
        assert!(matches!(err, Err(OrgError::SeparationOfDuties { .. })));
    }

    #[test]
    fn rejects_reporting_cycle_and_uncovered_stage() {
        let catalog = seed_catalog().unwrap();
        let mut chart = OrgChart::new();
        chart
            .add_unit("co", "Co", OrgUnitKind::Company, None, 10)
            .unwrap();
        let duties = vec!["duty-build-deliver".to_string()];
        chart
            .add_position(
                "pos-a",
                "co",
                "fullstack-architect",
                "A",
                Some("pos-b".into()),
                duties.clone(),
                vec!["fullstack-build".into()],
                SlotRoleKind::Execution,
                Some("G0".into()),
            )
            .unwrap();
        chart
            .add_position(
                "pos-b",
                "co",
                "fullstack-architect",
                "B",
                Some("pos-a".into()),
                duties,
                vec!["fullstack-build".into()],
                SlotRoleKind::Execution,
                None,
            )
            .unwrap();
        assert!(matches!(
            chart.validate(&catalog),
            Err(OrgError::ReportingCycle(_))
        ));

        let proc = ProcessTemplate {
            process_id: "p".into(),
            name: "P".into(),
            version: "1.0.0".into(),
            enterprise_type: EnterpriseType::Custom("x".into()),
            family: crate::enterprise::ProcessFamily::Custom,
            stage_gates: vec![
                StageGateSpec {
                    gate_id: "G0".into(),
                    label: "G0".into(),
                    requires_human_signoff: false,
                    named_legal_signoff_required: false,
                },
                StageGateSpec {
                    gate_id: "G1".into(),
                    label: "G1".into(),
                    requires_human_signoff: false,
                    named_legal_signoff_required: false,
                },
            ],
            slots: vec![ProcessSlot {
                slot_id: "s".into(),
                title: "S".into(),
                gate_id: "G0".into(),
                role_kind: SlotRoleKind::Execution,
                required_skills: vec!["fullstack-build".into()],
                requires_edge_adapter: None,
                explore_k_candidates: 1,
            }],
            edges: vec![],
        };
        assert_eq!(
            chart.validate_process_coverage(&proc),
            Err(OrgError::StageUncovered("G1".into()))
        );
    }
}
