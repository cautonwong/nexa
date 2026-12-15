//! Nexa Desk — Open-Source Self-Hosted Customer Support Desk in a Single Native GPUI Binary
//! (LibreDesk-inspired Nexa Flagship App #7).
//!
//! Features:
//! - Omnichannel Shared Inbox (Live Chat, Email, WhatsApp, API) backed by single-file SQLite
//! - Embedded Live Chat Widget (`http://127.0.0.1:<port>/widget`) & Help Center (`/help`)
//! - Capacity-aware Auto-Assignment (skipping Offline/Away agents), SLA clocks, Macros, Tags
//! - Dual-protocol AI Agent Copilot (Anthropic Claude + OpenAI-compatible / Ollama) + Local KB RAG
//! - CSAT ratings, real-time analytics, outgoing Webhooks (with `X-NexaDesk-Delivery-Id` & retries)
//! - Stateless MCP `2026-07-28` stdio server (`desk/inbox`, `desk/reply`, `desk/kb_search`, `desk/analytics`).

#![forbid(unsafe_code)]

mod copilot;
mod http_server;
mod models;
mod store;
mod workspace;

use std::env;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use nexa_sdk::NexaAppBuilder;
use nexa_sdk::core::AppArchetype;
use nexa_sdk::gpui_host::LiveShellData;
use serde_json::json;

