//! Pure, GPU-free view model for the bespoke AutoForge Orca x n8n cockpit.
//! Builds row lists for the left org/company tree, center 5-tab workbench,
//! and right contextual inspector directly from `AutoForgeWorkspace`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::bot_foundry::{BotCertification, BotKind};
use crate::edge::EdgeEvidenceStatus;
use crate::event_stream::StreamEvent;
use crate::org::{OrgChart, OrgUnit, OrgUnitKind};
use crate::protocol::ControlPlaneEventKind;
use crate::workspace::AutoForgeWorkspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CockpitTab {
    CommandDeck,
    Organization,
    BotFoundry,
    Connectors,
    ConfigStudio,
    EventStream,
    AlertsAndEdge,
}

impl CockpitTab {
    pub const ALL: [Self; 7] = [
        Self::CommandDeck,
        Self::Organization,
        Self::BotFoundry,
        Self::Connectors,
        Self::ConfigStudio,
        Self::EventStream,
        Self::AlertsAndEdge,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::CommandDeck => "Command Deck",
            Self::Organization => "Organization",
            Self::BotFoundry => "Bot Foundry",
            Self::Connectors => "Connectors",
            Self::ConfigStudio => "Config Studio",
            Self::EventStream => "Event Stream",
            Self::AlertsAndEdge => "Alerts & Edge",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgTreeRow {
    pub unit_id: String,
    pub depth: u8,
    pub label: String,
    pub badge: String,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorRow {
    pub connector_id: String,
    pub name: String,
    pub kind: String,
    pub direction: String,
    pub endpoint: String,
    pub enabled: bool,
    pub feeds_position: Option<String>,
    pub credential_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRow {
    pub seq: u64,
    pub event_id: String,
    pub source: String,
    pub kind: String,
    pub occurred_at: String,
    pub route: String,
    pub hash_short: String,
    pub payload_preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionRow {
    pub position_id: String,
    pub title: String,
    pub unit_name: String,
    pub role_id: String,
    pub assigned_bot: Option<String>,
    pub driver_badge: Option<String>,
    pub duties: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotRow {
    pub bot_id: String,
    pub display_name: String,
    pub kind: String,
    pub domain: String,
    pub version: String,
    pub generation: u32,
    pub parent_bot_id: Option<String>,
    pub driver_badge: String,
    pub model: String,
    pub endpoint: String,
    pub classification: String,
    pub write_scope: String,
    pub cert_badge: String,
    pub certified: bool,
    pub legal_guard: bool,
    pub skills_summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertRow {
    pub event_id: String,
    pub gate_id: String,
    pub kind: String,
    pub title: String,
    pub timestamp_utc: String,
    pub is_p0: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeEvidenceRow {
    pub evidence_id: String,
    pub adapter_id: String,
    pub enterprise_id: String,
    pub summary: String,
    pub status: String,
    pub sig_verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectorPanelData {
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub badge_tone: String,
    pub fields: Vec<(String, String)>,
    pub recent_logs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CockpitKpis {
    pub companies: usize,
    pub departments: usize,
    pub positions: usize,
    pub staffed: usize,
    pub bots_certified: usize,
    pub bots_total: usize,
    pub connectors_enabled: usize,
    pub connectors_total: usize,
    pub events: usize,
    pub chain_valid: bool,
    pub alerts: usize,
    pub kill_switch_active: bool,
}

pub struct CockpitView {
    pub active_company: String,
    pub active_company_name: String,
    pub company_options: Vec<String>,
    pub state_path_label: String,
    pub tab: CockpitTab,
    pub selected_idx: usize,
    pub kpis: CockpitKpis,
    pub org_tree: Vec<OrgTreeRow>,
    pub positions: Vec<PositionRow>,
    pub bots: Vec<BotRow>,
    pub connectors: Vec<ConnectorRow>,
    pub events: Vec<EventRow>,
    pub alerts: Vec<AlertRow>,
    pub edge_evidences: Vec<EdgeEvidenceRow>,
    pub inspector: InspectorPanelData,
}

pub fn unit_depth(chart: &OrgChart, unit: &OrgUnit) -> u8 {
    let mut depth = 0u8;
    let mut cursor = unit.parent_unit_id.clone();
    let mut guard = 0;
    while let Some(parent_id) = cursor {
        guard += 1;
        if guard > 32 {
            break;
        }
        depth += 1;
        cursor = chart.unit(&parent_id).and_then(|u| u.parent_unit_id.clone());
    }
    depth
}

/// Builds a true DFS pre-order org tree so child teams always sit directly under their parent.
pub fn build_org_tree(chart: &OrgChart) -> Vec<OrgTreeRow> {
    fn push_unit(
        chart: &OrgChart,
        unit: &OrgUnit,
        depth: u8,
        visited: &mut BTreeSet<String>,
        out: &mut Vec<OrgTreeRow>,
    ) {
        if !visited.insert(unit.unit_id.clone()) {
            return;
        }
        let seats = chart.positions_in_unit(&unit.unit_id);
        let staffed = seats
            .iter()
            .filter(|p| chart.assigned_bot(&p.position_id).is_some())
            .count();
        let badge = match unit.kind {
            OrgUnitKind::Holding | OrgUnitKind::Company => {
                format!("{}/{} seats", staffed, seats.len())
            }
            OrgUnitKind::Department | OrgUnitKind::Team => format!("{}/{}", staffed, seats.len()),
        };
        out.push(OrgTreeRow {
            unit_id: unit.unit_id.clone(),
            depth: depth.min(4),
            label: unit.name.clone(),
            badge,
            muted: unit.kind != OrgUnitKind::Company,
        });
        let mut children: Vec<&OrgUnit> = chart
            .units
            .iter()
            .filter(|u| u.parent_unit_id.as_deref() == Some(unit.unit_id.as_str()))
            .collect();
        children.sort_by(|a, b| a.unit_id.cmp(&b.unit_id));
        for child in children {
            push_unit(chart, child, depth.saturating_add(1), visited, out);
        }
    }

    let mut roots: Vec<&OrgUnit> = chart
        .units
        .iter()
        .filter(|u| {
            u.parent_unit_id
                .as_deref()
                .and_then(|pid| chart.unit(pid))
                .is_none()
        })
        .collect();
    roots.sort_by(|a, b| a.unit_id.cmp(&b.unit_id));

    let mut visited = BTreeSet::new();
    let mut out = Vec::new();
    for root in roots {
        push_unit(chart, root, 0, &mut visited, &mut out);
    }
    for unit in &chart.units {
        if !visited.contains(&unit.unit_id) {
            push_unit(chart, unit, 0, &mut visited, &mut out);
        }
    }
    out
}

pub fn event_route_label(ev: &StreamEvent) -> String {
    match &ev.routing {
        crate::event_stream::EventRouting::Unrouted => "unrouted".into(),
        crate::event_stream::EventRouting::Routed { position_id } => format!("→ {position_id}"),
        crate::event_stream::EventRouting::Ignored { reason } => format!("ignored: {reason}"),
        crate::event_stream::EventRouting::Failed { reason } => format!("failed: {reason}"),
    }
}

pub fn event_row(ev: &StreamEvent) -> EventRow {
    let payload_str = serde_json::to_string(&ev.payload).unwrap_or_else(|_| "{}".into());
    let payload_preview: String = payload_str.chars().take(120).collect();
    EventRow {
        seq: ev.seq,
        event_id: ev.event_id.clone(),
        source: ev.source.label(),
        kind: ev.kind.label(),
        occurred_at: ev.occurred_at.clone(),
        route: event_route_label(ev),
        hash_short: ev.entry_hash.chars().take(10).collect(),
        payload_preview,
    }
}

pub fn build_cockpit(
    ws: &AutoForgeWorkspace,
    company: Option<&str>,
    tab: CockpitTab,
    selected_idx: usize,
) -> CockpitView {
    let company_options: Vec<String> = ws
        .state
        .enterprises
        .iter()
        .map(|e| e.enterprise_id.clone())
        .collect();
    let active_company = company
        .map(str::to_string)
        .filter(|c| company_options.contains(c))
        .or_else(|| ws.active_enterprise().map(|e| e.enterprise_id.clone()))
        .or_else(|| company_options.first().cloned())
        .unwrap_or_default();
    let active_ent = ws
        .state
        .enterprises
        .iter()
        .find(|e| e.enterprise_id == active_company);
    let active_company_name = active_ent
        .map(|e| e.name.clone())
        .unwrap_or_else(|| active_company.clone());
    let kill_switch_active = active_ent
        .map(|e| e.governance.kill_switch_active)
        .unwrap_or(false);

    let chart = ws.state.org_charts.get(&active_company);
    let org_tree = chart.map(build_org_tree).unwrap_or_default();
    let positions: Vec<PositionRow> = chart
        .map(|c| {
            c.positions
                .iter()
                .map(|p| {
                    let assigned_bot = c.assigned_bot(&p.position_id).map(str::to_string);
                    let driver_badge = assigned_bot
                        .as_deref()
                        .and_then(|id| ws.state.foundry.get(id))
                        .map(|b| b.runtime.driver.short_badge().to_string());
                    PositionRow {
                        position_id: p.position_id.clone(),
                        title: p.title.clone(),
                        unit_name: c
                            .unit(&p.unit_id)
                            .map(|u| u.name.clone())
                            .unwrap_or_else(|| p.unit_id.clone()),
                        role_id: p.role_id.clone(),
                        assigned_bot,
                        driver_badge,
                        duties: p.duty_ids.len(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let bots: Vec<BotRow> = ws
        .state
        .foundry
        .list()
        .into_iter()
        .map(|b| BotRow {
            bot_id: b.bot_id.clone(),
            display_name: b.display_name.clone(),
            kind: match b.kind {
                BotKind::Worker => "WORKER",
                BotKind::MetaDesigner => "META_DESIGNER",
                BotKind::MetaTrainer => "META_TRAINER",
            }
            .into(),
            domain: b.domain.clone(),
            version: b.version.clone(),
            generation: b.generation,
            parent_bot_id: b.parent_bot_id.clone(),
            driver_badge: b.runtime.driver.short_badge().into(),
            model: b.runtime.model.clone(),
            endpoint: format!("{:?}", b.runtime.endpoint),
            classification: format!("{:?}", b.max_data_classification),
            write_scope: if b.write_allowlist.is_empty() {
                "read-only".into()
            } else {
                b.write_allowlist.join(", ")
            },
            cert_badge: cert_label(&b.certification),
            certified: matches!(b.certification, BotCertification::CertifiedActive { .. }),
            legal_guard: b.named_legal_signoff_required,
            skills_summary: b
                .skills
                .iter()
                .map(|s| format!("{}({:.0}%)", s.skill_id, f64::from(s.proficiency_bps) / 100.0))
                .collect::<Vec<_>>()
                .join(", "),
        })
        .collect();

    let connectors: Vec<ConnectorRow> = ws
        .state
        .connectors
        .list()
        .iter()
        .map(|c| ConnectorRow {
            connector_id: c.connector_id.clone(),
            name: c.name.clone(),
            kind: c.kind.label().to_string(),
            direction: format!("{:?}", c.direction),
            endpoint: c.endpoint.clone(),
            enabled: c.enabled,
            feeds_position: c.feeds_position.clone(),
            credential_ref: c.credential_ref.clone(),
        })
        .collect();

    let events: Vec<EventRow> = ws
        .state
        .stream
        .events()
        .iter()
        .rev()
        .take(200)
        .map(event_row)
        .collect();

    let alerts: Vec<AlertRow> = ws
        .notifier
        .pending_events()
        .iter()
        .map(|ev| AlertRow {
            event_id: ev.event_id.clone(),
            gate_id: ev.gate_id.clone(),
            kind: format!("{:?}", ev.kind),
            title: ev.title.clone(),
            timestamp_utc: ev.timestamp_utc.clone(),
            is_p0: ev.kind == ControlPlaneEventKind::P0SecurityAlert,
        })
        .collect();

    let edge_evidences: Vec<EdgeEvidenceRow> = ws
        .state
        .edge_evidences
        .iter()
        .rev()
        .take(20)
        .map(|e| EdgeEvidenceRow {
            evidence_id: e.evidence_id.clone(),
            adapter_id: e.adapter_id.clone(),
            enterprise_id: e.enterprise_id.clone(),
            summary: e.summary.clone(),
            status: match e.status {
                EdgeEvidenceStatus::Verified => "VERIFIED",
                EdgeEvidenceStatus::Failed => "FAILED",
            }
            .into(),
            sig_verified: e.verify_signature(),
        })
        .collect();

    let company_count = ws.state.enterprises.len();
    let department_count = ws
        .state
        .org_charts
        .values()
        .flat_map(|c| c.units.iter())
        .filter(|u| u.kind == OrgUnitKind::Department)
        .count();
    let total_positions = ws
        .state
        .org_charts
        .values()
        .map(|c| c.positions.len())
        .sum::<usize>();
    let staffed = ws
        .state
        .org_charts
        .values()
        .map(|c| c.assignments.len())
        .sum::<usize>();
    let bots_certified = ws.state.foundry.count_certified();
    let bots_total = bots.len();
    let state_path_label = ws
        .state_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "ephemeral (memory-only)".into());

    let recent_logs: Vec<String> = ws.logs.iter().rev().take(6).cloned().collect();
    let inspector = build_inspector(
        tab,
        selected_idx,
        &positions,
        &bots,
        &connectors,
        &events,
        &alerts,
        &edge_evidences,
        &active_company_name,
        recent_logs,
    );

    CockpitView {
        active_company,
        active_company_name,
        company_options,
        state_path_label,
        tab,
        selected_idx,
        kpis: CockpitKpis {
            companies: company_count,
            departments: department_count,
            positions: total_positions,
            staffed,
            bots_certified,
            bots_total,
            connectors_enabled: connectors.iter().filter(|c| c.enabled).count(),
            connectors_total: connectors.len(),
            events: ws.state.stream.events().len(),
            chain_valid: ws.state.stream.verify_chain().is_ok(),
            alerts: alerts.len(),
            kill_switch_active,
        },
        org_tree,
        positions,
        bots,
        connectors,
        events,
        alerts,
        edge_evidences,
        inspector,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_inspector(
    tab: CockpitTab,
    selected_idx: usize,
    positions: &[PositionRow],
    bots: &[BotRow],
    connectors: &[ConnectorRow],
    events: &[EventRow],
    alerts: &[AlertRow],
    edge_evidences: &[EdgeEvidenceRow],
    company_name: &str,
    recent_logs: Vec<String>,
) -> InspectorPanelData {
    match tab {
        CockpitTab::CommandDeck | CockpitTab::Organization | CockpitTab::ConfigStudio => {
            if let Some(pos) = positions.get(selected_idx).or_else(|| positions.first()) {
                let mut fields = vec![
                    ("Position ID".into(), pos.position_id.clone()),
                    ("Unit".into(), pos.unit_name.clone()),
                    ("Role Contract".into(), pos.role_id.clone()),
                    ("Duties".into(), pos.duties.to_string()),
                    (
                        "Assigned Bot".into(),
                        pos.assigned_bot
                            .clone()
                            .unwrap_or_else(|| "UNSTAFFED".into()),
                    ),
                ];
                if let Some(bot_id) = &pos.assigned_bot
                    && let Some(bot) = bots.iter().find(|b| &b.bot_id == bot_id)
                {
                    fields.push(("Runtime".into(), format!("{} / {}", bot.driver_badge, bot.model)));
                    fields.push(("Endpoint".into(), bot.endpoint.clone()));
                    fields.push(("Classification".into(), bot.classification.clone()));
                    fields.push(("Write Scope".into(), bot.write_scope.clone()));
                    fields.push(("Certification".into(), bot.cert_badge.clone()));
                }
                InspectorPanelData {
                    title: pos.title.clone(),
                    subtitle: format!("{company_name} · Role Containment Contract"),
                    badge: pos
                        .driver_badge
                        .clone()
                        .unwrap_or_else(|| "OPEN SEAT".into()),
                    badge_tone: if pos.assigned_bot.is_some() { "ok" } else { "warn" }.into(),
                    fields,
                    recent_logs,
                }
            } else {
                empty_inspector(company_name, "No positions in active company", recent_logs)
            }
        }
        CockpitTab::BotFoundry => {
            if let Some(bot) = bots.get(selected_idx).or_else(|| bots.first()) {
                InspectorPanelData {
                    title: bot.display_name.clone(),
                    subtitle: format!("{} · v{} · gen {}", bot.bot_id, bot.version, bot.generation),
                    badge: bot.cert_badge.clone(),
                    badge_tone: if bot.certified { "ok" } else { "warn" }.into(),
                    fields: vec![
                        ("Kind".into(), bot.kind.clone()),
                        ("Domain".into(), bot.domain.clone()),
                        ("Parent Lineage".into(), bot.parent_bot_id.clone().unwrap_or_else(|| "root".into())),
                        ("Runtime".into(), format!("{} ({})", bot.driver_badge, bot.model)),
                        ("Endpoint Policy".into(), bot.endpoint.clone()),
                        ("Data Class".into(), bot.classification.clone()),
                        ("Write Allowlist".into(), bot.write_scope.clone()),
                        ("Legal Guard".into(), if bot.legal_guard { "REQUIRED" } else { "standard" }.into()),
                        ("Skills".into(), bot.skills_summary.clone()),
                    ],
                    recent_logs,
                }
            } else {
                empty_inspector(company_name, "Bot Foundry is empty", recent_logs)
            }
        }
        CockpitTab::Connectors => {
            if let Some(c) = connectors.get(selected_idx).or_else(|| connectors.first()) {
                InspectorPanelData {
                    title: c.name.clone(),
                    subtitle: format!("{} · {}", c.connector_id, c.kind),
                    badge: if c.enabled { "ENABLED" } else { "DISABLED" }.into(),
                    badge_tone: if c.enabled { "ok" } else { "warn" }.into(),
                    fields: vec![
                        ("Direction".into(), c.direction.clone()),
                        ("Endpoint".into(), c.endpoint.clone()),
                        (
                            "Feeds Position".into(),
                            c.feeds_position.clone().unwrap_or_else(|| "none".into()),
                        ),
                        (
                            "Credential Ref".into(),
                            c.credential_ref.clone().unwrap_or_else(|| "none (local)".into()),
                        ),
                    ],
                    recent_logs,
                }
            } else {
                empty_inspector(company_name, "No connectors configured", recent_logs)
            }
        }
        CockpitTab::EventStream => {
            if let Some(ev) = events.get(selected_idx).or_else(|| events.first()) {
                InspectorPanelData {
                    title: format!("#{:03} {}", ev.seq, ev.kind),
                    subtitle: ev.event_id.clone(),
                    badge: ev.route.clone(),
                    badge_tone: "neutral".into(),
                    fields: vec![
                        ("Source".into(), ev.source.clone()),
                        ("Occurred At".into(), ev.occurred_at.clone()),
                        ("Hash Prefix".into(), ev.hash_short.clone()),
                        ("Payload".into(), ev.payload_preview.clone()),
                    ],
                    recent_logs,
                }
            } else {
                empty_inspector(company_name, "Event stream is empty", recent_logs)
            }
        }
        CockpitTab::AlertsAndEdge => {
            if let Some(al) = alerts.get(selected_idx).or_else(|| alerts.first()) {
                InspectorPanelData {
                    title: al.title.clone(),
                    subtitle: format!("{} · {}", al.event_id, al.gate_id),
                    badge: if al.is_p0 { "P0 CRITICAL" } else { "SIGNOFF" }.into(),
                    badge_tone: if al.is_p0 { "danger" } else { "warn" }.into(),
                    fields: vec![
                        ("Alert Kind".into(), al.kind.clone()),
                        ("Gate".into(), al.gate_id.clone()),
                        ("Timestamp".into(), al.timestamp_utc.clone()),
                        ("Edge Evidences".into(), edge_evidences.len().to_string()),
                    ],
                    recent_logs,
                }
            } else if let Some(ev) = edge_evidences.first() {
                InspectorPanelData {
                    title: ev.evidence_id.clone(),
                    subtitle: format!("{} · {}", ev.adapter_id, ev.enterprise_id),
                    badge: ev.status.clone(),
                    badge_tone: if ev.sig_verified { "ok" } else { "danger" }.into(),
                    fields: vec![
                        ("Summary".into(), ev.summary.clone()),
                        ("Ed25519 Verify".into(), if ev.sig_verified { "VALID" } else { "INVALID" }.into()),
                    ],
                    recent_logs,
                }
            } else {
                empty_inspector(company_name, "All alerts cleared · Edge idle", recent_logs)
            }
        }
    }
}

fn empty_inspector(title: &str, subtitle: &str, recent_logs: Vec<String>) -> InspectorPanelData {
    InspectorPanelData {
        title: title.into(),
        subtitle: subtitle.into(),
        badge: "READY".into(),
        badge_tone: "neutral".into(),
        fields: vec![],
        recent_logs,
    }
}

/// Short human-readable line for a bot's certification state, used in the inspector.
pub fn cert_label(cert: &BotCertification) -> String {
    match cert {
        BotCertification::Draft => "DRAFT".into(),
        BotCertification::InTraining { .. } => "IN_TRAINING".into(),
        BotCertification::EvaluatedCandidate { score_bps, .. } => {
            format!("CANDIDATE {:.1}%", f64::from(*score_bps) / 100.0)
        }
        BotCertification::CertifiedActive { score_bps, .. } => {
            format!("CERTIFIED {:.1}%", f64::from(*score_bps) / 100.0)
        }
        BotCertification::Suspended { reason } => format!("SUSPENDED ({reason})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::DEFAULT_TIMESTAMP;
    use std::fs;

    fn seeded_workspace() -> AutoForgeWorkspace {
        let tmp = std::env::temp_dir().join("nexa-autoforge-cockpit-vm-test.json");
        let _ = fs::remove_file(&tmp);
        let ws =
            AutoForgeWorkspace::open_or_seed("http://127.0.0.1:8080", Some(tmp.clone())).unwrap();
        let _ = fs::remove_file(&tmp);
        ws
    }

    #[test]
    fn cockpit_view_model_surfaces_all_five_tabs_and_inspector() {
        let ws = seeded_workspace();
        let vm = build_cockpit(&ws, Some("nordic-dtc-brand"), CockpitTab::BotFoundry, 0);
        assert_eq!(vm.active_company, "nordic-dtc-brand");
        assert!(vm.company_options.len() >= 3);
        assert!(!vm.org_tree.is_empty());
        assert!(!vm.bots.is_empty());
        assert!(vm.connectors.len() >= 2);
        assert!(!vm.events.is_empty());
        assert!(!vm.alerts.is_empty());
        assert!(vm.kpis.chain_valid);
        assert!(!vm.inspector.fields.is_empty());
        assert!(vm.positions.iter().any(|p| p.position_id == "slot-merch-scout"));
    }

    #[test]
    fn cockpit_rows_track_router_and_event_tail() {
        let mut ws = seeded_workspace();
        let before = ws.state.stream.events().len();
        let ev = ws
            .ingest_external_event(
                crate::event_stream::StreamSource::Connector("inbox".into()),
                crate::event_stream::InboundEvent {
                    event_id: None,
                    kind: "mail.received".into(),
                    occurred_at: Some(DEFAULT_TIMESTAMP.into()),
                    actor: Some("cam".into()),
                    subject: crate::event_stream::EventSubject {
                        position_id: Some("slot-merch-scout".into()),
                        ..Default::default()
                    },
                    payload: serde_json::json!({"from":"x"}),
                    idempotency_key: Some("vm-1".into()),
                },
                DEFAULT_TIMESTAMP,
            )
            .unwrap()
            .expect("accepted");
        let vm = build_cockpit(&ws, None, CockpitTab::EventStream, 0);
        assert_eq!(vm.events.len(), before + 1);
        let row = vm
            .events
            .iter()
            .find(|r| r.event_id == ev.event_id)
            .expect("event row present");
        assert_eq!(row.route, "→ slot-merch-scout");
        assert_eq!(row.kind, "mail.received");
        assert_eq!(row.source, "connector:inbox");
    }

    #[test]
    fn build_org_tree_uses_dfs_so_children_stay_under_their_parent() {
        let chart = OrgChart {
            units: vec![
                OrgUnit { unit_id: "co".into(), name: "Acme".into(), kind: OrgUnitKind::Company, parent_unit_id: None, headcount_cap: 16 },
                OrgUnit { unit_id: "dept-a".into(), name: "Dept A".into(), kind: OrgUnitKind::Department, parent_unit_id: Some("co".into()), headcount_cap: 8 },
                OrgUnit { unit_id: "dept-b".into(), name: "Dept B".into(), kind: OrgUnitKind::Department, parent_unit_id: Some("co".into()), headcount_cap: 8 },
                OrgUnit { unit_id: "team-a1".into(), name: "Team A1".into(), kind: OrgUnitKind::Team, parent_unit_id: Some("dept-a".into()), headcount_cap: 4 },
                OrgUnit { unit_id: "team-b1".into(), name: "Team B1".into(), kind: OrgUnitKind::Team, parent_unit_id: Some("dept-b".into()), headcount_cap: 4 },
            ],
            positions: vec![],
            assignments: std::collections::BTreeMap::new(),
        };
        let tree = build_org_tree(&chart);
        let ids: Vec<&str> = tree.iter().map(|r| r.unit_id.as_str()).collect();
        assert_eq!(ids, vec!["co", "dept-a", "team-a1", "dept-b", "team-b1"]);
    }

    #[test]
    fn unit_depth_counts_ancestors() {
        let ws = seeded_workspace();
        let chart = ws.state.org_charts.get("micro-saas-studio").expect("chart");
        let company = chart.units.iter().find(|u| u.kind == OrgUnitKind::Company).unwrap();
        let dept = chart.units.iter().find(|u| u.kind == OrgUnitKind::Department).unwrap();
        assert_eq!(unit_depth(chart, company), 0);
        assert_eq!(unit_depth(chart, dept), 1);
    }
}
