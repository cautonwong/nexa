//! Pure-Rust TLS (`rustls` + `ring` + OS native root certs, zero OpenSSL)
//! IMAPS (:993) sync, SMTPS (:465) send, plus CalDAV / CardDAV / JMAP request builders.

use anyhow::{Context, Result, bail};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TlsSyncReport {
    pub host: String,
    pub port: u16,
    pub folder: String,
    pub fetched_messages: usize,
    pub banner: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmtpSendReport {
    pub host: String,
    pub port: u16,
    pub from: String,
    pub to: String,
    pub server_reply: String,
}

fn build_tls_config() -> Result<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for cert in native.certs {
        let _ = roots.add(cert);
    }
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .context("failed to configure rustls protocol versions")?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

fn connect_tls(host: &str, port: u16, timeout_ms: u64) -> Result<StreamOwned<ClientConnection, TcpStream>> {
    let addr_str = format!("{host}:{port}");
    let addr = addr_str
        .to_socket_addrs()
        .with_context(|| format!("DNS resolution failed for {addr_str}"))?
        .next()
        .ok_or_else(|| anyhow::anyhow!("no socket address for {addr_str}"))?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms))
        .with_context(|| format!("TCP connect failed for {addr_str}"))?;
    let _ = tcp.set_read_timeout(Some(Duration::from_millis(timeout_ms)));
    let _ = tcp.set_write_timeout(Some(Duration::from_millis(timeout_ms)));
    let cfg = build_tls_config()?;
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|_| anyhow::anyhow!("invalid TLS server name `{host}`"))?;
    let conn = ClientConnection::new(cfg, server_name)
        .context("rustls client connection init failed")?;
    Ok(StreamOwned::new(conn, tcp))
}

/// Connects to a real IMAPS (:993) server over pure-Rust TLS, logs in, selects `folder`,
/// and fetches up to `max_msgs` raw RFC 5322 messages.
pub fn imaps_fetch_recent(
    host: &str,
    port: u16,
    user: &str,
    pass: &str,
    folder: &str,
    max_msgs: usize,
) -> Result<(TlsSyncReport, Vec<String>)> {
    let stream = connect_tls(host, port, 8_000)?;
    let mut reader = BufReader::new(stream);
    let mut banner = String::new();
    reader.read_line(&mut banner)?;
    let banner = banner.trim().to_string();

    // LOGIN
    write!(reader.get_mut(), "A001 LOGIN \"{}\" \"{}\"\r\n", user, pass)?;
    reader.get_mut().flush()?;
    let login_resp = read_until_tag(&mut reader, "A001")?;
    if !login_resp.contains("A001 OK") {
        bail!("IMAPS LOGIN rejected: {}", login_resp.trim());
    }

    // SELECT folder
    write!(reader.get_mut(), "A002 SELECT \"{}\"\r\n", folder)?;
    reader.get_mut().flush()?;
    let sel_resp = read_until_tag(&mut reader, "A002")?;
    let summary = crate::protocols::parse_imap_select_response(&sel_resp);

    let mut raw_messages = Vec::new();
    if summary.exists > 0 && max_msgs > 0 {
        let start = summary.exists.saturating_sub(max_msgs as u32).saturating_add(1);
        let end = summary.exists;
        write!(reader.get_mut(), "A003 FETCH {start}:{end} (BODY.PEEK[])\r\n")?;
        reader.get_mut().flush()?;
        let fetch_raw = read_until_tag(&mut reader, "A003")?;
        raw_messages = extract_imap_fetch_literals(&fetch_raw);
    }

    let _ = write!(reader.get_mut(), "A004 LOGOUT\r\n");
    let _ = reader.get_mut().flush();

    Ok((
        TlsSyncReport {
            host: host.to_string(),
            port,
            folder: folder.to_string(),
            fetched_messages: raw_messages.len(),
            banner,
        },
        raw_messages,
    ))
}

fn read_until_tag<R: BufRead>(reader: &mut R, tag: &str) -> Result<String> {
    let mut out = String::new();
    let mut line = String::new();
    for _ in 0..8192 {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        out.push_str(&line);
        if line.starts_with(tag) {
            break;
        }
    }
    Ok(out)
}

/// Extracts raw RFC 5322 message bodies from an IMAP `FETCH ... BODY[] {len}\r\n...` response.
pub fn extract_imap_fetch_literals(resp: &str) -> Vec<String> {
    let mut msgs = Vec::new();
    let bytes = resp.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        if let Some(rel_open) = resp[pos..].find('{') {
            let open = pos + rel_open;
            if let Some(rel_close) = resp[open + 1..].find("}\r\n") {
                let close = open + 1 + rel_close;
                if let Ok(len) = resp[open + 1..close].trim().parse::<usize>() {
                    let body_start = close + 3;
                    let body_end = (body_start + len).min(bytes.len());
                    let body = String::from_utf8_lossy(&bytes[body_start..body_end]).to_string();
                    if !body.trim().is_empty() {
                        msgs.push(body);
                    }
                    pos = body_end;
                    continue;
                }
            }
            pos = open + 1;
        } else {
            break;
        }
    }
    msgs
}

