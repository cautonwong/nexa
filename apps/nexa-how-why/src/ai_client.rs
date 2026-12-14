//! Dual-protocol AI client (Anthropic Claude Messages API + OpenAI-compatible Chat Completions),
//! live `/models` discovery for dropdown selection, OS Keyring API-key storage, and SQLite 0-token query cache.
//!
//! Prioritizes minimal token consumption:
//! - Checks SQLite `(repo_head_sha, mode, normalized_query, model)` cache BEFORE any LLM call (0 tokens)
//! - Sends only pruned high-signal code anchors + commit headers within `max_context_tokens`
//! - Records exact provider `usage` token counts (`input_tokens`/`output_tokens` for Claude,
//!   `prompt_tokens`/`completion_tokens` for OpenAI-compatible) into `TokenLedger`.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use nexa_sdk::os::{OsKeyringBridge, SecretStore};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::repo_engine::{HowWhyReport, QueryMode};
use crate::tokens::{TokenLedger, estimate_tokens};

const KEYRING_SERVICE: &str = "com.nexa.how-why";
const KEYRING_API_KEY_ENTRY: &str = "ai_api_key";
const ANTHROPIC_API_VERSION: &str = "2023-06-01";

/// Supported AI wire protocols (auto-detected from Base URL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    OpenAiCompat,
    AnthropicClaude,
}

impl AiProviderKind {
    pub fn detect_from_url(base_url: &str) -> Self {
        let lower = base_url.to_ascii_lowercase();
        if lower.contains("anthropic.com") || lower.contains("/messages") || lower.contains("claude") {
            Self::AnthropicClaude
        } else {
            Self::OpenAiCompat
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::OpenAiCompat => "OpenAI-Compatible",
            Self::AnthropicClaude => "Anthropic Claude",
        }
    }
}

/// User-configurable AI endpoint settings (shown in the AI connection box + model dropdown).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiProviderConfig {
    pub provider: AiProviderKind,
    pub base_url: String,
    pub model: String,
    pub available_models: Vec<String>,
    pub max_output_tokens: usize,
    pub enabled: bool,
}

impl Default for AiProviderConfig {
    fn default() -> Self {
        Self {
            provider: AiProviderKind::OpenAiCompat,
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini".into(),
            available_models: curated_fallback_models(AiProviderKind::OpenAiCompat),
            max_output_tokens: 650,
            enabled: false,
        }
    }
}

impl AiProviderConfig {
    pub fn set_base_url(&mut self, url: String) {
        let prev_provider = self.provider;
        self.provider = AiProviderKind::detect_from_url(&url);
        self.base_url = url;
        if self.available_models.is_empty() || prev_provider != self.provider {
            self.available_models = curated_fallback_models(self.provider);
            if let Some(first) = self.available_models.first() {
                self.model = first.clone();
            }
        }
    }

    pub fn is_local_endpoint(&self) -> bool {
        let lower = self.base_url.to_ascii_lowercase();
        lower.starts_with("http://127.0.0.1") || lower.starts_with("http://localhost")
    }

    pub fn is_ready(&self, has_api_key: bool) -> bool {
        self.enabled && (has_api_key || self.is_local_endpoint())
    }
}

/// Curated fallback models shown immediately when offline or before API key is configured.
pub fn curated_fallback_models(provider: AiProviderKind) -> Vec<String> {
    match provider {
        AiProviderKind::AnthropicClaude => vec![
            "claude-sonnet-4-6".into(),
            "claude-opus-4-6".into(),
            "claude-haiku-4-5".into(),
        ],
        AiProviderKind::OpenAiCompat => vec![
            "gpt-4o-mini".into(),
            "gpt-4.1-mini".into(),
            "deepseek-chat".into(),
            "qwen2.5-coder:14b".into(),
        ],
    }
}

