//! Pure, GPU-free view model for the bespoke AutoForge cockpit. Builds row lists
//! for the left org tree, center connectors/events/org panes, and the right
//! inspector directly from the workspace state, with no `LiveShellData` involved.

use serde::{Deserialize, Serialize};

use crate::bot_foundry::BotCertification;
use crate::event_stream::StreamEvent;
use crate::org::{OrgChart, OrgUnit, OrgUnitKind};
use crate::workspace::AutoForgeWorkspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CockpitTab {
    Organization,
    Connectors,
    EventStream,
}

impl CockpitTab {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Organization => "Organization",
            Self::Connectors => "Connectors",
            Self::EventStream => "Event Stream",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgTreeRow {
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionRow {
    pub position_id: String,
    pub title: String,
    pub unit_name: String,
    pub role_id: String,
    pub assigned_bot: Option<String>,
    pub duties: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CockpitKpis {
    pub companies: usize,
    pub departments: usize,
    pub positions: usize,
    pub staffed: usize,
    pub connectors_enabled: usize,
    pub connectors_total: usize,
    pub events: usize,
    pub chain_valid: bool,
    pub alerts: usize,
}

pub struct CockpitView {
    pub active_company: String,
    pub company_options: Vec<String>,
    pub tab: CockpitTab,
    pub kpis: CockpitKpis,
    pub org_tree: Vec<OrgTreeRow>,
    pub connectors: Vec<ConnectorRow>,
    pub events: Vec<EventRow>,
    pub positions: Vec<PositionRow>,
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

pub fn build_org_tree(chart: &OrgChart) -> Vec<OrgTreeRow> {
    let mut rows: Vec<(u8, &OrgUnit)> = chart
        .units
        .iter()
        .map(|u| (unit_depth(chart, u), u))
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.unit_id.cmp(&b.1.unit_id)));
    let mut out = Vec::new();
    for (depth, unit) in rows {
        let seats = chart.positions_in_unit(&unit.unit_id);
        let staffed = seats
            .iter()
            .filter(|p| chart.assigned_bot(&p.position_id).is_some())
            .count();
        let badge = match unit.kind {
            OrgUnitKind::Holding | OrgUnitKind::Company => format!("{}/{} seats", staffed, seats.len()),
            OrgUnitKind::Department | OrgUnitKind::Team => format!("{}/{}", staffed, seats.len()),
        };
        out.push(OrgTreeRow {
            depth: depth.min(4),
            label: unit.name.clone(),
            badge,
            muted: unit.kind != OrgUnitKind::Company,
        });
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
    EventRow {
        seq: ev.seq,
        event_id: ev.event_id.clone(),
        source: ev.source.label(),
        kind: ev.kind.label(),
        occurred_at: ev.occurred_at.clone(),
        route: event_route_label(ev),
        hash_short: ev.entry_hash.chars().take(10).collect(),
    }
}

pub fn build_cockpit(ws: &AutoForgeWorkspace, company: Option<&str>, tab: CockpitTab) -> CockpitView {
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

    let chart = ws.state.org_charts.get(&active_company);
    let org_tree = chart.map(build_org_tree).unwrap_or_default();
    let positions: Vec<PositionRow> = chart
        .map(|c| {
            c.positions
                .iter()
                .map(|p| PositionRow {
                    position_id: p.position_id.clone(),
                    title: p.title.clone(),
                    unit_name: c
                        .unit(&p.unit_id)
                        .map(|u| u.name.clone())
                        .unwrap_or_else(|| p.unit_id.clone()),
                    role_id: p.role_id.clone(),
                    assigned_bot: c.assigned_bot(&p.position_id).map(str::to_string),
                    duties: p.duty_ids.len(),
                })
                .collect()
        })
        .unwrap_or_default();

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
    let certified = ws.state.foundry.count_certified();
    let _ = certified;

    CockpitView {
        active_company,
        company_options,
        tab,
        kpis: CockpitKpis {
            companies: company_count,
            departments: department_count,
            positions: total_positions,
            staffed,
            connectors_enabled: connectors.iter().filter(|c| c.enabled).count(),
            connectors_total: connectors.len(),
            events: ws.state.stream.events().len(),
            chain_valid: ws.state.stream.verify_chain().is_ok(),
            alerts: ws.notifier.badge_state().unread_count,
        },
        org_tree,
        connectors,
        events,
        positions,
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
    fn cockpit_view_model_surfaces_org_connectors_and_events() {
        let ws = seeded_workspace();
        let vm = build_cockpit(&ws, Some("nordic-dtc-brand"), CockpitTab::EventStream);
        assert_eq!(vm.active_company, "nordic-dtc-brand");
        assert!(vm.company_options.len() >= 3);
        assert!(!vm.org_tree.is_empty());
        assert!(vm.connectors.len() >= 2);
        assert!(!vm.events.is_empty());
        assert!(vm.kpis.chain_valid);
        assert_eq!(vm.kpis.companies, ws.state.enterprises.len());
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
        let vm = build_cockpit(&ws, None, CockpitTab::Connectors);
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
    fn unit_depth_counts_ancestors() {
        let ws = seeded_workspace();
        let chart = ws.state.org_charts.get("micro-saas-studio").expect("chart");
        let company = chart.units.iter().find(|u| u.kind == OrgUnitKind::Company).unwrap();
        let dept = chart.units.iter().find(|u| u.kind == OrgUnitKind::Department).unwrap();
        assert_eq!(unit_depth(chart, company), 0);
        assert_eq!(unit_depth(chart, dept), 1);
    }
}
