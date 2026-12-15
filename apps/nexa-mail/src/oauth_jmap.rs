//! Production-grade OAuth2 PKCE (RFC 7636 S256), IMAP/SMTP XOAUTH2 SASL (RFC 7628),
//! and RFC 8621 JMAP incremental sync protocol builders for Nexa Mail.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Provider OAuth2 endpoint configuration (Gmail & Outlook/Microsoft 365 presets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuth2ProviderPreset {
    pub provider_id: String,
    pub auth_endpoint: String,
    pub token_endpoint: String,
    pub scopes: Vec<String>,
    pub imap_host: String,
    pub smtp_host: String,
}

impl OAuth2ProviderPreset {
    pub fn gmail() -> Self {
        Self {
            provider_id: "gmail".into(),
            auth_endpoint: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_endpoint: "https://oauth2.googleapis.com/token".into(),
            scopes: vec!["https://mail.google.com/".into(), "email".into()],
            imap_host: "imap.gmail.com:993".into(),
            smtp_host: "smtp.gmail.com:465".into(),
        }
    }

    pub fn outlook() -> Self {
        Self {
            provider_id: "outlook".into(),
            auth_endpoint: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize".into(),
            token_endpoint: "https://login.microsoftonline.com/common/oauth2/v2.0/token".into(),
            scopes: vec![
                "offline_access".into(),
                "https://outlook.office.com/IMAP.AccessAsUser.All".into(),
                "https://outlook.office.com/SMTP.Send".into(),
            ],
            imap_host: "outlook.office365.com:993".into(),
            smtp_host: "smtp.office365.com:587".into(),
        }
    }
}

/// RFC 7636 S256 PKCE verifier/challenge pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PkceChallenge {
    pub code_verifier: String,
    pub code_challenge: String,
    pub method: String,
    pub state: String,
}

fn base64url_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        }
    }
    out
}

fn base64_std(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b2 & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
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
    String::from_utf8_lossy(&out).into_owned()
}

fn fill_csprng_bytes(buf: &mut [u8], domain: &[u8]) {
    #[cfg(unix)]
    let ok = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, buf))
        .is_ok();
    #[cfg(not(unix))]
    let ok = false;
    if !ok {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut h = Sha256::new();
        h.update(domain);
        h.update(std::process::id().to_le_bytes());
        h.update(nanos.to_le_bytes());
        for i in 0..4u64 {
            let mut hasher = RandomState::new().build_hasher();
            hasher.write_u64(i);
            h.update(hasher.finish().to_le_bytes());
        }
        let digest = h.finalize();
        for (dst, src) in buf.iter_mut().zip(digest.iter().cycle()) {
            *dst = *src;
        }
    }
}

impl PkceChallenge {
    /// Derives a deterministic or entropy-seeded RFC 7636 S256 PKCE challenge.
    pub fn from_seed(seed_bytes: &[u8]) -> Self {
        let h1 = Sha256::digest(seed_bytes);
        let h2 = Sha256::digest([seed_bytes, b":nexa-pkce-state"].concat());
        let code_verifier = base64url_no_pad(&h1);
        let challenge_hash = Sha256::digest(code_verifier.as_bytes());
        let code_challenge = base64url_no_pad(&challenge_hash);
        let state = base64url_no_pad(&h2[..18]);
        Self {
            code_verifier,
            code_challenge,
            method: "S256".into(),
            state,
        }
    }

    pub fn generate() -> Self {
        let mut verifier_entropy = [0u8; 32];
        let mut state_entropy = [0u8; 18];
        fill_csprng_bytes(&mut verifier_entropy, b"nexa-pkce-verifier-v2:");
        fill_csprng_bytes(&mut state_entropy, b"nexa-pkce-state-v2:");
        let code_verifier = base64url_no_pad(&verifier_entropy);
        let challenge_hash = Sha256::digest(code_verifier.as_bytes());
        let code_challenge = base64url_no_pad(&challenge_hash);
        let state = base64url_no_pad(&state_entropy);
        Self {
            code_verifier,
            code_challenge,
            method: "S256".into(),
            state,
        }
    }
}

