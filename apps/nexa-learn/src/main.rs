//! Nexa Learn — Clean-room Apache-2.0 Rust/GPUI replication of LearnHarness.
//!
//! Supports:
//! - Native GPUI desktop shell (`--features gpui-host`) + embedded interactive Web Canvas (`--serve`)
//! - CLI headless/JSON inspection (`--headless`, `--json`, `--think`, `--confidence`, `--side-question`, `--goal`, `--export-svg`, `--export-md`, `--search`)
//! - MCP `2026-07-28` JSON-RPC stdio server (`--mcp-stdio`)

mod agent;
mod extras;
mod http_server;
mod models;
mod store;
mod store_ext;
mod web_ui;
mod web_ui_js;
mod workspace;

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use nexa_sdk::core::AppArchetype;
use nexa_sdk::gpui_host::LiveShellData;
use nexa_sdk::NexaAppBuilder;
use serde_json::{Value, json};

use crate::http_server::{derive_admin_token, spawn_embedded_server};
use crate::models::{AiConfig, SessionKind};
use crate::workspace::LearnWorkspace;

struct CliArgs {
    db_path: PathBuf,
    vault_path: PathBuf,
    port: u16,
    headless: bool,
    json_out: bool,
    serve: bool,
    mcp_stdio: bool,
    session_id: Option<i64>,
    goal: Option<String>,
    think: Option<String>,
    confidence: u8,
    side_question: Option<String>,
    export_svg: bool,
    export_md: bool,
    search: Option<String>,
}

fn default_data_dir() -> PathBuf {
    std::env::var_os("NEXA_LEARN_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("nexa-learn"))
}

fn parse_args() -> CliArgs {
    let base = default_data_dir();
    let mut args = CliArgs {
        db_path: base.join("nexa-learn.db"),
        vault_path: base.join("vault"),
        port: 8790,
        headless: false,
        json_out: false,
        serve: false,
        mcp_stdio: false,
        session_id: None,
        goal: None,
        think: None,
        confidence: 4,
        side_question: None,
        export_svg: false,
        export_md: false,
        search: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--db" => if let Some(v) = it.next() { args.db_path = PathBuf::from(v); },
            "--port" => if let Some(v) = it.next() { args.port = v.parse().unwrap_or(8790); },
            "--headless" => args.headless = true,
            "--json" => args.json_out = true,
            "--serve" => args.serve = true,
            "--mcp-stdio" => args.mcp_stdio = true,
            "--session" => if let Some(v) = it.next() { args.session_id = v.parse().ok(); },
            "--goal" => args.goal = it.next(),
            "--think" => args.think = it.next(),
            "--confidence" => if let Some(v) = it.next() { args.confidence = v.parse().unwrap_or(4).clamp(1, 5); },
            "--side-question" => args.side_question = it.next(),
            "--export-svg" => args.export_svg = true,
            "--export-md" => args.export_md = true,
            "--search" => args.search = it.next(),
            _ => {}
        }
    }
    args
}

