//! Standard mail/calendar/contact wire protocol helpers:
//! - IMAP4rev1 command framing, `* N EXISTS` parser & live TCP banner probe
//! - SMTP RFC 5321 envelope builder & live TCP banner probe
//! - iCalendar (RFC 5545 `.ics`) VEVENT parser
//! - vCard (RFC 6350 `.vcf`) contact parser

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub uid: String,
    pub summary: String,
    pub dtstart: String,
    pub dtend: String,
    pub location: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactCard {
    pub full_name: String,
    pub email: String,
    pub org: String,
    pub phone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImapSelectSummary {
    pub exists: u32,
    pub recent: u32,
    pub uid_validity: Option<u32>,
}

fn sanitize_single_line(s: &str) -> String {
    s.chars().filter(|&c| c != '\r' && c != '\n').collect()
}

fn escape_imap_quoted(s: &str) -> String {
    sanitize_single_line(s)
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

pub fn build_imap_login_sequence(tag_prefix: &str, user: &str, folder: &str) -> Vec<String> {
    let tag = sanitize_single_line(tag_prefix);
    vec![
        format!("{tag}1 CAPABILITY\r\n"),
        format!("{tag}2 LOGIN \"{}\" \"<redacted>\"\r\n", escape_imap_quoted(user)),
        format!("{tag}3 SELECT \"{}\"\r\n", escape_imap_quoted(folder)),
        format!("{tag}4 UID FETCH 1:* (FLAGS ENVELOPE RFC822.SIZE)\r\n"),
    ]
}

pub fn parse_imap_select_response(resp: &str) -> ImapSelectSummary {
    let mut exists = 0u32;
    let mut recent = 0u32;
    let mut uid_validity = None;
    for line in resp.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 3 && parts[0] == "*" {
            if parts[2].eq_ignore_ascii_case("EXISTS") {
                if let Ok(n) = parts[1].parse::<u32>() {
                    exists = n;
                }
            } else if parts[2].eq_ignore_ascii_case("RECENT") {
                if let Ok(n) = parts[1].parse::<u32>() {
                    recent = n;
                }
            }
        }
        if let Some(pos) = line.find("UIDVALIDITY ") {
            let tail = &line[pos + 12..];
            let num: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(v) = num.parse::<u32>() {
                uid_validity = Some(v);
            }
        }
    }
    ImapSelectSummary {
        exists,
        recent,
        uid_validity,
    }
}

pub fn build_smtp_envelope(from: &str, to: &str, subject: &str, body: &str) -> String {
    let from = sanitize_single_line(from);
    let to = sanitize_single_line(to);
    let subject = sanitize_single_line(subject);
    let stuffed_body: String = body
        .lines()
        .map(|l| if l.starts_with('.') { format!(".{l}") } else { l.to_string() })
        .collect::<Vec<_>>()
        .join("\r\n");
    format!(
        "EHLO nexa-mail.local\r\n\
         MAIL FROM:<{from}>\r\n\
         RCPT TO:<{to}>\r\n\
         DATA\r\n\
         From: <{from}>\r\n\
         To: <{to}>\r\n\
         Subject: {subject}\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         {stuffed_body}\r\n\
         .\r\n\
         QUIT\r\n"
    )
}

pub fn probe_tcp_banner(endpoint: &str, quit_cmd: &str, timeout_ms: u64) -> anyhow::Result<String> {
    let addr = endpoint
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| anyhow::anyhow!("unable to resolve `{endpoint}`"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms))?;
    stream.set_read_timeout(Some(Duration::from_millis(timeout_ms)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut banner = String::new();
    reader.read_line(&mut banner)?;
    let _ = stream.write_all(quit_cmd.as_bytes());
    Ok(banner.trim().to_string())
}

pub fn parse_ics(ics: &str) -> Vec<CalendarEvent> {
    let mut events = Vec::new();
    let mut in_ev = false;
    let mut cur = CalendarEvent {
        uid: String::new(),
        summary: String::new(),
        dtstart: String::new(),
        dtend: String::new(),
        location: String::new(),
    };
    for raw in ics.lines() {
        let line = raw.trim();
        if line.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_ev = true;
            cur = CalendarEvent {
                uid: String::new(),
                summary: String::new(),
                dtstart: String::new(),
                dtend: String::new(),
                location: String::new(),
            };
        } else if line.eq_ignore_ascii_case("END:VEVENT") && in_ev {
            in_ev = false;
            if !cur.summary.is_empty() {
                events.push(cur.clone());
            }
        } else if in_ev {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.split(';').next().unwrap_or("").to_ascii_uppercase();
                match key.as_str() {
                    "UID" => cur.uid = v.trim().into(),
                    "SUMMARY" => cur.summary = v.trim().into(),
                    "DTSTART" => cur.dtstart = v.trim().into(),
                    "DTEND" => cur.dtend = v.trim().into(),
                    "LOCATION" => cur.location = v.trim().into(),
                    _ => {}
                }
            }
        }
    }
    events
}

pub fn parse_vcf(vcf: &str) -> Vec<ContactCard> {
    let mut cards = Vec::new();
    let mut in_card = false;
    let mut cur = ContactCard {
        full_name: String::new(),
        email: String::new(),
        org: String::new(),
        phone: String::new(),
    };
    for raw in vcf.lines() {
        let line = raw.trim();
        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            in_card = true;
            cur = ContactCard {
                full_name: String::new(),
                email: String::new(),
                org: String::new(),
                phone: String::new(),
            };
        } else if line.eq_ignore_ascii_case("END:VCARD") && in_card {
            in_card = false;
            if !cur.full_name.is_empty() || !cur.email.is_empty() {
                cards.push(cur.clone());
            }
        } else if in_card {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.split(';').next().unwrap_or("").to_ascii_uppercase();
                match key.as_str() {
                    "FN" => cur.full_name = v.trim().into(),
                    "EMAIL" => cur.email = v.trim().into(),
                    "ORG" => cur.org = v.trim().into(),
                    "TEL" => cur.phone = v.trim().into(),
                    _ => {}
                }
            }
        }
    }
    cards
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_imap_select_ics_events_and_vcf_contacts() {
        let imap = "* 860 EXISTS\r\n* 3 RECENT\r\n* OK [UIDVALIDITY 17000012] UIDs valid\r\nA3 OK SELECT completed\r\n";
        let sum = parse_imap_select_response(imap);
        assert_eq!(sum.exists, 860);
        assert_eq!(sum.recent, 3);
        assert_eq!(sum.uid_validity, Some(17000012));

        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:ev-1\nSUMMARY:Firmware Tape-Out Review\nDTSTART:20261214T093000Z\nDTEND:20261214T103000Z\nLOCATION:Lab-B\nEND:VEVENT\nEND:VCALENDAR";
        let evs = parse_ics(ics);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].summary, "Firmware Tape-Out Review");

        let vcf = "BEGIN:VCARD\nVERSION:3.0\nFN:Linus Torvalds\nEMAIL;TYPE=WORK:torvalds@kernel.org\nORG:Linux Foundation\nTEL:+1-555-0100\nEND:VCARD";
        let cards = parse_vcf(vcf);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].email, "torvalds@kernel.org");

        let smtp = build_smtp_envelope("a@nexa.dev", "b@nexa.dev", "Hi", ".leading dot line");
        assert!(smtp.contains("..leading dot line\r\n.\r\nQUIT\r\n"));
    }
}
