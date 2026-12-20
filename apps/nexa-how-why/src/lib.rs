//! Nexa How & Why — Dedicated `/how`, `/why` & C/C++ `/arch` Multi-Workspace Codebase Explorer (Nexa Flagship App #6).
//!
//! Features:
//! - Multi-workspace tabs (`+` to open multiple independent local repositories side by side)
//! - Dual-protocol AI client: Anthropic Claude (`/v1/messages`) + OpenAI-compatible (`/v1/chat/completions`)
//! - Live `/models` discovery when selecting an AI URL + direct dropdown model switching
//! - Instant (< 50 ms) local `/how`, `/why`, and C/C++ DDD/Clean Architecture `/arch` dependency graph + SVG export
//! - Token-saving by design: local symbol pruner + pre-scan SQLite 0-token cache + real-time token meter.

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

use crate::ai_client::{AiProviderConfig, AiProviderKind};
use crate::repo_engine::QueryMode;
use crate::tokens::TokenBudgetConfig;
use crate::workspace::MultiWorkspaceHub;

fn default_app_data_dir(app_name: &str) -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library/Application Support"))
        .unwrap_or_else(env::temp_dir);
    #[cfg(target_os = "windows")]
    let base = env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(env::temp_dir);
    #[cfg(not(any(unix, target_os = "windows")))]
    let base = env::temp_dir();

    let dir = base.join(app_name);
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    dir
}

