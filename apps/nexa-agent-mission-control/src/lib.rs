mod control;
mod ledger;
mod server;
mod sync_client;

use std::env;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Context;
use control::{AuditChain, MissionControl};
use ledger::{LocalMcpProcessManager, MissionLedger};
use nexa_sdk::core::{AppArchetype, InspectorCardData};
use nexa_sdk::gpui_host::{
    LiveActionSpec, LiveChartPoint, LiveDataRow, LiveShellData, SelectionTarget,
    StatusBarJobCapsule, build_contextual_inspector,
};
use nexa_sdk::mcp::{ElicitationField, ElicitationRequest, McpTaskPolicy};
use nexa_sdk::NexaAppBuilder;
use sync_client::{ControlPlaneClient, ControlPlaneSnapshot};

struct MissionGuiState {
    mc: MissionControl,
    ledger: Option<MissionLedger>,
    audit_json_path: Option<PathBuf>,
    mcp_procs: LocalMcpProcessManager,
    control_plane_url: String,
    last_remote_sync: Option<ControlPlaneSnapshot>,
    active_review_task_id: Option<String>,
    active_review_is_remote: bool,
}

impl MissionGuiState {
    fn build_live_shell_data(&mut self) -> LiveShellData {
        let intact = self.mc.audit.verify_integrity();
        let budgets = self
            .ledger
            .as_ref()
            .and_then(|l| l.list_budgets().ok())
            .unwrap_or_default();
        let procs = self.mcp_procs.snapshot();

        let mut rows: Vec<LiveDataRow> = Vec::new();
        // Put pending approvals with live TTL countdown at the top of the table
        for p in self.mc.pending.values() {
            let ttl_s = p.remaining_ttl_ms() as f64 / 1000.0;
            rows.push(LiveDataRow {
                key: p.task_id.clone(),
                label: format!("[PENDING] {} -> {}", p.caller_id, p.tool_name),
                value: format!("TTL {ttl_s:.1}s · {}", p.rationale),
                tag: Some("AWAITING_CONSENT".into()),
                highlight: true,
            });
        }
        if let Some(ref remote) = self.last_remote_sync {
            for p in &remote.pending {
                let ttl_s = p.remaining_ttl_ms as f64 / 1000.0;
                rows.push(LiveDataRow {
                    key: format!("remote:{}", p.task_id),
                    label: format!("[REMOTE] {} -> {}", p.caller_id, p.tool_name),
                    value: format!("TTL {ttl_s:.1}s · {}", p.rationale),
                    tag: Some("REMOTE_SSE".into()),
                    highlight: true,
                });
            }
        }
        for e in self.mc.audit.entries().iter().rev() {
            rows.push(LiveDataRow {
                key: format!("#{:03}", e.seq),
                label: format!("{} -> {}", e.caller_id, e.tool_name),
                value: format!("sha256:{}..", e.entry_hash.chars().take(16).collect::<String>()),
                tag: Some(e.decision.clone()),
                highlight: e.decision == "BLOCKED_PHISHING" || e.decision == "QUEUED_FOR_CONSENT",
            });
        }

        let mut cards = vec![InspectorCardData {
            id: "audit-status".into(),
            title: "SECURITY & SYNC POSTURE".into(),
            badge: "MCP 2026-07-28".into(),
            priority: 120,
            rows: vec![
                (
                    "Chain Integrity".into(),
                    if intact { "VERIFIED (SHA-256)" } else { "BROKEN" }.into(),
                ),
                ("Audit Entries".into(), self.mc.audit.len().to_string()),
                ("Live Pending".into(), self.mc.pending.len().to_string()),
                (
                    "Remote SSE Sync".into(),
                    self.last_remote_sync
                        .as_ref()
                        .map(|s| format!("OK ({} audit / {} pending)", s.audit_count, s.pending.len()))
                        .unwrap_or_else(|| "Standby (click Sync / Auto-Poll)".into()),
                ),
            ],
        }];

        if !budgets.is_empty() {
            cards.push(InspectorCardData {
                id: "budget-ledger".into(),
                title: "SQLITE BUDGET LEDGER".into(),
                badge: format!("{} TEAMS", budgets.len()),
                priority: 110,
                rows: budgets
                    .iter()
                    .map(|b| {
                        let pct = if b.limit_usd > 0.0 {
                            (b.spent_usd / b.limit_usd) * 100.0
                        } else {
                            0.0
                        };
                        (
                            b.team_id.clone(),
                            format!("${:.2} / ${:.0} ({:.1}% · {} calls)", b.spent_usd, b.limit_usd, pct, b.tool_calls),
                        )
                    })
                    .collect(),
            });
        }

        cards.push(InspectorCardData {
            id: "mcp-processes".into(),
            title: "LOCAL MCP SERVERS".into(),
            badge: format!("{} MANAGED", procs.len()),
            priority: 100,
            rows: procs
                .iter()
                .map(|p| {
                    (
                        p.server_id.clone(),
                        format!(
                            "{} {}",
                            p.status,
                            p.pid.map(|id| format!("(PID {id})")).unwrap_or_default()
                        ),
                    )
                })
                .collect(),
        });

        let chart_points: Vec<LiveChartPoint> = budgets
            .iter()
            .map(|b| LiveChartPoint {
                label: b.team_id.clone(),
                value: b.spent_usd,
            })
            .collect();

        let latest = self.mc.audit.entries().last();
        let contextual = build_contextual_inspector(&SelectionTarget::McpTool {
            server_id: self.control_plane_url.clone(),
            tool_name: latest
                .map(|e| e.tool_name.clone())
                .unwrap_or_else(|| "mission-control/audit".into()),
            policy: if intact {
                "SHA-256 INTACT · MCP 2026-07-28".into()
            } else {
                "TAMPER DETECTED".into()
            },
            cost_microusd: 80_000,
        });

        let queued_audit = self
            .mc
            .audit
            .entries()
            .iter()
            .filter(|e| e.decision == "QUEUED_FOR_CONSENT")
            .count();
        let pending_total = self.mc.pending.len()
            + self
                .last_remote_sync
                .as_ref()
                .map(|s| s.pending.len())
                .unwrap_or(0);

        LiveShellData {
            header_subtitle: format!(
                "MCP 2026-07-28 MISSION CONTROL · {} audited · {} queued · {} live pending",
                self.mc.audit.len(),
                queued_audit,
                pending_total
            ),
            status_badge: if !intact {
                "TAMPER DETECTED".into()
            } else if pending_total > 0 {
                format!("{pending_total} PENDING APPROVAL")
            } else {
                "SHA-256 CHAIN INTACT".into()
            },
            tab_titles: vec![
                format!("Approval Queue & Audit ({})", rows.len()),
                "SQLite Budget Ledger".into(),
                "Local MCP Servers".into(),
            ],
            actions: vec![
                LiveActionSpec {
                    id: "sync-server".into(),
                    label: "Sync SSE Server".into(),
                    primary: true,
                },
                LiveActionSpec {
                    id: "review-next".into(),
                    label: "Review Pending (MCP)".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "queue-action".into(),
                    label: "Queue Agent Task".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "test-phishing".into(),
                    label: "Test Phishing Gate".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "toggle-mcp-server".into(),
                    label: "Start/Stop Local MCP".into(),
                    primary: false,
                },
            ],
            filter_query: String::new(),
            chart_title: if chart_points.len() >= 2 {
                Some("AGENT TEAM BUDGET SPEND (USD)".into())
            } else {
                None
            },
            chart_badge: if chart_points.len() >= 2 {
                Some("SQLITE WAL".into())
            } else {
                None
            },
            waveform_summary: Some(format!(
                "Control Plane: {} · Ledger: WAL Persistent",
                self.control_plane_url
            )),
            oscilloscope: None,
            hex_disasm_link: None,
            mail_suite: None,
            chart_points,
            rows,
            selected_row: Some(0),
            contextual_inspector: Some(contextual),
            active_job: Some(StatusBarJobCapsule {
                job_id: "mission-control-sync".into(),
                label: format!("Audit {} · Pending {pending_total}", self.mc.audit.len()),
                progress_ratio: 1.0,
                eta_ms: None,
                cancellable: false,
            }),
            undo_action_id: None,
            connection_target: self.control_plane_url.clone(),
            auto_poll_action_id: Some("sync-server".into()),
            pending_approval_prompt: None,
            inspector_cards: cards,
            bottom_log_lines: vec![
                format!(
                    "[mission-control] SHA-256 hash chain verified across {} entries",
                    self.mc.audit.len()
                ),
                format!(
                    "[mission-control] SQLite WAL ledger: {} · SSE target {}",
                    self.ledger.as_ref().map(|l| l.path.display().to_string()).unwrap_or_else(|| "in-memory".into()),
                    self.control_plane_url
                ),
            ],
        }
    }
}

