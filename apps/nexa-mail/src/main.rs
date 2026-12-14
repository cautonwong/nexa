//! Nexa Mail — Ultra-Low-RAM Native GPUI Mail, Calendar & Contacts Client.
//!
//! Zero WebView, zero JS email execution, default remote tracking-pixel blocking,
//! multi-account color tagging, local-first SQLite WAL+FTS5 (1 MiB cache cap),
//! tray memory trimming (`PRAGMA shrink_memory`), and MCP 2026-07-28 stdio server.

use nexa_mail::{html_render, mime, protocols, store};

use anyhow::Context;
use nexa_sdk::NexaAppBuilder;
use nexa_sdk::core::{AppArchetype, InspectorCardData};
use nexa_sdk::mcp::{McpServerResource, StdioMcpServer};
use nexa_sdk::view_model::{LiveActionSpec, LiveDataRow, LiveShellData};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use store::{MailAccount, MailStore};

fn seed_default_workspace(store: &MailStore) -> anyhow::Result<()> {
    let accounts = [
        MailAccount {
            id: "work".into(),
            label: "Work · Engineering".into(),
            email: "lead@nexa-systems.io".into(),
            color_hex: "#2563EB".into(),
            imap_host: "imap.gmail.com:993".into(),
            smtp_host: "smtp.gmail.com:465".into(),
        },
        MailAccount {
            id: "personal".into(),
            label: "Personal · Fastmail".into(),
            email: "me@fastmail.com".into(),
            color_hex: "#10B981".into(),
            imap_host: "imap.fastmail.com:993".into(),
            smtp_host: "smtp.fastmail.com:465".into(),
        },
        MailAccount {
            id: "alerts".into(),
            label: "Infra · Alerts".into(),
            email: "ops@outlook.com".into(),
            color_hex: "#F59E0B".into(),
            imap_host: "outlook.office365.com:993".into(),
            smtp_host: "smtp.office365.com:587".into(),
        },
    ];
    for a in &accounts {
        store.upsert_account(a)?;
    }

    let sample_emls = [
        (
            "work",
            "INBOX",
            concat!(
                "From: Release Bot <release@github.com>\r\n",
                "To: lead@nexa-systems.io\r\n",
                "Subject: [nexa] Three-OS Native GPUI CI Green\r\n",
                "Date: Sun, 13 Dec 2026 17:10:00 +0000\r\n",
                "Message-ID: <nexa-ci-1@github.com>\r\n",
                "Content-Type: text/html; charset=utf-8\r\n\r\n",
                "<h2>Release Build Verified</h2><p>Windows, macOS and Linux artifacts passed SHA-256 verification.</p>",
                "<img src=\"https://track.notify.io/open/pixel.gif\" width=\"1\" height=\"1\" />",
                "<script>console.log('blocked')</script>"
            ),
        ),
        (
            "personal",
            "INBOX",
            concat!(
                "From: Newsletter <digest@rustweekly.org>\r\n",
                "To: me@fastmail.com\r\n",
                "Subject: Rust Native Desktop Memory Benchmarks\r\n",
                "Date: Sun, 13 Dec 2026 14:20:00 +0000\r\n",
                "Message-ID: <rust-weekly-2@rustweekly.org>\r\n",
                "Content-Type: text/html; charset=utf-8\r\n\r\n",
                "<p>Zero-WebView HTML rendering cuts idle RAM by 12x compared to browser-shell clients.</p>",
                "<img src=\"https://cdn.rustweekly.org/beacon.png?utm_source=mail\" width=\"1\" height=\"1\" />"
            ),
        ),
        (
            "alerts",
            "INBOX",
            concat!(
                "From: Substation SCADA <scada@grid.local>\r\n",
                "To: ops@outlook.com\r\n",
                "Subject: DL/T645 Feeder #04 Voltage Normal (220.4V)\r\n",
                "Date: Sun, 13 Dec 2026 12:00:00 +0000\r\n",
                "Message-ID: <scada-3@grid.local>\r\n",
                "Content-Type: text/plain; charset=utf-8\r\n\r\n",
                "Feeder #04 steady at 220.4V RMS, 50.00Hz. Zero CRC errors over last 24h."
            ),
        ),
    ];
    for (acc, folder, raw) in sample_emls {
        store.ingest_raw_eml(acc, folder, raw)?;
    }

    let ics = concat!(
        "BEGIN:VCALENDAR\n",
        "BEGIN:VEVENT\nUID:nexa-ev-1\nSUMMARY:Nexa v0.3.0 Acceptance Review\nDTSTART:20261214T120000Z\nDTEND:20261214T130000Z\nLOCATION:Main Studio\nEND:VEVENT\n",
        "BEGIN:VEVENT\nUID:nexa-ev-2\nSUMMARY:Smart Meter Fieldbus Sync\nDTSTART:20261215T020000Z\nDTEND:20261215T030000Z\nLOCATION:Lab 3\nEND:VEVENT\n",
        "END:VCALENDAR"
    );
    for ev in protocols::parse_ics(ics) {
        store.upsert_event(&ev)?;
    }

    let vcf = concat!(
        "BEGIN:VCARD\nVERSION:3.0\nFN:Alice Chen\nEMAIL:alice@nexa-systems.io\nORG:Nexa Core\nTEL:+86-138-0000-0001\nEND:VCARD\n",
        "BEGIN:VCARD\nVERSION:3.0\nFN:David Park\nEMAIL:david@grid-lab.org\nORG:Fieldbus Lab\nTEL:+1-415-555-0199\nEND:VCARD"
    );
    for c in protocols::parse_vcf(vcf) {
        store.upsert_contact(&c)?;
    }
    Ok(())
}