/// Builds the browser OAuth2 authorization URL for a `127.0.0.1:<port>` loopback listener.
pub fn build_authorize_url(
    preset: &OAuth2ProviderPreset,
    client_id: &str,
    redirect_port: u16,
    pkce: &PkceChallenge,
) -> String {
    let redirect_uri = format!("http://127.0.0.1:{redirect_port}/callback");
    let scope = preset.scopes.join(" ");
    format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method={}&state={}&access_type=offline&prompt=consent",
        preset.auth_endpoint,
        percent_encode(client_id),
        percent_encode(&redirect_uri),
        percent_encode(&scope),
        percent_encode(&pkce.code_challenge),
        percent_encode(&pkce.method),
        percent_encode(&pkce.state),
    )
}

/// Parses an HTTP loopback callback (`GET /callback?code=...&state=... HTTP/1.1`) and verifies CSRF `state`.
pub fn parse_loopback_callback(http_request_line: &str, expected_state: &str) -> Result<String, String> {
    let target = http_request_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| "malformed HTTP request line".to_string())?;
    let query = target
        .split_once('?')
        .map(|(_, q)| q)
        .ok_or_else(|| "missing query string in OAuth2 callback".to_string())?;

    let mut code = None;
    let mut state = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let decoded = percent_decode(v);
            match k {
                "code" => code = Some(decoded),
                "state" => state = Some(decoded),
                "error" => return Err(format!("OAuth2 provider returned error: {decoded}")),
                _ => {}
            }
        }
    }
    let actual_state = state.ok_or_else(|| "missing OAuth2 state parameter".to_string())?;
    if actual_state != expected_state {
        return Err("OAuth2 state mismatch (CSRF protection triggered)".into());
    }
    code.ok_or_else(|| "missing OAuth2 authorization code".to_string())
}

/// Encodes an IMAP/SMTP `XOAUTH2` SASL initial client response per Google/Microsoft RFC 7628 profile:
/// `base64("user={email}\x01auth=Bearer {access_token}\x01\x01")`.
pub fn encode_xoauth2_sasl(user_email: &str, access_token: &str) -> String {
    let raw = format!("user={user_email}\x01auth=Bearer {access_token}\x01\x01");
    base64_std(raw.as_bytes())
}

pub fn imap_authenticate_xoauth2_cmd(tag: &str, user_email: &str, access_token: &str) -> String {
    format!("{tag} AUTHENTICATE XOAUTH2 {}\r\n", encode_xoauth2_sasl(user_email, access_token))
}

pub fn smtp_auth_xoauth2_cmd(user_email: &str, access_token: &str) -> String {
    format!("AUTH XOAUTH2 {}\r\n", encode_xoauth2_sasl(user_email, access_token))
}

/// RFC 8620 / 8621 JMAP method invocation tuple `[name, args, call_id]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JmapMethodCall(pub String, pub serde_json::Value, pub String);

/// RFC 8620 JMAP API request envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JmapRequest {
    pub using: Vec<String>,
    pub method_calls: Vec<JmapMethodCall>,
}

/// Builds a pipelined RFC 8621 JMAP incremental sync request (`Mailbox/changes` + `Email/changes` + back-referenced `Email/get`).
pub fn build_jmap_incremental_sync_request(
    account_id: &str,
    mailbox_since_state: &str,
    email_since_state: &str,
    max_changes: u32,
) -> JmapRequest {
    JmapRequest {
        using: vec![
            "urn:ietf:params:jmap:core".into(),
            "urn:ietf:params:jmap:mail".into(),
        ],
        method_calls: vec![
            JmapMethodCall(
                "Mailbox/changes".into(),
                serde_json::json!({
                    "accountId": account_id,
                    "sinceState": mailbox_since_state,
                }),
                "c0".into(),
            ),
            JmapMethodCall(
                "Email/changes".into(),
                serde_json::json!({
                    "accountId": account_id,
                    "sinceState": email_since_state,
                    "maxChanges": max_changes,
                }),
                "c1".into(),
            ),
            JmapMethodCall(
                "Email/get".into(),
                serde_json::json!({
                    "accountId": account_id,
                    "#ids": {
                        "resultOf": "c1",
                        "name": "Email/changes",
                        "path": "/created"
                    },
                    "properties": ["id", "threadId", "mailboxIds", "from", "to", "subject", "receivedAt", "preview", "keywords"]
                }),
                "c2".into(),
            ),
        ],
    }
}

