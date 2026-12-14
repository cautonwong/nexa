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

/// Opens a timeout-bounded TLS stream to `host:port` using the cached OS root certificate store.
pub fn connect_tls_stream(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<StreamOwned<ClientConnection, TcpStream>> {
    let addr_str = format!("{host}:{port}");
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

    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\nUser-Agent: nexa-platform/18.0\r\n"
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!("Content-Length: {}\r\n\r\n{b}", b.len()));
    } else {
        req.push_str("\r\n");
    }

    let mut raw_resp = Vec::new();
    if is_https {
        let mut tls = connect_tls_stream(&host, port, timeout)?;
        tls.write_all(req.as_bytes())?;
        tls.flush()?;
        let _ = tls.read_to_end(&mut raw_resp);
    } else {
        let addr_str = format!("{host}:{port}");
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

/// Decodes HTTP/1.1 `Transfer-Encoding: chunked` payloads at the byte level so multi-byte
/// UTF-8 characters split across chunk boundaries never panic.
pub fn decode_chunked_bytes(input: &[u8]) -> String {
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
    if out.is_empty() {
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
