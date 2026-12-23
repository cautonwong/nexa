use super::*;

pub fn seed_org_charts(
    enterprises: &[EnterpriseInstance],
    catalog: &Catalog,
    foundry: &BotFoundry,
) -> BTreeMap<String, OrgChart> {
    let mut charts = BTreeMap::new();
    for ent in enterprises {
        if let Ok(chart) =
            OrgChart::from_process(&ent.enterprise_id, &ent.process, catalog, foundry, &ent.staffing)
        {
            charts.insert(ent.enterprise_id.clone(), chart);
        }
    }
    charts
}

pub fn seed_connectors() -> Result<ConnectorRegistry, anyhow::Error> {
    let mut reg = ConnectorRegistry::new();
    reg.add(ConnectorSpec {
        connector_id: "inbox-spool".into(),
        name: "Inbox NDJSON spool".into(),
        kind: ConnectorKind::FileSpool,
        direction: ConnectorDirection::Inbound,
        endpoint: "autoforge/inbox.ndjson".into(),
        credential_ref: None,
        event_filter: vec!["mail.received".into()],
        feeds_position: Some("slot-merch-scout".into()),
        enabled: true,
    })
    .map_err(|e| anyhow::anyhow!(e))?;
    reg.add(ConnectorSpec {
        connector_id: "outbound-webhook".into(),
        name: "Control-plane outbound webhook".into(),
        kind: ConnectorKind::OutboundWebhook,
        direction: ConnectorDirection::Outbound,
        endpoint: "http://127.0.0.1:8080/api/v1/events".into(),
        credential_ref: Some("keyring:autoforge/control-plane-token".into()),
        event_filter: vec![],
        feeds_position: None,
        enabled: true,
    })
    .map_err(|e| anyhow::anyhow!(e))?;
    Ok(reg)
}

impl AutoForgeWorkspace {
    /// Seeds workspace catalog, org charts, connectors, and stream when opening a legacy snapshot.
    pub fn hydrate_definition(&mut self) {
        if self.state.catalog.roles().is_empty() {
            if let Ok(c) = seed_catalog() {
                self.state.catalog = c;
            }
        }
        if self.state.org_charts.is_empty() {
            self.state.org_charts =
                seed_org_charts(&self.state.enterprises, &self.state.catalog, &self.state.foundry);
        }
        if self.state.connectors.list().is_empty() {
            if let Ok(reg) = seed_connectors() {
                self.state.connectors = reg;
            }
        }
        if self.state.stream.events().is_empty() {
            let _ = self.ingest_external_event(
                StreamSource::Workspace,
                InboundEvent {
                    event_id: None,
                    kind: "gate.signoff.requested".into(),
                    occurred_at: Some(DEFAULT_TIMESTAMP.into()),
                    actor: Some("holding-os".into()),
                    subject: EventSubject {
                        company_id: Some("nordic-dtc-brand".into()),
                        gate_id: Some("G2_COMPLIANCE".into()),
                        ..EventSubject::default()
                    },
                    payload: json!({"gate": "G2_COMPLIANCE", "reason": "customs legal signoff"}),
                    idempotency_key: Some("seed-gate-signoff".into()),
                },
                DEFAULT_TIMESTAMP,
            );
            let _ = self.tick_connectors(DEFAULT_TIMESTAMP);
        }
        let _ = self.state.stream.verify_chain();
    }