/// Persists the AI API key in the OS native credential manager (Windows Credential Manager / macOS Keychain / encrypted vault).
pub fn save_api_key_to_keyring(vault_path: &Path, api_key: &str) -> Result<String> {
    let keyring = OsKeyringBridge::open(vault_path, KEYRING_SERVICE)?;
    let backend = format!("{:?}", keyring.backend());
    keyring
        .set_secret(KEYRING_SERVICE, KEYRING_API_KEY_ENTRY, api_key)
        .map_err(|e| anyhow::anyhow!("failed to store AI API key in OS keyring: {e}"))?;
    Ok(backend)
}

/// Loads the stored AI API key from OS keyring (or `NEXA_AI_API_KEY` / `ANTHROPIC_API_KEY` / `OPENAI_API_KEY` env fallback).
pub fn load_api_key_from_keyring(vault_path: &Path) -> (Option<String>, String) {
    let backend = match OsKeyringBridge::open(vault_path, KEYRING_SERVICE) {
        Ok(keyring) => {
            let kind = format!("{:?}", keyring.backend());
            if let Ok(secret) = keyring.get_secret(KEYRING_SERVICE, KEYRING_API_KEY_ENTRY) {
                if !secret.trim().is_empty() {
                    return (Some(secret), kind);
                }
            }
            kind
        }
        Err(_) => "Unavailable".into(),
    };

    for env_name in ["NEXA_AI_API_KEY", "ANTHROPIC_API_KEY", "OPENAI_API_KEY"] {
        if let Ok(val) = std::env::var(env_name) {
            if !val.trim().is_empty() {
                return (Some(val), format!("{backend} (env:{env_name})"));
            }
        }
    }
    (None, backend)
}

/// SQLite-backed query cache keyed by `(repo_path, repo_head_sha, mode, normalized_query, model_key)`.
/// Repeat `/how` and `/why` queries on the same Git HEAD return instantaneously at **0 tokens**.
pub struct QueryCacheDb {
    conn: Connection,
}

impl QueryCacheDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open SQLite cache at {}", path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS how_why_cache (
                 cache_key TEXT PRIMARY KEY,
                 report_json TEXT NOT NULL,
                 avoided_tokens INTEGER NOT NULL,
                 created_epoch INTEGER NOT NULL
             );",
        )?;
        Ok(Self { conn })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS how_why_cache (
                 cache_key TEXT PRIMARY KEY,
                 report_json TEXT NOT NULL,
                 avoided_tokens INTEGER NOT NULL,
                 created_epoch INTEGER NOT NULL
             );",
        )?;
        Ok(Self { conn })
    }

    pub fn compute_key(
        repo_path: &str,
        head_sha: &str,
        mode: QueryMode,
        query: &str,
        model_tag: &str,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(repo_path.as_bytes());
        hasher.update(b"|");
        hasher.update(head_sha.as_bytes());
        hasher.update(b"|");
        hasher.update(mode.as_slash().as_bytes());
        hasher.update(b"|");
        hasher.update(query.trim().to_ascii_lowercase().as_bytes());
        hasher.update(b"|");
        hasher.update(model_tag.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    pub fn get(&self, cache_key: &str) -> Option<(HowWhyReport, usize)> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT report_json, avoided_tokens FROM how_why_cache WHERE cache_key = ?1",
            )
            .ok()?;
        let row: (String, i64) = stmt
            .query_row(params![cache_key], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok()?;
        let mut report: HowWhyReport = serde_json::from_str(&row.0).ok()?;
        report.from_cache = true;
        Some((report, row.1.max(0) as usize))
    }

    pub fn put(&self, cache_key: &str, report: &HowWhyReport, avoided_tokens: usize) -> Result<()> {
        let json = serde_json::to_string(report)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.conn.execute(
            "INSERT OR REPLACE INTO how_why_cache (cache_key, report_json, avoided_tokens, created_epoch)
             VALUES (?1, ?2, ?3, ?4)",
            params![cache_key, json, avoided_tokens as i64, now],
        )?;
        Ok(())
    }

    pub fn entry_count(&self) -> usize {
        self.conn
            .query_row("SELECT COUNT(*) FROM how_why_cache", [], |r| r.get::<_, i64>(0))
            .map(|n| n.max(0) as usize)
            .unwrap_or(0)
    }
}