fn main() -> Result<()> {
    let args = parse_args();
    let token = derive_admin_token(&args.db_path);
    let url = format!("http://127.0.0.1:{}/?token={token}", args.port);
    let mut ws = LearnWorkspace::open(args.db_path.clone(), args.vault_path.clone(), AiConfig::default(), url)?;
    if let Some(sid) = args.session_id {
        ws.selected_session_id = Some(sid);
    }

    if args.mcp_stdio {
        return run_mcp_stdio_loop(&mut ws);
    }

    if let Some(goal) = args.goal.as_deref() {
        let msg = ws.create_new_lesson(goal)?;
        if !args.json_out {
            println!("{msg}");
        }
    }
    if let Some(thought) = args.think.as_deref() {
        let msg = ws.submit_thinking(thought, args.confidence)?;
        if !args.json_out {
            println!("{msg}");
        }
    }
    if let Some(q) = args.side_question.as_deref() {
        let msg = ws.ask_side(q)?;
        if !args.json_out {
            println!("{msg}");
        }
    }
    if args.export_svg {
        let p = ws.export_graph_svg()?;
        if !args.json_out {
            println!("SVG: {}", p.display());
        }
    }
    if args.export_md {
        let sid = ws.active_session_id()?;
        println!("{}", ws.store.export_session_markdown(sid)?);
        return Ok(());
    }
    if let Some(q) = args.search.as_deref() {
        let hits = ws.store.search_all(q)?;
        println!("{}", serde_json::to_string_pretty(&hits)?);
        return Ok(());
    }

    if args.headless || args.json_out {
        let analytics = ws.store.analytics()?;
        let sessions = ws.store.list_sessions(None, "")?;
        let settings = ws.settings_snapshot();
        if args.json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "app": "nexa-learn",
                    "analytics": analytics,
                    "sessions": sessions,
                    "settings": settings,
                }))?
            );
        } else {
            println!(
                "Nexa Learn · {} 课程 · {} 命题 · {} 闪卡 · {} 代码题 · 5 内置插件",
                analytics.total_sessions,
                analytics.total_propositions,
                analytics.total_flashcards,
                analytics.total_coding_problems
            );
        }
        return Ok(());
    }

    let ws_arc = Arc::new(Mutex::new(ws));
    let embedded_srv = spawn_embedded_server(Arc::clone(&ws_arc), args.port, token)?;
    if let Ok(mut guard) = ws_arc.lock() {
        guard.web_url = embedded_srv.url.clone();
    }

    if args.serve {
        println!("Nexa Learn Web Canvas & Settings running at: {}", embedded_srv.url);
        println!("Admin Bearer Token: {}", embedded_srv.admin_token);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    }

    let initial_live = ws_arc
        .lock()
        .map_err(|_| anyhow::anyhow!("workspace mutex poisoned"))?
        .build_live_shell_data();
    let ws_for_handler = Arc::clone(&ws_arc);

    let handler = Arc::new(
        move |action_id: &str, live: &mut LiveShellData| -> Result<String, String> {
            let mut guard = ws_for_handler
                .lock()
                .map_err(|_| "workspace mutex poisoned".to_string())?;
            let msg = if let Some(path) = action_id.strip_prefix("open-file:") {
                let p = path.trim().to_string();
                if !p.is_empty() && !guard.attached_paths.contains(&p) {
                    guard.attached_paths.push(p.clone());
                }
                format!("已关联本地参考文件（不复制）：{p}")
            } else if let Some(idx_s) = action_id.strip_prefix("select-row:") {
                let sessions = guard.store.list_sessions(guard.filter_kind, &guard.search_query).unwrap_or_default();
                if let Ok(idx) = idx_s.parse::<usize>() {
                    if let Some(s) = sessions.get(idx) {
                        guard.selected_session_id = Some(s.id);
                        format!("已选中课程 #{} · {}", s.id, s.title)
                    } else {
                        "课程索引越界".into()
                    }
                } else {
                    "无效行索引".into()
                }
            } else {
                match action_id {
                    "submit_turn" => guard.submit_thinking("", 4).map_err(|e| e.to_string())?,
                    "side_question" => guard.ask_side("").map_err(|e| e.to_string())?,
                    "new_lesson" => guard.create_new_lesson("").map_err(|e| e.to_string())?,
                    "gen_practice" => guard.generate_practice_from_graph().map_err(|e| e.to_string())?,
                    "export_svg" => {
                        let p = guard.export_graph_svg().map_err(|e| e.to_string())?;
                        let _ = open::that(&p);
                        format!("已导出知识图谱 SVG：{}", p.display())
                    }
                    "open_web" => {
                        let url = guard.web_url.clone();
                        let _ = open::that(&url);
                        format!("已打开完整交互学习画布与设置中心：{url}")
                    }
                    "cycle_provider" => guard.cycle_provider(),
                    "test_provider" => guard.test_active_provider(),
                    "fetch_models" => guard.refresh_models(),
                    "next_session" => guard.select_next_session().map_err(|e| e.to_string())?,
                    "filter_all" => {
                        guard.filter_kind = None;
                        "显示全部课程".into()
                    }
                    "filter_teaching" => {
                        guard.filter_kind = Some(SessionKind::Teaching);
                        "仅显示教学课程".into()
                    }
                    "filter_practice" => {
                        guard.filter_kind = Some(SessionKind::Practice);
                        "仅显示迁移练习".into()
                    }
                    _ => format!("未知动作: {action_id}"),
                }
            };

            *live = guard.build_live_shell_data();
            Ok(msg)
        },
    );

    let _keep_server_alive = embedded_srv;
    NexaAppBuilder::new(
        "com.nexa.learn",
        "Nexa Learn — Agent Harness for Learning",
        AppArchetype::AiWorkspace,
    )
    .with_live_data(initial_live)
    .with_live_action_handler(handler)
    .build()
    .context("failed to build Nexa Learn app")?
    .run()
}