    /// Appends an event to the local stream, recording it in logs.
    pub fn ingest_external_event(
        &mut self,
        source: StreamSource,
        inbound: InboundEvent,
        received_at: &str,
    ) -> Result<Option<crate::event_stream::StreamEvent>, String> {
        let label = source.label();
        let routed_position = self
            .state
            .org_charts
            .values()
            .find_map(|chart| {
                let pos = inbound.subject.position_id.clone()?;
                chart.position(&pos).map(|p| p.position_id.clone())
            })
            .or_else(|| inbound.subject.position_id.clone());
        let stream = &mut self.state.stream;
        let ev = stream
            .ingest(source, inbound, received_at)
            .map_err(|e| e.to_string())?;
        let Some(event) = ev.cloned() else {
            self.push_log(format!("[stream] duplicate event from `{label}` ignored"));
            return Ok(None);
        };
        if let Some(pos) = routed_position {
            let _ = self
                .state
                .stream
                .route(&event.event_id, EventRouting::Routed { position_id: pos });
        } else {
            let _ = self
                .state
                .stream
                .route(&event.event_id, EventRouting::Unrouted);
        }
        match &event.kind {
            EventKind::GateSignoffRequested => {
                self.notifier.ingest_event(ControlPlaneEvent {
                    event_id: event.event_id.clone(),
                    envelope_id: "env-stream".into(),
                    gate_id: event
                        .subject
                        .gate_id
                        .clone()
                        .unwrap_or_else(|| "G0".into()),
                    kind: ControlPlaneEventKind::PendingGateSignoff,
                    title: format!("{} event", event.kind.label()),
                    timestamp_utc: event.occurred_at.clone(),
                });
            }
            _ => {}
        }
        self.push_log(format!(
            "[stream:{label}] {} seq={} route={:?}",
            event.kind.label(),
            event.seq,
            event.routing
        ));
        let _ = self.save_if_configured();
        Ok(Some(event))
    }

    pub fn tick_connectors(&mut self, received_at: &str) -> usize {
        let ids: Vec<String> = self
            .state
            .connectors
            .list()
            .into_iter()
            .filter(|c| c.enabled && c.kind == ConnectorKind::FileSpool)
            .map(|c| c.connector_id.clone())
            .collect();
        let mut ingested = 0usize;
        for id in ids {
            let Ok(lines) = self.state.connectors.pull_spool_lines(&id) else {
                continue;
            };
            for line in lines {
                let Ok(inbound) = serde_json::from_str::<InboundEvent>(&line) else {
                    self.push_log(format!("[connector:{id}] dropped malformed spool line"));
                    continue;
                };
                if let Ok(Some(_)) =
                    self.ingest_external_event(StreamSource::Connector(id.clone()), inbound, received_at)
                {
                    ingested += 1;
                }
            }
        }
        ingested
    }

    pub fn add_connector(&mut self, spec: ConnectorSpec) -> Result<(), String> {
        self.state
            .connectors
            .add(spec)
            .map_err(|e| e.to_string())?;
        self.push_log(format!(
            "[connector] added `{}`",
            self.state.connectors.list().last().map(|c| c.connector_id.as_str()).unwrap_or("?")
        ));
        let _ = self.save_if_configured();
        Ok(())
    }

    pub fn assign_org_position(
        &mut self,
        company_id: &str,
        position_id: &str,
        bot_id: &str,
    ) -> Result<(), String> {
        let chart = self
            .state
            .org_charts
            .get_mut(company_id)
            .ok_or_else(|| format!("org chart `{company_id}` not found"))?;
        let catalog = self.state.catalog.clone();
        let foundry = self.state.foundry.clone();
        chart
            .assign(position_id, bot_id, &catalog, &foundry)
            .map_err(|e| e.to_string())?;
        if let Some(ent) = self
            .state
            .enterprises
            .iter_mut()
            .find(|e| e.enterprise_id == company_id)
        {
            ent.staffing
                .insert(position_id.to_string(), bot_id.to_string());
        }
        self.push_log(format!(
            "[org] assigned `{bot_id}` to `{company_id}/{position_id}`"
        ));
        let _ = self.save_if_configured();
        Ok(())
    }

    pub fn route_event_to_position(
        &mut self,
        event_id: &str,
        position_id: &str,
    ) -> Result<(), String> {
        self.state
            .stream
            .route(
                event_id,
                EventRouting::Routed {
                    position_id: position_id.to_string(),
                },
            )
            .map_err(|e| e.to_string())?;
        self.push_log(format!("[stream] routed `{event_id}` -> `{position_id}`"));
        let _ = self.save_if_configured();
        Ok(())
    }
}

