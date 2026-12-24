#![allow(dead_code)]

mod bot_foundry;
mod catalog;
mod cli;
mod config_studio;
mod connector;
mod control_plane_server;
mod ed25519_rfc8032;
mod edge;
mod enterprise;
mod event_stream;
mod hil_bridge;
mod meta_forge;
mod mission_engine;
mod org;
mod protocol;
mod tray;
#[cfg(feature = "gpui-host")]
mod view;
#[cfg(feature = "gpui-host")]
mod view_command;
#[cfg(feature = "gpui-host")]
mod view_holding;
mod view_model;
#[cfg(feature = "gpui-host")]
mod view_studio;
#[cfg(feature = "gpui-host")]
mod view_theme;
mod worker_runner;
mod workspace;

use std::env;

use nexa_sdk::NexaAppBuilder;
use nexa_sdk::core::AppArchetype;
use protocol::{EnvelopeStatus, EnvelopeSummary};

use crate::ed25519_rfc8032::Ed25519Keypair;
use crate::hil_bridge::{HilBridgeDaemon, SimHilConfig, SimHilDriver};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let sample = vec![EnvelopeSummary {
        envelope_id: "env-m3-seed-001".into(),
        gate_id: "G1_SPEC_LOCK".into(),
        from_role: "ee-schematic-power-role".into(),
        status: EnvelopeStatus::WaitingPhysicalInput,
    }];
    let control_plane_url = arg_value(&args, "--control-plane")
        .unwrap_or_else(|| "http://127.0.0.1:8080".to_string());
    let state_path = if args.iter().any(|a| a == "--ephemeral") {
        None
    } else {
        Some(std::path::PathBuf::from(
            arg_value(&args, "--state").unwrap_or_else(|| "autoforge-state.json".into()),
        ))
    };

    if nexa_sdk::try_handle_platform_cli("Nexa AutoForge · Virtual Enterprise OS", &args, || {
        let ws = workspace::AutoForgeWorkspace::open_or_seed(&control_plane_url, None)?;
        Ok(ws.build_live_shell_data())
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

    let workspace = std::sync::Arc::new(std::sync::Mutex::new(
        workspace::AutoForgeWorkspace::open_or_seed(&control_plane_url, state_path)?,
    ));
    let listen_addr = arg_value(&args, "--listen").unwrap_or_else(|| "127.0.0.1:18790".to_string());
    if let Err(err) = control_plane_server::spawn_control_plane_server(std::sync::Arc::clone(&workspace), &listen_addr) {
        eprintln!("nexa-autoforge warning: {err}");
    }
    let builder = NexaAppBuilder::new(
        "com.nexa.autoforge",
        "Nexa AutoForge · Virtual Enterprise OS",
        AppArchetype::AiWorkspace,
    );
    #[cfg(feature = "gpui-host")]
    let builder = builder.with_custom_root(view::custom_root(std::sync::Arc::clone(&workspace)));
    #[cfg(not(feature = "gpui-host"))]
    let builder = {
        let live = workspace
            .lock()
            .map(|w| w.build_live_shell_data())
            .map_err(|_| anyhow::anyhow!("workspace lock poisoned"))?;
        builder.with_live_data(live)
    };
    let _ = &workspace;
    let app = builder.build()?;
    app.run()
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}
