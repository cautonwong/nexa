//! Pure-Rust RFC 5322 & MIME (multipart, Quoted-Printable, Base64) email parser.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailAttachment {
    pub filename: String,
    pub content_type: String,
    pub size_bytes: usize,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedEmail {
    pub message_id: String,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub date: String,
    pub content_type: String,
    pub text_body: String,
    pub html_body: Option<String>,
    pub attachments: Vec<MailAttachment>,
    pub headers: BTreeMap<String, String>,
}

pub fn parse_eml(raw: &str) -> ParsedEmail {
    let normalized = raw.replace("\r\n", "\n");
    let (header_block, body_block) = normalized
        .split_once("\n\n")
        .unwrap_or((normalized.as_str(), ""));

    let headers = parse_headers(header_block);
    let content_type = headers
        .get("content-type")
        .cloned()
        .unwrap_or_else(|| "text/plain; charset=utf-8".into());
    let cte = headers
        .get("content-transfer-encoding")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let mut text_body = String::new();
    let mut html_body: Option<String> = None;
    let mut attachments = Vec::new();

    if let Some(boundary) = extract_param(&content_type, "boundary") {
        parse_multipart_parts(
            body_block,
            &boundary,
            0,
            &mut text_body,
            &mut html_body,
            &mut attachments,
        );
    } else {
        let bytes = decode_transfer_encoding(body_block, &cte);
        let decoded = String::from_utf8_lossy(&bytes).into_owned();
        if content_type.to_ascii_lowercase().starts_with("text/html") {
            html_body = Some(decoded);
        } else {
            text_body = decoded;
        }
    }

    ParsedEmail {
        message_id: headers
            .get("message-id")
            .cloned()
            .unwrap_or_else(|| "<local@nexa.mail>".into()),
        from: headers.get("from").cloned().unwrap_or_default(),
        to: headers.get("to").cloned().unwrap_or_default(),
        subject: headers
            .get("subject")
            .cloned()
            .unwrap_or_else(|| "(No Subject)".into()),
        date: headers.get("date").cloned().unwrap_or_default(),
        content_type,
        text_body,
        html_body,
        attachments,
        headers,
    }
}

const MAX_MULTIPART_DEPTH: usize = 8;

fn parse_multipart_parts(
    body_block: &str,
    boundary: &str,
    depth: usize,
    text_body: &mut String,
    html_body: &mut Option<String>,
    attachments: &mut Vec<MailAttachment>,
) {
    if depth >= MAX_MULTIPART_DEPTH {
        return;
    }
    let delimiter = format!("--{boundary}");
    for part in body_block.split(&delimiter).skip(1) {
        let trimmed = part.trim_start_matches('\n');
        if trimmed.starts_with("--") || trimmed.trim().is_empty() {
            continue;
        }
        let (p_hdr_raw, p_body_raw) = trimmed.split_once("\n\n").unwrap_or(("", trimmed));
        let p_hdr = parse_headers(p_hdr_raw);
        let p_ct = p_hdr
            .get("content-type")
            .cloned()
            .unwrap_or_else(|| "text/plain".into());
        let p_ct_low = p_ct.to_ascii_lowercase();

        if p_ct_low.starts_with("multipart/") {
            if let Some(sub_boundary) = extract_param(&p_ct, "boundary") {
                parse_multipart_parts(
                    p_body_raw,
                    &sub_boundary,
                    depth + 1,
                    text_body,
                    html_body,
                    attachments,
                );
                continue;
            }
        }

        let p_cte = p_hdr
            .get("content-transfer-encoding")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let p_disp = p_hdr
            .get("content-disposition")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        let decoded_bytes = decode_transfer_encoding(p_body_raw.trim_end_matches('\n'), &p_cte);
        let filename = p_hdr
            .get("content-disposition")
            .and_then(|d| extract_param(d, "filename"))
            .or_else(|| extract_param(&p_ct, "name"));

        if p_disp.contains("attachment") || filename.is_some() {
            let mut h = Sha256::new();
            h.update(&decoded_bytes);
            let digest = format!("{:x}", h.finalize());
            attachments.push(MailAttachment {
                filename: filename.unwrap_or_else(|| "attachment.bin".into()),
                content_type: p_ct
                    .split(';')
                    .next()
                    .unwrap_or("application/octet-stream")
                    .trim()
                    .into(),
                size_bytes: decoded_bytes.len(),
                sha256: digest,
            });
        } else if p_ct_low.starts_with("text/html") {
            if html_body.is_none() {
                *html_body = Some(String::from_utf8_lossy(&decoded_bytes).into_owned());
            }
        } else if p_ct_low.starts_with("text/plain") && text_body.is_empty() {
            *text_body = String::from_utf8_lossy(&decoded_bytes).into_owned();
        }
    }
}

