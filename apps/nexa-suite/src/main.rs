//! Nexa Suite — BusyBox-style Single-Binary Multicall Launcher for all 6 Native GPUI Apps.
//!
//! Shares a single GPUI + gpui-kit + SQLite + TLS runtime (~20 MB total for all 6 apps).
//! Dispatch priority:
//!   1. `argv[0]` executable stem (e.g. hardlink `nexa-mail.exe` -> `nexa-suite.exe`)
//!   2. First subcommand (`nexa-suite mail`, `nexa-suite meter`, `nexa-suite binary`,
//!      `nexa-suite data`, `nexa-suite agent`, `nexa-suite how-why`)

use std::path::Path;

fn dispatch(app: &str, args: Vec<String>) -> Option<anyhow::Result<()>> {
    match app {
        "meter" | "meter-studio" | "nexa-meter-studio" => Some(nexa_meter_studio::run_with_args(args)),
        "binary" | "binary-inspector" | "nexa-binary-inspector" => Some(nexa_binary_inspector::run_with_args(args)),
        "data" | "data-studio" | "nexa-data-studio" => Some(nexa_data_studio::run_with_args(args)),
        "agent" | "mission-control" | "nexa-agent-mission-control" => Some(nexa_agent_mission_control::run_with_args(args)),
        "mail" | "nexa-mail" => Some(nexa_mail::run_with_args(args)),
        "how-why" | "how" | "why" | "nexa-how-why" => Some(nexa_how_why::run_with_args(args)),
        _ => None,
    }
}

fn main() -> anyhow::Result<()> {
    let mut all_args = std::env::args();
    let argv0 = all_args.next().unwrap_or_default();
    let rest: Vec<String> = all_args.collect();

    let stem = Path::new(&argv0)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if stem != "nexa-suite" && stem != "nexa" {
        if let Some(res) = dispatch(&stem, rest.clone()) {
            return res;
        }
    }

    if let Some((first, tail)) = rest.split_first() {
        let cmd = first.to_ascii_lowercase();
        if let Some(res) = dispatch(&cmd, tail.to_vec()) {
            return res;
        }
    }

    println!("Nexa Suite v18.0 — Single-Binary Native GPUI Platform");
    println!("Usage: nexa-suite <app> [args...]");
    println!();
    println!("Available apps:");
    println!("  meter    (nexa-meter-studio)           Smart Meter & Serial Studio");
    println!("  binary   (nexa-binary-inspector)       Binary & Packet Inspector");
    println!("  data     (nexa-data-studio)            Data & SQLite Studio");
    println!("  agent    (nexa-agent-mission-control)  Agent Mission Control");
    println!("  mail     (nexa-mail)                   Zero-WebView Mail, Calendar & Contacts");
    println!("  how-why  (nexa-how-why)                Multi-Workspace Codebase Explorer");
    println!();
    println!("Tip: Create zero-overhead hardlinks (e.g. `mklink /H nexa-mail.exe nexa-suite.exe`)");
    Ok(())
}