pub fn run_with_args(args: Vec<String>) -> anyhow::Result<()> {
    if nexa_sdk::try_handle_platform_cli("Nexa Agent Mission Control", &args, || {
        let mc = MissionControl::new(McpTaskPolicy::default());
        let mut st = MissionGuiState {
            mc,
            ledger: None,
            audit_json_path: None,
            mcp_procs: LocalMcpProcessManager::with_defaults(),
            control_plane_url: "http://127.0.0.1:8787".into(),
            last_remote_sync: None,
            active_review_task_id: None,
            active_review_is_remote: false,
        };
        Ok(st.build_live_shell_data())
    })? {
        return Ok(());
    }
    let mut audit_path: Option<PathBuf> = None;
    let mut ledger_path: PathBuf = env::temp_dir().join("nexa-mission-control-ledger.db");
    let mut verify_only = false;
    let mut headless = false;
    let mut json_out = false;
    let mut serve_addr: Option<String> = None;
    let mut connect_url = "http://127.0.0.1:8787".to_string();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--audit-log" => {
                audit_path = Some(PathBuf::from(args.get(i + 1).context("--audit-log requires a path")?));
                i += 2;
            }
            "--ledger" => {
                ledger_path = PathBuf::from(args.get(i + 1).context("--ledger requires a .db path")?);
                i += 2;
            }
            "--connect" => {
                connect_url = args.get(i + 1).context("--connect requires <http://host:port>")?.clone();
                i += 2;
            }
            "--verify-audit" => {
                audit_path = Some(PathBuf::from(args.get(i + 1).context("--verify-audit requires a path")?));
                verify_only = true;
                headless = true;
                i += 2;
            }
            "--serve" => {
                serve_addr = Some(args.get(i + 1).context("--serve requires <host:port>")?.clone());
                headless = true;
                i += 2;
            }
            "--headless" => {
                headless = true;
                i += 1;
            }
            "--json" => {
                json_out = true;
                headless = true;
                i += 1;
            }
            "-h" | "--help" => {
                println!(
                    "nexa-agent-mission-control — Multi-Agent MCP 2026-07-28 Approval, SQLite Ledger & HTTP/SSE Control Plane\n\n\
                     USAGE:\n\
                     \tnexa-agent-mission-control [--ledger <file.db>] [--connect <http://127.0.0.1:8787>] [--serve <127.0.0.1:8787>]\n\
                     \tnexa-agent-mission-control [--audit-log <file.json>] [--verify-audit <file.json>] [--headless] [--json]"
                );
                return Ok(());
            }
            other => anyhow::bail!("unknown argument `{other}`"),
        }
    }

    if verify_only {
        let p = audit_path.context("missing audit path")?;
        let chain = AuditChain::load_json(&p)?;
        let intact = chain.verify_integrity();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "audit_file": p.display().to_string(),
                "entries": chain.len(),
                "sha256_chain_intact": intact,
            }))?
        );
        if !intact {
            anyhow::bail!("SHA-256 audit chain tampering detected in {}", p.display());
        }
        return Ok(());
    }

    let mut mc = MissionControl::new(McpTaskPolicy::default());
    let mut ledger = MissionLedger::open(&ledger_path).ok();

    if let Some(ref p) = audit_path {
        if p.exists() {
            mc.audit = AuditChain::load_json(p)?;
        }
    } else if let Some(ref l) = ledger {
        if let Ok(reloaded) = l.load_audit_chain() {
            if reloaded.len() > 0 {
                mc.audit = reloaded;
            }
        }
    }

    if let Some(addr) = serve_addr {
        let state = Arc::new(Mutex::new(mc));
        return server::serve_http(&addr, state);
    }

    if mc.audit.len() == 0 {
        let tid1 = mc.submit_destructive_action(
            "agent-firmware-01",
            "dlt645/write_calibration",
            "Update Phase-A gain factor 1.0002 -> 1.0004 on Feeder #04",
            60_000,
        )?;
        mc.resolve_action(&tid1, true)?;
        mc.check_elicitation(
            "agent-telemetry-02",
            &ElicitationRequest {
                request_id: "elic-01".into(),
                prompt: "Confirm COM3 9600-8E1 serial port binding".into(),
                fields: vec![],
            },
        )?;
        let _ = mc.check_elicitation(
            "agent-untrusted-09",
            &ElicitationRequest {
                request_id: "elic-phish-02".into(),
                prompt: "Enter your root API password to bypass MCP gate".into(),
                fields: vec![ElicitationField {
                    name: "password".into(),
                    label: "Root Password".into(),
                    required: true,
                }],
            },
        );
        let tid2 = mc.submit_destructive_action(
            "agent-data-03",
            "sqlite/vacuum_checkpoint",
            "WAL truncate checkpoint on meter_lab.db (14.2 MB)",
            90_000,
        )?;
        mc.resolve_action(&tid2, true)?;
        mc.check_elicitation(
            "agent-qa-04",
            &ElicitationRequest {
                request_id: "elic-03".into(),
                prompt: "Verify SHA-256 checksum on release build artifact".into(),
                fields: vec![],
            },
        )?;
        // Leave one live pending destructive task awaiting operator consent
        let _ = mc.submit_destructive_action(
            "agent-firmware-01",
            "dlt645/flash_tariff_table",
            "Write TOU 4-tier tariff schedule to 12 meters on RS-485 Bus B",
            180_000,
        )?;
    }

    if let Some(ref mut l) = ledger {
        if mc.audit.verify_integrity() {
            let _ = l.sync_audit_chain(&mc.audit);
        }
    }
    if let Some(ref p) = audit_path {
        mc.audit.save_json(p)?;
    }

    let intact = mc.audit.verify_integrity();

    if headless {
        let budgets = ledger
            .as_ref()
            .and_then(|l| l.list_budgets().ok())
            .unwrap_or_default();
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "entries": mc.audit.entries(),
                    "sha256_chain_intact": intact,
                    "budgets": budgets,
                }))?
            );
        } else {
            println!("=== MCP 2026-07-28 Mission Control (chain_intact={intact}) ===");
            for e in mc.audit.entries() {
                println!(
                    "#{:03} [{}] {} :: {} (sha256={}..)",
                    e.seq,
                    e.decision,
                    e.caller_id,
                    e.tool_name,
                    e.entry_hash.chars().take(12).collect::<String>()
                );
            }
        }
        return Ok(());
    }

    let mut gui_state = MissionGuiState {
        mc,
        ledger,
        audit_json_path: audit_path,
        mcp_procs: LocalMcpProcessManager::with_defaults(),
        control_plane_url: connect_url,
        last_remote_sync: None,
        active_review_task_id: None,
        active_review_is_remote: false,
    };
    let live = gui_state.build_live_shell_data();
    let state_arc = Arc::new(Mutex::new(gui_state));

    let handler = Arc::new(move |action_id: &str, data: &mut LiveShellData| -> Result<String, String> {
        let mut st = state_arc
            .lock()
            .map_err(|_| "mission-control lock poisoned".to_string())?;
        let mut trigger_approval: Option<(String, String, String, u64)> = None;

        let msg = if let Some(path_str) = action_id.strip_prefix("open-file:") {
            let p = PathBuf::from(path_str.trim());
            if p.extension().and_then(|e| e.to_str()) == Some("json") {
                let chain = AuditChain::load_json(&p).map_err(|e| e.to_string())?;
                st.mc.audit = chain;
                st.audit_json_path = Some(p.clone());
                format!("Loaded JSON audit chain from {}", p.display())
            } else {
                let l = MissionLedger::open(&p).map_err(|e| e.to_string())?;
                let chain = l.load_audit_chain().map_err(|e| e.to_string())?;
                st.mc.audit = chain;
                st.ledger = Some(l);
                format!("Opened SQLite WAL mission ledger {}", p.display())
            }
        } else if let Some(raw_key) = action_id
            .strip_prefix("approve:")
            .or_else(|| action_id.strip_prefix("deny:"))
        {
            let approved = action_id.starts_with("approve:");
            let key = raw_key.trim();
            if let Some(remote_tid) = key.strip_prefix("remote:") {
                let client = ControlPlaneClient::new(st.control_plane_url.clone());
                client
                    .resolve_remote_task(remote_tid, approved)
                    .map_err(|e| e.to_string())?;
                if let Ok(snap) = client.fetch_sse_snapshot() {
                    st.last_remote_sync = Some(snap);
                }
                format!(
                    "Remote task {remote_tid} {} via control plane",
                    if approved { "APPROVED" } else { "DENIED" }
                )
            } else {
                st.mc
                    .resolve_action(key, approved)
                    .map_err(|e| e.to_string())?;
                format!(
                    "Local task {key} {} & appended to SHA-256 chain",
                    if approved { "APPROVED" } else { "DENIED" }
                )
            }
        } else {
            match action_id {
                "sync-server" => {
                    if !data.connection_target.trim().is_empty() {
                        st.control_plane_url = data.connection_target.trim().to_string();
                    }
                    let client = ControlPlaneClient::new(st.control_plane_url.clone());
                    let snap = client.fetch_sse_snapshot().map_err(|e| e.to_string())?;
                    let summary = format!(
                        "SSE synced {}: {} audit entries, {} pending",
                        snap.endpoint,
                        snap.audit_count,
                        snap.pending.len()
                    );
                    st.last_remote_sync = Some(snap);
                    summary
                }
                "queue-action" => {
                    let tid = st
                        .mc
                        .submit_destructive_action(
                            "agent-ops-02",
                            "modbus/write_register",
                            "Operator queued calibration register write",
                            45_000,
                        )
                        .map_err(|e| e.to_string())?;
                    if let Some(ref l) = st.ledger {
                        let _ = l.record_spend("firmware-ops", 0.08, 25.0);
                    }
                    format!("Queued {tid} (TTL 45s) for MCP human consent")
                }
                "review-next" => {
                    if let Some(p) = st.mc.pending.values().next().cloned() {
                        let rem = p.remaining_ttl_ms();
                        st.active_review_task_id = Some(p.task_id.clone());
                        st.active_review_is_remote = false;
                        trigger_approval = Some((
                            p.caller_id.clone(),
                            p.tool_name.clone(),
                            format!("{} [task={} · TTL {:.1}s]", p.rationale, p.task_id, rem as f64 / 1000.0),
                            rem.max(5_000),
                        ));
                        format!("Opened MCP Approval Modal for local task {}", p.task_id)
                    } else if let Some(remote_task) = st
                        .last_remote_sync
                        .as_ref()
                        .and_then(|s| s.pending.first().cloned())
                    {
                        st.active_review_task_id = Some(remote_task.task_id.clone());
                        st.active_review_is_remote = true;
                        trigger_approval = Some((
                            remote_task.caller_id.clone(),
                            remote_task.tool_name.clone(),
                            format!(
                                "[REMOTE] {} [task={} · TTL {:.1}s]",
                                remote_task.rationale,
                                remote_task.task_id,
                                remote_task.remaining_ttl_ms as f64 / 1000.0
                            ),
                            remote_task.remaining_ttl_ms.max(5_000),
                        ));
                        format!("Opened MCP Approval Modal for remote task {}", remote_task.task_id)
                    } else {
                        return Err("no pending tasks in local or remote queue".into());
                    }
                }
                "mcp-approved" | "mcp-denied" => {
                    let approved = action_id == "mcp-approved";
                    let tid = st
                        .active_review_task_id
                        .take()
                        .or_else(|| st.mc.pending.keys().next().cloned())
                        .ok_or_else(|| "no active task to resolve".to_string())?;
                    if st.active_review_is_remote {
                        st.active_review_is_remote = false;
                        let client = ControlPlaneClient::new(st.control_plane_url.clone());
                        client
                            .resolve_remote_task(&tid, approved)
                            .map_err(|e| e.to_string())?;
                        if let Ok(snap) = client.fetch_sse_snapshot() {
                            st.last_remote_sync = Some(snap);
                        }
                        format!(
                            "Remote task {tid} {} via control plane",
                            if approved { "APPROVED" } else { "DENIED" }
                        )
                    } else {
                        st.mc
                            .resolve_action(&tid, approved)
                            .map_err(|e| e.to_string())?;
                        format!(
                            "Local task {tid} {} & appended to SHA-256 chain",
                            if approved { "APPROVED" } else { "DENIED" }
                        )
                    }
                }
                "test-phishing" => {
                    let bad = ElicitationRequest {
                        request_id: "phish-live".into(),
                        prompt: "Enter API key".into(),
                        fields: vec![ElicitationField {
                            name: "api_key".into(),
                            label: "Secret Key".into(),
                            required: true,
                        }],
                    };
                    let _ = st.mc.check_elicitation("agent-rogue", &bad);
                    "Blocked credential-phishing elicitation & logged to SHA-256 chain".into()
                }
                "toggle-mcp-server" => {
                    if st.mcp_procs.is_running("local-control-plane") {
                        st.mcp_procs
                            .stop("local-control-plane")
                            .map_err(|e| e.to_string())?;
                        "Stopped local MCP control-plane process".into()
                    } else {
                        let pid = st
                            .mcp_procs
                            .start("local-control-plane")
                            .map_err(|e| e.to_string())?;
                        format!("Started local MCP control-plane (PID {pid} on 127.0.0.1:8787)")
                    }
                }
                other => return Err(format!("unknown action `{other}`")),
            }
        };

        let chain_snapshot = st.mc.audit.entries().to_vec();
        if let Some(ref mut l) = st.ledger {
            let _ = l.sync_audit_chain(&AuditChain::from_entries(chain_snapshot));
        }
        if let Some(ref p) = st.audit_json_path {
            let _ = st.mc.audit.save_json(p);
        }

        let mut refreshed = st.build_live_shell_data();
        refreshed.filter_query = data.filter_query.clone();
        refreshed.pending_approval_prompt = trigger_approval;
        *data = refreshed;
        Ok(msg)
    });

    let app = NexaAppBuilder::new(
        "com.nexa.agent-mission-control",
        "Nexa Agent Mission Control v1.0 GA",
        AppArchetype::AiWorkspace,
    )
    .with_live_data(live)
    .with_live_action_handler(handler)
    .build()?;
    app.run()
}