/// Builds distilled Lauren Tan `/how`, `/why`, and `/arch` skill prompts + pruned user context.
/// Preserves full methodological rigor (runtime flow, placement precedents, epistemic separation,
/// strict `file:line` grounding) while keeping system prompt under ~210 tokens and eligible for
/// Anthropic Prompt Caching (`cache_control: ephemeral`).
pub fn build_compact_messages(report: &HowWhyReport) -> (String, String) {
    let sys = match report.mode {
        QueryMode::How => {
            "You are a senior engineer running /how codebase onboarding & placement analysis.              Explain runtime architecture clearly from the provided code excerpts ONLY—never invent files or symbols.              Reply ONLY in strict JSON with keys:              overview (2-3 sentence intuitive mental model),              key_concepts (string[3..5]: core types/invariants with file:line),              how_it_works (string[4..6]: step-by-step runtime data/control flow, NOT a file list),              where_things_live (string[2..4]: layer ownership & explicit placement guidance grounded in repo precedents),              gotchas (string[2..4]: real edge cases, guards, or traps visible in the excerpts)."
        }
        QueryMode::Why => {
            "You are a senior engineer running /why code archaeology.              Strictly separate verified facts from inference; avoid recency bias (check older commits too).              Reply ONLY in strict JSON with keys:              what_we_found (string[3..5]: verified commit/code facts with sha or file:line),              reasonable_inferences (string[2..3]: evidence-backed design rationale),              competing_hypotheses (string[2]: plausible alternative explanations fitting the same evidence),              what_we_dont_know (string[2]: explicit evidence gaps from unconnected sources),              preserve (string[2]), change (string[2]), avoid (string[2]), risk (string[2])."
        }
        QueryMode::Arch => {
            "You are a C/C++ DDD & Clean Architecture (Six-Walls) auditor.              Reply ONLY in strict JSON with keys:              overview (string: architectural health diagnosis),              gotchas (string[3]: top dependency violations with file:line),              preserve (string[2]: valid consumer-driven *_ops_t / pure-virtual boundaries),              avoid (string[2]: concrete DIP inversion & user-alloc fixes)."
        }
    };
    let user = format!(
        "MODE: {}\nQUERY: {}\nHEAD: {}\nCONTEXT:\n{}",
        report.mode.as_slash(),
        report.query,
        report.repo_head_sha,
        report.pruned_context
    );
    (sys.to_string(), user)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEndpoint {
    pub is_tls: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

fn parse_base_url(base_url: &str) -> Result<(bool, String, u16, String)> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let (is_tls, rest, default_port) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r, 443u16)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r, 80u16)
    } else {
        bail!("AI base URL must start with https:// or http:// (got `{base_url}`)");
    };

    let (authority, base_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };

    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_string(), p.parse::<u16>().unwrap_or(default_port))
        }
        _ => (authority.to_string(), default_port),
    };

    if host.is_empty() {
        bail!("AI base URL is missing host");
    }
    Ok((is_tls, host, port, base_path.to_string()))
}

pub fn parse_chat_endpoint(base_url: &str, provider: AiProviderKind) -> Result<ParsedEndpoint> {
    let (is_tls, host, port, base_path) = parse_base_url(base_url)?;
    let path = match provider {
        AiProviderKind::AnthropicClaude => {
            if base_path.ends_with("/messages") {
                base_path
            } else if base_path.is_empty() {
                "/v1/messages".to_string()
            } else {
                format!("{base_path}/messages")
            }
        }
        AiProviderKind::OpenAiCompat => {
            if base_path.ends_with("/chat/completions") {
                base_path
            } else if base_path.is_empty() {
                "/v1/chat/completions".to_string()
            } else {
                format!("{base_path}/chat/completions")
            }
        }
    };
    Ok(ParsedEndpoint {
        is_tls,
        host,
        port,
        path,
    })
}