/// Encodes RFC 4616 SASL PLAIN auth payload (`\0user\0pass`) in standard Base64.
pub fn encode_sasl_plain(user: &str, pass: &str) -> String {
    let mut raw = Vec::with_capacity(user.len() + pass.len() + 2);
    raw.push(0);
    raw.extend_from_slice(user.as_bytes());
    raw.push(0);
    raw.extend_from_slice(pass.as_bytes());
    base64_encode(&raw)
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Connects to a real SMTPS (:465) server over pure-Rust TLS and sends a dot-stuffed RFC 5322 email.
#[allow(clippy::too_many_arguments)]
pub fn smtps_send_message(
    host: &str,
    port: u16,
    user: &str,
    pass: &str,
    from: &str,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<SmtpSendReport> {
    let stream = connect_tls(host, port, 8_000)?;
    let mut reader = BufReader::new(stream);
    let _banner = read_smtp_reply(&mut reader)?;

    smtp_cmd(&mut reader, "EHLO nexa-mail.local")?;
    let auth = encode_sasl_plain(user, pass);
    let auth_rep = smtp_cmd(&mut reader, &format!("AUTH PLAIN {auth}"))?;
    if !auth_rep.starts_with("235") {
        bail!("SMTPS AUTH PLAIN rejected: {}", auth_rep.trim());
    }
    smtp_cmd(&mut reader, &format!("MAIL FROM:<{from}>"))?;
    smtp_cmd(&mut reader, &format!("RCPT TO:<{to}>"))?;
    let data_rep = smtp_cmd(&mut reader, "DATA")?;
    if !data_rep.starts_with("354") {
        bail!("SMTPS DATA rejected: {}", data_rep.trim());
    }

    let envelope = crate::protocols::build_smtp_envelope(from, to, subject, body);
    // Extract DATA body after "DATA\r\n"
    let payload = envelope
        .split_once("DATA\r\n")
        .map(|(_, rest)| rest)
        .unwrap_or(&envelope);
    reader.get_mut().write_all(payload.as_bytes())?;
    reader.get_mut().flush()?;
    let final_reply = read_smtp_reply(&mut reader)?;
    let _ = smtp_cmd(&mut reader, "QUIT");

    Ok(SmtpSendReport {
        host: host.to_string(),
        port,
        from: from.to_string(),
        to: to.to_string(),
        server_reply: final_reply.trim().to_string(),
    })
}

fn smtp_cmd(reader: &mut BufReader<StreamOwned<ClientConnection, TcpStream>>, cmd: &str) -> Result<String> {
    write!(reader.get_mut(), "{cmd}\r\n")?;
    reader.get_mut().flush()?;
    read_smtp_reply(reader)
}

fn read_smtp_reply<R: BufRead>(reader: &mut R) -> Result<String> {
    let mut full = String::new();
    let mut line = String::new();
    for _ in 0..64 {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        full.push_str(&line);
        let bytes = line.as_bytes();
        if bytes.len() >= 4 && bytes[3] == b' ' {
            break;
        }
    }
    Ok(full)
}

/// Builds an RFC 4791 CalDAV `REPORT calendar-query` XML request body.
pub fn build_caldav_report_xml() -> &'static str {
    concat!(
        "<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n",
        "<C:calendar-query xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\">\n",
        "  <D:prop><D:getetag/><C:calendar-data/></D:prop>\n",
        "  <C:filter><C:comp-filter name=\"VCALENDAR\"><C:comp-filter name=\"VEVENT\"/></C:comp-filter></C:filter>\n",
        "</C:calendar-query>"
    )
}

/// Builds an RFC 6352 CardDAV `REPORT addressbook-query` XML request body.
pub fn build_carddav_report_xml() -> &'static str {
    concat!(
        "<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n",
        "<C:addressbook-query xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:carddav\">\n",
        "  <D:prop><D:getetag/><C:address-data/></D:prop>\n",
        "</C:addressbook-query>"
    )
}

/// Builds an RFC 8620 JMAP `Email/query` + `Email/get` JSON request payload.
pub fn build_jmap_inbox_request(account_id: &str, limit: usize) -> serde_json::Value {
    serde_json::json!({
        "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"],
        "methodCalls": [
            ["Email/query", { "accountId": account_id, "limit": limit, "sort": [{"property": "receivedAt", "isAscending": false}] }, "q1"],
            ["Email/get", { "accountId": account_id, "#ids": { "resultOf": "q1", "name": "Email/query", "path": "/ids" } }, "g1"]
        ]
    })
}

