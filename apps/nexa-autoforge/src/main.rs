#![allow(dead_code)]

mod bot_foundry;
mod catalog;
mod cli;
mod connector;
mod ed25519_rfc8032;
mod edge;
mod enterprise;
mod event_stream;
mod hil_bridge;
mod meta_forge;
mod org;
mod protocol;
mod tray;
#[cfg(feature = "gpui-host")]
mod view;
mod view_model;
mod workspace;

use std::env;

use nexa_sdk::NexaAppBuilder;
use nexa_sdk::core::{AppArchetype, InspectorCardData};
use nexa_sdk::gpui_host::{
    LiveActionSpec, LiveDataRow, LiveShellData, StatusBarJobCapsule,
};
use protocol::{
    ControlPlaneEvent, ControlPlaneEventKind, EnvelopeStatus, EnvelopeSummary, HardwareBridge,
};
use tray::TrayNotifier;

use crate::ed25519_rfc8032::Ed25519Keypair;
use crate::hil_bridge::{HilBridgeDaemon, SimHilConfig, SimHilDriver};

fn build_shell_data(control_plane_url: &str, envelopes: &[EnvelopeSummary]) -> LiveShellData {
    let mut notifier = TrayNotifier::new(control_plane_url);
    notifier.ingest_event(ControlPlaneEvent {
        event_id: "evt-m3-init-001".into(),
        envelope_id: "env-m3-seed-001".into(),
        gate_id: "G1_SPEC_LOCK".into(),
        kind: ControlPlaneEventKind::PendingLegalSignoff,
        title: "pending legal/safety signoff".into(),
        timestamp_utc: "2026-12-20T14:00:00Z".into(),
    });
    let badge = notifier.badge_state();
    let daemon = HilBridgeDaemon::new(SimHilDriver::new(SimHilConfig::default()));

    let rows: Vec<LiveDataRow> = envelopes
        .iter()
        .map(|e| LiveDataRow {
            key: e.envelope_id.clone(),
            label: format!("[{}] {}", e.gate_id, e.from_role),
            value: format!("{:?}", e.status),
            tag: Some(format!("{:?}", e.status).to_uppercase()),
            highlight: matches!(
                e.status,
                EnvelopeStatus::Blocked | EnvelopeStatus::NeedsArbitration
            ),
        })
        .collect();

    LiveShellData {
        header_subtitle: format!("AutoForge M3-PR1 Command Shell - {}", control_plane_url),
        status_badge: if daemon.is_connected() {
            "HIL SIM READY".into()
        } else {
            "HIL DISCONNECTED".into()
        },
        tab_titles: vec![
            format!("Envelopes ({})", rows.len()),
            format!("P0 Alerts & Tray ({})", badge.unread_count),
        ],
        actions: vec![
            LiveActionSpec {
                id: "refresh-state".into(),
                label: "Sync Control Plane".into(),
                primary: true,
            },
            LiveActionSpec {
                id: "run-sim-hil".into(),
                label: "Run Sim HIL".into(),
                primary: false,
            },
        ],
        filter_query: String::new(),
        chart_title: None,
        chart_badge: None,
        waveform_summary: Some(format!(
            "WS: {} | HIL Bridge: SimHilDriver + Serial/SCPI slots",
            notifier.ws_endpoint()
        )),
        oscilloscope: None,
        hex_disasm_link: None,
        mail_suite: None,
        chart_points: vec![],
        rows,
        selected_row: Some(0),
        contextual_inspector: None,
        active_job: Some(StatusBarJobCapsule {
            job_id: "autoforge-ws".into(),
            label: format!("Tray {:?} ({})", badge.severity, badge.unread_count),
            progress_ratio: 1.0,
            eta_ms: None,
            cancellable: false,
        }),
        undo_action_id: None,
        connection_target: control_plane_url.into(),
        auto_poll_action_id: Some("refresh-state".into()),
        pending_approval_prompt: badge.banner_text.map(|msg| ("evt-m3-init-001".into(), "G1_SPEC_LOCK".into(), msg, badge.unread_count as u64)),
        inspector_cards: vec![InspectorCardData {
            id: "autoforge-posture".into(),
            title: "M3 Bridge & Tray".into(),
            badge: "M3-PR1".into(),
            priority: 100,
            rows: vec![
                ("Canvas".into(), "apps/web-console (React Flow)".into()),
                ("Tray Alert".into(), "/api/v1/ws/events (RBAC 5 roles)".into()),
                ("Serial/PSU/HIL".into(), "SimHilDriver + Ed25519 evidence".into()),
            ],
        }],
        bottom_log_lines: vec![format!(
            "[nexa-autoforge] ready | control_plane={} | ws={}",
            control_plane_url,
            notifier.ws_endpoint()
        )],
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let sample = vec![EnvelopeSummary {
        envelope_id: "env-m3-seed-001".into(),
        gate_id: "G1_SPEC_LOCK".into(),
        from_role: "ee-schematic-power-role".into(),
        status: EnvelopeStatus::WaitingPhysicalInput,
    }];
    let control_plane_url = "http://127.0.0.1:8080".to_string();

    if nexa_sdk::try_handle_platform_cli("Nexa AutoForge Shell", &args, || {
        Ok(build_shell_data(&control_plane_url, &sample))
    })? {
        return Ok(());
    }

    if matches!(
        args.first().map(String::as_str),
        Some("events" | "connector" | "catalog" | "org" | "process")
    ) {
        match cli::run(&args) {
            Ok(code) => std::process::exit(code),
            Err(msg) => {
                eprintln!("{msg}");
                std::process::exit(1);
            }
        }
    }

    if args.iter().any(|a| a == "--headless") {
        if args.iter().any(|a| a == "--sim-hil-evidence") {
            let mut daemon = HilBridgeDaemon::new(SimHilDriver::new(SimHilConfig::default()));
            let kp = Ed25519Keypair::from_seed([42u8; 32]);
            let report = daemon.run_verification_cycle(
                "HIL-SAMPLE-001",
                b"autoforge-fw-m3-pr1-demo",
                "2026-12-20T14:00:00Z",
                &kp,
            )?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        if args.iter().any(|a| a == "--json") {
            println!("{}", serde_json::to_string_pretty(&sample)?);
        } else {
            println!("nexa-autoforge ready (control_plane={})", control_plane_url);
        }
        return Ok(());
    }

    let state_path = arg_value(&args, "--state").map(std::path::PathBuf::from);
    let workspace = std::sync::Arc::new(std::sync::Mutex::new(
        workspace::AutoForgeWorkspace::open_or_seed(&control_plane_url, state_path)?,
    ));
    let builder = NexaAppBuilder::new(
        "com.nexa.autoforge",
        "Nexa AutoForge Command Shell",
        AppArchetype::AiWorkspace,
    );
    #[cfg(feature = "gpui-host")]
    let builder = builder.with_custom_root(view::custom_root(std::sync::Arc::clone(&workspace)));
    #[cfg(not(feature = "gpui-host"))]
    let builder = builder.with_live_data(build_shell_data(&control_plane_url, &sample));
    let _ = &workspace;
    let app = builder.build()?;
    app.run()
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}