pub fn run_with_args(mut raw_args: Vec<String>) -> Result<()> {
    let mut args = vec!["nexa-how-why".to_string()];
    args.append(&mut raw_args);

    let mut repos: Vec<PathBuf> = Vec::new();
    let mut query_override: Option<(Option<QueryMode>, String)> = None;
    let mut ai_config = AiProviderConfig::default();
    let mut ai_key_arg: Option<String> = None;
    let mut ai_model_override: Option<String> = None;
    let mut budget = TokenBudgetConfig::default();
    let mut export_svg_path: Option<PathBuf> = None;
    let mut list_models = false;
    let mut headless = false;
    let mut json_mode = false;
    let mut mcp_stdio = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" if i + 1 < args.len() => {
                repos.push(PathBuf::from(&args[i + 1]));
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
                ai_config.set_base_url(args[i + 1].clone());
                ai_config.enabled = true;
                i += 2;
            }
            "--provider" if i + 1 < args.len() => {
                let p = args[i + 1].to_ascii_lowercase();
                if p.contains("claude") || p.contains("anthropic") {
                    ai_config.provider = AiProviderKind::AnthropicClaude;
                    if ai_config.base_url == "https://api.openai.com/v1" {
                        ai_config.set_base_url("https://api.anthropic.com/v1".into());
                    }
                } else {
                    ai_config.provider = AiProviderKind::OpenAiCompat;
                }
                i += 2;
            }
            "--ai-model" if i + 1 < args.len() => {
                ai_model_override = Some(args[i + 1].clone());
                ai_config.enabled = true;
                i += 2;
            }
            "--ai-key" if i + 1 < args.len() => {
                ai_key_arg = Some(args[i + 1].clone());
                ai_config.enabled = true;
                i += 2;
            }
            "--list-models" => {
                list_models = true;
                headless = true;
                i += 1;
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

    if let Some(m) = ai_model_override {
        ai_config.model = m;
    }

    let state_dir = default_app_data_dir("nexa-how-why");
    let cache_path = state_dir.join("how_why_cache.sqlite");
    let vault_path = state_dir.join("ai_keyring.vault");

    let mut hub = MultiWorkspaceHub::open_initial(repos, cache_path, vault_path, ai_config, budget)?;

    if let Some(ref key) = ai_key_arg {
        hub.set_ai_key_all(key)?;
    }

    if nexa_sdk::try_handle_platform_cli("nexa-how-why", &args, || Ok(hub.build_live_shell_data()))? {
        return Ok(());
    }

    if mcp_stdio {
        return run_mcp_stdio_loop(&mut hub);
    }

    if list_models {
        let status = hub.refresh_model_list();
        let ws = hub.active();
        if json_mode {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "provider": ws.ai_config.provider,
                    "base_url": ws.ai_config.base_url,
                    "active_model": ws.ai_config.model,
                    "available_models": ws.ai_config.available_models,
                    "status": status,
                }))?
            );
        } else {
            println!("{status}");
            for m in &ws.ai_config.available_models {
                let mark = if m == &ws.ai_config.model { "●" } else { "○" };
                println!("  {mark} {m}");
            }
        }
        return Ok(());
    }

    if let Some((forced, q)) = query_override {
        hub.active_mut().ask(&q, forced)?;
    }

    if let Some(ref svg_path) = export_svg_path {
        hub.active_mut().export_visual_svg(svg_path)?;
    }

    if headless {
        let ws = hub.active();
        if json_mode {
            let out = json!({
                "app": "nexa-how-why",
                "workspaces_open": hub.workspaces.len(),
                "active_workspace_idx": hub.active_idx,
                "provider": ws.ai_config.provider,
                "active_model": ws.ai_config.model,
                "available_models": ws.ai_config.available_models,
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
                "🧭 Nexa How & Why [{}] (WS {}/{}) — {}",
                ws.active_mode.as_slash(),
                hub.active_idx + 1,
                hub.workspaces.len(),
                ws.last_report.query
            );
            println!("🪙 {}", ws.ledger.snapshot.badge_text());
            println!(
                "🤖 {} · {} ({} models in dropdown)",
                ws.ai_config.provider.display_name(),
                ws.ai_config.model,
                ws.ai_config.available_models.len()
            );
            println!(
                "📂 Repo: {} (HEAD {})",
                ws.last_report.repo_path, ws.last_report.repo_head_sha
            );
            println!("⚡ Elapsed: {:.1} ms", ws.last_report.elapsed_ms);
            println!("Overview: {}", ws.last_report.overview);
        }
        return Ok(());
    }

    let initial_live = hub.build_live_shell_data();
    let shared = Arc::new(Mutex::new(hub));
    let shared_for_handler = Arc::clone(&shared);

    let handler: nexa_sdk::gpui_host::LiveActionHandler = Arc::new(
        move |action_id: &str, live: &mut LiveShellData| -> std::result::Result<String, String> {
            let mut guard = shared_for_handler
                .lock()
                .map_err(|_| "workspace hub lock poisoned".to_string())?;

            // Sync editable target box: if an HTTP(S) URL is entered, auto-detect Claude/OpenAI and fetch /models!
            let target = live.connection_target.trim().to_string();
            if !target.is_empty() && target != guard.active().repo_root.display().to_string() {
                if target.starts_with("http://") || target.starts_with("https://") {
                    if target != guard.active().ai_config.base_url {
                        let _ = guard.set_ai_url_and_fetch_models(&target);
                    }
                } else {
                    let p = PathBuf::from(&target);
                    if p.exists() {
                        guard.active_mut().repo_root = p;
                    }
                }
            }
            let current_query = live.filter_query.trim().to_string();

            let msg = match action_id {
                "ask_how" => guard
                    .active_mut()
                    .ask(&current_query, Some(QueryMode::How))
                    .map_err(|e| e.to_string())?,
                "ask_why" => guard
                    .active_mut()
                    .ask(&current_query, Some(QueryMode::Why))
                    .map_err(|e| e.to_string())?,
                "ask_arch" => guard
                    .active_mut()
                    .ask("/arch", Some(QueryMode::Arch))
                    .map_err(|e| e.to_string())?,
                "new_workspace" => {
                    let bridge = SystemDesktopBridge;
                    let spec = FileDialogSpec {
                        title: "Open new Workspace: select any file inside target repository".into(),
                        extensions: vec!["toml".into(), "json".into(), "rs".into(), "c".into(), "h".into(), "cpp".into()],
                        multiple: false,
                    };
                    let repo_dir = match bridge.open_file_dialog(&spec) {
                        Ok(paths) if !paths.is_empty() => paths[0]
                            .parent()
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| paths[0].clone()),
                        _ => guard.active().repo_root.clone(),
                    };
                    guard.add_workspace(repo_dir).map_err(|e| e.to_string())?
                }
                "next_workspace" => guard.next_workspace(),
                "close_workspace" => guard.close_active_workspace(),
                "select_repo" => {
                    let bridge = SystemDesktopBridge;
                    let spec = FileDialogSpec {
                        title: "Select any file inside target local Git repository".into(),
                        extensions: vec!["toml".into(), "json".into(), "rs".into(), "c".into(), "h".into(), "cpp".into(), "md".into()],
                        multiple: false,
                    };
                    match bridge.open_file_dialog(&spec) {
                        Ok(paths) if !paths.is_empty() => {
                            let chosen = paths[0].clone();
                            let repo_dir = chosen
                                .parent()
                                .map(Path::to_path_buf)
                                .unwrap_or(chosen);
                            guard
                                .active_mut()
                                .set_repo_root(repo_dir)
                                .map_err(|e| e.to_string())?
                        }
                        Ok(_) => "Repository selection cancelled".into(),
                        Err(e) => {
                            format!("Native dialog unavailable ({e}); type repo path in header box")
                        }
                    }
                }
                "fetch_models" => guard.refresh_model_list(),
                "cycle_model" => guard.cycle_model(),
                "toggle_ai" => {
                    let enabled = !guard.active().ai_config.enabled;
                    for ws in &mut guard.workspaces {
                        ws.ai_config.enabled = enabled;
                    }
                    if enabled {
                        format!(
                            "🤖 {} ENABLED ({} · max {} in / {} out tok)",
                            guard.active().ai_config.provider.display_name(),
                            guard.active().ai_config.model,
                            guard.active().ledger.budget.max_context_tokens,
                            guard.active().ai_config.max_output_tokens
                        )
                    } else {
                        "⚡ Switched to Local Instant 0-Token Mode".into()
                    }
                }
                "export_svg" => {
                    let out = env::temp_dir().join("nexa-how-why").join(format!(
                        "nexa-ws{}-{}.svg",
                        guard.active_idx + 1,
                        guard.active().active_mode.as_slash().trim_start_matches('/')
                    ));
                    guard
                        .active_mut()
                        .export_visual_svg(&out)
                        .map_err(|e| e.to_string())?;
                    format!("✨ Visual SVG exported to {}", out.display())
                }
                "reset_tokens" => {
                    guard.active_mut().ledger.reset();
                    "🪙 Active workspace token meter reset to 0".into()
                }
                _ => format!("Unknown action: {action_id}"),
            };

            *live = guard.build_live_shell_data();
            Ok(msg)
        },
    );

    NexaAppBuilder::new(
        "com.nexa.how-why",
        "Nexa How & Why — Multi-Workspace Codebase Explorer",
        AppArchetype::AiWorkspace,
    )
    .with_live_data(initial_live)
    .with_live_action_handler(handler)
    .build()
    .context("failed to build Nexa How & Why app")?
    .run()
}

/// Stateless MCP `2026-07-28` JSON-RPC stdio server exposing `how/explain`, `why/investigate`, and `arch/check_deps`.
fn run_mcp_stdio_loop(hub: &mut MultiWorkspaceHub) -> Result<()> {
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
                match hub.active_mut().ask(query, Some(mode)) {
                    Ok(_) => {
                        let ws = hub.active();
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "report": ws.last_report,
                                "arch_report": ws.last_arch_report,
                                "token_usage": ws.ledger.snapshot
                            }
                        })
                    }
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
