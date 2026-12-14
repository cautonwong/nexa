//! Nexa How & Why — Dedicated `/how` & `/why` Codebase Explorer (Nexa Flagship App #6).
//!
//! Inspired by Lauren Tan's `pstack` `/how` and `/why` skills:
//! - Left side: local Git repository selector, AI connection config box, and focused `/how` / `/why` dialog
//! - Right side: instant (< 50 ms) visual architecture & Git archaeology canvas with embedded icons
//! - Token-saving by design: local AST/symbol pruner + SQLite HEAD-keyed 0-token cache + real-time token meter.

#![forbid(unsafe_code)]

mod ai_client;
mod arch_graph;
mod repo_engine;
mod tokens;
mod workspace;

use std::env;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use nexa_sdk::NexaAppBuilder;
use nexa_sdk::core::AppArchetype;
use nexa_sdk::gpui_host::LiveShellData;
use nexa_sdk::os::{DesktopBridge, FileDialogSpec, SystemDesktopBridge};
use serde_json::json;

use crate::ai_client::AiProviderConfig;
use crate::repo_engine::QueryMode;
use crate::tokens::TokenBudgetConfig;
use crate::workspace::HowWhyWorkspaceState;

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();

    // Platform CLI handled after workspace initialization below.

    let mut repo_root = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut query_override: Option<(Option<QueryMode>, String)> = None;
    let mut ai_config = AiProviderConfig::default();
    let mut ai_key_arg: Option<String> = None;
    let mut budget = TokenBudgetConfig::default();
    let mut export_svg_path: Option<PathBuf> = None;
    let mut headless = false;
    let mut json_mode = false;
    let mut mcp_stdio = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" if i + 1 < args.len() => {
                repo_root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--how" if i + 1 < args.len() => {
                query_override = Some((Some(QueryMode::How), args[i + 1].clone()));
                headless = true;
                i += 2;
            }
            "--why" if i + 1 < args.len() => {
                query_override = Some((Some(QueryMode::Why), args[i + 1].clone()));
                headless = true;
                i += 2;
            }
            "--arch" => {
                query_override = Some((Some(QueryMode::Arch), "cpp-dependency-audit".into()));
                headless = true;
                i += 1;
            }
            "--ai-url" if i + 1 < args.len() => {
                ai_config.base_url = args[i + 1].clone();
                ai_config.enabled = true;
                i += 2;
            }
            "--ai-model" if i + 1 < args.len() => {
                ai_config.model = args[i + 1].clone();
                ai_config.enabled = true;
                i += 2;
            }
            "--ai-key" if i + 1 < args.len() => {
                ai_key_arg = Some(args[i + 1].clone());
                ai_config.enabled = true;
                i += 2;
            }
            "--max-context-tokens" if i + 1 < args.len() => {
                if let Ok(n) = args[i + 1].parse::<usize>() {
                    budget.max_context_tokens = n.clamp(200, 16_000);
                }
                i += 2;
            }
            "--export-svg" if i + 1 < args.len() => {
                export_svg_path = Some(PathBuf::from(&args[i + 1]));
                headless = true;
                i += 2;
            }
            "--headless" => {
                headless = true;
                i += 1;
            }
            "--json" => {
                json_mode = true;
                headless = true;
                i += 1;
            }
            "--mcp-stdio" => {
                mcp_stdio = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    let state_dir = env::temp_dir().join("nexa-how-why");
    let cache_path = state_dir.join("how_why_cache.sqlite");
    let vault_path = state_dir.join("ai_keyring.vault");

    let mut ws = HowWhyWorkspaceState::initialize(
        repo_root,
        &cache_path,
        vault_path,
        ai_config,
        budget,
    )?;

    if let Some(ref key) = ai_key_arg {
        ws.set_ai_key(key)?;
    }

    if nexa_sdk::try_handle_platform_cli("nexa-how-why", &args, || Ok(ws.build_live_shell_data()))? {
        return Ok(());
    }

    if mcp_stdio {
        return run_mcp_stdio_loop(&mut ws);
    }

    if let Some((forced, q)) = query_override {
        ws.ask(&q, forced)?;
    }

    if let Some(ref svg_path) = export_svg_path {
        ws.export_visual_svg(svg_path)?;
    }

    if headless {
        if json_mode {
            let out = json!({
                "app": "nexa-how-why",
                "mode": ws.active_mode,
                "report": ws.last_report,
                "arch_report": ws.last_arch_report,
                "token_usage": ws.ledger.snapshot,
                "token_badge": ws.ledger.snapshot.badge_text(),
                "svg_exported": ws.last_svg_path.as_ref().map(|p| p.display().to_string()),
                "icons_loaded": ws.icon_registry.len(),
            });
            println!("{}", serde_json::to_string_pretty(&out)?);
        } else {
            println!(
                "🧭 Nexa How & Why [{}] — {}",
                ws.active_mode.as_slash(),
                ws.last_report.query
            );
            println!("🪙 {}", ws.ledger.snapshot.badge_text());
            println!("📂 Repo: {} (HEAD {})", ws.last_report.repo_path, ws.last_report.repo_head_sha);
            println!("⚡ Elapsed: {:.1} ms", ws.last_report.elapsed_ms);
            println!("Overview: {}", ws.last_report.overview);
        }
        return Ok(());
    }

    let initial_live = ws.build_live_shell_data();
    let shared = Arc::new(Mutex::new(ws));
    let shared_for_handler = Arc::clone(&shared);

    let handler: nexa_sdk::gpui_host::LiveActionHandler = Arc::new(
        move |action_id: &str, live: &mut LiveShellData| -> std::result::Result<String, String> {
            let mut guard = shared_for_handler
                .lock()
                .map_err(|_| "workspace state lock poisoned".to_string())?;

            // Sync editable target input box (local repo path or AI endpoint) & query filter box.
            let target = live.connection_target.trim().to_string();
            if !target.is_empty() && target != guard.repo_root.display().to_string() {
                if target.starts_with("http://") || target.starts_with("https://") {
                    guard.ai_config.base_url = target;
                    guard.ai_config.enabled = true;
                } else {
                    let p = PathBuf::from(&target);
                    if p.exists() {
                        guard.repo_root = p;
                    }
                }
            }
            let current_query = live.filter_query.trim().to_string();

            let msg = match action_id {
                "ask_how" => guard
                    .ask(&current_query, Some(QueryMode::How))
                    .map_err(|e| e.to_string())?,
                "ask_why" => guard
                    .ask(&current_query, Some(QueryMode::Why))
                    .map_err(|e| e.to_string())?,
                "ask_arch" => guard
                    .ask("/arch", Some(QueryMode::Arch))
                    .map_err(|e| e.to_string())?,
                "select_repo" => {
                    let bridge = SystemDesktopBridge;
                    let spec = FileDialogSpec {
                        title: "Select any file inside target local Git repository".into(),
                        extensions: vec!["toml".into(), "json".into(), "rs".into(), "md".into()],
                        multiple: false,
                    };
                    match bridge.open_file_dialog(&spec) {
                        Ok(paths) if !paths.is_empty() => {
                            let chosen = paths[0].clone();
                            let repo_dir = chosen
                                .parent()
                                .map(Path::to_path_buf)
                                .unwrap_or(chosen);
                            guard.set_repo_root(repo_dir).map_err(|e| e.to_string())?
                        }
                        Ok(_) => "Repository selection cancelled".into(),
                        Err(e) => format!("Native dialog unavailable ({e}); type repo path in header box"),
                    }
                }
                "toggle_ai" => {
                    guard.ai_config.enabled = !guard.ai_config.enabled;
                    if guard.ai_config.enabled {
                        format!(
                            "🤖 AI enrichment ENABLED ({} · max {} in / {} out tok)",
                            guard.ai_config.model,
                            guard.ledger.budget.max_context_tokens,
                            guard.ai_config.max_output_tokens
                        )
                    } else {
                        "⚡ Switched to Local Instant 0-Token Mode".into()
                    }
                }
                "export_svg" => {
                    let out = env::temp_dir()
                        .join("nexa-how-why")
                        .join(format!("nexa-{}.svg", guard.active_mode.as_slash().trim_start_matches('/')));
                    guard.export_visual_svg(&out).map_err(|e| e.to_string())?;
                    format!("✨ Visual SVG exported to {}", out.display())
                }
                "reset_tokens" => {
                    guard.ledger.reset();
                    "🪙 Session token meter reset to 0".into()
                }
                _ => format!("Unknown action: {action_id}"),
            };

            *live = guard.build_live_shell_data();
            Ok(msg)
        },
    );

    NexaAppBuilder::new(
        "com.nexa.how-why",
        "Nexa How & Why — Codebase Explorer",
        AppArchetype::AiWorkspace,
    )
    .with_live_data(initial_live)
    .with_live_action_handler(handler)
    .build()
    .context("failed to build Nexa How & Why app")?
    .run()
}