impl AutoForgeWorkspace {
    pub fn build_live_shell_data(&self) -> LiveShellData {
        let badge = self.notifier.badge_state();
        let total_bots = self.state.foundry.list().len();
        let certified_bots = self.state.foundry.count_certified();
        let ent_count = self.state.enterprises.len();

        let (rows, inspector, chart_title, chart_points) = match self.view {
            WorkspaceView::Enterprises => self.build_enterprise_view(),
            WorkspaceView::BotFoundry => self.build_foundry_view(),
            WorkspaceView::AlertsAndEdge => self.build_alerts_edge_view(),
        };

        let active_ent_label = self
            .active_enterprise()
            .map(|e| {
                let ks = if e.governance.kill_switch_active {
                    " [KILL-SWITCH]"
                } else {
                    ""
                };
                format!(
                    "{} ({}){ks}",
                    e.name,
                    e.process.enterprise_type.label()
                )
            })
            .unwrap_or_else(|| "No Enterprise".into());

        let status_badge = if self
            .active_enterprise()
            .is_some_and(|e| e.governance.kill_switch_active)
        {
            "KILL-SWITCH ACTIVE".into()
        } else if badge.strong_reminder_active {
            format!("ALERT {:?} ({})", badge.severity, badge.unread_count)
        } else {
            format!("{ent_count} ENTERPRISES READY")
        };

        let mut actions = vec![
            LiveActionSpec {
                id: "view-enterprises".into(),
                label: format!("Enterprises ({ent_count})"),
                primary: self.view == WorkspaceView::Enterprises,
            },
            LiveActionSpec {
                id: "view-foundry".into(),
                label: format!("Bot Foundry ({total_bots})"),
                primary: self.view == WorkspaceView::BotFoundry,
            },
            LiveActionSpec {
                id: "view-alerts".into(),
                label: format!("Alerts & Edge ({})", badge.unread_count),
                primary: self.view == WorkspaceView::AlertsAndEdge,
            },
        ];
        match self.view {
            WorkspaceView::Enterprises => {
                actions.push(LiveActionSpec {
                    id: "next-enterprise".into(),
                    label: "Switch Enterprise".into(),
                    primary: false,
                });
                actions.push(LiveActionSpec {
                    id: "forge-enterprise".into(),
                    label: "Meta-Forge Enterprise".into(),
                    primary: false,
                });
                actions.push(LiveActionSpec {
                    id: "run-edge-adapter".into(),
                    label: "Run Edge Verify".into(),
                    primary: false,
                });
                actions.push(LiveActionSpec {
                    id: "toggle-kill-switch".into(),
                    label: "Toggle Kill-Switch".into(),
                    primary: false,
                });
            }
            WorkspaceView::BotFoundry => {
                actions.push(LiveActionSpec {
                    id: "clone-selected-bot".into(),
                    label: "Clone Bot".into(),
                    primary: false,
                });
                actions.push(LiveActionSpec {
                    id: "meta-forge-bot".into(),
                    label: "Meta-Design Bot".into(),
                    primary: false,
                });
                actions.push(LiveActionSpec {
                    id: "meta-train-bot".into(),
                    label: "Meta-Train Eval".into(),
                    primary: false,
                });
                actions.push(LiveActionSpec {
                    id: "meta-arena".into(),
                    label: "3x Arena Race".into(),
                    primary: false,
                });
                actions.push(LiveActionSpec {
                    id: "certify-bot".into(),
                    label: "Chairman Certify".into(),
                    primary: false,
                });
            }
            WorkspaceView::AlertsAndEdge => {
                actions.push(LiveActionSpec {
                    id: "quick-approve".into(),
                    label: "Approve Pending".into(),
                    primary: false,
                });
                actions.push(LiveActionSpec {
                    id: "reject-with-feedback".into(),
                    label: "Reject -> Train Feedback".into(),
                    primary: false,
                });
                actions.push(LiveActionSpec {
                    id: "run-edge-adapter".into(),
                    label: "Run Edge Adapter".into(),
                    primary: false,
                });
            }
        }

        let selected = if rows.is_empty() {
            None
        } else {
            Some(self.selected_row.min(rows.len() - 1))
        };

        let pending_approval_prompt = badge.banner_text.and_then(|msg| {
            self.notifier
                .first_pending_event_id()
                .map(|ev_id| (ev_id, "CHAIRMAN_SIGNOFF".into(), msg, badge.unread_count as u64))
        });

        LiveShellData {
            header_subtitle: format!(
                "AutoForge Universal Virtual Enterprise OS | Active: {active_ent_label}"
            ),
            status_badge,
            tab_titles: vec![
                format!("Enterprises ({ent_count})"),
                format!("Bot Foundry ({certified_bots}/{total_bots})"),
                format!("Alerts & Edge ({})", badge.unread_count),
            ],
            actions,
            filter_query: String::new(),
            chart_title,
            chart_badge: Some("LIVE".into()),
            waveform_summary: Some(format!(
                "Enterprise = Process x Bots | Holding: {ent_count} companies | Foundry: {certified_bots}/{total_bots} certified | Queued Feedback: {}",
                self.state.feedback_queue.len()
            )),
            oscilloscope: None,
            hex_disasm_link: None,
            mail_suite: None,
            chart_points,
            rows,
            selected_row: selected,
            contextual_inspector: inspector,
            active_job: Some(StatusBarJobCapsule {
                job_id: "autoforge-holding-os".into(),
                label: format!(
                    "Holding OS: {ent_count} ents | {certified_bots}/{total_bots} bots | {} alerts",
                    badge.unread_count
                ),
                progress_ratio: if total_bots == 0 {
                    0.0
                } else {
                    (certified_bots as f64) / (total_bots as f64)
                },
                eta_ms: None,
                cancellable: false,
            }),
            undo_action_id: None,
            connection_target: self.state.control_plane_url.clone(),
            auto_poll_action_id: None,
            pending_approval_prompt,
            inspector_cards: vec![InspectorCardData {
                id: "autoforge-constitution".into(),
                title: "Virtual Enterprise OS Posture".into(),
                badge: "ADR-027".into(),
                priority: 100,
                rows: vec![
                    ("Formula".into(), "Enterprise = Process x Bots".into()),
                    (
                        "Meta-Bots".into(),
                        format!("{DESIGNER_BOT_ID} + {TRAINER_BOT_ID}"),
                    ),
                    (
                        "Governance".into(),
                        "No Self-Certify | SoD | RBAC 5 | Ed25519".into(),
                    ),
                    (
                        "Edge Adapters".into(),
                        format!("{} pluggable (HIL is 1 of N)", self.adapters.len()),
                    ),
                ],
            }],
            bottom_log_lines: self.logs.clone(),
        }
    }