/// Connects to a real IMAPS (:993) server over pure-Rust TLS using RFC 7628 `AUTHENTICATE XOAUTH2`,
/// selects `folder`, and fetches up to `max_msgs` raw RFC 5322 messages.
pub fn imaps_fetch_recent_xoauth2(
    host: &str,
    port: u16,
    user_email: &str,
    access_token: &str,
    folder: &str,
    max_msgs: usize,
) -> Result<(TlsSyncReport, Vec<String>)> {
    let stream = connect_tls(host, port, 8_000)?;
    let mut reader = BufReader::new(stream);
    let mut banner = String::new();
    reader.read_line(&mut banner)?;
    let banner = banner.trim().to_string();

    let auth_cmd = crate::oauth_jmap::imap_authenticate_xoauth2_cmd("A001", user_email, access_token);
    reader.get_mut().write_all(auth_cmd.as_bytes())?;
    reader.get_mut().flush()?;
    let login_resp = read_until_tag(&mut reader, "A001")?;
    if !login_resp.contains("A001 OK") {
        bail!("IMAPS AUTHENTICATE XOAUTH2 rejected: {}", login_resp.trim());
    }

    write!(reader.get_mut(), "A002 SELECT \"{}\"\r\n", folder)?;
    reader.get_mut().flush()?;
    let sel_resp = read_until_tag(&mut reader, "A002")?;
    let summary = crate::protocols::parse_imap_select_response(&sel_resp);

    let mut raw_messages = Vec::new();
    if summary.exists > 0 && max_msgs > 0 {
        let start = summary.exists.saturating_sub(max_msgs as u32).saturating_add(1);
        let end = summary.exists;
        write!(reader.get_mut(), "A003 FETCH {start}:{end} (BODY.PEEK[])\r\n")?;
        reader.get_mut().flush()?;
        let fetch_raw = read_until_tag(&mut reader, "A003")?;
        raw_messages = extract_imap_fetch_literals(&fetch_raw);
    }

    let _ = write!(reader.get_mut(), "A004 LOGOUT\r\n");
    let _ = reader.get_mut().flush();

    Ok((
        TlsSyncReport {
            host: host.to_string(),
            port,
            folder: folder.to_string(),
            fetched_messages: raw_messages.len(),
            banner,
        },
        raw_messages,
    ))
}

/// Connects to a real SMTPS (:465) server over pure-Rust TLS using RFC 7628 `AUTH XOAUTH2`.
#[allow(clippy::too_many_arguments)]
pub fn smtps_send_message_xoauth2(
    host: &str,
    port: u16,
    user_email: &str,
    access_token: &str,
    from: &str,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<SmtpSendReport> {
    let stream = connect_tls(host, port, 8_000)?;
    let mut reader = BufReader::new(stream);
    let _banner = read_smtp_reply(&mut reader)?;

    smtp_cmd(&mut reader, "EHLO nexa-mail.local")?;
    let auth_line = crate::oauth_jmap::smtp_auth_xoauth2_cmd(user_email, access_token);
    let auth_rep = smtp_cmd(&mut reader, auth_line.trim_end_matches("\r\n"))?;
    if !auth_rep.starts_with("235") {
        bail!("SMTPS AUTH XOAUTH2 rejected: {}", auth_rep.trim());
    }
    smtp_cmd(&mut reader, &format!("MAIL FROM:<{from}>"))?;
    smtp_cmd(&mut reader, &format!("RCPT TO:<{to}>"))?;
    let data_rep = smtp_cmd(&mut reader, "DATA")?;
    if !data_rep.starts_with("354") {
        bail!("SMTPS DATA rejected: {}", data_rep.trim());
    }
    let envelope = crate::protocols::build_smtp_envelope(from, to, subject, body);
    let payload = envelope
        .split_once("DATA\r\n")
        .map(|(_, rest)| rest)
        .unwrap_or(&envelope);
    reader.get_mut().write_all(payload.as_bytes())?;
    reader.get_mut().flush()?;
    let final_reply = read_smtp_reply(&mut reader)?;
    let _ = smtp_cmd(&mut reader, "QUIT");

    Ok(SmtpSendReport {
        host: host.to_string(),
        port,
        from: from.to_string(),
        to: to.to_string(),
        server_reply: final_reply.trim().to_string(),
    })
}

/// Executes an HTTP/1.1 POST over pure-Rust `rustls` TLS and returns `(status_code, body)`.
pub fn https_post_tls(
    host: &str,
    port: u16,
    path: &str,
    content_type: &str,
    authorization: Option<&str>,
    body: &str,
) -> Result<(u16, String)> {
    use std::io::Read;
    let mut stream = connect_tls(host, port, 10_000)?;
    let auth_hdr = authorization
        .map(|a| format!("Authorization: {a}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: nexa-mail/0.3\r\nContent-Type: {content_type}\r\n{auth_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes())?;
    stream.flush()?;
    let mut raw = String::new();
    let _ = stream.read_to_string(&mut raw);
    let (headers, resp_body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = headers
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    Ok((status, resp_body.to_string()))
}

/// Executes a real RFC 8621 JMAP incremental sync POST over pure-Rust TLS.
pub fn jmap_incremental_sync_tls(
    host: &str,
    port: u16,
    path: &str,
    bearer_token: &str,
    account_id: &str,
    since_state: &str,
    max_changes: u32,
) -> Result<serde_json::Value> {
    let payload = crate::oauth_jmap::build_jmap_incremental_sync_request(
        account_id,
        since_state,
        since_state,
        max_changes,
    );
    let body = serde_json::to_string(&payload)?;
    let (status, resp_body) = https_post_tls(
        host,
        port,
        path,
        "application/json",
        Some(&format!("Bearer {bearer_token}")),
        &body,
    )?;
    if !(200..300).contains(&status) {
        bail!("JMAP sync HTTP {status}: {}", resp_body.chars().take(240).collect::<String>());
    }
    let parsed: serde_json::Value =
        serde_json::from_str(&resp_body).context("invalid JSON response from JMAP server")?;
    Ok(parsed)
}

fn parse_https_host_path(url: &str) -> Result<(String, u16, String)> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| anyhow::anyhow!("OAuth2 token endpoint must use https://"))?;
    let (host_port, path_part) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(443)),
        None => (host_port.to_string(), 443),
    };
    Ok((host, port, format!("/{path_part}")))
}

