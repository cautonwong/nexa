//! Dual-protocol AI Agent Copilot (Anthropic Claude + OpenAI-compatible / Ollama)
//! and outgoing Webhook Dispatcher (with X-NexaDesk-Delivery-Id & retries).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use nexa_sdk::os::{OsKeyringBridge, SecretStore};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::models::{Conversation, KbArticle, Message, now_unix};
use crate::store::DeskStore;

const KEYRING_SERVICE: &str = "com.nexa.desk.ai";
const KEYRING_ACCOUNT: &str = "default_api_key";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    AnthropicClaude,
    OpenAiCompat,
}

impl AiProviderKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::AnthropicClaude => "Anthropic Claude",
            Self::OpenAiCompat => "OpenAI / Local",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiConfig {
    pub enabled: bool,
    pub provider: AiProviderKind,
    pub base_url: String,
    pub model: String,
    pub available_models: Vec<String>,
    pub max_output_tokens: usize,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: AiProviderKind::AnthropicClaude,
            base_url: "https://api.anthropic.com/v1".into(),
            model: "claude-sonnet-4-20250514".into(),
            available_models: curated_fallback_models(AiProviderKind::AnthropicClaude),
            max_output_tokens: 512,
        }
    }
}

impl AiConfig {
    pub fn set_base_url(&mut self, url: String) {
        let trimmed = url.trim().trim_end_matches('/').to_string();
        let lower = trimmed.to_ascii_lowercase();
        let new_provider = if lower.contains("anthropic") || lower.contains("claude") {
            AiProviderKind::AnthropicClaude
        } else {
            AiProviderKind::OpenAiCompat
        };
        let provider_changed = new_provider != self.provider;
        self.provider = new_provider;
        self.base_url = trimmed;
        if provider_changed {
            self.available_models = curated_fallback_models(new_provider);
            if let Some(first) = self.available_models.first() {
                self.model = first.clone();
            }
        }
    }
}

pub fn curated_fallback_models(provider: AiProviderKind) -> Vec<String> {
    match provider {
        AiProviderKind::AnthropicClaude => vec![
            "claude-sonnet-4-20250514".into(),
            "claude-3-7-sonnet-20250219".into(),
            "claude-3-5-haiku-20241022".into(),
        ],
        AiProviderKind::OpenAiCompat => vec![
            "gpt-4o-mini".into(),
            "gpt-4.1-mini".into(),
            "qwen2.5:7b".into(),
            "llama3.2:latest".into(),
        ],
    }
}

pub fn save_api_key(vault_path: &Path, key: &str) -> Result<String> {
    let keyring = OsKeyringBridge::open(vault_path, KEYRING_SERVICE)?;
    let backend = format!("{:?}", keyring.backend());
    keyring
        .set_secret(KEYRING_SERVICE, KEYRING_ACCOUNT, key.trim())
        .map_err(|e| anyhow!("failed to store AI API key in OS keyring: {e}"))?;
    Ok(backend)
}