fn build_live_view(store: &MailStore, mode: &str) -> anyhow::Result<LiveShellData> {
    let accounts = store.list_accounts()?;
    let msgs = store.list_messages(100)?;
    let events = store.list_events()?;
    let contacts = store.list_contacts()?;
    let total_blocked: usize = msgs.iter().map(|m| m.blocked_trackers).sum();
    let total_scripts: usize = msgs.iter().map(|m| m.stripped_scripts).sum();

    let rows: Vec<LiveDataRow> = match mode {
        "calendar" => events
            .iter()
            .map(|e| LiveDataRow {
                key: e.dtstart.clone(),
                label: e.summary.clone(),
                value: e.location.clone(),
                tag: Some("CALDAV".into()),
                highlight: false,
            })
            .collect(),
        "contacts" => contacts
            .iter()
            .map(|c| LiveDataRow {
                key: c.full_name.clone(),
                label: c.email.clone(),
                value: format!("{} · {}", c.org, c.phone),
                tag: Some("CARDDAV".into()),
                highlight: false,
            })
            .collect(),
        _ => msgs
            .iter()
            .map(|m| LiveDataRow {
                key: format!("[{}] {}", m.account_id.to_uppercase(), m.sender),
                label: m.subject.clone(),
                value: m.preview.chars().take(68).collect(),
                tag: if m.blocked_trackers > 0 {
                    Some(format!("SHIELD -{}PX", m.blocked_trackers))
                } else {
                    Some("CLEAN".into())
                },
                highlight: m.unread,
            })
            .collect(),
    };

    let mut live = LiveShellData {
        header_subtitle: format!(
            "Nexa Mail · {} Accounts · Zero-WebView Native HTML · SQLite 1 MiB Cache",
            accounts.len()
        ),
        status_badge: format!(
            "INBOX {} · TRACKERS BLOCKED {} · SCRIPTS STRIPPED {}",
            msgs.len(),
            total_blocked,
            total_scripts
        ),
        tab_titles: vec!["Unified Inbox".into(), "Calendar".into(), "Contacts".into()],
        rows,
        inspector_cards: vec![
            InspectorCardData {
                id: "mail-privacy-engine".into(),
                title: "ZERO-WEBVIEW PRIVACY ENGINE".into(),
                badge: "NO JS · NO TRACKERS".into(),
                priority: 10,
                rows: vec![
                    ("HTML Renderer".into(), "Native Rust Semantic Blocks".into()),
                    ("Remote Images".into(), format!("Blocked ({total_blocked} intercepted)")),
                    ("Active Scripts".into(), format!("Stripped ({total_scripts} removed)")),
                    ("SQLite Cache Cap".into(), "1024 KiB WAL + FTS5".into()),
                ],
            },
            InspectorCardData {
                id: "mail-suite-counts".into(),
                title: "UNIFIED SUITE COUNTS".into(),
                badge: "MAIL · CAL · CONTACTS".into(),
                priority: 20,
                rows: vec![
                    ("Accounts".into(), format!("{} color-tagged", accounts.len())),
                    ("Messages".into(), format!("{} offline cached", msgs.len())),
                    ("Calendar Events".into(), format!("{} VEVENTs", events.len())),
                    ("Contacts".into(), format!("{} vCards", contacts.len())),
                ],
            },
        ],
        ..Default::default()
    };
    live.actions = vec![
        LiveActionSpec { id: "view-inbox".into(), label: "Unified Inbox".into(), primary: mode == "inbox" },
        LiveActionSpec { id: "view-calendar".into(), label: "Calendar".into(), primary: mode == "calendar" },
        LiveActionSpec { id: "view-contacts".into(), label: "Contacts".into(), primary: mode == "contacts" },
        LiveActionSpec { id: "tray-trim".into(), label: "Trim RAM to Tray".into(), primary: false },
    ];
    live.bottom_log_lines = vec![
        format!("[nexa-mail] Zero-WebView engine active · {total_blocked} remote tracking pixel(s) blocked"),
        format!("[nexa-mail] SQLite WAL+FTS5 ready · cache_size=-1024 KiB · {} accounts", accounts.len()),
    ];
    Ok(live)
}

