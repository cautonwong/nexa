mod protocol;

use std::env;

use nexa_sdk::NexaAppBuilder;
use nexa_sdk::core::{AppArchetype, InspectorCardData};
use nexa_sdk::gpui_host::{
    LiveActionSpec, LiveDataRow, LiveShellData, StatusBarJobCapsule,
};
use protocol::{EnvelopeStatus, EnvelopeSummary, HardwareBridge, StubHardwareBridge};

fn build_shell_data(control_plane_url: &str, envelopes: &[EnvelopeSummary]) -> LiveShellData {
    let bridge = StubHardwareBridge;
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
        header_subtitle: format!("AutoForge M0 Command Shell · {}", control_plane_url),
        status_badge: if bridge.is_connected() {
            "HIL CONNECTED".into()
        } else {
            "M0 STANDBY (HIL STUB)".into()
        },
        tab_titles: vec![
            format!("Envelopes ({})", rows.len()),
            "P0 Alerts & Tray".into(),
        ],
        actions: vec![LiveActionSpec {
            id: "refresh-state".into(),
            label: "Sync Control Plane".into(),
            primary: true,
        }],
        filter_query: String::new(),
        chart_title: None,
        chart_badge: None,
        waveform_summary: Some(format!(
            "Control Plane: {} · HardwareBridge: stub (M3)",
            control_plane_url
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
            label: "WS Ready (M0)".into(),
            progress_ratio: 1.0,
            eta_ms: None,
            cancellable: false,
        }),
        undo_action_id: None,
        connection_target: control_plane_url.into(),
        auto_poll_action_id: Some("refresh-state".into()),
        pending_approval_prompt: None,
        inspector_cards: vec![InspectorCardData {
            id: "autoforge-posture".into(),
            title: "控制面边界".into(),
            badge: "M0".into(),
            priority: 100,
            rows: vec![
                ("拖拽画布".into(), "apps/web-console (React Flow)".into()),
                ("串口 / HIL 桥接".into(), "M3 Stub (HardwareBridge)".into()),
            ],
        }],
        bottom_log_lines: vec![format!(
            "[nexa-autoforge] ready · control_plane={}",
            control_plane_url
        )],
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let sample = vec![EnvelopeSummary {
        envelope_id: "env-m0-seed-001".into(),
        gate_id: "G2_ALPHA".into(),
        from_role: "backend-role".into(),
        status: EnvelopeStatus::Verifying,
    }];
    let control_plane_url = "http://127.0.0.1:8080".to_string();

    if nexa_sdk::try_handle_platform_cli("Nexa AutoForge Shell", &args, || {
        Ok(build_shell_data(&control_plane_url, &sample))
    })? {
        return Ok(());
    }

    if args.iter().any(|a| a == "--headless") {
        if args.iter().any(|a| a == "--json") {
            println!("{}", serde_json::to_string_pretty(&sample)?);
        } else {
            println!("nexa-autoforge ready (control_plane={})", control_plane_url);
        }
        return Ok(());
    }

    let app = NexaAppBuilder::new(
        "com.nexa.autoforge",
        "Nexa AutoForge Command Shell",
        AppArchetype::AiWorkspace,
    )
    .with_live_data(build_shell_data(&control_plane_url, &sample))
    .build()?;
    app.run()
}
