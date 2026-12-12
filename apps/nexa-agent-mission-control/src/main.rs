mod control;

use std::env;
use std::path::PathBuf;

use anyhow::Context;
use control::{AuditChain, MissionControl};
use nexa_sdk::core::{AppArchetype, InspectorCardData};
use nexa_sdk::gpui_host::{LiveDataRow, LiveShellData};
use nexa_sdk::mcp::{ElicitationRequest, McpTaskPolicy};
use nexa_sdk::NexaAppBuilder;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut audit_path: Option<PathBuf> = None;
    let mut verify_only = false;
    let mut headless = false;
    let mut json_out = false;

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
    if let Some(ref p) = audit_path {
        if p.exists() {
            mc.audit = AuditChain::load_json(p)?;
        }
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
    };

    let app = NexaAppBuilder::new(
        "com.nexa.agent-mission-control",
        "Nexa Agent Mission Control v3.1",
        AppArchetype::AiWorkspace,
    )
    .with_live_data(live)
    .build()?;
    app.run()
}