pub fn load_api_key(vault_path: &Path) -> (Option<String>, String) {
    if let Ok(keyring) = OsKeyringBridge::open(vault_path, KEYRING_SERVICE) {
        let backend = format!("{:?}", keyring.backend());
        if let Ok(secret) = keyring.get_secret(KEYRING_SERVICE, KEYRING_ACCOUNT) {
            if !secret.trim().is_empty() {
                return (Some(secret), backend);
            }
        }
        return (None, backend);
    }
    (None, "none".into())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopilotOutput {
    pub mode: String,
    pub text: String,
    pub kb_sources: Vec<String>,
    pub ai_used: bool,
    pub tokens_used: usize,
    pub cached_tokens: usize,
}

/// Generate a reply draft using top Help Center KB articles + conversation thread.
/// Falls back to an instant 0-token KB-grounded draft when AI is disabled or unreachable.
pub fn draft_reply(
    cfg: &AiConfig,
    api_key: Option<&str>,
    conv: &Conversation,
    messages: &[Message],
    kb_hits: &[(KbArticle, usize)],
) -> CopilotOutput {
    let kb_sources: Vec<String> = kb_hits.iter().map(|(a, _)| a.title.clone()).collect();
    let local_draft = build_local_draft(conv, kb_hits);

    if !cfg.enabled {
        return CopilotOutput {
            mode: "draft_reply".into(),
            text: local_draft,
            kb_sources,
            ai_used: false,
            tokens_used: 0,
            cached_tokens: 0,
        };
    }

    let system = "You are LibreDesk/Nexa Desk Agent Copilot. Draft a concise, empathetic, technically accurate customer reply grounded ONLY in the provided Help Center KB and conversation history. Never invent URLs or policies.";
    let user_msg = format_copilot_context("Draft a ready-to-send customer reply.", conv, messages, kb_hits);

    match call_llm(cfg, api_key, system, &user_msg) {
        Ok((text, tokens, cached)) => CopilotOutput {
            mode: "draft_reply".into(),
            text,
            kb_sources,
            ai_used: true,
            tokens_used: tokens,
            cached_tokens: cached,
        },
        Err(err) => CopilotOutput {
            mode: "draft_reply".into(),
            text: format!("[Local KB Draft — AI fallback: {err}]\n\n{local_draft}"),
            kb_sources,
            ai_used: false,
            tokens_used: 0,
            cached_tokens: 0,
        },
    }
}

/// Summarize a conversation thread (intent, current state, SLA risk, recommended next step).
pub fn summarize_conversation(
    cfg: &AiConfig,
    api_key: Option<&str>,
    conv: &Conversation,
    messages: &[Message],
    kb_hits: &[(KbArticle, usize)],
) -> CopilotOutput {
    let kb_sources: Vec<String> = kb_hits.iter().map(|(a, _)| a.title.clone()).collect();
    let local_summary = build_local_summary(conv, messages, kb_hits);

    if !cfg.enabled {
        return CopilotOutput {
            mode: "summarize".into(),
            text: local_summary,
            kb_sources,
            ai_used: false,
            tokens_used: 0,
            cached_tokens: 0,
        };
    }

    let system = "You are Nexa Desk Agent Copilot. Summarize the support ticket in 4 crisp bullets: (1) Customer Intent, (2) Key Facts, (3) SLA & Priority Risk, (4) Recommended Next Step.";
    let user_msg = format_copilot_context("Summarize this ticket for the assigned agent.", conv, messages, kb_hits);

    match call_llm(cfg, api_key, system, &user_msg) {
        Ok((text, tokens, cached)) => CopilotOutput {
            mode: "summarize".into(),
            text,
            kb_sources,
            ai_used: true,
            tokens_used: tokens,
            cached_tokens: cached,
        },
        Err(err) => CopilotOutput {
            mode: "summarize".into(),
            text: format!("[Local Summary — AI fallback: {err}]\n\n{local_summary}"),
            kb_sources,
            ai_used: false,
            tokens_used: 0,
            cached_tokens: 0,
        },
    }
}

fn build_local_draft(conv: &Conversation, kb_hits: &[(KbArticle, usize)]) -> String {
    if let Some((top, _)) = kb_hits.first() {
        format!(
            "Hi {},\n\nThanks for reaching out about \"{}\". Based on our Help Center guide ({}):\n\n{}\n\nPlease let us know if this resolves the issue or if you'd like us to inspect your logs directly.\n\nBest,\nNexa Desk Support",
            conv.contact_name, conv.subject, top.title, top.body
        )
    } else {
        format!(
            "Hi {},\n\nThanks for contacting us regarding \"{}\" (Ticket #{}). Our team is reviewing your details right now and will follow up shortly.\n\nBest,\nNexa Desk Support",
            conv.contact_name, conv.subject, conv.id
        )
    }
}

fn build_local_summary(
    conv: &Conversation,
    messages: &[Message],
    kb_hits: &[(KbArticle, usize)],
) -> String {
    let first_customer = messages
        .iter()
        .find(|m| m.kind == crate::models::MessageKind::Customer)
        .map(|m| m.body.as_str())
        .unwrap_or(&conv.subject);
    let kb_hint = kb_hits
        .first()
        .map(|(a, _)| a.title.as_str())
        .unwrap_or("No direct KB match");
    format!(
        "• Ticket #{id} [{ch}] — {subj}\n• Contact: {name} ({email}) | Status: {st} | SLA: {sla} ({rem}m)\n• Customer Request: {req}\n• Suggested KB: {kb}",
        id = conv.id,
        ch = conv.channel.badge(),
        subj = conv.subject,
        name = conv.contact_name,
        email = conv.contact_email,
        st = conv.status.badge(),
        sla = conv.sla_state.badge(),
        rem = conv.sla_remaining_mins,
        req = first_customer,
        kb = kb_hint,
    )
}

fn format_copilot_context(
    task: &str,
    conv: &Conversation,
    messages: &[Message],
    kb_hits: &[(KbArticle, usize)],
) -> String {
    let mut out = format!(
        "Task: {task}\nTicket #{}: {} | Channel: {} | Priority: {} | SLA: {} ({}m)\nContact: {} <{}>\n\nMessages:\n",
        conv.id,
        conv.subject,
        conv.channel.as_str(),
        conv.priority.as_str(),
        conv.sla_state.badge(),
        conv.sla_remaining_mins,
        conv.contact_name,
        conv.contact_email,
    );
    for m in messages.iter().rev().take(8).rev() {
        out.push_str(&format!("[{}] {}: {}\n", m.kind.as_str(), m.author_name, m.body));
    }
    if !kb_hits.is_empty() {
        out.push_str("\nHelp Center KB:\n");
        for (art, _) in kb_hits.iter().take(3) {
            out.push_str(&format!("- {}: {}\n", art.title, art.body));
        }
    }
    out
}

pub fn fetch_available_models(cfg: &AiConfig, api_key: Option<&str>) -> Result<Vec<String>> {
    let url = format!("{}/models", cfg.base_url.trim_end_matches('/'));
    let mut headers = Vec::new();
    if let Some(key) = api_key.filter(|k| !k.trim().is_empty()) {
        match cfg.provider {
            AiProviderKind::AnthropicClaude => {
                headers.push(("x-api-key", key.to_string()));
                headers.push(("anthropic-version", "2023-06-01".to_string()));
            }
            AiProviderKind::OpenAiCompat => {
                headers.push(("Authorization", format!("Bearer {key}")));
            }
        }
    }
    let (status, body) = http_request("GET", &url, &headers, None, Duration::from_secs(8))?;
    if !(200..300).contains(&status) {
        return Err(anyhow!("GET /models returned HTTP {status}"));
    }
    let parsed: Value = serde_json::from_str(&body)?;
    let mut models = Vec::new();
    if let Some(arr) = parsed.get("data").and_then(Value::as_array) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(Value::as_str) {
                models.push(id.to_string());
            }
        }
    }
    if models.is_empty() {
        return Err(anyhow!("empty model list from {url}"));
    }
    Ok(models)
}

