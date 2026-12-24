//! Command-line surface for the AutoForge event-stream ingestion boundary and
//! company definition admin. Every subcommand prints JSON or NDJSON for piping.
//!
//! Event stream boundary:
//!   nexa-autoforge events publish --source <id> --kind <kind> [--payload-file -]
//!   nexa-autoforge events tail [--follow] [--limit N] [--source <id>]
//!   nexa-autoforge events route <event_id> --position <position_id>
//!   nexa-autoforge events verify
//! Company definition:
//!   nexa-autoforge connector list|probe|pull|add|enable|disable
//!   nexa-autoforge catalog skills|duties|roles
//!   nexa-autoforge org show --company <id> | validate --company <id> | assign ...
//!   nexa-autoforge process ipd
//! Exit codes: 0 success, 1 domain failure, 2 usage error.

use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde_json::json;

use crate::connector::{ConnectorDirection, ConnectorKind, ConnectorSpec};
use crate::event_stream::{InboundEvent, StreamSource};
use crate::workspace::AutoForgeWorkspace;

const DEFAULT_STATE: &str = "autoforge-state.json";
const DEFAULT_TIMESTAMP: &str = "2026-12-22T04:00:00Z";

fn state_path(args: &[String]) -> PathBuf {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--state" && i + 1 < args.len() {
            return PathBuf::from(&args[i + 1]);
        }
        i += 1;
    }
    PathBuf::from(DEFAULT_STATE)
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == name && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn print_json<T: serde::Serialize>(value: &T) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn load_workspace(args: &[String]) -> Result<AutoForgeWorkspace, String> {
    let path = state_path(args);
    let control_plane = flag_value(args, "--control-plane")
        .unwrap_or_else(|| "http://127.0.0.1:8080".to_string());
    AutoForgeWorkspace::open_or_seed(&control_plane, Some(path)).map_err(|e| e.to_string())
}

pub fn run(args: &[String]) -> Result<i32, String> {
    let Some(group) = args.first() else {
        return Err(usage());
    };
    match group.as_str() {
        "events" => run_events(&args[1..]),
        "connector" => run_connector(&args[1..]),
        "catalog" => run_catalog(&args[1..]),
        "org" => run_org(&args[1..]),
        "process" => run_process(&args[1..]),
        other => Err(format!("unknown command `{other}`\n{}", usage())),
    }
}

fn usage() -> String {
    [
        "usage: nexa-autoforge <group> <command> [flags]",
        "  events publish --kind <kind> [--source <connector_id>] [--payload-file -] [--position <pos>] [--idempotency-key <k>]",
        "  events tail [--limit N] [--source <id|connector:id>]",
        "  events route <event_id> --position <position_id>",
        "  events verify",
        "  connector list | probe <id> | pull <id> | enable <id> | disable <id>",
        "  connector add --id <id> --kind <file-spool|email-imap|email-smtp|inbound-webhook|outbound-webhook|mcp-stdio|mcp-http|git-repo|calendar-caldav|custom> --endpoint <url|path> [--name <n>] [--position <pos>] [--credential-ref <ref>]",
        "  catalog skills | duties | roles",
        "  org show --company <id> | validate --company <id> | assign --company <id> --position <pos> --bot <bot_id>",
        "  process ipd",
        "  all commands accept --state <path>",
        "exit codes: 0 success, 1 domain failure, 2 usage error",
    ]
    .join("\n")
}

fn parse_source(raw: Option<String>) -> StreamSource {
    match raw.as_deref() {
        None | Some("workspace") => StreamSource::Workspace,
        Some("control-plane") => StreamSource::ControlPlane,
        Some("meta-bot") => StreamSource::MetaBot,
        Some(id) if id.starts_with("connector:") => {
            StreamSource::Connector(id["connector:".len()..].to_string())
        }
        Some(id) => StreamSource::Connector(id.to_string()),
    }
}

