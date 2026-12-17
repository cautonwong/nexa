//! Embedded HTTP server (`127.0.0.1:8790` default) exposing the interactive
//! Nexa Learn Web Canvas, `/graph.svg`, and complete Bearer-authenticated REST APIs
//! for all 8 LearnHarness modules + dedicated Settings Center.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::agent::{
    answer_side_question, discover_models, evaluate_learning_turn, generate_transfer_practice,
    plan_steps_for_goal, render_knowledge_graph_svg, test_provider_connection,
};
use crate::models::{
    AiProviderKind, GraphRenderSettings, LearningPhase, ProviderProfile, SessionKind, StepStatus,
    SttConfig, ThemeConfig, curated_models_for,
};
use crate::extras::{build_interactive_demo, build_plan_tree, inspect_local_path_v2, transcribe_audio_via_stt};
use crate::web_ui::WEB_UI_HTML;
use crate::web_ui_js::WEB_UI_JS;
use crate::workspace::LearnWorkspace;

pub struct EmbeddedLearnServer {
    pub url: String,
    pub admin_token: String,
}

pub fn derive_admin_token(db_path: &std::path::Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"nexa-learn-admin-v1:");
    hasher.update(db_path.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    format!("nl_{:016x}", u64::from_be_bytes([
        digest[0], digest[1], digest[2], digest[3],
        digest[4], digest[5], digest[6], digest[7],
    ]))
}

pub fn spawn_embedded_server(
    ws: Arc<Mutex<LearnWorkspace>>,
    port: u16,
    admin_token: String,
) -> Result<EmbeddedLearnServer> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
        .context("failed to bind embedded Nexa Learn HTTP listener")?;
    let actual_port = listener.local_addr()?.port();
    let url = format!("http://127.0.0.1:{actual_port}/?token={admin_token}");
    let tok = admin_token.clone();

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let ws_ref = Arc::clone(&ws);
            let tok_ref = tok.clone();
            thread::spawn(move || {
                let _ = handle_client(stream, &ws_ref, &tok_ref);
            });
        }
    });

    Ok(EmbeddedLearnServer { url, admin_token })
}

fn handle_client(
    mut stream: TcpStream,
    ws: &Arc<Mutex<LearnWorkspace>>,
    admin_token: &str,
) -> Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line)? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() < 2 {
        return Ok(());
    }
    let method = parts[0];
    let full_target = parts[1];
    let (path, query) = full_target.split_once('?').unwrap_or((full_target, ""));

    let mut content_len = 0usize;
    let mut auth_header = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            if kl == "content-length" {
                content_len = v.trim().parse::<usize>().unwrap_or(0);
            } else if kl == "authorization" {
                auth_header = v.trim().to_string();
            }
        }
    }

    let mut body_bytes = vec![0u8; content_len.min(2 * 1024 * 1024)];
    if !body_bytes.is_empty() {
        reader.read_exact(&mut body_bytes)?;
    }
    let body_str = String::from_utf8_lossy(&body_bytes).to_string();

    if method == "GET" && (path == "/" || path == "/index.html") {
        let html = WEB_UI_HTML.replace("/*__NEXA_LEARN_JS__*/", WEB_UI_JS);
        return write_resp(&mut stream, "200 OK", "text/html; charset=utf-8", html.as_bytes());
    }

    let expected_bearer = format!("Bearer {admin_token}");
    let query_ok = query.split('&').any(|kv| kv == format!("token={admin_token}"));
    if path.starts_with("/api/") && auth_header != expected_bearer && !query_ok {
        return write_json(&mut stream, "401 Unauthorized", &json!({"error":"unauthorized"}));
    }

    let mut guard = ws.lock().map_err(|_| anyhow::anyhow!("workspace mutex poisoned"))?;
    let (status, ctype, bytes) = route_request(&mut guard, method, path, query, &body_str);
    write_resp(&mut stream, status, ctype, &bytes)
}