fn run_mcp_stdio_loop(ws: &mut LearnWorkspace) -> Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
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
                    "server": "nexa-learn",
                    "tools": [
                        {"name": "learn/sessions", "description": "List learning & practice sessions with analytics"},
                        {"name": "learn/think", "description": "Submit thinking-out-loud reasoning & confidence (1-5)"},
                        {"name": "learn/side_question", "description": "Ask a durable side question on the active step"},
                        {"name": "learn/graph", "description": "Read persistent knowledge graph propositions & edges"},
                        {"name": "learn/flashcards", "description": "List or review spaced-repetition flashcards"},
                        {"name": "learn/coding", "description": "List coding problems and grade submissions"},
                        {"name": "learn/search", "description": "Full-text search across sessions, graph, and flashcards"},
                        {"name": "learn/settings", "description": "Inspect AI providers, CLI bridge, prompts, STT, theme, and plugins"}
                    ]
                }
            }),
            "tools/call" => {
                let name = req["params"]["name"].as_str().unwrap_or("");
                let a = &req["params"]["arguments"];
                let out = match name {
                    "learn/sessions" => json!({
                        "sessions": ws.store.list_sessions(None, "").unwrap_or_default(),
                        "analytics": ws.store.analytics().ok()
                    }),
                    "learn/think" => {
                        let text = a["thinking"].as_str().unwrap_or("");
                        let conf = a["confidence"].as_u64().unwrap_or(4).clamp(1, 5) as u8;
                        match ws.submit_thinking(text, conf) {
                            Ok(msg) => json!({"ok": true, "message": msg}),
                            Err(e) => json!({"ok": false, "error": e.to_string()}),
                        }
                    }
                    "learn/side_question" => {
                        let q = a["question"].as_str().unwrap_or("");
                        match ws.ask_side(q) {
                            Ok(msg) => json!({"ok": true, "message": msg}),
                            Err(e) => json!({"ok": false, "error": e.to_string()}),
                        }
                    }
                    "learn/graph" => json!(ws.store.knowledge_graph().ok()),
                    "learn/flashcards" => json!(ws.store.list_flashcards().unwrap_or_default()),
                    "learn/coding" => json!(ws.store.list_coding_problems().unwrap_or_default()),
                    "learn/search" => {
                        let q = a["query"].as_str().unwrap_or("");
                        json!(ws.store.search_all(q).unwrap_or_default())
                    }
                    "learn/settings" => json!(ws.settings_snapshot()),
                    _ => json!({"error": format!("unknown tool: {name}")}),
                };
                json!({"jsonrpc": "2.0", "id": id, "result": out})
            }
            _ => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}}),
        };
        writeln!(stdout, "{resp}")?;
        stdout.flush()?;
    }
    Ok(())
}