pub fn parse_models_endpoint(base_url: &str) -> Result<ParsedEndpoint> {
    let (is_tls, host, port, base_path) = parse_base_url(base_url)?;
    let trimmed = base_path
        .trim_end_matches("/chat/completions")
        .trim_end_matches("/messages");
    let path = if trimmed.ends_with("/models") {
        trimmed.to_string()
    } else if trimmed.is_empty() {
        "/v1/models".to_string()
    } else {
        format!("{trimmed}/models")
    };
    Ok(ParsedEndpoint {
        is_tls,
        host,
        port,
        path,
    })
}

/// Fetches the live available model IDs from `GET <base_url>/models` for dropdown selection.
/// Supports Anthropic (`x-api-key` + `anthropic-version`), OpenAI-compatible (`Bearer`), and Ollama.
pub fn fetch_available_models(
    config: &AiProviderConfig,
    api_key: Option<&str>,
) -> Result<Vec<String>> {
    let endpoint = parse_models_endpoint(&config.base_url)?;
    let headers = build_auth_headers(config.provider, api_key);
    let raw_response = http11_request("GET", &endpoint, &headers, None)?;
    let parsed: serde_json::Value =
        serde_json::from_str(&raw_response).context("invalid JSON returned by /models endpoint")?;
    let models = parse_models_list_json(&parsed);
    if models.is_empty() {
        bail!("no models returned by {}", config.base_url);
    }
    Ok(models)
}

/// Extracts model IDs from OpenAI/Anthropic (`data[].id`) or Ollama (`models[].name`) payloads.
pub fn parse_models_list_json(parsed: &serde_json::Value) -> Vec<String> {
    let mut ids = Vec::new();
    if let Some(arr) = parsed.get("data").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                if !id.trim().is_empty() {
                    ids.push(id.trim().to_string());
                }
            }
        }
    }
    if ids.is_empty() {
        if let Some(arr) = parsed.get("models").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(name) = item
                    .get("name")
                    .or_else(|| item.get("id"))
                    .and_then(|v| v.as_str())
                {
                    if !name.trim().is_empty() {
                        ids.push(name.trim().to_string());
                    }
                }
            }
        }
    }
    ids.sort();
    ids.dedup();
    ids
}

/// Calls either Anthropic Claude (`/v1/messages`) or OpenAI-compatible (`/v1/chat/completions`)
/// with pruned context, merges compact JSON into `report`, and updates `ledger` with real token usage.
pub fn enrich_report_with_ai(
    config: &AiProviderConfig,
    api_key: Option<&str>,
    report: &mut HowWhyReport,
    ledger: &mut TokenLedger,
) -> Result<String> {
    let endpoint = parse_chat_endpoint(&config.base_url, config.provider)?;
    let (sys_prompt, user_prompt) = build_compact_messages(report);
    let headers = build_auth_headers(config.provider, api_key);

    let payload = match config.provider {
        AiProviderKind::AnthropicClaude => serde_json::to_string(&serde_json::json!({
            "model": config.model,
            "max_tokens": config.max_output_tokens,
            "temperature": 0.1,
            "system": [
                {
                    "type": "text",
                    "text": sys_prompt,
                    "cache_control": { "type": "ephemeral" }
                }
            ],
            "messages": [
                { "role": "user", "content": user_prompt }
            ]
        }))?,
        AiProviderKind::OpenAiCompat => serde_json::to_string(&serde_json::json!({
            "model": config.model,
            "temperature": 0.1,
            "max_tokens": config.max_output_tokens,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": sys_prompt },
                { "role": "user", "content": user_prompt }
            ]
        }))?,
    };

    let raw_response = http11_request("POST", &endpoint, &headers, Some(&payload))?;
    let parsed: serde_json::Value =
        serde_json::from_str(&raw_response).context("invalid JSON returned by AI endpoint")?;

    let (content, prompt_tokens, completion_tokens, cache_read_tokens) =
        extract_completion_and_usage(config.provider, &parsed, &sys_prompt, &user_prompt);

    let pruned_saved = report
        .raw_context_tokens
        .saturating_sub(report.pruned_context_tokens)
        .saturating_add((cache_read_tokens * 9) / 10);
    ledger.record_llm_call(prompt_tokens, completion_tokens, pruned_saved);

    let cleaned_json = strip_json_code_fence(&content);
    if let Ok(delta) = serde_json::from_str::<serde_json::Value>(cleaned_json) {
        apply_ai_json_delta(report, &delta);
        report.ai_enriched = true;
    }

    Ok(format!(
        "AI enriched via {} [{}] ({prompt_tokens} in / {completion_tokens} out)",
        config.model,
        config.provider.display_name()
    ))
}