fn parse_headers(block: &str) -> BTreeMap<String, String> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    let mut last_key: Option<String> = None;
    for line in block.lines() {
        if (line.starts_with(' ') || line.starts_with('\t')) && last_key.is_some() {
            if let Some(ref k) = last_key {
                if let Some(v) = map.get_mut(k) {
                    v.push(' ');
                    v.push_str(line.trim());
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            map.insert(key.clone(), val);
            last_key = Some(key);
        }
    }
    map
}

fn extract_param(header: &str, param_name: &str) -> Option<String> {
    let needle = format!("{}=", param_name.to_ascii_lowercase());
    for part in header.split(';').skip(1) {
        let p = part.trim();
        let low = p.to_ascii_lowercase();
        if low.starts_with(&needle) {
            let val = &p[needle.len()..];
            return Some(val.trim().trim_matches('"').to_string());
        }
    }
    None
}

pub fn decode_transfer_encoding(input: &str, encoding: &str) -> Vec<u8> {
    match encoding.trim() {
        "quoted-printable" => decode_quoted_printable(input),
        "base64" => decode_base64(input),
        _ => input.as_bytes().to_vec(),
    }
}

pub fn decode_quoted_printable(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < bytes.len() {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn decode_base64(input: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multipart_mime_with_quoted_printable_html_and_base64_attachment() {
        let raw = concat!(
            "From: Alice <alice@corp.io>\r\n",
            "To: Bob <bob@nexa.dev>\r\n",
            "Subject: Quarterly Firmware Release\r\n",
            "Message-ID: <msg-001@corp.io>\r\n",
            "Content-Type: multipart/mixed; boundary=\"NEXA_BOUND\"\r\n",
            "\r\n",
            "--NEXA_BOUND\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "Content-Transfer-Encoding: quoted-printable\r\n",
            "\r\n",
            "Hello=20World!=\r\n NextLine\r\n",
            "--NEXA_BOUND\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<h1>Release v1.0</h1><p>Ready.</p>\r\n",
            "--NEXA_BOUND\r\n",
            "Content-Type: application/octet-stream; name=\"checksum.txt\"\r\n",
            "Content-Disposition: attachment; filename=\"checksum.txt\"\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "bmV4YS1tYWls\r\n",
            "--NEXA_BOUND--\r\n"
        );
        let parsed = parse_eml(raw);
        assert_eq!(parsed.subject, "Quarterly Firmware Release");
        assert_eq!(parsed.text_body, "Hello World! NextLine");
        assert_eq!(parsed.html_body.as_deref(), Some("<h1>Release v1.0</h1><p>Ready.</p>"));
        assert_eq!(parsed.attachments.len(), 1);
        assert_eq!(parsed.attachments[0].filename, "checksum.txt");
        assert_eq!(parsed.attachments[0].size_bytes, 9);
    }

    #[test]
    fn parses_nested_multipart_mixed_wrapping_multipart_alternative() {
        let raw = concat!(
            "From: Alice <alice@corp.io>\r\n",
            "To: Bob <bob@nexa.dev>\r\n",
            "Subject: Nested MIME\r\n",
            "Message-ID: <nested-001@corp.io>\r\n",
            "Content-Type: multipart/mixed; boundary=\"OUTER\"\r\n",
            "\r\n",
            "--OUTER\r\n",
            "Content-Type: multipart/alternative; boundary=\"INNER\"\r\n",
            "\r\n",
            "--INNER\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "Plain fallback body\r\n",
            "--INNER\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<p>Rich HTML body</p>\r\n",
            "--INNER--\r\n",
            "--OUTER\r\n",
            "Content-Type: application/pdf; name=\"spec.pdf\"\r\n",
            "Content-Disposition: attachment; filename=\"spec.pdf\"\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "JVBERi0xLjQ=\r\n",
            "--OUTER--\r\n"
        );
        let parsed = parse_eml(raw);
        assert_eq!(parsed.text_body, "Plain fallback body");
        assert_eq!(parsed.html_body.as_deref(), Some("<p>Rich HTML body</p>"));
        assert_eq!(parsed.attachments.len(), 1);
        assert_eq!(parsed.attachments[0].filename, "spec.pdf");
    }
}
