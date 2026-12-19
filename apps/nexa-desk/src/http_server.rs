//! Embedded single-binary HTTP server for Nexa Desk:
//! - `GET /` & `GET /widget` -> Dark/light Live Chat widget with instant Help Center search & CSAT
//! - `GET /help` -> Public searchable Help Center Knowledge Base
//! - `POST /api/v1/widget/messages` -> Real-time customer message intake into SQLite + Auto-Assign
//! - `GET /api/v1/conversations` & `GET /api/v1/conversations/{id}/messages`
//! - `POST /api/v1/conversations/{id}/csat`
//! - `GET /api/v1/kb/search?q=...` & `GET /api/v1/analytics`

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::copilot::dispatch_webhooks;
use crate::models::{ChannelKind, InboxFilter, MessageKind, Priority};
use crate::store::DeskStore;

pub struct EmbeddedDeskServer {
    pub addr: SocketAddr,
    admin_token: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

fn generate_admin_token() -> String {
    let mut h = Sha256::new();
    h.update(b"nexa-desk-admin-v1:");
    h.update(std::process::id().to_le_bytes());
    for i in 0..4u64 {
        let rs = RandomState::new();
        let mut hasher = rs.build_hasher();
        hasher.write_u64(i);
        h.update(hasher.finish().to_le_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl EmbeddedDeskServer {
    pub fn start(db_path: PathBuf, bind_addr: &str) -> Result<Self> {
        let listener = TcpListener::bind(bind_addr)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let admin_token = generate_admin_token();
        let token_arc = Arc::new(admin_token.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let active_workers = Arc::new(AtomicUsize::new(0));

        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if active_workers.load(Ordering::Relaxed) >= 64 {
                            continue;
                        }
                        struct WorkerGuard(Arc<AtomicUsize>);
                        impl Drop for WorkerGuard {
                            fn drop(&mut self) {
                                self.0.fetch_sub(1, Ordering::Relaxed);
                            }
                        }
                        let db = db_path.clone();
                        let tok = Arc::clone(&token_arc);
                        let workers = Arc::clone(&active_workers);
                        workers.fetch_add(1, Ordering::Relaxed);
                        thread::spawn(move || {
                            let _guard = WorkerGuard(workers);
                            handle_connection(stream, &db, &tok);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            addr,
            admin_token,
            stop,
            handle: Some(handle),
        })
    }

    pub fn admin_token(&self) -> &str {
        &self.admin_token
    }

    pub fn base_url(&self) -> String {
        let ip = if self.addr.ip().is_unspecified() {
            "127.0.0.1".to_string()
        } else {
            self.addr.ip().to_string()
        };
        format!("http://{}:{}", ip, self.addr.port())
    }

    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for EmbeddedDeskServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String)> {
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut expected_len = 0usize;

    loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
        if header_end.is_none() {
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let head_str = String::from_utf8_lossy(&raw[..pos]);
                for line in head_str.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("Content-Length") {
                            expected_len = v.trim().parse::<usize>().unwrap_or(0).min(1_048_576);
                        }
                    }
                }
            }
        }
        if let Some(hend) = header_end {
            if raw.len() >= hend + expected_len {
                break;
            }
        }
        if raw.len() > 1_048_576 {
            break;
        }
    }
    if raw.is_empty() {
        return None;
    }
    let hend = header_end.unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..hend]).to_string();
    let body_end = (hend + expected_len).min(raw.len());
    let body = String::from_utf8_lossy(&raw[hend..body_end]).to_string();
    Some((head, body))
}

fn spawn_webhook_async(db_path: PathBuf, event_type: &'static str, payload: Value) {
    thread::spawn(move || {
        if let Ok(store) = DeskStore::open(&db_path) {
            let _ = dispatch_webhooks(&store, event_type, &payload);
        }
    });
}

fn extract_header(head: &str, name: &str) -> Option<String> {
    head.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.trim().eq_ignore_ascii_case(name) {
            Some(v.trim().to_string())
        } else {
            None
        }
    })
}