    fn build_enterprise_view(
        &self,
    ) -> (
        Vec<LiveDataRow>,
        Option<ContextualInspectorModel>,
        Option<String>,
        Vec<LiveChartPoint>,
    ) {
        let Some(ent) = self.active_enterprise() else {
            return (vec![], None, None, vec![]);
        };
        let rows: Vec<LiveDataRow> = ent
            .process
            .slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let bot_id = ent
                    .staffing
                    .get(&slot.slot_id)
                    .map(String::as_str)
                    .unwrap_or("(unassigned)");
                let status = ent
                    .envelopes
                    .get(i)
                    .map(|e| e.status)
                    .unwrap_or(EnvelopeStatus::Pending);
                LiveDataRow {
                    key: slot.slot_id.clone(),
                    label: format!("[{}] {} -> {}", slot.gate_id, slot.title, bot_id),
                    value: format!("{status:?}"),
                    tag: Some(format!("{:?}", slot.role_kind).to_uppercase()),
                    highlight: matches!(
                        status,
                        EnvelopeStatus::Blocked
                            | EnvelopeStatus::NeedsArbitration
                            | EnvelopeStatus::WaitingPhysicalInput
                    ),
                }
            })
            .collect();

        let sel_idx = self.selected_row.min(ent.process.slots.len().saturating_sub(1));
        let inspector = ent.process.slots.get(sel_idx).map(|slot| {
            let bot_id = ent
                .staffing
                .get(&slot.slot_id)
                .cloned()
                .unwrap_or_default();
            let bot_cert = self
                .state
                .foundry
                .get(&bot_id)
                .map(|b| b.certification_label())
                .unwrap_or_else(|| "UNKNOWN".into());
            ContextualInspectorModel {
                title: format!("{} :: {}", ent.name, slot.title),
                subtitle: format!(
                    "{} | Process `{}` | Gate `{}`",
                    ent.process.enterprise_type.label(),
                    ent.process.process_id,
                    slot.gate_id
                ),
                sections: vec![
                    InspectorSection {
                        title: "Process Slot x Staffed Bot".into(),
                        fields: vec![
                            InspectorField {
                                label: "Staffed Bot".into(),
                                value: bot_id.clone(),
                                kind: InspectorFieldKind::ReadOnlyCode,
                            },
                            InspectorField {
                                label: "Certification".into(),
                                value: bot_cert,
                                kind: InspectorFieldKind::Badge,
                            },
                            InspectorField {
                                label: "Required Skills".into(),
                                value: slot.required_skills.join(", "),
                                kind: InspectorFieldKind::Text,
                            },
                            InspectorField {
                                label: "Edge Adapter".into(),
                                value: slot
                                    .requires_edge_adapter
                                    .clone()
                                    .unwrap_or_else(|| "none (pure digital)".into()),
                                kind: InspectorFieldKind::Badge,
                            },
                        ],
                    },
                    InspectorSection {
                        title: "Enterprise Governance".into(),
                        fields: vec![
                            InspectorField {
                                label: "Token Spent / Cap".into(),
                                value: format!(
                                    "${:.2} / ${:.2}",
                                    ent.governance.spent_token_usd,
                                    ent.governance.token_budget_usd.monthly_total_usd
                                ),
                                kind: InspectorFieldKind::NumericTabular,
                            },
                            InspectorField {
                                label: "Cash Threshold".into(),
                                value: format!(
                                    "{:.0} {:?}",
                                    ent.governance.cash_approval_threshold,
                                    ent.governance.base_currency
                                ),
                                kind: InspectorFieldKind::NumericTabular,
                            },
                        ],
                    },
                ],
                cli_equivalent: format!(
                    "nexa-autoforge --headless --list-enterprises # active={} slot={}",
                    ent.enterprise_id, slot.slot_id
                ),
                json_payload: json!({
                    "enterprise_id": ent.enterprise_id,
                    "enterprise_type": ent.process.enterprise_type,
                    "slot_id": slot.slot_id,
                    "staffed_bot": bot_id,
                    "gate_id": slot.gate_id,
                }),
            }
        });

        let chart_points: Vec<LiveChartPoint> = self
            .state
            .enterprises
            .iter()
            .map(|e| LiveChartPoint {
                label: e.enterprise_id.clone(),
                value: e.process.slots.len() as f64,
            })
            .collect();
        (rows, inspector, Some("Holding OS Enterprises (Process Slots)".into()), chart_points)
    }

    fn build_foundry_view(
        &self,
    ) -> (
        Vec<LiveDataRow>,
        Option<ContextualInspectorModel>,
        Option<String>,
        Vec<LiveChartPoint>,
    ) {
        let bots = self.state.foundry.list();
        let rows: Vec<LiveDataRow> = bots
            .iter()
            .map(|b| {
                let lineage = b
                    .parent_bot_id
                    .as_deref()
                    .map(|p| format!("gen{} <- {p}", b.generation))
                    .unwrap_or_else(|| "gen0 root".into());
                LiveDataRow {
                    key: b.bot_id.clone(),
                    label: format!("{} v{} ({lineage})", b.display_name, b.version),
                    value: b.certification_label(),
                    tag: Some(format!("{:?}", b.kind).to_uppercase()),
                    highlight: !b.is_certified_active(),
                }
            })
            .collect();

        let sel_idx = self.selected_row.min(bots.len().saturating_sub(1));
        let inspector = bots.get(sel_idx).map(|b| {
            let skills_txt = b
                .skills
                .iter()
                .map(|s| format!("{} ({:.0}%)", s.skill_id, f64::from(s.proficiency_bps) / 100.0))
                .collect::<Vec<_>>()
                .join(", ");
            let lineage_chain = self.state.foundry.lineage_chain(&b.bot_id).join(" -> ");
            ContextualInspectorModel {
                title: format!("{} ({})", b.display_name, b.bot_id),
                subtitle: format!(
                    "{:?} | Domain: {} | v{}",
                    b.kind, b.domain, b.version
                ),
                sections: vec![
                    InspectorSection {
                        title: "Bot Genome & Lineage".into(),
                        fields: vec![
                            InspectorField {
                                label: "Certification".into(),
                                value: b.certification_label(),
                                kind: InspectorFieldKind::Badge,
                            },
                            InspectorField {
                                label: "Lineage".into(),
                                value: lineage_chain,
                                kind: InspectorFieldKind::ReadOnlyCode,
                            },
                            InspectorField {
                                label: "Skills".into(),
                                value: skills_txt,
                                kind: InspectorFieldKind::Text,
                            },
                        ],
                    },
                    InspectorSection {
                        title: "Guardrails".into(),
                        fields: vec![
                            InspectorField {
                                label: "Model / Automation".into(),
                                value: format!("{:?} / {:?}", b.default_model_tier, b.automation_tier),
                                kind: InspectorFieldKind::Badge,
                            },
                            InspectorField {
                                label: "Data Class / Legal".into(),
                                value: format!(
                                    "{:?} / legal_signoff={}",
                                    b.max_data_classification, b.named_legal_signoff_required
                                ),
                                kind: InspectorFieldKind::Text,
                            },
                        ],
                    },
                ],
                cli_equivalent: format!(
                    "nexa-autoforge --headless --clone-bot {}:{}-fork-1",
                    b.bot_id, b.bot_id
                ),
                json_payload: serde_json::to_value(b).unwrap_or_else(|_| json!({})),
            }
        });

        let chart_points: Vec<LiveChartPoint> = bots
            .iter()
            .map(|b| {
                let avg = if b.skills.is_empty() {
                    0.0
                } else {
                    let sum: u32 = b.skills.iter().map(|s| u32::from(s.proficiency_bps)).sum();
                    (sum as f64) / (b.skills.len() as f64) / 100.0
                };
                LiveChartPoint {
                    label: b.bot_id.clone(),
                    value: avg,
                }
            })
            .collect();
        (rows, inspector, Some("Bot Foundry Avg Skill Proficiency (%)".into()), chart_points)
    }

    fn build_alerts_edge_view(
        &self,
    ) -> (
        Vec<LiveDataRow>,
        Option<ContextualInspectorModel>,
        Option<String>,
        Vec<LiveChartPoint>,
    ) {
        let mut rows: Vec<LiveDataRow> = self
            .adapters
            .iter()
            .map(|a| LiveDataRow {
                key: a.adapter_id.clone(),
                label: format!("[EDGE {:?}] {}", a.kind, a.capabilities.join(", ")),
                value: if a.connected { "CONNECTED" } else { "OFFLINE" }.into(),
                tag: Some("EDGE".into()),
                highlight: !a.connected,
            })
            .collect();

        for ev in &self.state.edge_evidences {
            rows.push(LiveDataRow {
                key: ev.evidence_id.clone(),
                label: format!("[{}] {}", ev.enterprise_id, ev.summary),
                value: format!("{:?} (sig={})", ev.status, ev.verify_signature()),
                tag: Some("SIGNED_EVIDENCE".into()),
                highlight: false,
            });
        }

        let inspector = self.state.edge_evidences.last().map(|ev| ContextualInspectorModel {
            title: format!("Evidence {}", ev.evidence_id),
            subtitle: format!("Adapter `{}` | Enterprise `{}`", ev.adapter_id, ev.enterprise_id),
            sections: vec![InspectorSection {
                title: "Ed25519 Signed Physical/Local Proof".into(),
                fields: vec![
                    InspectorField {
                        label: "Status".into(),
                        value: format!("{:?}", ev.status),
                        kind: InspectorFieldKind::Badge,
                    },
                    InspectorField {
                        label: "Signature Valid".into(),
                        value: ev.verify_signature().to_string(),
                        kind: InspectorFieldKind::Badge,
                    },
                    InspectorField {
                        label: "Payload SHA-256".into(),
                        value: ev.payload_sha256.clone(),
                        kind: InspectorFieldKind::ReadOnlyCode,
                    },
                ],
            }],
            cli_equivalent: "nexa-autoforge --headless --sim-hil-evidence".into(),
            json_payload: serde_json::to_value(ev).unwrap_or_else(|_| json!({})),
        });

        (rows, inspector, None, vec![])
    }
}
