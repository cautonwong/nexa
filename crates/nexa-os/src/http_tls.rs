//! Shared HTTP/1.1 + TLS (`rustls`) client with process-wide cached OS root certificates
//! and UTF-8-safe `Transfer-Encoding: chunked` decoding.
//!
//! Replaces duplicated hand-rolled TLS/HTTP clients across `nexa-how-why`, `nexa-desk`,
//! and `nexa-mail` so root certificates are loaded once per process (`OnceLock`) and
//! chunked-transfer fixes apply everywhere.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

/// Maximum HTTP response size accepted by `http_request` (16 MiB).
pub const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Returns a process-wide cached `rustls::ClientConfig` populated with OS native root certificates.
pub fn shared_tls_client_config() -> Arc<ClientConfig> {
    static TLS_CFG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    Arc::clone(TLS_CFG.get_or_init(|| {
        let mut roots = RootCertStore::empty();
        for cert in rustls_native_certs::load_native_certs().certs {
            let _ = roots.add(cert);
        }
        Arc::new(
            ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    }))
}

fn format_socket_addr(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn reject_crlf(label: &str, value: &str) -> Result<()> {
    if value.contains('\r') || value.contains('\n') {
        return Err(anyhow!("invalid CRLF character in HTTP {label}"));
    }
    Ok(())
}

fn parse_host_port(host_port: &str, default_port: u16) -> Result<(String, u16)> {
    if let Some(rest) = host_port.strip_prefix('[') {
        let (ipv6, after) = rest
            .split_once(']')
            .ok_or_else(|| anyhow!("unclosed IPv6 bracket in host `{host_port}`"))?;
        if ipv6.is_empty() {
            return Err(anyhow!("empty IPv6 host in `{host_port}`"));
        }
        let port = if after.is_empty() {
            default_port
        } else if let Some(p) = after.strip_prefix(':') {
            p.parse::<u16>()
                .map_err(|_| anyhow!("invalid port `{p}` in `{host_port}`"))?
        } else {
            return Err(anyhow!("invalid IPv6 host/port `{host_port}`"));
        };
        return Ok((ipv6.to_string(), port));
    }
    if host_port.is_empty() {
        return Err(anyhow!("empty host in URL"));
    }
    match host_port.rsplit_once(':') {
        Some((h, p)) => {
            let port = p
                .parse::<u16>()
                .map_err(|_| anyhow!("invalid port `{p}` in `{host_port}`"))?;
            Ok((h.to_string(), port))
        }
        None => Ok((host_port.to_string(), default_port)),
    }
}

fn read_response_bounded<R: Read>(reader: &mut R) -> Result<Vec<u8>> {
    let mut raw_resp = Vec::new();
    let cap = (MAX_HTTP_BODY_BYTES as u64).saturating_add(1);
    match reader.take(cap).read_to_end(&mut raw_resp) {
        Ok(_) => {}
        Err(e)
            if e.kind() == std::io::ErrorKind::UnexpectedEof
                && raw_resp.windows(4).any(|w| w == b"\r\n\r\n") => {}
        Err(e) => return Err(e).context("HTTP response read failed"),
    }
    if raw_resp.len() > MAX_HTTP_BODY_BYTES {
        return Err(anyhow!(
            "HTTP response exceeds maximum allowed size of {MAX_HTTP_BODY_BYTES} bytes"
        ));
    }
    Ok(raw_resp)
}

/// Opens a timeout-bounded TLS stream to `host:port` using the cached OS root certificate store.
pub fn connect_tls_stream(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<StreamOwned<ClientConnection, TcpStream>> {
    let addr_str = format_socket_addr(host, port);
    let addr = addr_str
        .to_socket_addrs()
        .with_context(|| format!("DNS resolution failed for {addr_str}"))?
        .next()
        .ok_or_else(|| anyhow!("no socket address resolved for {addr_str}"))?;
    let tcp = TcpStream::connect_timeout(&addr, timeout)
        .with_context(|| format!("TCP connect failed for {addr_str}"))?;
    let _ = tcp.set_read_timeout(Some(timeout));
    let _ = tcp.set_write_timeout(Some(timeout));
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|_| anyhow!("invalid TLS server name `{host}`"))?;
    let conn = ClientConnection::new(shared_tls_client_config(), server_name)
        .context("rustls client connection init failed")?;
    Ok(StreamOwned::new(conn, tcp))
}

/// Executes an HTTP/1.1 request over `http://` or `https://`, returning `(status_code, body)`.
/// Automatically decodes `Transfer-Encoding: chunked` responses at the byte level.
pub fn http_request(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: Option<&str>,
    timeout: Duration,
) -> Result<(u16, String)> {
    reject_crlf("method", method)?;
    reject_crlf("URL", url)?;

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
    let (host, port) = parse_host_port(host_port, default_port)?;

    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\nUser-Agent: nexa-platform/18.0\r\n"
    );
    for (k, v) in headers {
        reject_crlf("header name", k)?;
        reject_crlf("header value", v)?;
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!("Content-Length: {}\r\n\r\n{b}", b.len()));
    } else {
        req.push_str("\r\n");
    }

    let raw_resp = if is_https {
        let mut tls = connect_tls_stream(&host, port, timeout)?;
        tls.write_all(req.as_bytes())?;
        tls.flush()?;
        read_response_bounded(&mut tls)?
    } else {
        let addr_str = format_socket_addr(&host, port);
        let addr = addr_str
            .to_socket_addrs()
            .with_context(|| format!("DNS resolution failed for {addr_str}"))?
            .next()
            .ok_or_else(|| anyhow!("no socket address resolved for {addr_str}"))?;
        let mut tcp = TcpStream::connect_timeout(&addr, timeout)
            .with_context(|| format!("TCP connect failed for {addr_str}"))?;
        let _ = tcp.set_read_timeout(Some(timeout));
        let _ = tcp.set_write_timeout(Some(timeout));
        tcp.write_all(req.as_bytes())?;
        tcp.flush()?;
        read_response_bounded(&mut tcp)?
    };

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

/// Decodes HTTP/1.1 `Transfer-Encoding: chunked` payloads at the byte level so multi-byte
/// UTF-8 characters split across chunk boundaries never panic.
pub fn decode_chunked_bytes(input: &[u8]) -> String {
    let mut out = Vec::with_capacity(input.len());
    let mut pos = 0usize;
    let mut saw_terminal_zero = false;
    while pos < input.len() {
        let Some(rel_crlf) = input[pos..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_str = String::from_utf8_lossy(&input[pos..pos + rel_crlf]);
        let size_hex = size_str.split(';').next().unwrap_or("").trim();
        let Ok(len) = usize::from_str_radix(size_hex, 16) else {
            return String::from_utf8_lossy(input).to_string();
        };
        pos = pos.saturating_add(rel_crlf).saturating_add(2);
        if len == 0 {
            saw_terminal_zero = true;
            break;
        }
        let end = pos.saturating_add(len).min(input.len());
        out.extend_from_slice(&input[pos..end]);
        pos = end;
        if input.get(pos..pos.saturating_add(2)) == Some(b"\r\n") {
            pos = pos.saturating_add(2);
        }
    }
    if out.is_empty() && !saw_terminal_zero {
        String::from_utf8_lossy(input).to_string()
    } else {
        String::from_utf8_lossy(&out).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn chunked_decoder_handles_split_utf8_chinese_bytes() {
        let raw = "你好，Nexa共享TLS客户端".as_bytes();
        let mut wire = Vec::new();
        wire.extend_from_slice(format!("{:x}\r\n", 1).as_bytes());
        wire.extend_from_slice(&raw[..1]);
        wire.extend_from_slice(b"\r\n");
        wire.extend_from_slice(format!("{:x}\r\n", raw.len() - 1).as_bytes());
        wire.extend_from_slice(&raw[1..]);
        wire.extend_from_slice(b"\r\n0\r\n\r\n");
        assert_eq!(decode_chunked_bytes(&wire), "你好，Nexa共享TLS客户端");
    }

    #[test]
    fn chunked_decoder_handles_valid_empty_response() {
        assert_eq!(decode_chunked_bytes(b"0\r\n\r\n"), "");
    }

    #[test]
    fn http_request_rejects_crlf_injection() {
        assert!(http_request(
            "GET\r\nInjected: 1",
            "http://127.0.0.1:80/ping",
            &[],
            None,
            Duration::from_secs(1),
        )
        .is_err());
        assert!(http_request(
            "GET",
            "http://127.0.0.1:80/ping\r\nX-Evil: 1",
            &[],
            None,
            Duration::from_secs(1),
        )
        .is_err());
        assert!(http_request(
            "GET",
            "http://127.0.0.1:80/ping",
            &[("X-Test", "ok\r\nEvil: yes".into())],
            None,
            Duration::from_secs(1),
        )
        .is_err());
    }

    #[test]
    fn parse_host_port_handles_bracketed_ipv6() {
        assert_eq!(
            parse_host_port("[::1]:8080", 80).unwrap(),
            ("::1".to_string(), 8080)
        );
        assert_eq!(
            parse_host_port("[::1]", 80).unwrap(),
            ("::1".to_string(), 80)
        );
        assert_eq!(format_socket_addr("::1", 8080), "[::1]:8080");
    }

    #[test]
    fn http_request_roundtrips_chunked_loopback_response() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("addr");
        let handle = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
            );
        });
        let (code, body) = http_request(
            "GET",
            &format!("http://{addr}/ping"),
            &[],
            None,
            Duration::from_secs(3),
        )
        .expect("http_request");
        handle.join().expect("join");
        assert_eq!(code, 200);
        assert_eq!(body, "hello");
    }
}