/// Exchanges a PKCE authorization code for an [`crate::oauth_jmap::OAuth2TokenBundle`] over real `rustls` TLS.
pub fn exchange_oauth2_code_tls(
    preset: &crate::oauth_jmap::OAuth2ProviderPreset,
    client_id: &str,
    code: &str,
    redirect_port: u16,
    code_verifier: &str,
) -> Result<crate::oauth_jmap::OAuth2TokenBundle> {
    let (host, port, path) = parse_https_host_path(&preset.token_endpoint)?;
    let form = crate::oauth_jmap::build_token_exchange_form(client_id, code, redirect_port, code_verifier);
    let (status, resp_body) = https_post_tls(
        &host,
        port,
        &path,
        "application/x-www-form-urlencoded",
        None,
        &form,
    )?;
    if !(200..300).contains(&status) {
        bail!("OAuth2 token exchange HTTP {status}: {}", resp_body.chars().take(240).collect::<String>());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    crate::oauth_jmap::parse_token_response_json(&preset.provider_id, &resp_body, now)
}

/// Refreshes an expired OAuth2 access token using a stored `refresh_token` over real `rustls` TLS.
pub fn refresh_oauth2_token_tls(
    preset: &crate::oauth_jmap::OAuth2ProviderPreset,
    client_id: &str,
    refresh_token: &str,
) -> Result<crate::oauth_jmap::OAuth2TokenBundle> {
    let (host, port, path) = parse_https_host_path(&preset.token_endpoint)?;
    let form = crate::oauth_jmap::build_token_refresh_form(client_id, refresh_token);
    let (status, resp_body) = https_post_tls(
        &host,
        port,
        &path,
        "application/x-www-form-urlencoded",
        None,
        &form,
    )?;
    if !(200..300).contains(&status) {
        bail!("OAuth2 token refresh HTTP {status}: {}", resp_body.chars().take(240).collect::<String>());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut bundle = crate::oauth_jmap::parse_token_response_json(&preset.provider_id, &resp_body, now)?;
    if bundle.refresh_token.is_none() {
        bundle.refresh_token = Some(refresh_token.to_string());
    }
    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_sasl_plain_extracts_imap_literals_and_builds_dav_jmap_requests() {
        let auth = encode_sasl_plain("alice", "secret");
        assert_eq!(auth, "AGFsaWNlAHNlY3JldA==");

        let raw_fetch = "* 1 FETCH (BODY[] {37}\r\nFrom: a@b.io\r\nSubject: Hi\r\n\r\nHello!\r\n)\r\nA003 OK FETCH completed\r\n";
        let msgs = extract_imap_fetch_literals(raw_fetch);
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].contains("Subject: Hi"));

        assert!(build_caldav_report_xml().contains("calendar-query"));
        assert!(build_carddav_report_xml().contains("addressbook-query"));
        let jmap = build_jmap_inbox_request("acct-1", 50);
        assert_eq!(jmap["using"][1], "urn:ietf:params:jmap:mail");
    }
}