fn parse_connector_kind(raw: &str) -> Option<ConnectorKind> {
    match raw {
        "file-spool" | "FILE_SPOOL" => Some(ConnectorKind::FileSpool),
        "email-imap" | "EMAIL_IMAP" => Some(ConnectorKind::EmailImap),
        "email-smtp" | "EMAIL_SMTP" => Some(ConnectorKind::EmailSmtp),
        "inbound-webhook" | "INBOUND_WEBHOOK" => Some(ConnectorKind::InboundWebhook),
        "outbound-webhook" | "OUTBOUND_WEBHOOK" => Some(ConnectorKind::OutboundWebhook),
        "mcp-stdio" | "MCP_STDIO" => Some(ConnectorKind::McpStdio),
        "mcp-http" | "MCP_HTTP" => Some(ConnectorKind::McpHttp),
        "git-repo" | "GIT_REPO" => Some(ConnectorKind::GitRepo),
        "calendar-caldav" | "CALENDAR_CALDAV" => Some(ConnectorKind::CalendarCalDav),
        "custom" | "CUSTOM" => Some(ConnectorKind::Custom),
        _ => None,
    }
}

fn run_events(args: &[String]) -> Result<i32, String> {
    let Some(cmd) = args.first() else {
        return Err(usage());
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "publish" => {
            let Some(kind) = flag_value(rest, "--kind") else {
                return Err("events publish requires --kind".into());
            };
            let mut ws = load_workspace(rest)?;
            let payload_text = flag_value(rest, "--payload-file").unwrap_or_else(|| "-".into());
            let raw = if payload_text == "-" {
                let mut buf = String::new();
                io::stdin().read_to_string(&mut buf).map_err(|e| e.to_string())?;
                buf
            } else {
                fs::read_to_string(&payload_text).map_err(|e| e.to_string())?
            };
            let payload: serde_json::Value = if raw.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(raw.trim()).map_err(|e| format!("invalid JSON payload: {e}"))?
            };
            let inbound = InboundEvent {
                event_id: flag_value(rest, "--event-id"),
                kind,
                occurred_at: flag_value(rest, "--occurred-at"),
                actor: flag_value(rest, "--actor"),
                subject: crate::event_stream::EventSubject {
                    company_id: flag_value(rest, "--company"),
                    position_id: flag_value(rest, "--position"),
                    bot_id: flag_value(rest, "--bot"),
                    envelope_id: flag_value(rest, "--envelope"),
                    gate_id: flag_value(rest, "--gate"),
                },
                payload,
                idempotency_key: flag_value(rest, "--idempotency-key"),
            };
            let source = parse_source(flag_value(rest, "--source"));
            let received_at = flag_value(rest, "--received-at")
                .unwrap_or_else(|| DEFAULT_TIMESTAMP.to_string());
            match ws.ingest_external_event(source, inbound, &received_at)? {
                Some(ev) => {
                    print_json(&ev)?;
                    Ok(0)
                }
                None => {
                    println!("{{\"deduplicated\":true}}");
                    Ok(0)
                }
            }
        }
        "tail" => {
            let ws = load_workspace(rest)?;
            let limit = flag_value(rest, "--limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50);
            let source_filter = flag_value(rest, "--source");
            let events = ws.state.stream.tail(limit);
            let stdout = io::stdout();
            let mut lock = stdout.lock();
            for ev in events {
                if let Some(filter) = &source_filter
                    && &ev.source.label() != filter
                    && ev.source.label() != format!("connector:{filter}")
                {
                    continue;
                }
                writeln!(lock, "{}", serde_json::to_string(ev).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            }
            Ok(0)
        }
        "route" => {
            let Some(event_id) = rest.first() else {
                return Err("events route requires <event_id>".into());
            };
            let Some(position) = flag_value(rest, "--position") else {
                return Err("events route requires --position".into());
            };
            let mut ws = load_workspace(rest)?;
            ws.route_event_to_position(event_id, &position)?;
            print_json(&json!({"event_id": event_id, "routed_to": position}))?;
            Ok(0)
        }
        "verify" => {
            let ws = load_workspace(rest)?;
            match ws.state.stream.verify_chain() {
                Ok(()) => {
                    print_json(&json!({
                        "chain_valid": true,
                        "events": ws.state.stream.events().len(),
                        "head": ws.state.stream.events().last().map(|e| e.entry_hash.clone()),
                    }))?;
                    Ok(0)
                }
                Err(e) => {
                    print_json(&json!({"chain_valid": false, "error": e.to_string()}))?;
                    Ok(1)
                }
            }
        }
        other => Err(format!("unknown events command `{other}`\n{}", usage())),
    }
}

fn run_connector(args: &[String]) -> Result<i32, String> {
    let Some(cmd) = args.first() else {
        return Err(usage());
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "list" => {
            let ws = load_workspace(rest)?;
            print_json(&ws.state.connectors.list())?;
            Ok(0)
        }
        "probe" => {
            let Some(id) = rest.first() else {
                return Err("connector probe requires <id>".into());
            };
            let ws = load_workspace(rest)?;
            let health = ws.state.connectors.probe(id).map_err(|e| e.to_string())?;
            print_json(&health)?;
            Ok(if health.reachable { 0 } else { 1 })
        }
        "pull" => {
            let Some(id) = rest.first() else {
                return Err("connector pull requires <id>".into());
            };
            let mut ws = load_workspace(rest)?;
            let ingested = ws.tick_connectors(DEFAULT_TIMESTAMP);
            print_json(&json!({"requested": id, "ingested": ingested}))?;
            Ok(0)
        }
        "enable" | "disable" => {
            let Some(id) = rest.first() else {
                return Err(format!("connector {cmd} requires <id>"));
            };
            let mut ws = load_workspace(rest)?;
            ws.state
                .connectors
                .set_enabled(id, cmd == "enable")
                .map_err(|e| e.to_string())?;
            ws.save_if_configured().map_err(|e| e.to_string())?;
            print_json(&json!({"connector_id": id, "enabled": cmd == "enable"}))?;
            Ok(0)
        }
        "add" => {
            let Some(id) = flag_value(rest, "--id") else {
                return Err("connector add requires --id".into());
            };
            let Some(kind_raw) = flag_value(rest, "--kind") else {
                return Err("connector add requires --kind".into());
            };
            let Some(kind) = parse_connector_kind(&kind_raw) else {
                return Err(format!("unknown connector kind `{kind_raw}`"));
            };
            let Some(endpoint) = flag_value(rest, "--endpoint") else {
                return Err("connector add requires --endpoint".into());
            };
            let mut ws = load_workspace(rest)?;
            let spec = ConnectorSpec {
                connector_id: id.clone(),
                name: flag_value(rest, "--name").unwrap_or_else(|| id.clone()),
                kind,
                direction: ConnectorDirection::Inbound,
                endpoint,
                credential_ref: flag_value(rest, "--credential-ref"),
                event_filter: flag_value(rest, "--event-filter")
                    .map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
                    .unwrap_or_default(),
                feeds_position: flag_value(rest, "--position"),
                enabled: true,
            };
            ws.add_connector(spec)?;
            print_json(&json!({"added": id}))?;
            Ok(0)
        }
        other => Err(format!("unknown connector command `{other}`\n{}", usage())),
    }
}

fn run_catalog(args: &[String]) -> Result<i32, String> {
    let Some(cmd) = args.first() else {
        return Err(usage());
    };
    let rest = &args[1..];
    let ws = load_workspace(rest)?;
    match cmd.as_str() {
        "skills" => {
            print_json(&ws.state.catalog.skills())?;
            Ok(0)
        }
        "duties" => {
            print_json(&ws.state.catalog.duties())?;
            Ok(0)
        }
        "roles" => {
            print_json(&ws.state.catalog.roles())?;
            Ok(0)
        }
        other => Err(format!("unknown catalog command `{other}`\n{}", usage())),
    }
}

fn run_org(args: &[String]) -> Result<i32, String> {
    let Some(cmd) = args.first() else {
        return Err(usage());
    };
    let rest = &args[1..];
    let Some(company) = flag_value(rest, "--company") else {
        return Err(format!("org {cmd} requires --company"));
    };
    match cmd.as_str() {
        "show" => {
            let ws = load_workspace(rest)?;
            let chart = ws
                .state
                .org_charts
                .get(&company)
                .ok_or_else(|| format!("org chart `{company}` not found"))?;
            print_json(chart)?;
            Ok(0)
        }
        "validate" => {
            let ws = load_workspace(rest)?;
            let chart = ws
                .state
                .org_charts
                .get(&company)
                .ok_or_else(|| format!("org chart `{company}` not found"))?;
            chart.validate(&ws.state.catalog).map_err(|e| e.to_string())?;
            if let Some(ent) = ws
                .state
                .enterprises
                .iter()
                .find(|e| e.enterprise_id == company)
            {
                chart
                    .validate_process_coverage(&ent.process)
                    .map_err(|e| e.to_string())?;
            }
            print_json(&json!({"company": company, "valid": true}))?;
            Ok(0)
        }
        "assign" => {
            let Some(position) = flag_value(rest, "--position") else {
                return Err("org assign requires --position".into());
            };
            let Some(bot) = flag_value(rest, "--bot") else {
                return Err("org assign requires --bot".into());
            };
            let mut ws = load_workspace(rest)?;
            ws.assign_org_position(&company, &position, &bot)?;
            print_json(&json!({"company": company, "position": position, "bot": bot}))?;
            Ok(0)
        }
        other => Err(format!("unknown org command `{other}`\n{}", usage())),
    }
}

fn run_process(args: &[String]) -> Result<i32, String> {
    match args.first().map(String::as_str) {
        Some("ipd") => {
            print_json(&crate::enterprise::template_ipd())?;
            Ok(0)
        }
        _ => Err(format!("unknown process command\n{}", usage())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_connector_kind_aliases() {
        assert_eq!(parse_connector_kind("email-imap"), Some(ConnectorKind::EmailImap));
        assert_eq!(parse_connector_kind("FILE_SPOOL"), Some(ConnectorKind::FileSpool));
        assert_eq!(parse_connector_kind("nope"), None);
    }

    #[test]
    fn events_publish_via_cli_file_into_stream() {
        let tmp = std::env::temp_dir().join("autoforge-cli-test-state.json");
        let input = std::env::temp_dir().join("autoforge-cli-payload.json");
        let _ = fs::remove_file(&tmp);
        fs::write(&input, r#"{"from":"buyer@example.com","subject":"lot 7"}"#).unwrap();
        let args: Vec<String> = vec![
            "events".into(),
            "publish".into(),
            "--state".into(),
            tmp.to_string_lossy().into(),
            "--source".into(),
            "inbox".into(),
            "--kind".into(),
            "mail.received".into(),
            "--payload-file".into(),
            input.to_string_lossy().into(),
            "--position".into(),
            "slot-merch-scout".into(),
            "--idempotency-key".into(),
            "cli-msg-1".into(),
        ];
        assert_eq!(run(&args).unwrap(), 0);
        let args2 = vec![
            "events".into(),
            "verify".into(),
            "--state".into(),
            tmp.to_string_lossy().into(),
        ];
        assert_eq!(run(&args2).unwrap(), 0);
        let ws = load_workspace(&args).unwrap();
        let ev = ws
            .state
            .stream
            .events()
            .iter()
            .find(|e| e.kind.label() == "mail.received")
            .expect("published event");
        assert_eq!(ev.source.label(), "connector:inbox");
        let _ = fs::remove_file(&tmp);
        let _ = fs::remove_file(&input);
    }
}