fn route_request(
    ws: &mut LearnWorkspace,
    method: &str,
    path: &str,
    query: &str,
    body_str: &str,
) -> (&'static str, &'static str, Vec<u8>) {
    let body: Value = serde_json::from_str(body_str).unwrap_or(Value::Null);

    if method == "GET" && path == "/graph.svg" {
        if let (Ok(g), Ok(a)) = (ws.store.knowledge_graph(), ws.store.analytics()) {
            let badge = format!("{} tok · ${:.4}", a.total_tokens, a.estimated_cost_usd);
            let rs = ws.store.get_graph_render_settings();
            let svg = render_knowledge_graph_svg(&g, &badge, &rs);
            return ("200 OK", "image/svg+xml; charset=utf-8", svg.into_bytes());
        }
    }

    if method == "GET" && path == "/api/v1/sessions" {
        let kind = query_param(query, "kind").and_then(|k| match k.as_str() {
            "teaching" => Some(SessionKind::Teaching),
            "practice" => Some(SessionKind::Practice),
            _ => None,
        });
        let sessions = ws.store.list_sessions(kind, "").unwrap_or_default();
        let analytics = ws.store.analytics().ok();
        return json_ok(&json!({"sessions": sessions, "analytics": analytics}));
    }

    if method == "POST" && path == "/api/v1/sessions" {
        let goal = body["goal"].as_str().unwrap_or("深入理解核心原理");
        let title: String = goal.chars().take(36).collect();
        if let Ok(sid) = ws.store.create_session(&title, goal, SessionKind::Teaching) {
            for (idx, (ph, st, pr, ex, ck)) in plan_steps_for_goal(goal).into_iter().enumerate() {
                let status = if idx == 0 { StepStatus::Active } else { StepStatus::Pending };
                let _ = ws.store.add_step(sid, (idx + 1) as i64, ph, &st, &pr, &ex, &ck, status);
            }
            ws.selected_session_id = Some(sid);
            return json_ok(&json!({"session_id": sid}));
        }
    }

    if method == "POST" && path == "/api/v1/practice/generate" {
        if let Ok(g) = ws.store.knowledge_graph() {
            let (title, prompt, expl, chk) = generate_transfer_practice(&g);
            if let Ok(sid) = ws.store.create_session(&title, &expl, SessionKind::Practice) {
                let _ = ws.store.add_step(sid, 1, LearningPhase::Practice, &title, &prompt, &expl, &chk, StepStatus::Active);
                ws.selected_session_id = Some(sid);
                return json_ok(&json!({"session_id": sid}));
            }
        }
    }

    if let Some(rest) = path.strip_prefix("/api/v1/sessions/") {
        let segs: Vec<&str> = rest.split('/').collect();
        if let Ok(sid) = segs[0].parse::<i64>() {
            if segs.len() == 1 && method == "GET" {
                let sess = ws.store.get_session(sid).ok().flatten();
                let steps = ws.store.list_steps(sid).unwrap_or_default();
                let turns = ws.store.list_turns(sid).unwrap_or_default();
                let sides = ws.store.list_side_questions(sid).unwrap_or_default();
                return json_ok(&json!({"session": sess, "steps": steps, "turns": turns, "side_questions": sides}));
            }
            if segs.get(1) == Some(&"turn") && method == "POST" {
                let thinking = body["thinking_out_loud"].as_str().unwrap_or("");
                let conf = body["confidence"].as_u64().unwrap_or(3).clamp(1, 5) as u8;
                let paths: Vec<String> = body["attached_paths"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                if let (Ok(Some(sess)), Ok(steps)) = (ws.store.get_session(sid), ws.store.list_steps(sid)) {
                    if let Some(active) = steps.iter().find(|s| matches!(s.status, StepStatus::Active | StepStatus::Repairing)).or_else(|| steps.first()) {
                        let prompts = ws.store.list_prompt_overrides().unwrap_or_default();
                        let ev = evaluate_learning_turn(&ws.ai_config, ws.api_key.as_deref(), &prompts, &sess, active, thinking, thinking, conf, &paths);
                        let _ = ws.store.record_turn(sid, Some(active.id), thinking, thinking, conf, &ev.feedback, ev.needs_repair, &paths, ev.tokens_used);
                        if ev.needs_repair {
                            let _ = ws.store.update_step_status(active.id, StepStatus::Repairing);
                        } else {
                            let _ = ws.store.update_step_status(active.id, StepStatus::Verified);
                            if let Some(next_st) = steps.iter().find(|s| s.ord > active.ord && s.status == StepStatus::Pending) {
                                let _ = ws.store.update_step_status(next_st.id, StepStatus::Active);
                            }
                            if let Some(claim) = ev.extracted_claim {
                                let _ = ws.store.add_proposition(&claim, "learned", conf, Some(sid));
                            }
                            let nm = (sess.mastery_pct + 25).min(100);
                            let np = if nm >= 100 { LearningPhase::Mastered } else { sess.phase.next() };
                            let _ = ws.store.update_session_progress(sid, np, nm, ev.tokens_used, ev.cost_usd);
                        }
                        return json_ok(&json!({"ok": true, "needs_repair": ev.needs_repair, "feedback": ev.feedback}));
                    }
                }
            }
            if segs.get(1) == Some(&"steer") && method == "POST" {
                let instr = body["instruction"].as_str().unwrap_or("");
                let _ = ws.store.record_turn(sid, None, instr, instr, 4, &format!("[Steer 纠偏已生效] 后续步骤将遵循指令：{instr}"), false, &[], 0);
                return json_ok(&json!({"ok": true}));
            }
            if segs.get(1) == Some(&"dismiss") && method == "POST" {
                let dis = body["dismissed"].as_bool().unwrap_or(true);
                let _ = ws.store.dismiss_session(sid, dis);
                return json_ok(&json!({"ok": true}));
            }
            if segs.get(1) == Some(&"plan-tree") && method == "GET" {
                let title = ws.store.get_session(sid).ok().flatten().map(|s| s.title).unwrap_or_default();
                let steps = ws.store.list_steps(sid).unwrap_or_default();
                return json_ok(&build_plan_tree(&title, &steps));
            }
            if segs.get(1) == Some(&"demo") && method == "POST" {
                let freq = body["freq"].as_f64().unwrap_or(2.0);
                let gain = body["gain"].as_f64().unwrap_or(1.0);
                let title = ws.store.get_session(sid).ok().flatten().map(|s| s.title).unwrap_or_default();
                return json_ok(&build_interactive_demo(&title, freq, gain));
            }
            if segs.get(1) == Some(&"abort") && method == "POST" {
                ws.status_note = format!("已中止会话 #{sid} 当前生成请求");
                return json_ok(&json!({"ok": true, "aborted": true}));
            }
            if segs.get(1) == Some(&"side-threads") {
                if method == "GET" {
                    return json_ok(&json!(ws.store.list_side_threads(sid).unwrap_or_default()));
                }
                if method == "POST" {
                    let anchor = body["anchor_label"].as_str().unwrap_or("支线追问");
                    let tid = ws.store.create_side_thread(sid, anchor).unwrap_or_else(|_| "default".into());
                    return json_ok(&json!({"thread_id": tid}));
                }
            }
            if segs.get(1) == Some(&"side-chats") && segs.get(3) == Some(&"stop") && method == "POST" {
                if let Some(tid) = segs.get(2) {
                    let _ = ws.store.stop_side_thread(tid);
                    return json_ok(&json!({"ok": true, "stopped": true}));
                }
            }
            if segs.get(1) == Some(&"images") {
                if method == "GET" {
                    return json_ok(&json!(ws.store.list_learner_images(sid).unwrap_or_default()));
                }
                if method == "POST" {
                    let title = body["title"].as_str().unwrap_or("图片批注");
                    let data_url = body["image_data_url"].as_str().unwrap_or("");
                    let svg = body["annotation_svg"].as_str().unwrap_or("");
                    let id = ws.store.save_learner_image(sid, None, title, data_url, svg).unwrap_or(0);
                    return json_ok(&json!({"id": id}));
                }
            }
            if segs.get(1) == Some(&"markdown") && method == "GET" {
                if let Ok(md) = ws.store.export_session_markdown(sid) {
                    return ("200 OK", "text/markdown; charset=utf-8", md.into_bytes());
                }
            }
            if segs.get(1) == Some(&"side-questions") && method == "POST" {
                let q = body["question"].as_str().unwrap_or("");
                if let Ok(Some(sess)) = ws.store.get_session(sid) {
                    let steps = ws.store.list_steps(sid).unwrap_or_default();
                    let active = steps.iter().find(|s| s.status == StepStatus::Active);
                    let prompts = ws.store.list_prompt_overrides().unwrap_or_default();
                    let (ans, tok, cost) = answer_side_question(&ws.ai_config, ws.api_key.as_deref(), &prompts, &sess, active, q);
                    let _ = ws.store.add_side_question(sid, active.map(|s| s.id), q, &ans);
                    if let Some(tid) = body["thread_id"].as_str().filter(|t| !t.is_empty()) {
                        let _ = ws.store.bump_side_thread_tokens(tid, tok.max(q.chars().count() + ans.chars().count()));
                    }
                    if tok > 0 {
                        let _ = ws.store.update_session_progress(sid, sess.phase, sess.mastery_pct, tok, cost);
                    }
                    return json_ok(&json!({"ok": true, "answer": ans}));
                }
            }
            if segs.get(1) == Some(&"drawings") {
                if method == "GET" {
                    return json_ok(&json!(ws.store.list_drawings(sid).unwrap_or_default()));
                }
                if method == "POST" {
                    let title = body["title"].as_str().unwrap_or("草图");
                    let svg = body["svg_data"].as_str().unwrap_or("");
                    let id = ws.store.save_drawing(sid, None, title, svg).unwrap_or(0);
                    return json_ok(&json!({"id": id}));
                }
            }
            if segs.get(1) == Some(&"notes") {
                if method == "GET" {
                    return json_ok(&json!(ws.store.get_session_note(sid).ok()));
                }
                if method == "POST" {
                    let title = body["title"].as_str().unwrap_or("随堂笔记");
                    let md = body["markdown"].as_str().unwrap_or("");
                    let _ = ws.store.save_session_note(sid, title, md);
                    return json_ok(&json!({"ok": true}));
                }
            }
        }
    }

    if method == "GET" && path == "/api/v1/graph" {
        let g = ws.store.knowledge_graph().ok();
        let folders = ws.store.list_source_folders().unwrap_or_default();
        return json_ok(&json!({"nodes": g.as_ref().map(|x| &x.nodes), "edges": g.as_ref().map(|x| &x.edges), "folders": folders}));
    }
    if method == "POST" && path == "/api/v1/graph/import" {
        let domain = body["domain"].as_str().unwrap_or("notes");
        let md = body["markdown"].as_str().unwrap_or("");
        let n = ws.store.import_markdown_notes(domain, md).unwrap_or(0);
        return json_ok(&json!({"imported": n}));
    }
    if method == "POST" && path == "/api/v1/graph/sources" {
        let name = body["name"].as_str().unwrap_or("local");
        let root_path = body["root_path"].as_str().unwrap_or("");
        let (fid, cnt) = ws.store.import_source_folder(name, root_path).unwrap_or((0, 0));
        return json_ok(&json!({"folder_id": fid, "imported": cnt}));
    }
    if method == "POST" && path == "/api/v1/graph/render-settings" {
        if let Ok(rs) = serde_json::from_value::<GraphRenderSettings>(body.clone()) {
            let _ = ws.store.save_graph_render_settings(&rs);
            return json_ok(&json!({"ok": true}));
        }
    }
    if method == "POST" && path == "/api/v1/graph/positions" {
        if let (Some(id), Some(x), Some(y)) = (body["id"].as_i64(), body["x"].as_f64(), body["y"].as_f64()) {
            let _ = ws.store.update_proposition_position(id, x, y);
            return json_ok(&json!({"ok": true}));
        }
    }
    if let Some(id_s) = path.strip_prefix("/api/v1/graph/nodes/") {
        if method == "DELETE" {
            if let Ok(id) = id_s.parse::<i64>() {
                let _ = ws.store.delete_proposition(id);
                return json_ok(&json!({"ok": true}));
            }
        }
    }

    if method == "POST" && path == "/api/v1/files/inspect" {
        let p = body["path"].as_str().unwrap_or("");
        let mode = body["mode"].as_str().unwrap_or("ls");
        let q = body["query"].as_str().or_else(|| body["grep"].as_str());
        return match inspect_local_path_v2(p, mode, q) {
            Ok(v) => json_ok(&v),
            Err(e) => ("400 Bad Request", "application/json", json!({"error": e.to_string()}).to_string().into_bytes()),
        };
    }

    if method == "GET" && path == "/api/v1/flashcards" {
        return json_ok(&json!(ws.store.list_flashcards().unwrap_or_default()));
    }
    if method == "POST" && path == "/api/v1/flashcards/generate" {
        let mut added = 0usize;
        if let Ok(g) = ws.store.knowledge_graph() {
            for n in g.nodes.iter().rev().take(3) {
                let front = format!("请用自己的话解释并举反例验证：[{}] {}", n.domain, n.claim);
                let _ = ws.store.add_flashcard(n.source_session_id, Some(n.id), &front, &n.claim);
                added += 1;
            }
        }
        return json_ok(&json!({"added": added}));
    }
    if let Some(rest) = path.strip_prefix("/api/v1/flashcards/") {
        if let Some(id_s) = rest.strip_suffix("/review") {
            if let Ok(id) = id_s.parse::<i64>() {
                let rating = body["rating"].as_str().unwrap_or("good");
                if let Ok(card) = ws.store.review_flashcard(id, rating) {
                    return json_ok(&json!(card));
                }
            }
        }
    }

    if method == "GET" && path == "/api/v1/coding" {
        return json_ok(&json!(ws.store.list_coding_problems().unwrap_or_default()));
    }
    if let Some(rest) = path.strip_prefix("/api/v1/coding/") {
        if let Some(id_s) = rest.strip_suffix("/submit") {
            if let Ok(id) = id_s.parse::<i64>() {
                let code = body["code"].as_str().unwrap_or("");
                if let Ok(prob) = ws.store.grade_coding_submission(id, code) {
                    return json_ok(&json!(prob));
                }
            }
        }
    }

    if method == "GET" && path == "/api/v1/search" {
        let q = query_param(query, "q").unwrap_or_default();
        return json_ok(&json!(ws.store.search_all(&q).unwrap_or_default()));
    }

    if method == "GET" && path == "/api/v1/settings" {
        return json_ok(&json!(ws.settings_snapshot()));
    }
    if method == "POST" && path == "/api/v1/settings" {
        if let Ok(t) = serde_json::from_value::<ThemeConfig>(body["theme"].clone()) {
            let _ = ws.store.save_theme_config(&t);
        }
        if let Ok(s) = serde_json::from_value::<SttConfig>(body["stt"].clone()) {
            let _ = ws.store.save_stt_config(&s);
        }
        return json_ok(&json!({"ok": true}));
    }
    if method == "POST" && path == "/api/v1/settings/keys" {
        let key = body["api_key"].as_str().unwrap_or("");
        return match ws.set_api_key(key.to_string()) {
            Ok(msg) => json_ok(&json!({"ok": true, "message": msg})),
            Err(e) => ("400 Bad Request", "application/json", json!({"error": e.to_string()}).to_string().into_bytes()),
        };
    }
    if method == "POST" && path == "/api/v1/settings/providers" {
        let pkind = AiProviderKind::from_db(body["provider"].as_str().unwrap_or("local_zero_token"));
        ws.ai_config.enabled = body["enabled"].as_bool().unwrap_or(false);
        ws.ai_config.provider = pkind;
        ws.ai_config.base_url = body["base_url"].as_str().unwrap_or("").to_string();
        ws.ai_config.model = body["model"].as_str().unwrap_or("").to_string();
        ws.ai_config.cli_binary = body["cli_binary"].as_str().unwrap_or("claude").to_string();
        ws.ai_config.custom_headers_json = body["custom_headers_json"].as_str().unwrap_or("{}").to_string();
        ws.ai_config.available_models = curated_models_for(pkind);
        let prof = ProviderProfile {
            id: pkind.as_str().to_string(),
            name: pkind.display_name().to_string(),
            provider: pkind,
            base_url: ws.ai_config.base_url.clone(),
            model: ws.ai_config.model.clone(),
            cli_binary: ws.ai_config.cli_binary.clone(),
            custom_headers_json: ws.ai_config.custom_headers_json.clone(),
            is_active: true,
        };
        let _ = ws.store.upsert_provider_profile(&prof);
        let _ = ws.store.save_ai_enabled(ws.ai_config.enabled);
        return json_ok(&json!({"ok": true}));
    }
    if method == "POST" && path == "/api/v1/settings/discover-models" {
        return match discover_models(&ws.ai_config, ws.api_key.as_deref()) {
            Ok(models) => {
                ws.ai_config.available_models = models.clone();
                json_ok(&json!({"ok": true, "models": models}))
            }
            Err(e) => json_ok(&json!({"ok": false, "models": ws.ai_config.available_models, "error": e.to_string()})),
        };
    }
    if method == "POST" && path == "/api/v1/settings/test-provider" {
        let msg = test_provider_connection(&ws.ai_config, ws.api_key.as_deref());
        return json_ok(&json!({"message": msg}));
    }
    if method == "GET" && path == "/api/v1/costs" {
        let sessions = ws.store.list_sessions(None, "").unwrap_or_default();
        let analytics = ws.store.analytics().ok();
        return json_ok(&json!({"analytics": analytics, "sessions": sessions}));
    }
    if method == "POST" && path == "/api/v1/stt/transcribe" {
        let stt = ws.store.get_stt_config();
        let res = transcribe_audio_via_stt(
            &stt,
            ws.api_key.as_deref(),
            body["transcript_hint"].as_str(),
            body["audio_base64"].as_str(),
        );
        return json_ok(&res);
    }
    if method == "POST" && path == "/api/v1/plugins" {
        let id = body["id"].as_str().unwrap_or("custom-plugin");
        let name = body["name"].as_str().unwrap_or("自定义插件");
        let desc = body["description"].as_str().unwrap_or("");
        let ver = body["version"].as_str().unwrap_or("0.1.0");
        let _ = ws.store.register_custom_plugin(id, name, desc, ver);
        return json_ok(&json!({"ok": true, "id": id}));
    }
    if let Some(rest) = path.strip_prefix("/api/v1/settings/prompts/") {
        if method == "POST" {
            if let Some(key) = rest.strip_suffix("/reset") {
                if let Ok(content) = ws.store.reset_prompt_override(key) {
                    return json_ok(&json!({"ok": true, "content": content}));
                }
            } else {
                let content = body["content"].as_str().unwrap_or("");
                let _ = ws.store.save_prompt_override(rest, content);
                return json_ok(&json!({"ok": true}));
            }
        }
    }
    if let Some(pid) = path.strip_prefix("/api/v1/plugins/") {
        if method == "POST" {
            let en = body["enabled"].as_bool().unwrap_or(true);
            let _ = ws.store.set_plugin_enabled(pid, en);
            return json_ok(&json!({"ok": true}));
        }
    }

    ("404 Not Found", "application/json", json!({"error":"not_found","path":path}).to_string().into_bytes())
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v.replace("%20", " "));
            }
        }
    }
    None
}