/// Stateless MCP `2026-07-28` JSON-RPC stdio server exposing `how/explain` and `why/investigate`.
fn run_mcp_stdio_loop(ws: &mut HowWhyWorkspaceState) -> Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        let id = req.get("id").cloned().unwrap_or(json!(null));
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let resp = match method {
            "server/discover" | "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2026-07-28",
                    "server": "nexa-how-why",
                    "tools": [
                        { "name": "how/explain", "description": "Instant local + compact AI /how architecture mental model" },
                        { "name": "why/investigate", "description": "Git archaeology + 7-source /why rationale investigation" },
                        { "name": "arch/check_deps", "description": "C/C++ DDD & Clean Architecture dependency graph & violation audit" }
                    ]
                }
            }),
            "tools/call" => {
                let name = req
                    .pointer("/params/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("how/explain");
                let query = req
                    .pointer("/params/arguments/query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("architecture");
                let mode = if name.contains("arch") {
                    QueryMode::Arch
                } else if name.contains("why") {
                    QueryMode::Why
                } else {
                    QueryMode::How
                };
                match ws.ask(query, Some(mode)) {
                    Ok(_) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "report": ws.last_report,
                "arch_report": ws.last_arch_report,
                            "token_usage": ws.ledger.snapshot
                        }
                    }),
                    Err(e) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32000, "message": e.to_string() }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("unsupported method: {method}") }
            }),
        };
        writeln!(stdout, "{}", serde_json::to_string(&resp)?)?;
        stdout.flush()?;
    }
    Ok(())
}