use crate::copilot::{AiConfig, AiProviderKind};
use crate::http_server::EmbeddedDeskServer;
use crate::models::{ChannelKind, ConversationStatus, InboxFilter, Priority};
use crate::workspace::{DeskWorkspace, default_state_paths, normalize_db_path};

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();

    let mut db_override: Option<PathBuf> = None;
    let mut bind_addr = "127.0.0.1:8787".to_string();
    let mut ai_config = AiConfig::default();
    let mut ai_key_arg: Option<String> = None;
    let mut ai_model_override: Option<String> = None;
    let mut ai_url_explicit = false;
    let mut headless = false;
    let mut json_mode = false;
    let mut serve_only = false;
    let mut mcp_stdio = false;
    let mut list_models = false;
    let mut filter_arg = InboxFilter::All;
    let mut search_arg = String::new();
    let mut kb_query: Option<String> = None;
    let mut draft_ticket: Option<i64> = None;
    let mut summary_ticket: Option<i64> = None;
    let mut new_ticket_subject: Option<String> = None;
    let mut new_ticket_body: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--db" if i + 1 < args.len() => {
                db_override = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--bind" if i + 1 < args.len() => {
                bind_addr = args[i + 1].clone();
                i += 2;
            }
            "--provider" if i + 1 < args.len() => {
                let p = args[i + 1].to_ascii_lowercase();
                if p.contains("claude") || p.contains("anthropic") {
                    ai_config.provider = AiProviderKind::AnthropicClaude;
                    if !ai_url_explicit {
                        ai_config.set_base_url("https://api.anthropic.com/v1".into());
                    }
                } else {
                    ai_config.provider = AiProviderKind::OpenAiCompat;
                    if !ai_url_explicit {
                        ai_config.set_base_url("https://api.openai.com/v1".into());
                    }
                }
                i += 2;
            }
            "--ai-url" if i + 1 < args.len() => {
                ai_url_explicit = true;
                ai_config.set_base_url(args[i + 1].clone());
                ai_config.enabled = true;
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
            "--filter" if i + 1 < args.len() => {
                filter_arg = match args[i + 1].to_ascii_lowercase().as_str() {
                    "open" => InboxFilter::Open,
                    "pending" => InboxFilter::Pending,
                    "snoozed" => InboxFilter::Snoozed,
                    "resolved" => InboxFilter::Resolved,
                    "sla" | "sla_alert" => InboxFilter::SlaAlert,
                    _ => InboxFilter::All,
                };
                headless = true;
                i += 2;
            }
            "--search" if i + 1 < args.len() => {
                search_arg = args[i + 1].clone();
                headless = true;
                i += 2;
            }
            "--kb" if i + 1 < args.len() => {
                kb_query = Some(args[i + 1].clone());
                headless = true;
                i += 2;
            }
            "--draft" if i + 1 < args.len() => {
                draft_ticket = args[i + 1].parse::<i64>().ok();
                headless = true;
                i += 2;
            }
            "--summarize" if i + 1 < args.len() => {
                summary_ticket = args[i + 1].parse::<i64>().ok();
                headless = true;
                i += 2;
            }
            "--new-ticket" if i + 2 < args.len() => {
                new_ticket_subject = Some(args[i + 1].clone());
                new_ticket_body = Some(args[i + 2].clone());
                headless = true;
                i += 3;
            }
            "--list-models" => {
                list_models = true;
                headless = true;
                i += 1;
            }
            "--serve" => {
                serve_only = true;
                i += 1;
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

    let db_path = normalize_db_path(db_override.as_deref());
    let (_, vault_path) = default_state_paths();

    // Start embedded Live Chat Widget & Help Center server (auto-fallback to ephemeral port if busy)
    let _server = if !headless && !mcp_stdio {
        let srv = EmbeddedDeskServer::start(db_path.clone(), &bind_addr)
            .or_else(|_| EmbeddedDeskServer::start(db_path.clone(), "127.0.0.1:0"))
            .ok();
        srv
    } else if serve_only {
        Some(EmbeddedDeskServer::start(db_path.clone(), &bind_addr)?)
    } else {
        None
    };

    let widget_url = _server
        .as_ref()
        .map(EmbeddedDeskServer::base_url)
        .unwrap_or_else(|| format!("http://{bind_addr}"));

    let mut ws = DeskWorkspace::open(db_path, vault_path, ai_config, widget_url.clone())?;
    ws.active_filter = filter_arg;
    ws.search_query = search_arg;

    if let Some(ref key) = ai_key_arg {
        let _ = ws.set_api_key(key)?;
    }

    if nexa_sdk::try_handle_platform_cli("nexa-desk", &args, || Ok(ws.build_live_shell_data()))? {
        return Ok(());
    }

    if serve_only {
        println!("🎧 Nexa Desk server listening on {widget_url}");
        println!("   💬 Live Chat Widget : {widget_url}/widget");
        println!("   📚 Help Center KB   : {widget_url}/help");
        println!("   🔌 REST API         : {widget_url}/api/v1/conversations");
        if let Some(ref srv) = _server {
            println!("   🔑 Admin Bearer Tok : {}", srv.admin_token());
        }
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    }

    if mcp_stdio {
        return run_mcp_stdio_loop(&mut ws);
    }

    if list_models {
        let status = ws.refresh_models();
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

    if let (Some(subj), Some(body)) = (new_ticket_subject, new_ticket_body) {
        let created = ws.store.create_conversation(
            &subj,
            ChannelKind::LiveChat,
            Priority::High,
            "CLI Customer",
            "cli@example.com",
            "",
            &body,
            &["cli".into()],
        )?;
        ws.selected_conv_id = Some(created.id);
    }

    if let Some(cid) = draft_ticket {
        ws.selected_conv_id = Some(cid);
        let _ = ws.run_copilot_draft()?;
    }

    if let Some(cid) = summary_ticket {
        ws.selected_conv_id = Some(cid);
        let _ = ws.run_copilot_summary()?;
    }

    if headless {
        let convs = ws
            .store
            .list_conversations(ws.active_filter, &ws.search_query)?;
        let stats = ws.store.compute_analytics()?;
        let kb_hits = if let Some(ref q) = kb_query {
            ws.store
                .search_kb(q, 5)?
                .into_iter()
                .map(|(a, _)| a)
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        if json_mode {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "app": "nexa-desk",
                    "filter": ws.active_filter,
                    "conversations": convs,
                    "analytics": stats,
                    "kb_hits": kb_hits,
                    "copilot": ws.last_copilot,
                    "icons_loaded": ws.icon_registry.len(),
                }))?
            );
        } else {
            println!(
                "🎧 Nexa Desk — {} conversations ({} open, {} SLA breached, CSAT {:.1}★)",
                stats.total_conversations,
                stats.open_count,
                stats.sla_breached_count,
                stats.csat_avg
            );
            for c in &convs {
                println!(
                    "  #{} [{}] {} | {} ({}m) | @{} | {}",
                    c.id,
                    c.channel.badge(),
                    c.status.badge(),
                    c.sla_state.badge(),
                    c.sla_remaining_mins,
                    c.assignee_name.as_deref().unwrap_or("Unassigned"),
                    c.subject
                );
            }
            if let Some(ref cop) = ws.last_copilot {
                println!("\n🤖 Copilot [{}]:\n{}", cop.mode, cop.text);
            }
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
                .map_err(|_| "desk workspace lock poisoned".to_string())?;

            // Sync editable URL box if user enters a Claude/OpenAI endpoint
            let target = live.connection_target.trim().to_string();
            if (target.starts_with("http://") || target.starts_with("https://"))
                && target != guard.widget_url
                && target != guard.ai_config.base_url
            {
                guard.ai_config.set_base_url(target);
                let _ = guard.refresh_models();
            }
            let input_text = live.filter_query.trim().to_string();
            let is_reply_action = matches!(action_id, "reply_public" | "reply_note");
            if !is_reply_action {
                guard.search_query = input_text.clone();
            }

            let msg = match action_id {
                "filter_all" => {
                    guard.active_filter = InboxFilter::All;
                    "Showing all conversations".into()
                }
                "filter_open" => {
                    guard.active_filter = InboxFilter::Open;
                    "Showing Open conversations".into()
                }
                "filter_sla" => {
                    guard.active_filter = InboxFilter::SlaAlert;
                    "Showing SLA At-Risk & Breached tickets".into()
                }
                "next_ticket" => guard
                    .select_next_conversation()
                    .map_err(|e| e.to_string())?,
                "reply_public" => {
                    let res = guard.send_reply(&input_text, false).map_err(|e| e.to_string())?;
                    guard.search_query.clear();
                    res
                }
                "reply_note" => {
                    let res = guard.send_reply(&input_text, true).map_err(|e| e.to_string())?;
                    guard.search_query.clear();
                    res
                }
                "copilot_draft" => guard.run_copilot_draft().map_err(|e| e.to_string())?,
                "copilot_summary" => guard.run_copilot_summary().map_err(|e| e.to_string())?,
                "apply_macro" => guard.apply_next_macro().map_err(|e| e.to_string())?,
                "auto_assign" => guard.auto_assign_active().map_err(|e| e.to_string())?,
                "snooze_ticket" => guard
                    .update_active_status(ConversationStatus::Snoozed)
                    .map_err(|e| e.to_string())?,
                "resolve_ticket" => guard
                    .update_active_status(ConversationStatus::Resolved)
                    .map_err(|e| e.to_string())?,
                "record_csat" => guard.record_demo_csat(5).map_err(|e| e.to_string())?,
                "open_widget" => {
                    let url = format!("{}/widget", guard.widget_url);
                    let _ = open::that(&url);
                    format!("🌐 Opened Live Chat Widget: {url}")
                }
                "fetch_models" => guard.refresh_models(),
                "cycle_model" => guard.cycle_model(),
                "toggle_ai" => {
                    guard.ai_config.enabled = !guard.ai_config.enabled;
                    if guard.ai_config.enabled {
                        format!(
                            "🤖 AI Copilot ENABLED ({} · {})",
                            guard.ai_config.provider.display_name(),
                            guard.ai_config.model
                        )
                    } else {
                        "⚡ Switched Copilot to Local 0-Token KB Mode".into()
                    }
                }
                _ => format!("Unknown action: {action_id}"),
            };

            *live = guard.build_live_shell_data();
            let db_path_bg = guard.db_path.clone();
            let pending_webhooks = guard.take_pending_webhooks();
            drop(guard);
            if !pending_webhooks.is_empty() {
                std::thread::spawn(move || {
                    if let Ok(store) = crate::store::DeskStore::open(&db_path_bg) {
                        for (event_type, payload) in pending_webhooks {
                            crate::copilot::dispatch_webhooks(&store, event_type, &payload);
                        }
                    }
                });
            }
            Ok(msg)
        },
    );

    NexaAppBuilder::new(
        "com.nexa.desk",
        "Nexa Desk — Self-Hosted Customer Support Desk",
        AppArchetype::AiWorkspace,
    )
    .with_live_data(initial_live)
    .with_live_action_handler(handler)
    .build()
    .context("failed to build Nexa Desk app")?
    .run()
}