fn json_ok(val: &Value) -> (&'static str, &'static str, Vec<u8>) {
    ("200 OK", "application/json; charset=utf-8", val.to_string().into_bytes())
}

fn write_json(stream: &mut TcpStream, status: &str, val: &Value) -> Result<()> {
    write_resp(stream, status, "application/json; charset=utf-8", val.to_string().as_bytes())
}

fn write_resp(stream: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) -> Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AiConfig, now_unix};

    #[test]
    fn route_settings_and_graph_svg() {
        let dir = std::env::temp_dir().join(format!("nexa-learn-http-{}", now_unix()));
        let mut ws = LearnWorkspace::open(
            dir.join("learn.db"),
            dir.join("vault"),
            AiConfig::default(),
            "http://127.0.0.1:8790".into(),
        )
        .unwrap();
        let (st, ct, bytes) = route_request(&mut ws, "GET", "/api/v1/settings", "", "");
        assert_eq!(st, "200 OK");
        assert!(ct.contains("application/json"));
        let txt = String::from_utf8_lossy(&bytes);
        assert!(txt.contains("claude_code_cli") || txt.contains("providers"));

        let (st2, ct2, svg) = route_request(&mut ws, "GET", "/graph.svg", "", "");
        assert_eq!(st2, "200 OK");
        assert!(ct2.contains("image/svg+xml"));
        assert!(String::from_utf8_lossy(&svg).contains("<svg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