fn run_mail_mcp_stdio(db_path: &Path) -> anyhow::Result<()> {
    let db = db_path.to_path_buf();
    let mut srv = StdioMcpServer::new("nexa-mail", "0.3.0");
    srv.register_resource(McpServerResource {
        uri: "nexa://mail/privacy-engine".into(),
        name: "Zero-WebView Mail, Calendar & Contacts".into(),
        description: "RFC 5322/MIME, tracker-blocking HTML renderer, SQLite FTS5, CalDAV/CardDAV".into(),
        mime_type: "application/json".into(),
    });

    let db_search = db.clone();
    srv.register_tool(
        "mail/search_fts",
        "Full-text search cached offline emails via SQLite FTS5",
        serde_json::json!({
            "type": "object",
            "properties": { "query": { "type": "string" } },
            "required": ["query"]
        }),
        false,
        move |args| {
            let q = args.get("query").and_then(|v| v.as_str()).ok_or("missing `query`")?;
            let store = MailStore::open(&db_search).map_err(|e| e.to_string())?;
            let _ = seed_default_workspace(&store);
            let hits = store.search_fts(q, 20).map_err(|e| e.to_string())?;
            serde_json::to_value(hits).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "mail/parse_eml_safe",
        "Parse RFC 5322/MIME email and sanitize HTML with tracking-pixel blocking (zero WebView)",
        serde_json::json!({
            "type": "object",
            "properties": { "raw_eml": { "type": "string" } },
            "required": ["raw_eml"]
        }),
        false,
        |args| {
            let raw = args.get("raw_eml").and_then(|v| v.as_str()).ok_or("missing `raw_eml`")?;
            let parsed = mime::parse_eml(raw);
            let rendered = parsed.html_body.as_deref().map(|h| html_render::render_email_html_safely(h, false));
            Ok(serde_json::json!({ "parsed": parsed, "safe_render": rendered }))
        },
    );

    let db_cal = db.clone();
    srv.register_tool(
        "mail/list_calendar",
        "List local offline iCalendar VEVENT entries",
        serde_json::json!({ "type": "object", "properties": {} }),
        false,
        move |_| {
            let store = MailStore::open(&db_cal).map_err(|e| e.to_string())?;
            let _ = seed_default_workspace(&store);
            let evs = store.list_events().map_err(|e| e.to_string())?;
            serde_json::to_value(evs).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "mail/list_contacts",
        "List local offline vCard contacts",
        serde_json::json!({ "type": "object", "properties": {} }),
        false,
        move |_| {
            let store = MailStore::open(&db).map_err(|e| e.to_string())?;
            let _ = seed_default_workspace(&store);
            let contacts = store.list_contacts().map_err(|e| e.to_string())?;
            serde_json::to_value(contacts).map_err(|e| e.to_string())
        },
    );

    srv.serve_stdio()?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut db_path = env::temp_dir().join("nexa-mail-v1.db");
    let mut headless = false;
    let mut json_out = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--db" => {
                db_path = PathBuf::from(args.get(i + 1).context("--db requires a path")?);
                i += 2;
            }
            "--parse-eml" => {
                let p = args.get(i + 1).context("--parse-eml requires <file.eml>")?;
                let raw = fs::read_to_string(p)?;
                let parsed = mime::parse_eml(&raw);
                let rendered = parsed.html_body.as_deref().map(|h| html_render::render_email_html_safely(h, false));
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "parsed": parsed, "safe_render": rendered }))?);
                return Ok(());
            }
            "--parse-ics" => {
                let p = args.get(i + 1).context("--parse-ics requires <file.ics>")?;
                let evs = protocols::parse_ics(&fs::read_to_string(p)?);
                println!("{}", serde_json::to_string_pretty(&evs)?);
                return Ok(());
            }
            "--parse-vcf" => {
                let p = args.get(i + 1).context("--parse-vcf requires <file.vcf>")?;
                let cards = protocols::parse_vcf(&fs::read_to_string(p)?);
                println!("{}", serde_json::to_string_pretty(&cards)?);
                return Ok(());
            }
            "--probe-imap" => {
                let ep = args.get(i + 1).context("--probe-imap requires <host:port>")?;
                let banner = protocols::probe_tcp_banner(ep, "A1 LOGOUT\r\n", 3000)?;
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "protocol": "imap", "endpoint": ep, "banner": banner }))?);
                return Ok(());
            }
            "--probe-smtp" => {
                let ep = args.get(i + 1).context("--probe-smtp requires <host:port>")?;
                let banner = protocols::probe_tcp_banner(ep, "QUIT\r\n", 3000)?;
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "protocol": "smtp", "endpoint": ep, "banner": banner }))?);
                return Ok(());
            }
            "--search" => {
                let q = args.get(i + 1).context("--search requires <fts5-query>")?;
                let store = MailStore::open(&db_path)?;
                seed_default_workspace(&store)?;
                let hits = store.search_fts(q, 50)?;
                println!("{}", serde_json::to_string_pretty(&hits)?);
                return Ok(());
            }
            "--mcp-stdio" => return run_mail_mcp_stdio(&db_path),
            "--headless" => {
                headless = true;
                i += 1;
            }
            "--json" => {
                json_out = true;
                headless = true;
                i += 1;
            }
            "-h" | "--help" => {
                println!(
                    "nexa-mail — Ultra-Low-RAM Native GPUI Mail, Calendar & Contacts Client\n\n\
                     USAGE:\n\
                     \tnexa-mail [--db <path.db>] [--headless] [--json]\n\
                     \tnexa-mail --parse-eml <file.eml> | --parse-ics <file.ics> | --parse-vcf <file.vcf>\n\
                     \tnexa-mail --search <query> | --probe-imap <host:port> | --probe-smtp <host:port>\n\
                     \tnexa-mail --mcp-stdio"
                );
                return Ok(());
            }
            other => anyhow::bail!("unknown argument `{other}`"),
        }
    }

    let store = MailStore::open(&db_path)?;
    seed_default_workspace(&store)?;
    let live = build_live_view(&store, "inbox")?;

    if headless {
        if json_out {
            let trim = store.trim_to_tray()?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "app": "nexa-mail",
                    "accounts": store.list_accounts()?,
                    "messages": store.list_messages(50)?,
                    "calendar_events": store.list_events()?,
                    "contacts": store.list_contacts()?,
                    "tray_trim": trim,
                }))?
            );
        } else {
            println!("=== {} [{}] ===", live.header_subtitle, live.status_badge);
            for r in &live.rows {
                println!("{} | {} | {}", r.key, r.label, r.value);
            }
        }
        return Ok(());
    }

    let store_arc = Arc::new(Mutex::new(store));
    let handler = Arc::new(move |action_id: &str, data: &mut LiveShellData| -> Result<String, String> {
        let store = store_arc.lock().map_err(|_| "mail store lock poisoned".to_string())?;
        match action_id {
            "view-inbox" | "view-calendar" | "view-contacts" => {
                let mode = action_id.trim_start_matches("view-");
                let mut refreshed = build_live_view(&store, mode).map_err(|e| e.to_string())?;
                refreshed.filter_query = data.filter_query.clone();
                *data = refreshed;
                Ok(format!("Switched Nexa Mail view -> {mode}"))
            }
            "tray-trim" => {
                let rep = store.trim_to_tray().map_err(|e| e.to_string())?;
                data.status_badge = format!(
                    "TRAY LOW-RAM · CACHE {} KiB · {} ACCOUNTS",
                    rep.cache_cap_kib, rep.accounts_synced
                );
                data.bottom_log_lines.push(format!(
                    "[tray-trim] PRAGMA shrink_memory + wal_checkpoint(PASSIVE) done ({} msgs)",
                    rep.total_messages
                ));
                Ok(format!(
                    "Trimmed SQLite cache to {} KiB ({} accounts synced)",
                    rep.cache_cap_kib, rep.accounts_synced
                ))
            }
            other if other.starts_with("select-row:") => Ok("Selected mail item".into()),
            other => Err(format!("unknown action `{other}`")),
        }
    });

    let app = NexaAppBuilder::new(
        "com.nexa.mail",
        "Nexa Mail · Zero-WebView Mail, Calendar & Contacts",
        AppArchetype::EnterpriseApp,
    )
    .with_live_data(live)
    .with_live_action_handler(handler)
    .build()?;
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_unified_mail_calendar_contacts_and_builds_views() {
        let store = MailStore::open_in_memory().unwrap();
        seed_default_workspace(&store).unwrap();
        let inbox = build_live_view(&store, "inbox").unwrap();
        assert_eq!(inbox.rows.len(), 3);
        assert!(inbox.status_badge.contains("TRACKERS BLOCKED 2"));
        assert!(inbox.status_badge.contains("SCRIPTS STRIPPED 1"));

        let cal = build_live_view(&store, "calendar").unwrap();
        assert_eq!(cal.rows.len(), 2);

        let contacts = build_live_view(&store, "contacts").unwrap();
        assert_eq!(contacts.rows.len(), 2);
    }
}