fn extract_completion_and_usage(
    provider: AiProviderKind,
    parsed: &serde_json::Value,
    sys_prompt: &str,
    user_prompt: &str,
) -> (String, usize, usize, usize) {
    match provider {
        AiProviderKind::AnthropicClaude => {
            let content = parsed
                .get("content")
                .and_then(|v| v.as_array())
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            let in_toks = parsed
                .pointer("/usage/input_tokens")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or_else(|| estimate_tokens(sys_prompt) + estimate_tokens(user_prompt));
            let out_toks = parsed
                .pointer("/usage/output_tokens")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or_else(|| estimate_tokens(&content));
            let cache_read = parsed
                .pointer("/usage/cache_read_input_tokens")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(0);
            (content, in_toks, out_toks, cache_read)
        }
        AiProviderKind::OpenAiCompat => {
            let content = parsed
                .pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let in_toks = parsed
                .pointer("/usage/prompt_tokens")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or_else(|| estimate_tokens(sys_prompt) + estimate_tokens(user_prompt));
            let out_toks = parsed
                .pointer("/usage/completion_tokens")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or_else(|| estimate_tokens(&content));
            let cache_read = parsed
                .pointer("/usage/prompt_tokens_details/cached_tokens")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(0);
            (content, in_toks, out_toks, cache_read)
        }
    }
}

fn build_auth_headers(provider: AiProviderKind, api_key: Option<&str>) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    match provider {
        AiProviderKind::AnthropicClaude => {
            headers.push(("anthropic-version".into(), ANTHROPIC_API_VERSION.into()));
            if let Some(k) = api_key.filter(|k| !k.trim().is_empty()) {
                headers.push(("x-api-key".into(), k.trim().to_string()));
            }
        }
        AiProviderKind::OpenAiCompat => {
            if let Some(k) = api_key.filter(|k| !k.trim().is_empty()) {
                headers.push(("Authorization".into(), format!("Bearer {}", k.trim())));
            }
        }
    }
    headers
}

fn apply_ai_json_delta(report: &mut HowWhyReport, delta: &serde_json::Value) {
    if let Some(ov) = delta.get("overview").and_then(|v| v.as_str()) {
        if !ov.trim().is_empty() {
            report.overview = ov.trim().to_string();
        }
    }
    replace_str_list(delta, "key_concepts", &mut report.key_concepts);
    replace_str_list(delta, "how_it_works", &mut report.how_it_works);
    replace_str_list(delta, "where_things_live", &mut report.where_things_live);
    replace_str_list(delta, "gotchas", &mut report.gotchas);
    replace_str_list(delta, "what_we_found", &mut report.what_we_found);
    replace_str_list(delta, "reasonable_inferences", &mut report.reasonable_inferences);
    replace_str_list(delta, "competing_hypotheses", &mut report.competing_hypotheses);
    replace_str_list(delta, "what_we_dont_know", &mut report.what_we_dont_know);
    replace_str_list(delta, "preserve", &mut report.constraints.preserve);
    replace_str_list(delta, "change", &mut report.constraints.change);
    replace_str_list(delta, "avoid", &mut report.constraints.avoid);
    replace_str_list(delta, "risk", &mut report.constraints.risk);
}