/// Stateless MCP `2026-07-28` JSON-RPC stdio server exposing `desk/inbox`, `desk/reply`, `desk/kb_search`, and `desk/analytics`.
fn run_mcp_stdio_loop(ws: &mut DeskWorkspace) -> Result<()> {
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
                    "server": "nexa-desk",
                    "tools": [
                        { "name": "desk/inbox", "description": "List or search omnichannel support conversations with live SLA status" },
                        { "name": "desk/reply", "description": "Send a public reply or private internal note to a conversation" },
                        { "name": "desk/kb_search", "description": "Search published Help Center knowledge base articles" },
                        { "name": "desk/analytics", "description": "Compute live CSAT, SLA compliance, FRT, and agent workload metrics" }
                    ]
                }
            }),
            "tools/call" => {
                let name = req
                    .pointer("/params/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("desk/inbox");
                let result = match name {
                    "desk/kb_search" => {
                        let q = req.pointer("/params/arguments/query").and_then(|v| v.as_str()).unwrap_or("");
                        ws.store.search_kb(q, 5).map(|hits| {
                            json!({"articles": hits.into_iter().map(|(a, _)| a).collect::<Vec<_>>()})
                        })
                    }
                    "desk/analytics" => ws.store.compute_analytics().map(|s| json!(s)),
                    "desk/reply" => {
                        let cid = req.pointer("/params/arguments/conversation_id").and_then(|v| v.as_i64()).unwrap_or(1);
                        let body = req.pointer("/params/arguments/body").and_then(|v| v.as_str()).unwrap_or("");
                        let note = req.pointer("/params/arguments/private_note").and_then(|v| v.as_bool()).unwrap_or(false);
                        ws.selected_conv_id = Some(cid);
                        let res = ws.send_reply(body, note).map(|msg| json!({"status": msg}));
                        let pending = ws.take_pending_webhooks();
                        if !pending.is_empty() {
                            let db_bg = ws.db_path.clone();
                            std::thread::spawn(move || {
                                if let Ok(store) = crate::store::DeskStore::open(&db_bg) {
                                    for (ev, payload) in pending {
                                        crate::copilot::dispatch_webhooks(&store, ev, &payload);
                                    }
                                }
                            });
                        }
                        res
                    }
                    _ => {
                        let q = req.pointer("/params/arguments/query").and_then(|v| v.as_str()).unwrap_or("");
                        ws.store.list_conversations(InboxFilter::All, q).map(|c| json!({"conversations": c}))
                    }
                };
                match result {
                    Ok(val) => json!({"jsonrpc": "2.0", "id": id, "result": val}),
                    Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": e.to_string()}}),
                }
            }
            _ => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("unsupported method: {method}")}}),
        };
        writeln!(stdout, "{}", serde_json::to_string(&resp)?)?;
        stdout.flush()?;
    }
    Ok(())
}