fn call_llm(
    cfg: &AiConfig,
    api_key: Option<&str>,
    system: &str,
    user_msg: &str,
) -> Result<(String, usize, usize)> {
    let key_opt = api_key.filter(|k| !k.trim().is_empty());

    match cfg.provider {
        AiProviderKind::AnthropicClaude => {
            let key = key_opt.ok_or_else(|| anyhow!("Anthropic API key not configured"))?;
            let url = format!("{}/messages", cfg.base_url.trim_end_matches('/'));
            let payload = json!({
                "model": cfg.model,
                "max_tokens": cfg.max_output_tokens,
                "system": [{
                    "type": "text",
                    "text": system,
                    "cache_control": { "type": "ephemeral" }
                }],
                "messages": [{ "role": "user", "content": user_msg }]
            });
            let headers = vec![
                ("x-api-key", key.to_string()),
                ("anthropic-version", "2023-06-01".to_string()),
                ("Content-Type", "application/json".to_string()),
            ];
            let (status, body) = http_request(
                "POST",
                &url,
                &headers,
                Some(&payload.to_string()),
                Duration::from_secs(20),
            )?;
            if !(200..300).contains(&status) {
                return Err(anyhow!("Anthropic HTTP {status}"));
            }
            let parsed: Value = serde_json::from_str(&body)?;
            let text = parsed
                .pointer("/content/0/text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let in_tok = parsed.pointer("/usage/input_tokens").and_then(Value::as_u64).unwrap_or(0) as usize;
            let out_tok = parsed.pointer("/usage/output_tokens").and_then(Value::as_u64).unwrap_or(0) as usize;
            let cached = parsed
                .pointer("/usage/cache_read_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            Ok((text, in_tok + out_tok, cached))
        }
        AiProviderKind::OpenAiCompat => {
            let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
            let payload = json!({
                "model": cfg.model,
                "max_tokens": cfg.max_output_tokens,
                "messages": [
                    { "role": "system", "content": system },
                    { "role": "user", "content": user_msg }
                ]
            });
            let mut headers = vec![("Content-Type", "application/json".to_string())];
            if let Some(key) = key_opt {
                headers.push(("Authorization", format!("Bearer {key}")));
            }
            let (status, body) = http_request(
                "POST",
                &url,
                &headers,
                Some(&payload.to_string()),
                Duration::from_secs(20),
            )?;
            if !(200..300).contains(&status) {
                return Err(anyhow!("OpenAI-compat HTTP {status}"));
            }
            let parsed: Value = serde_json::from_str(&body)?;
            let text = parsed
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let total = parsed
                .pointer("/usage/total_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let cached = parsed
                .pointer("/usage/prompt_tokens_details/cached_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            Ok((text, total, cached))
        }
    }
}

/// Dispatch an event to all enabled webhooks subscribed to `event_type`,
/// sending a stable `X-NexaDesk-Delivery-Id` across up to 3 retry attempts.
pub fn dispatch_webhooks(store: &DeskStore, event_type: &str, payload: &Value) -> usize {
    let Ok(hooks) = store.list_webhooks() else {
        return 0;
    };
    let body = json!({
        "event": event_type,
        "timestamp": now_unix(),
        "data": payload,
    })
    .to_string();

    let mut delivered = 0usize;
    for hook in hooks {
        if !hook.enabled || (!hook.events.is_empty() && !hook.events.iter().any(|e| e == event_type))
        {
            continue;
        }
        let mut hasher = Sha256::new();
        hasher.update(format!("{}:{}:{}:{}", hook.id, event_type, now_unix(), body).as_bytes());
        let delivery_id = format!("dlv_{:x}", hasher.finalize())[..20].to_string();

        let mut headers = vec![
            ("Content-Type", "application/json".to_string()),
            ("X-NexaDesk-Event", event_type.to_string()),
            ("X-NexaDesk-Delivery-Id", delivery_id.clone()),
        ];
        if !hook.secret.trim().is_empty() {
            let sig = hmac_sha256_hex(hook.secret.as_bytes(), body.as_bytes());
            headers.push(("X-NexaDesk-Signature", format!("sha256={sig}")));
        }

        let mut last_status = 0i64;
        let mut last_outcome = "unreachable".to_string();
        let mut attempts = 0i64;
        for attempt in 1..=3 {
            attempts = attempt;
            match http_request("POST", &hook.url, &headers, Some(&body), Duration::from_secs(3)) {
                Ok((code, _)) => {
                    last_status = i64::from(code);
                    if (200..300).contains(&code) {
                        last_outcome = "delivered".into();
                        delivered += 1;
                        break;
                    }
                    last_outcome = format!("http_{code}");
                }
                Err(e) => {
                    last_status = 0;
                    last_outcome = format!("error: {e}");
                }
            }
        }
        let _ = store.record_webhook_delivery(
            &delivery_id,
            hook.id,
            event_type,
            last_status,
            attempts,
            &last_outcome,
        );
    }
    delivered
}

/// Minimal HTTP/1.1 client supporting both `http://` and `https://` via `rustls`.
pub fn http_request(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: Option<&str>,
    timeout: Duration,
) -> Result<(u16, String)> {
    let (is_https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(anyhow!("unsupported URL scheme: {url}"));
    };

    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let default_port = if is_https { 443 } else { 80 };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(default_port)),
        None => (host_port.to_string(), default_port),
    };

    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\nUser-Agent: nexa-desk/18.0\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!("Content-Length: {}\r\n\r\n{b}", b.len()));
    } else {
        req.push_str("\r\n");
    }

    let addr = format!("{host}:{port}")
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| anyhow!("DNS resolution failed for {host}:{port}"))?;
    let tcp = TcpStream::connect_timeout(&addr, timeout)?;
    tcp.set_read_timeout(Some(timeout)).ok();
    tcp.set_write_timeout(Some(timeout)).ok();

    let mut raw_resp = Vec::new();
    if is_https {
        static TLS_CFG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
        let tls_cfg = TLS_CFG.get_or_init(|| {
            let mut root_store = RootCertStore::empty();
            for cert in rustls_native_certs::load_native_certs().certs {
                let _ = root_store.add(cert);
            }
            Arc::new(
                ClientConfig::builder()
                    .with_root_certificates(root_store)
                    .with_no_client_auth(),
            )
        });
        let server_name = ServerName::try_from(host)
            .map_err(|_| anyhow!("invalid TLS server name"))?;
        let conn = ClientConnection::new(Arc::clone(tls_cfg), server_name)?;
        let mut tls = StreamOwned::new(conn, tcp);
        tls.write_all(req.as_bytes())?;
        tls.flush()?;
        let _ = tls.read_to_end(&mut raw_resp);
    } else {
        let mut tcp = tcp;
        tcp.write_all(req.as_bytes())?;
        tcp.flush()?;
        let _ = tcp.read_to_end(&mut raw_resp);
    }

    let sep = raw_resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .context("malformed HTTP response")?;
    let head = String::from_utf8_lossy(&raw_resp[..sep]);
    let raw_body = &raw_resp[sep + 4..];
    let status_code = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(500);
    let is_chunked = head.lines().any(|l| {
        let low = l.to_ascii_lowercase();
        low.contains("transfer-encoding") && low.contains("chunked")
    });
    let resp_body = if is_chunked {
        decode_chunked_bytes(raw_body)
    } else {
        String::from_utf8_lossy(raw_body).to_string()
    };
    Ok((status_code, resp_body))
}