fn replace_str_list(delta: &serde_json::Value, key: &str, target: &mut Vec<String>) {
    if let Some(arr) = delta.get(key).and_then(|v| v.as_array()) {
        let items: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !items.is_empty() {
            *target = items;
        }
    }
}

fn http11_request(
    method: &str,
    ep: &ParsedEndpoint,
    extra_headers: &[(String, String)],
    json_body: Option<&str>,
) -> Result<String> {
    let mut req = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: nexa-how-why/18.0\r\nAccept: application/json\r\n",
        ep.path, ep.host
    );
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(body) = json_body {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
        req.push_str("Connection: close\r\n\r\n");
        req.push_str(body);
    } else {
        req.push_str("Connection: close\r\n\r\n");
    }

    let tcp = TcpStream::connect((ep.host.as_str(), ep.port))
        .with_context(|| format!("failed to connect to {}:{}", ep.host, ep.port))?;
    tcp.set_read_timeout(Some(Duration::from_secs(20)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(10)))?;

    let mut raw = Vec::new();
    if ep.is_tls {
        let mut root_store = rustls::RootCertStore::empty();
        for cert in rustls_native_certs::load_native_certs().certs {
            let _ = root_store.add(cert);
        }
        let tls_cfg = rustls::ClientConfig::builder()
            .with_root_certificates(root_store)
            .with_no_client_auth();
        let server_name = rustls_pki_types::ServerName::try_from(ep.host.clone())
            .map_err(|e| anyhow::anyhow!("invalid TLS server name `{}`: {e}", ep.host))?;
        let conn = rustls::ClientConnection::new(Arc::new(tls_cfg), server_name)?;
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        tls.write_all(req.as_bytes())?;
        tls.flush()?;
        let _ = tls.read_to_end(&mut raw);
    } else {
        let mut stream = tcp;
        stream.write_all(req.as_bytes())?;
        stream.flush()?;
        let _ = stream.read_to_end(&mut raw);
    }

    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| anyhow::anyhow!("malformed HTTP response from AI endpoint"))?;
    let headers = String::from_utf8_lossy(&raw[..sep]);
    let body_bytes = &raw[sep + 4..];
    let status_line = headers.lines().next().unwrap_or("");
    if !status_line.contains(" 200 ") && !status_line.contains(" 201 ") {
        bail!("AI endpoint returned HTTP error: {status_line}");
    }
    if headers
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        Ok(decode_chunked_bytes(body_bytes))
    } else {
        Ok(String::from_utf8_lossy(body_bytes).into_owned())
    }
}

fn strip_json_code_fence(raw: &str) -> &str {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        rest.trim().strip_suffix("```").unwrap_or(rest).trim()
    } else if let Some(rest) = t.strip_prefix("```") {
        rest.trim().strip_suffix("```").unwrap_or(rest).trim()
    } else {
        t
    }
}