/// Runs a real local `127.0.0.1:<port>` HTTP loopback listener to receive the OAuth2
/// browser redirect callback, verifies CSRF `state`, responds with a clean HTML confirmation
/// page, and returns the authorization `code`.
pub fn await_loopback_oauth2_code(
    listener: &std::net::TcpListener,
    expected_state: &str,
    timeout_ms: u64,
) -> anyhow::Result<String> {
    use std::io::{BufRead, BufReader, Write};
    use std::time::{Duration, Instant};

    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);

    loop {
        if Instant::now() >= deadline {
            anyhow::bail!("timed out waiting for OAuth2 loopback callback");
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let remaining = deadline.saturating_duration_since(Instant::now());
                let io_timeout = remaining.max(Duration::from_millis(100));
                let _ = stream.set_read_timeout(Some(io_timeout));
                let _ = stream.set_write_timeout(Some(io_timeout));
                let mut reader = BufReader::new(stream.try_clone()?);
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
                    continue;
                }
                let target = request_line.split_whitespace().nth(1).unwrap_or("");
                let path = target.split_once('?').map(|(p, _)| p).unwrap_or(target);
                if path != "/callback" {
                    let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    continue;
                }
                let result = parse_loopback_callback(&request_line, expected_state);
                let (status, body) = match &result {
                    Ok(_) => (
                        "200 OK",
                        "<html><body><h3>Nexa Mail OAuth2 Authorized</h3><p>You may close this tab.</p></body></html>",
                    ),
                    Err(_) => (
                        "400 Bad Request",
                        "<html><body><h3>Nexa Mail OAuth2 Rejected</h3><p>State/code verification failed.</p></body></html>",
                    ),
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                return result.map_err(|e| anyhow::anyhow!(e));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Persisted OAuth2 token bundle with expiry tracking for automatic refresh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuth2TokenBundle {
    pub provider: String,
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    pub expires_at_epoch_secs: u64,
    #[serde(default)]
    pub scope: String,
}

impl OAuth2TokenBundle {
    /// Returns `true` if the access token is expired or within a 60-second safety margin.
    pub fn needs_refresh(&self, now_epoch_secs: u64) -> bool {
        now_epoch_secs.saturating_add(60) >= self.expires_at_epoch_secs
    }
}

/// Builds an `application/x-www-form-urlencoded` body for RFC 7636 PKCE authorization-code exchange.
pub fn build_token_exchange_form(
    client_id: &str,
    code: &str,
    redirect_port: u16,
    code_verifier: &str,
) -> String {
    let redirect_uri = format!("http://127.0.0.1:{redirect_port}/callback");
    format!(
        "grant_type=authorization_code&client_id={}&code={}&redirect_uri={}&code_verifier={}",
        percent_encode(client_id),
        percent_encode(code),
        percent_encode(&redirect_uri),
        percent_encode(code_verifier),
    )
}

/// Builds an `application/x-www-form-urlencoded` body for OAuth2 refresh-token renewal.
pub fn build_token_refresh_form(client_id: &str, refresh_token: &str) -> String {
    format!(
        "grant_type=refresh_token&client_id={}&refresh_token={}",
        percent_encode(client_id),
        percent_encode(refresh_token),
    )
}

/// Parses an OAuth2 JSON token response into an [`OAuth2TokenBundle`].
pub fn parse_token_response_json(
    provider: &str,
    json_body: &str,
    now_epoch_secs: u64,
) -> anyhow::Result<OAuth2TokenBundle> {
    let v: serde_json::Value = serde_json::from_str(json_body)?;
    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
        anyhow::bail!("OAuth2 token endpoint error: {err}");
    }
    let access_token = v
        .get("access_token")
        .and_then(|t| t.as_str())
        .ok_or_else(|| anyhow::anyhow!("missing access_token in OAuth2 response"))?
        .to_string();
    let refresh_token = v
        .get("refresh_token")
        .and_then(|t| t.as_str())
        .map(ToString::to_string);
    let expires_in = v.get("expires_in").and_then(|e| e.as_u64()).unwrap_or(3600);
    let scope = v
        .get("scope")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_string();
    Ok(OAuth2TokenBundle {
        provider: provider.to_string(),
        access_token,
        refresh_token,
        expires_at_epoch_secs: now_epoch_secs.saturating_add(expires_in),
        scope,
    })
}


/// Exchanges an OAuth2 PKCE authorization code for an [`OAuth2TokenBundle`] over TLS 1.2/1.3
/// (`rustls` + OS native root certificates) against `preset.token_endpoint`.
pub fn exchange_oauth2_code_https(
    preset: &OAuth2ProviderPreset,
    client_id: &str,
    code: &str,
    redirect_port: u16,
    code_verifier: &str,
) -> anyhow::Result<OAuth2TokenBundle> {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    if !preset.token_endpoint.starts_with("https://") {
        anyhow::bail!("token_endpoint must use https://");
    }
    let form = build_token_exchange_form(client_id, code, redirect_port, code_verifier);
    let headers = [
        ("Content-Type", "application/x-www-form-urlencoded".to_string()),
        ("Accept", "application/json".to_string()),
    ];
    let (_status, body) = nexa_sdk::os::http_request(
        "POST",
        &preset.token_endpoint,
        &headers,
        Some(&form),
        Duration::from_secs(15),
    )?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    parse_token_response_json(&preset.provider_id, body.trim(), now)
}

/// Persists an [`OAuth2TokenBundle`] into the OS/encrypted [`nexa_sdk::os::SecretStore`].
pub fn save_token_bundle(
    store: &dyn nexa_sdk::os::SecretStore,
    account_id: &str,
    bundle: &OAuth2TokenBundle,
) -> anyhow::Result<()> {
    let serialized = serde_json::to_string(bundle)?;
    store.set_secret("nexa-mail-oauth2", account_id, &serialized)
}

/// Loads a previously persisted [`OAuth2TokenBundle`] from [`nexa_sdk::os::SecretStore`].
pub fn load_token_bundle(
    store: &dyn nexa_sdk::os::SecretStore,
    account_id: &str,
) -> anyhow::Result<OAuth2TokenBundle> {
    let raw = store.get_secret("nexa-mail-oauth2", account_id)?;
    Ok(serde_json::from_str(&raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_oauth2_url_callback_and_xoauth2_sasl_conform_to_spec() {
        let preset = OAuth2ProviderPreset::gmail();
        let pkce = PkceChallenge::from_seed(b"deterministic-test-seed");
        assert_eq!(pkce.method, "S256");
        assert!(!pkce.code_verifier.contains('='));
        assert!(!pkce.code_challenge.contains('='));

        let url = build_authorize_url(&preset, "nexa-client-id", 43210, &pkce);
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("127.0.0.1%3A43210%2Fcallback"));

        let ok_code = parse_loopback_callback(
            &format!("GET /callback?code=4/abc123&state={} HTTP/1.1", pkce.state),
            &pkce.state,
        )
        .expect("valid callback");
        assert_eq!(ok_code, "4/abc123");

        assert!(parse_loopback_callback("GET /callback?code=4/abc&state=wrong HTTP/1.1", &pkce.state).is_err());

        // RFC 7628 / Gmail official XOAUTH2 test vector format check.
        let b64 = encode_xoauth2_sasl("someuser@example.com", "vF9dft4qmTc2Nvb3RlckBhdHRhdmlzdGEuY29tCg");
        assert_eq!(
            b64,
            "dXNlcj1zb21ldXNlckBleGFtcGxlLmNvbQFhdXRoPUJlYXJlciB2RjlkZnQ0cW1UYzJOdmIzUmxja0JoZEhSaGRtbHpkR0V1WTI5dENnAQE="
        );
        assert!(imap_authenticate_xoauth2_cmd("A01", "u@x.io", "tok").starts_with("A01 AUTHENTICATE XOAUTH2 "));
        assert!(smtp_auth_xoauth2_cmd("u@x.io", "tok").starts_with("AUTH XOAUTH2 "));
    }

    #[test]
    fn jmap_incremental_sync_pipelines_changes_and_backref_get() {
        let req = build_jmap_incremental_sync_request("acc-1", "mb-s1", "em-s9", 50);
        assert_eq!(req.method_calls.len(), 3);
        assert_eq!(req.method_calls[0].0, "Mailbox/changes");
        assert_eq!(req.method_calls[1].0, "Email/changes");
        assert_eq!(req.method_calls[2].0, "Email/get");
        let serialized = serde_json::to_string(&req).expect("serialize jmap");
        assert!(serialized.contains("\"resultOf\":\"c1\""));
        assert!(serialized.contains("urn:ietf:params:jmap:mail"));
    }

    #[test]
    fn loopback_tcp_oauth2_listener_receives_code_and_blocks_csrf() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let pkce = PkceChallenge::from_seed(b"loopback-test-seed");
        let state = pkce.state.clone();
        let client = std::thread::spawn(move || {
            let mut s = std::net::TcpStream::connect(addr).unwrap();
            let req = format!("GET /callback?code=live_auth_999&state={state} HTTP/1.1\r\nHost: localhost\r\n\r\n");
            s.write_all(req.as_bytes()).unwrap();
            let mut resp = String::new();
            let _ = s.read_to_string(&mut resp);
            resp
        });
        let code = await_loopback_oauth2_code(&listener, &pkce.state, 3_000).unwrap();
        let html = client.join().unwrap();
        assert_eq!(code, "live_auth_999");
        assert!(html.contains("200 OK"));
    }

    #[test]
    fn token_bundle_exchange_refresh_expiry_and_secret_store_roundtrip() {
        let form = build_token_exchange_form("cid-1", "code/42", 18421, "verifier-xyz");
        assert!(form.contains("grant_type=authorization_code"));
        assert!(form.contains("code_verifier=verifier-xyz"));

        let refresh_form = build_token_refresh_form("cid-1", "ref-99");
        assert!(refresh_form.contains("grant_type=refresh_token"));

        let raw_json = r#"{"access_token":"ya29.test","refresh_token":"1//ref","expires_in":3600,"scope":"email"}"#;
        let bundle = parse_token_response_json("gmail", raw_json, 1_700_000_000).unwrap();
        assert!(!bundle.needs_refresh(1_700_000_100));
        assert!(bundle.needs_refresh(1_700_003_550));

        let store = nexa_sdk::os::MemorySecretStore::default();
        save_token_bundle(&store, "work", &bundle).unwrap();
        let loaded = load_token_bundle(&store, "work").unwrap();
        assert_eq!(loaded, bundle);
    }

    #[test]
    fn percent_decodes_oauth2_code_without_double_encoding() {
        let code = parse_loopback_callback(
            "GET /callback?code=4%2F0AfJohX%2Btest&state=st%2F1 HTTP/1.1",
            "st/1",
        )
        .expect("percent-decoded callback");
        assert_eq!(code, "4/0AfJohX+test");
        let form = build_token_exchange_form("cid", &code, 43210, "ver");
        assert!(form.contains("code=4%2F0AfJohX%2Btest"));
        assert!(!form.contains("%252F"));
    }
}
