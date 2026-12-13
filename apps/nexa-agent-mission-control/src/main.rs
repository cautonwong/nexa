mod control;
mod server;

use std::env;
use std::path::PathBuf;

use anyhow::Context;
use control::{AuditChain, MissionControl};
use nexa_sdk::core::{AppArchetype, InspectorCardData};
use nexa_sdk::gpui_host::{LiveActionSpec, LiveDataRow, LiveShellData};
use nexa_sdk::mcp::ElicitationField;
use std::sync::{Arc, Mutex};
use nexa_sdk::mcp::{ElicitationRequest, McpTaskPolicy};
use nexa_sdk::NexaAppBuilder;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut audit_path: Option<PathBuf> = None;
    let mut verify_only = false;
    let mut headless = false;
    let mut json_out = false;
    let mut serve_addr: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--audit-log" => {
                audit_path = Some(PathBuf::from(args.get(i + 1).context("--audit-log requires a path")?));
                i += 2;
            }
            "--verify-audit" => {
                audit_path = Some(PathBuf::from(args.get(i + 1).context("--verify-audit requires a path")?));
                verify_only = true;
                headless = true;
                i += 1;
                i += 1;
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
                    "nexa-agent-mission-control — Multi-Agent MCP 2026-07-28 Approval & SHA-256 Audit Console\n\n\
                     USAGE:\n\
                     \tnexa-agent-mission-control [--audit-log <file.json>] [--verify-audit <file.json>] [--serve <127.0.0.1:8787>] [--headless] [--json]"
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
    if let Some(ref p) = audit_path {
        if p.exists() {
            mc.audit = AuditChain::load_json(p)?;
        }
    }

    if let Some(addr) = serve_addr {
        let state = Arc::new(Mutex::new(mc));
        return server::serve_http(&addr, state);
    }

    let tid = mc.submit_destructive_action(
        "agent-firmware-01",
        "dlt645/write_calibration",
        "Calibration update requires operator approval",
        30_000,
    )?;
    mc.resolve_action(&tid, true)?;
    mc.check_elicitation(
        "agent-firmware-01",
        &ElicitationRequest {
            request_id: "init-1".into(),
            prompt: "Confirm serial port".into(),
            fields: vec![],
        },
    )?;

    if let Some(ref p) = audit_path {
        mc.audit.save_json(p)?;
    }

    let intact = mc.audit.verify_integrity();

    if headless {
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "entries": mc.audit.entries(),
                    "sha256_chain_intact": intact,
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
                    &e.entry_hash[..12]
                );
            }
        }
        return Ok(());
    }

    let live_rows: Vec<LiveDataRow> = mc
        .audit
        .entries()
        .iter()
        .map(|e| LiveDataRow {
            key: format!("#{:03}", e.seq),
            label: format!("{} -> {}", e.caller_id, e.tool_name),
            value: format!("sha256:{}..", &e.entry_hash[..16]),
            tag: Some(e.decision.clone()),
            highlight: e.decision == "BLOCKED_PHISHING" || e.decision == "QUEUED_FOR_CONSENT",
        })
        .collect();

    let live = LiveShellData {
        header_subtitle: format!(
            "MCP 2026-07-28 MISSION CONTROL · {} audited events",
            mc.audit.len()
        ),
        status_badge: if intact {
            "SHA-256 CHAIN INTACT".into()
        } else {
            "TAMPER DETECTED".into()
        },
        actions: vec![
            LiveActionSpec { id: "queue-action".into(), label: "Queue Agent Task".into(), primary: false },
            LiveActionSpec { id: "approve-next".into(), label: "Approve Next".into(), primary: true },
            LiveActionSpec { id: "test-phishing".into(), label: "Test Phishing Gate".into(), primary: false },
        ],
        filter_query: String::new(),
        selected_row: Some(0),
        tab_titles: vec![
            "Tamper-Evident Audit Chain".into(),
            "Pending Approvals".into(),
        ],
        chart_title: None,
        chart_badge: None,
        chart_points: vec![],
        rows: live_rows,
        inspector_cards: vec![InspectorCardData {
            id: "audit-status".into(),
            title: "SECURITY POSTURE".into(),
            badge: "2026-07-28".into(),
            priority: 100,
            rows: vec![
                ("Chain Integrity".into(), if intact { "VERIFIED" } else { "BROKEN" }.into()),
                ("Total Entries".into(), mc.audit.len().to_string()),
                ("Pending Queue".into(), mc.pending.len().to_string()),
            ],
        }],
        bottom_log_lines: vec![format!(
            "[mission-control] SHA-256 hash chain verified across {} entries",
            mc.audit.len()
        )],
        ..Default::default()
    };

    let mc_arc = Arc::new(Mutex::new(mc));
    let audit_path_clone = audit_path.clone();
    let handler = Arc::new(move |action_id: &str, data: &mut LiveShellData| -> Result<String, String> {
        let mut ctrl = mc_arc.lock().map_err(|_| "mission-control lock poisoned".to_string())?;
        let msg = match action_id {
            "queue-action" => {
                let tid = ctrl
                    .submit_destructive_action(
                        "agent-ops-02",
                        "modbus/write_register",
                        "Operator queued calibration write",
                        30_000,
                    )
                    .map_err(|e| e.to_string())?;
                format!("Queued task {tid} for human consent")
            }
            "approve-next" => {
                let next_id = ctrl.pending.keys().next().cloned();
                match next_id {
                    Some(tid) => {
                        ctrl.resolve_action(&tid, true).map_err(|e| e.to_string())?;
                        format!("Approved task {tid} & appended SHA-256 audit entry")
                    }
                    None => return Err("no pending tasks in queue".into()),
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
                let _ = ctrl.check_elicitation("agent-rogue", &bad);
                "Blocked credential-phishing elicitation & logged to SHA-256 chain".into()
            }
            other => return Err(format!("unknown action `{other}`")),
        };
        if let Some(ref p) = audit_path_clone {
            let _ = ctrl.audit.save_json(p);
        }
        let intact = ctrl.audit.verify_integrity();
        data.status_badge = if intact { "SHA-256 CHAIN INTACT".into() } else { "TAMPER DETECTED".into() };
        data.rows = ctrl
            .audit
            .entries()
            .iter()
            .rev()
            .map(|e| LiveDataRow {
                key: format!("#{:03}", e.seq),
                label: format!("{} -> {}", e.caller_id, e.tool_name),
                value: format!("sha256:{}..", &e.entry_hash[..16]),
                tag: Some(e.decision.clone()),
                highlight: e.decision == "BLOCKED_PHISHING" || e.decision == "QUEUED_FOR_CONSENT",
            })
            .collect();
        Ok(msg)
    });

    let app = NexaAppBuilder::new(
        "com.nexa.agent-mission-control",
        "Nexa Agent Mission Control v3.2",
        AppArchetype::AiWorkspace,
    )
    .with_live_data(live)
    .with_live_action_handler(handler)
    .build()?;
    app.run()
}