fn decode_chunked_bytes(body: &[u8]) -> String {
    let mut out = Vec::with_capacity(body.len());
    let mut pos = 0usize;
    while pos < body.len() {
        let Some(rel_crlf) = body[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_str = String::from_utf8_lossy(&body[pos..pos + rel_crlf]);
        let hex_part = size_str.split(';').next().unwrap_or("").trim();
        let Ok(size) = usize::from_str_radix(hex_part, 16) else {
            break;
        };
        pos += rel_crlf + 2;
        if size == 0 || pos.saturating_add(size) > body.len() {
            break;
        }
        out.extend_from_slice(&body[pos..pos + size]);
        pos += size;
        if body[pos..].starts_with(b"\r\n") {
            pos += 2;
        }
    }
    if out.is_empty() {
        String::from_utf8_lossy(body).into_owned()
    } else {
        String::from_utf8_lossy(&out).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo_engine::analyze_local_repo;

    #[test]
    fn supports_anthropic_claude_openai_model_discovery_and_sqlite_cache() {
        // 1. Anthropic Claude auto-detection & endpoints
        assert_eq!(
            AiProviderKind::detect_from_url("https://api.anthropic.com/v1"),
            AiProviderKind::AnthropicClaude
        );
        let ep_claude =
            parse_chat_endpoint("https://api.anthropic.com/v1", AiProviderKind::AnthropicClaude)
                .unwrap();
        assert!(ep_claude.is_tls);
        assert_eq!(ep_claude.path, "/v1/messages");
        let ep_claude_models = parse_models_endpoint("https://api.anthropic.com/v1").unwrap();
        assert_eq!(ep_claude_models.path, "/v1/models");

        // 2. Anthropic Messages API response & usage parsing
        let claude_resp = serde_json::json!({
            "content": [{ "type": "text", "text": "{\"overview\":\"Claude parsed\",\"where_things_live\":[\"crates/core owns domain\"]}" }],
            "usage": { "input_tokens": 210, "output_tokens": 95, "cache_read_input_tokens": 160 }
        });
        let (text, in_tok, out_tok, cache_read) =
            extract_completion_and_usage(AiProviderKind::AnthropicClaude, &claude_resp, "", "");
        assert!(text.contains("Claude parsed"));
        assert_eq!(in_tok, 210);
        assert_eq!(out_tok, 95);
        assert_eq!(cache_read, 160);

        // 3. Model list JSON parsing (Anthropic/OpenAI `data[].id` + Ollama `models[].name`)
        let models_claude = parse_models_list_json(&serde_json::json!({
            "data": [{ "id": "claude-sonnet-4-6" }, { "id": "claude-opus-4-6" }]
        }));
        assert_eq!(models_claude, vec!["claude-opus-4-6", "claude-sonnet-4-6"]);
        let models_ollama = parse_models_list_json(&serde_json::json!({
            "models": [{ "name": "qwen2.5-coder:14b" }]
        }));
        assert_eq!(models_ollama, vec!["qwen2.5-coder:14b"]);

        // 4. OpenAI & local Ollama endpoints + SQLite 0-token cache + UTF-8 chunked decoding
        let ep = parse_chat_endpoint("http://127.0.0.1:11434/v1", AiProviderKind::OpenAiCompat).unwrap();
        assert!(!ep.is_tls);
        assert_eq!(ep.port, 11434);
        assert_eq!(ep.path, "/v1/chat/completions");

        let dir = std::env::temp_dir().join(format!("nexa_how_why_cache_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rs"), "pub fn init_cache() {}\n").unwrap();

        let report = analyze_local_repo(&dir, QueryMode::How, "init_cache", 600).unwrap();
        let (sys, usr) = build_compact_messages(&report);
        assert!(estimate_tokens(&sys) <= 210, "distilled /how skill prompt too large: {}", estimate_tokens(&sys));
        assert!(sys.contains("where_things_live"));
        assert!(usr.contains("init_cache"));

        let cache = QueryCacheDb::open_in_memory().unwrap();
        let key = QueryCacheDb::compute_key(
            &report.repo_path,
            &report.repo_head_sha,
            QueryMode::How,
            "init_cache",
            "claude-sonnet-4-6",
        );
        cache.put(&key, &report, 420).unwrap();
        let (hit, avoided) = cache.get(&key).unwrap();
        assert!(hit.from_cache);
        assert_eq!(avoided, 420);

        let cn_json = r#"{"overview":"中文架构解析"}"#;
        let chunked = format!("{:x}\r\n{}\r\n0\r\n\r\n", cn_json.len(), cn_json);
        assert_eq!(decode_chunked_bytes(chunked.as_bytes()), cn_json);
        assert_eq!(strip_json_code_fence("```json\n{\"a\":1}\n```"), "{\"a\":1}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