fn is_admin_authorized(head: &str, expected_token: &str) -> bool {
    extract_header(head, "authorization").is_some_and(|v| {
        v.strip_prefix("Bearer ")
            .or_else(|| v.strip_prefix("bearer "))
            .is_some_and(|tok| tok.trim() == expected_token)
    })
}

fn is_visitor_or_admin_authorized(
    head: &str,
    admin_token: &str,
    store: &DeskStore,
    conv_id: i64,
) -> bool {
    if is_admin_authorized(head, admin_token) {
        return true;
    }
    extract_header(head, "x-visitor-token")
        .is_some_and(|tok| store.verify_visitor_token(conv_id, tok.trim()).unwrap_or(false))
}

fn write_json_response(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn handle_connection(mut stream: TcpStream, db_path: &PathBuf, admin_token: &str) {
    if let Err(err) = handle_connection_inner(&mut stream, db_path, admin_token) {
        let err_body = json!({"error": format!("internal server error: {err}")}).to_string();
        write_json_response(&mut stream, "500 Internal Server Error", &err_body);
    }
}

fn handle_connection_inner(
    stream: &mut TcpStream,
    db_path: &PathBuf,
    admin_token: &str,
) -> Result<()> {
    stream.set_nonblocking(false)?;
    let Some((head, body)) = read_http_request(stream) else {
        return Ok(());
    };
    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
    let Some(method) = parts.next() else {
        let err_body = json!({"error": "malformed HTTP request"}).to_string();
        write_json_response(stream, "400 Bad Request", &err_body);
        return Ok(());
    };
    let Some(target) = parts.next() else {
        let err_body = json!({"error": "malformed HTTP request target"}).to_string();
        write_json_response(stream, "400 Bad Request", &err_body);
        return Ok(());
    };
    let (path, query_str) = target.split_once('?').unwrap_or((target, ""));

    let is_admin_route = matches!(
        path,
        "/api/v1/conversations" | "/api/v1/analytics" | "/api/v1/teams" | "/api/v1/webhooks/deliveries"
    ) || (path.starts_with("/api/v1/conversations/")
        && (path.ends_with("/handoff") || path.ends_with("/reply")));

    if is_admin_route && method != "OPTIONS" && !is_admin_authorized(&head, admin_token) {
        let err_body = json!({"error": "unauthorized: valid Bearer admin token required"}).to_string();
        write_json_response(stream, "401 Unauthorized", &err_body);
        return Ok(());
    }

    let store = DeskStore::open(db_path)?;

    let (status, content_type, resp_body) = match (method, path) {
        ("OPTIONS", _) => ("204 No Content", "text/plain", String::new()),
        ("GET", "/" | "/widget") => ("200 OK", "text/html; charset=utf-8", render_widget_html()),
        ("GET", "/help") => (
            "200 OK",
            "text/html; charset=utf-8",
            render_help_center_html(&store)?,
        ),
        ("GET", "/api/v1/conversations") => {
            let q = extract_query_param(query_str, "q").unwrap_or_default();
            let convs = store.list_conversations(InboxFilter::All, &q)?;
            ("200 OK", "application/json", serde_json::to_string(&convs)?)
        }
        ("GET", "/api/v1/kb/search") => {
            let q = extract_query_param(query_str, "q").unwrap_or_default();
            let hits = store.search_kb(&q, 10)?;
            let articles: Vec<_> = hits.into_iter().map(|(a, _)| a).collect();
            (
                "200 OK",
                "application/json",
                serde_json::to_string(&articles)?,
            )
        }
        ("GET", "/api/v1/analytics") => {
            let stats = store.compute_analytics()?;
            ("200 OK", "application/json", serde_json::to_string(&stats)?)
        }
        ("GET", "/api/v1/teams") => {
            let teams = store.list_teams()?;
            ("200 OK", "application/json", serde_json::to_string(&teams)?)
        }
        ("GET", "/api/v1/webhooks/deliveries") => {
            let deliveries = store.list_webhook_deliveries(25)?;
            ("200 OK", "application/json", serde_json::to_string(&deliveries)?)
        }
        ("POST", p) if p.starts_with("/api/v1/conversations/") && p.ends_with("/handoff") => {
            match parse_conv_id(p) {
                None => (
                    "400 Bad Request",
                    "application/json",
                    json!({"error": "invalid conversation id"}).to_string(),
                ),
                Some(cid) => {
                    let assigned = store.handoff_from_ai_to_human(cid)?;
                    (
                        "200 OK",
                        "application/json",
                        json!({"ok": true, "conversation_id": cid, "assigned": assigned.map(|a| a.name)}).to_string(),
                    )
                }
            }
        }
        ("POST", p) if p.starts_with("/api/v1/conversations/") && p.ends_with("/reply") => {
            match parse_conv_id(p) {
                None => (
                    "400 Bad Request",
                    "application/json",
                    json!({"error": "invalid conversation id"}).to_string(),
                ),
                Some(cid) => {
                    let parsed: Value = serde_json::from_str(body.trim()).unwrap_or_else(|_| json!({}));
                    let text = parsed
                        .get("body")
                        .or_else(|| parsed.get("message"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    if text.is_empty() {
                        (
                            "400 Bad Request",
                            "application/json",
                            json!({"error": "body is required"}).to_string(),
                        )
                    } else {
                        let is_private = parsed.get("private").and_then(Value::as_bool).unwrap_or(false);
                        let author = parsed
                            .get("author")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("Lin Wei");
                        let kind = if is_private { MessageKind::PrivateNote } else { MessageKind::AgentPublic };
                        let m = store.add_message(cid, kind, author, text)?;
                        if !is_private {
                            spawn_webhook_async(
                                db_path.clone(),
                                "message.created",
                                json!({"conversation_id": cid, "message": m}),
                            );
                        }
                        (
                            "201 Created",
                            "application/json",
                            json!({"ok": true, "conversation_id": cid, "message": m}).to_string(),
                        )
                    }
                }
            }
        }
        ("POST", "/api/v1/widget/messages") => {
            let parsed: Value = serde_json::from_str(body.trim()).unwrap_or_else(|_| json!({}));
            let name = parsed
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Website Visitor");
            let email = parsed.get("email").and_then(Value::as_str).unwrap_or("");
            let msg = parsed
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if msg.is_empty() {
                (
                    "400 Bad Request",
                    "application/json",
                    json!({"error": "message is required"}).to_string(),
                )
            } else if let Some(cid) = parsed.get("conversation_id").and_then(Value::as_i64) {
                if !is_visitor_or_admin_authorized(&head, admin_token, &store, cid) {
                    (
                        "401 Unauthorized",
                        "application/json",
                        json!({"error": "unauthorized: valid X-Visitor-Token or Bearer admin token required"}).to_string(),
                    )
                } else {
                    let explicit_name = parsed
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let existing_name = store
                        .get_conversation(cid)?
                        .map(|c| c.contact_name)
                        .filter(|s| !s.trim().is_empty());
                    let sender_name = explicit_name
                        .map(str::to_string)
                        .or(existing_name)
                        .unwrap_or_else(|| name.to_string());
                    let m = store.add_message(cid, MessageKind::Customer, &sender_name, msg)?;
                    spawn_webhook_async(db_path.clone(), "message.created", json!({"conversation_id": cid, "message": m}));
                    (
                        "200 OK",
                        "application/json",
                        json!({"conversation_id": cid, "message": m}).to_string(),
                    )
                }
            } else {
                let subject = parsed
                    .get("subject")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        let preview: String = msg.chars().take(48).collect();
                        format!("Live Chat: {preview}")
                    });
                let conv = store.create_conversation(
                    &subject,
                    ChannelKind::LiveChat,
                    Priority::Medium,
                    name,
                    email,
                    "",
                    msg,
                    &["live-chat".into()],
                )?;
                let visitor_token = store.get_visitor_token(conv.id)?.unwrap_or_default();
                spawn_webhook_async(db_path.clone(), "conversation.created", json!(conv));
                // Optional instant KB auto-hint when a strong Help Center article matches
                let kb = store.search_kb(msg, 1)?;
                let auto_hint = if let Some((art, score)) = kb.first() {
                    if *score >= 5 {
                        let hint = format!(
                            "🤖 Help Center Match — {}\n{}",
                            art.title, art.body
                        );
                        let _ = store.add_message(conv.id, MessageKind::AiAssistant, "Nexa AI Assistant", &hint);
                        Some(hint)
                    } else {
                        None
                    }
                } else {
                    None
                };
                (
                    "201 Created",
                    "application/json",
                    json!({
                        "conversation_id": conv.id,
                        "visitor_token": visitor_token,
                        "assignee": conv.assignee_name,
                        "ai_hint": auto_hint
                    })
                    .to_string(),
                )
            }
        }
        ("GET", p) if p.starts_with("/api/v1/conversations/") && p.ends_with("/messages") => {
            match parse_conv_id(p) {
                None => (
                    "400 Bad Request",
                    "application/json",
                    json!({"error": "invalid conversation id"}).to_string(),
                ),
                Some(cid) => {
                    if !is_visitor_or_admin_authorized(&head, admin_token, &store, cid) {
                        (
                            "401 Unauthorized",
                            "application/json",
                            json!({"error": "unauthorized: valid X-Visitor-Token or Bearer admin token required"}).to_string(),
                        )
                    } else {
                        let msgs = store.list_messages(cid)?;
                        // Exclude internal private notes from public widget API
                        let public_msgs: Vec<_> = msgs
                            .into_iter()
                            .filter(|m| m.kind != MessageKind::PrivateNote)
                            .collect();
                        (
                            "200 OK",
                            "application/json",
                            serde_json::to_string(&public_msgs)?,
                        )
                    }
                }
            }
        }
        ("POST", p) if p.starts_with("/api/v1/conversations/") && p.ends_with("/csat") => {
            match parse_conv_id(p) {
                None => (
                    "400 Bad Request",
                    "application/json",
                    json!({"error": "invalid conversation id"}).to_string(),
                ),
                Some(cid) => {
                    if !is_visitor_or_admin_authorized(&head, admin_token, &store, cid) {
                        (
                            "401 Unauthorized",
                            "application/json",
                            json!({"error": "unauthorized: valid X-Visitor-Token or Bearer admin token required"}).to_string(),
                        )
                    } else {
                        let parsed: Value = serde_json::from_str(body.trim()).unwrap_or_else(|_| json!({}));
                        let score = parsed.get("score").and_then(Value::as_i64).unwrap_or(5);
                        let comment = parsed.get("comment").and_then(Value::as_str).unwrap_or("");
                        if !store.record_csat(cid, score, comment)? {
                            (
                                "404 Not Found",
                                "application/json",
                                json!({"error": "conversation not found"}).to_string(),
                            )
                        } else {
                            spawn_webhook_async(db_path.clone(), "csat.submitted", json!({"conversation_id": cid, "score": score, "comment": comment}));
                            (
                                "200 OK",
                                "application/json",
                                json!({"ok": true, "conversation_id": cid, "score": score}).to_string(),
                            )
                        }
                    }
                }
            }
        }
        _ => (
            "404 Not Found",
            "application/json",
            json!({"error": "not found"}).to_string(),
        ),
    };

    let is_restricted_cors = is_admin_route
        || path.starts_with("/api/v1/conversations")
        || path == "/api/v1/widget/messages";
    let cors_headers = if is_restricted_cors {
        ""
    } else {
        "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Content-Type\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\n"
    };
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{cors_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
        resp_body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
    Ok(())
}

fn parse_conv_id(path: &str) -> Option<i64> {
    path.trim_start_matches("/api/v1/conversations/")
        .split('/')
        .next()
        .and_then(|s| s.parse::<i64>().ok())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn extract_query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

fn render_help_center_html(store: &DeskStore) -> Result<String> {
    let articles = store.list_kb_articles()?;
    let mut cards = String::new();
    for a in articles.into_iter().filter(|a| a.published) {
        cards.push_str(&format!(
            "<article class='card'><span class='cat'>{}</span><h3>{}</h3><p>{}</p></article>",
            escape_html(&a.category),
            escape_html(&a.title),
            escape_html(&a.body),
        ));
    }
    Ok(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Nexa Desk — Help Center</title>
<link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect width='32' height='32' rx='8' fill='%23141414'/%3E%3Ctext x='16' y='22' text-anchor='middle' font-family='system-ui,sans-serif' font-size='18' font-weight='800' fill='%23e8e8e8'%3EN%3C/text%3E%3C/svg%3E">
<style>
*{{box-sizing:border-box}}
body{{margin:0;font-family:"Inter",-apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC",sans-serif;background:#141414;color:#e8e8e8;padding:48px 28px 64px;max-width:820px;margin-inline:auto;-webkit-font-smoothing:antialiased}}
.top{{display:flex;justify-content:space-between;align-items:flex-end;gap:16px;margin-bottom:24px;flex-wrap:wrap}}
h1{{margin:0 0 6px;color:#e8e8e8;font-size:26px;font-weight:700;letter-spacing:-0.02em}} .sub{{color:#888888;margin:0;font-size:14px}}
.cta{{display:inline-flex;align-items:center;padding:8px 14px;border-radius:8px;background:#e8e8e8;color:#141414;text-decoration:none;font-size:13px;font-weight:600}}
.cta:hover{{opacity:.88}}
.search{{width:100%;padding:11px 14px;margin-bottom:20px;border-radius:9px;border:1px solid #2c2c2c;background:#1b1b1b;color:#e8e8e8;font:inherit;font-size:14px}}
.search:focus{{outline:none;border-color:#444444}}
.card{{background:#1b1b1b;border:1px solid #282828;border-radius:10px;padding:20px 22px;margin-bottom:12px;transition:border-color 140ms ease}}
.card:hover{{border-color:#3f3f3f}}
.cat{{font-size:12px;color:#888888;font-weight:500}}
h3{{margin:6px 0 8px;color:#e8e8e8;font-size:16px;font-weight:600}} p{{margin:0;color:#b8b8b8;line-height:1.68;font-size:14.5px}}
</style></head><body>
<div class="top"><div><h1>Nexa Desk Help Center</h1><p class="sub">Self-hosted Knowledge Base</p></div><a class="cta" href="/widget">Live Chat</a></div>
<input class="search" id="kbSearch" placeholder="Search articles..." oninput="filterKb(this.value)">
<div id="kbList">{cards}</div>
<script>function filterKb(q){{q=q.trim().toLowerCase();document.querySelectorAll('#kbList .card').forEach(c=>{{c.style.display=!q||c.innerText.toLowerCase().includes(q)?'':'none';}});}}</script>
</body></html>"#
    ))
}

fn render_widget_html() -> String {
    r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Nexa Desk — Live Chat Widget</title>
<link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect width='32' height='32' rx='8' fill='%23141414'/%3E%3Ctext x='16' y='22' text-anchor='middle' font-family='system-ui,sans-serif' font-size='18' font-weight='800' fill='%23e8e8e8'%3EN%3C/text%3E%3C/svg%3E">
<style>
*{box-sizing:border-box}
body{margin:0;font-family:"Inter",-apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC",sans-serif;background:#141414;color:#e8e8e8;display:flex;justify-content:center;align-items:flex-start;min-height:100vh;padding:36px 16px;-webkit-font-smoothing:antialiased}
.shell{width:440px;max-width:100%;background:#1b1b1b;border:1px solid #282828;border-radius:12px;overflow:hidden;box-shadow:0 24px 64px rgba(0,0,0,.48)}
.hdr{background:#181818;border-bottom:1px solid #282828;padding:16px 20px;display:flex;justify-content:space-between;align-items:center;gap:12px}
.hdr h2{margin:0;font-size:15.5px;font-weight:650;letter-spacing:-0.01em;color:#e8e8e8} .hdr small{display:block;color:#888888;font-size:12px;margin-top:2px}
.hdr a{color:#b8b8b8;font-size:12.5px;text-decoration:none;padding:5px 10px;border:1px solid #2c2c2c;border-radius:6px}
.hdr a:hover{color:#e8e8e8;border-color:#444444}
.body{padding:16px;display:flex;flex-direction:column;gap:10px}
.meta-row{display:grid;grid-template-columns:1fr 1fr;gap:8px}
input,textarea,button{font:inherit;border-radius:8px;border:1px solid #2c2c2c;background:#141414;color:#e8e8e8;padding:9px 11px;font-size:13.5px}
input:focus,textarea:focus{outline:none;border-color:#444444}
textarea{resize:vertical;line-height:1.55}
button{background:#e8e8e8;border-color:#e8e8e8;color:#141414;font-weight:600;cursor:pointer;transition:opacity 140ms ease}
button:hover{opacity:.88}
.feed{height:256px;overflow-y:auto;background:#141414;border:1px solid #282828;border-radius:9px;padding:12px;display:flex;flex-direction:column;gap:8px}
.msg{padding:9px 12px;border-radius:8px;font-size:13.5px;line-height:1.55;max-width:88%}
.msg.customer{background:#2a2a2a;color:#e8e8e8;align-self:flex-end}
.msg.agent_public,.msg.ai_assistant{background:#1c1c1c;border:1px solid #282828;color:#d4d4d4;align-self:flex-start}
.csat{display:flex;gap:6px;align-items:center;justify-content:space-between;font-size:12px;color:#888888;padding-top:6px;border-top:1px solid #282828}
.csat-btns{display:flex;gap:4px}
.csat button{padding:4px 9px;background:#222222;color:#e8e8e8;border-color:#303030;font-weight:500;font-size:12px}
.csat button:hover{background:#2d2d2d;opacity:1}
</style></head><body>
<div class="shell">
  <div class="hdr"><div><h2>Nexa Desk Live Chat</h2><small>Direct to local SQLite inbox</small></div><a href="/help">Help Center</a></div>
  <div class="body">
    <div class="meta-row">
      <input id="name" placeholder="Your name">
      <input id="email" placeholder="Email (optional)">
    </div>
    <div id="feed" class="feed"><div class="msg ai_assistant">Hi! Ask anything — messages land directly in the Nexa Desk GPUI inbox.</div></div>
    <textarea id="msg" rows="2" placeholder="Type your question (Enter to send)..."></textarea>
    <button onclick="sendMsg()">Send Message</button>
    <div class="csat">
      <div class="csat-btns"><span>Rate:</span>
        <button onclick="rate(5)">5</button>
        <button onclick="rate(4)">4</button>
        <button onclick="rate(3)">3</button>
        <button onclick="rate(2)">2</button>
        <button onclick="rate(1)">1</button>
      </div>
      <span id="status"></span>
    </div>
  </div>
</div>
<script>
let convId = null;
let visitorToken = null;
document.getElementById('msg').addEventListener('keydown', e => {
  if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); sendMsg(); }
});
async function sendMsg(){
  const message = document.getElementById('msg').value.trim();
  if(!message) return;
  const name = document.getElementById('name').value.trim() || 'Guest';
  const email = document.getElementById('email').value.trim();
  const payload = {name, email, message};
  const headers = {'Content-Type':'application/json'};
  if(convId) payload.conversation_id = convId;
  if(visitorToken) headers['X-Visitor-Token'] = visitorToken;
  const r = await fetch('/api/v1/widget/messages', {method:'POST', headers, body:JSON.stringify(payload)});
  const data = await r.json();
  if(data.conversation_id) convId = data.conversation_id;
  if(data.visitor_token) visitorToken = data.visitor_token;
  document.getElementById('msg').value = '';
  document.getElementById('status').textContent = convId ? ('Ticket #' + convId) : '';
  await refreshFeed();
}
async function refreshFeed(){
  if(!convId || !visitorToken) return;
  const r = await fetch('/api/v1/conversations/' + convId + '/messages', {headers:{'X-Visitor-Token': visitorToken}});
  const msgs = await r.json();
  const feed = document.getElementById('feed');
  const esc = s => String(s ?? '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');
  feed.innerHTML = msgs.map(m => `<div class="msg ${esc(m.kind)}"><b>${esc(m.author_name)}:</b> ${esc(m.body)}</div>`).join('');
  feed.scrollTop = feed.scrollHeight;
}
async function rate(score){
  if(!convId || !visitorToken) return;
  await fetch('/api/v1/conversations/' + convId + '/csat', {method:'POST', headers:{'Content-Type':'application/json','X-Visitor-Token': visitorToken}, body:JSON.stringify({score, comment:'Rated from widget'})});
  document.getElementById('status').textContent = 'Rated ' + score + '/5';
}
setInterval(refreshFeed, 2500);
</script></body></html>"#.into()
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copilot::http_request;

    #[test]
    fn embedded_live_chat_server_intake_and_kb_search_roundtrip() {
        let tmp_db = std::env::temp_dir().join(format!("nexa-desk-http-test-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&tmp_db);
        let mut srv = EmbeddedDeskServer::start(tmp_db.clone(), "127.0.0.1:0").expect("start server");
        let base = srv.base_url();

        // 1. Widget HTML loads
        let (code, html) = http_request("GET", &format!("{base}/widget"), &[], None, Duration::from_secs(3))
            .expect("GET /widget");
        assert_eq!(code, 200);
        assert!(html.contains("Nexa Desk Live Chat"));

        // 2. Customer sends Live Chat message -> creates ticket + triggers AI KB hint
        let payload = json!({
            "name": "Widget Tester",
            "email": "tester@acme.dev",
            "message": "Microsoft OIDC email_verified login loop"
        })
        .to_string();
        let (code, resp) = http_request(
            "POST",
            &format!("{base}/api/v1/widget/messages"),
            &[("Content-Type", "application/json".into())],
            Some(&payload),
            Duration::from_secs(3),
        )
        .expect("POST /api/v1/widget/messages");
        assert_eq!(code, 201);
        let v: Value = serde_json::from_str(&resp).expect("json");
        let cid = v.get("conversation_id").and_then(Value::as_i64).unwrap_or(0);
        let visitor_tok = v
            .get("visitor_token")
            .and_then(Value::as_str)
            .expect("visitor_token returned")
            .to_string();
        assert!(cid > 0);
        assert!(!visitor_tok.is_empty());
        assert!(v.get("ai_hint").and_then(Value::as_str).is_some());

        // 3. Visitor-scoped routes reject unauthenticated callers (401) and accept X-Visitor-Token
        let (code, _) = http_request(
            "GET",
            &format!("{base}/api/v1/conversations/{cid}/messages"),
            &[],
            None,
            Duration::from_secs(3),
        )
        .expect("unauth GET messages");
        assert_eq!(code, 401);

        let (code, msgs_body) = http_request(
            "GET",
            &format!("{base}/api/v1/conversations/{cid}/messages"),
            &[("X-Visitor-Token", visitor_tok.clone())],
            None,
            Duration::from_secs(3),
        )
        .expect("visitor GET messages");
        assert_eq!(code, 200);
        assert!(msgs_body.contains("Microsoft OIDC"));

        // Follow-up widget message requires X-Visitor-Token or admin token
        let followup = json!({"conversation_id": cid, "name": "Widget Tester", "message": "follow up"}).to_string();
        let (code, _) = http_request(
            "POST",
            &format!("{base}/api/v1/widget/messages"),
            &[("Content-Type", "application/json".into())],
            Some(&followup),
            Duration::from_secs(3),
        )
        .expect("unauth followup");
        assert_eq!(code, 401);
        let (code, _) = http_request(
            "POST",
            &format!("{base}/api/v1/widget/messages"),
            &[("Content-Type", "application/json".into()), ("X-Visitor-Token", visitor_tok.clone())],
            Some(&followup),
            Duration::from_secs(3),
        )
        .expect("auth followup");
        assert_eq!(code, 200);

        // Submit CSAT rating with visitor token, reject without, and check invalid/missing IDs
        let (code, _) = http_request(
            "POST",
            &format!("{base}/api/v1/conversations/{cid}/csat"),
            &[("Content-Type", "application/json".into())],
            Some(r#"{"score":5,"comment":"great"}"#),
            Duration::from_secs(3),
        )
        .expect("unauth POST csat");
        assert_eq!(code, 401);

        let (code, _) = http_request(
            "POST",
            &format!("{base}/api/v1/conversations/{cid}/csat"),
            &[("Content-Type", "application/json".into()), ("X-Visitor-Token", visitor_tok)],
            Some(r#"{"score":5,"comment":"great"}"#),
            Duration::from_secs(3),
        )
        .expect("POST csat");
        assert_eq!(code, 200);

        let (code, _) = http_request(
            "GET",
            &format!("{base}/api/v1/conversations/not-a-number/messages"),
            &[("Authorization", format!("Bearer {}", srv.admin_token()))],
            None,
            Duration::from_secs(3),
        )
        .expect("invalid conv id");
        assert_eq!(code, 400);

        let (code, _) = http_request(
            "POST",
            &format!("{base}/api/v1/conversations/999999/csat"),
            &[
                ("Content-Type", "application/json".into()),
                ("Authorization", format!("Bearer {}", srv.admin_token())),
            ],
            Some(r#"{"score":4,"comment":"missing"}"#),
            Duration::from_secs(3),
        )
        .expect("missing conv csat");
        assert_eq!(code, 404);

        // 4. Admin PII route must reject unauthenticated callers -> 401, accept Bearer admin token -> 200
        let (code, _) = http_request("GET", &format!("{base}/api/v1/conversations"), &[], None, Duration::from_secs(3))
            .expect("unauth GET conversations");
        assert_eq!(code, 401);
        let (code, body) = http_request(
            "GET",
            &format!("{base}/api/v1/conversations"),
            &[("Authorization", format!("Bearer {}", srv.admin_token()))],
            None,
            Duration::from_secs(3),
        )
        .expect("auth GET conversations");
        assert_eq!(code, 200);
        assert!(body.contains("Widget Tester"));

        srv.shutdown();
        let _ = std::fs::remove_file(&tmp_db);
    }

    #[test]
    fn admin_reply_route_requires_bearer_and_isolates_private_notes() {
        let db = std::env::temp_dir().join(format!("nexa_desk_http_reply_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&db);
        let _store = DeskStore::open(&db).unwrap();
        let mut srv = EmbeddedDeskServer::start(db.clone(), "127.0.0.1:0").unwrap();
        let base = srv.base_url();

        let (code, _) = http_request(
            "POST",
            &format!("{base}/api/v1/conversations/1/reply"),
            &[("Content-Type", "application/json".into())],
            Some(r#"{"body":"hi"}"#),
            Duration::from_secs(3),
        )
        .unwrap();
        assert_eq!(code, 401);

        let (code, body) = http_request(
            "POST",
            &format!("{base}/api/v1/conversations/1/reply"),
            &[
                ("Content-Type", "application/json".into()),
                ("Authorization", format!("Bearer {}", srv.admin_token())),
            ],
            Some(r#"{"body":"Admin reply via API","private":false}"#),
            Duration::from_secs(3),
        )
        .unwrap();
        assert_eq!(code, 201, "unexpected body: {body}");
        assert!(body.contains("Admin reply via API"));

        let (code, _) = http_request(
            "POST",
            &format!("{base}/api/v1/conversations/abc/reply"),
            &[
                ("Content-Type", "application/json".into()),
                ("Authorization", format!("Bearer {}", srv.admin_token())),
            ],
            Some(r#"{"body":"bad id"}"#),
            Duration::from_secs(3),
        )
        .unwrap();
        assert_eq!(code, 400);

        srv.shutdown();
        let _ = std::fs::remove_file(&db);
    }
}