fn decode_chunked_bytes(input: &[u8]) -> String {
    let mut out = Vec::with_capacity(input.len());
    let mut pos = 0usize;
    while pos < input.len() {
        let Some(rel_crlf) = input[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_str = String::from_utf8_lossy(&input[pos..pos + rel_crlf]);
        let size_hex = size_str.split(';').next().unwrap_or("").trim();
        let Ok(len) = usize::from_str_radix(size_hex, 16) else {
            return String::from_utf8_lossy(input).to_string();
        };
        pos += rel_crlf + 2;
        if len == 0 {
            break;
        }
        let end = (pos + len).min(input.len());
        out.extend_from_slice(&input[pos..end]);
        pos = end;
        if input.get(pos..pos + 2) == Some(b"\r\n") {
            pos += 2;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn hmac_sha256_hex(key: &[u8], msg: &[u8]) -> String {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        k[..32].copy_from_slice(&digest);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn chunked_decoder_handles_split_utf8_chinese_bytes() {
        let raw = "你好，Nexa客服台".as_bytes();
        // Deliberately split inside a 3-byte UTF-8 Chinese character (byte 1)
        let mut wire = Vec::new();
        wire.extend_from_slice(format!("{:x}\r\n", 1).as_bytes());
        wire.extend_from_slice(&raw[..1]);
        wire.extend_from_slice(b"\r\n");
        wire.extend_from_slice(format!("{:x}\r\n", raw.len() - 1).as_bytes());
        wire.extend_from_slice(&raw[1..]);
        wire.extend_from_slice(b"\r\n0\r\n\r\n");
        assert_eq!(decode_chunked_bytes(&wire), "你好，Nexa客服台");
    }

    #[test]
    fn webhook_dispatch_signs_payload_and_records_delivery() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock webhook");
        let addr = listener.local_addr().expect("addr");
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            req
        });

        let store = DeskStore::open_in_memory().expect("store");
        store.enable_test_webhook(&format!("http://{addr}/hook"), "top-secret-key").expect("enable hook");
        let count = dispatch_webhooks(&store, "conversation.created", &json!({"id": 99}));
        assert_eq!(count, 1);
        let received = handle.join().expect("join");
        assert!(received.contains("X-NexaDesk-Delivery-Id: dlv_"));
        assert!(received.contains("X-NexaDesk-Signature: sha256="));
        let deliveries = store.list_webhook_deliveries(5).expect("deliveries");
        assert_eq!(deliveries.len(), 1);
        assert_eq!(deliveries[0].outcome, "delivered");
    }
}
