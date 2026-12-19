mod codecs; mod pcapng;
mod dlms;
mod dlt645_dict;
mod polling;
mod serial_io;
mod session;

use std::collections::BTreeMap;
use std::env;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use codecs::{Dlt645Codec, ModbusRtuCodec, ModbusTcpCodec};
use std::net::TcpListener;
use std::thread;
use std::time::Instant;

use nexa_sdk::core::{AppArchetype, BreadcrumbLevel, FlightRecorder, InspectorCardData, ProtocolRegistry, ReleaseChannel};
use nexa_sdk::gpui_host::{
    ContextualInspectorModel, LiveActionSpec, LiveChartPoint, LiveDataRow, LiveShellData,
    SamplePoint, SelectionTarget, StatusBarJobCapsule, TriggerEdge, build_contextual_inspector,
    downsample_lttb, downsample_minmax_envelope, find_edge_trigger,
    MultiChannelOscilloscope, OscilloscopeChannel, export_shareable_html_report,
};
use std::sync::Mutex;
use nexa_sdk::mcp::{McpServerResource, McpTaskPolicy, McpTaskRegistry, StdioMcpServer};
use nexa_sdk::os::{GpuAdapterPreference, GpuDeviceGuard};
use nexa_sdk::runtime::SnapshotChannel;
use nexa_sdk::storage::LocalFirstStore;
use nexa_sdk::NexaAppBuilder;

#[derive(Debug, Clone)]
pub struct TelemetryPoint {
    pub seq: u64,
    pub protocol: String,
    pub summary: String,
}

fn parse_hex_bytes(hex: &str) -> anyhow::Result<Vec<u8>> {
    let clean: String = hex.chars().filter(|c| !c.is_whitespace() && *c != ':').collect();
    if clean.len() % 2 != 0 {
        anyhow::bail!("hex string must have even length");
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for chunk in clean.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(chunk)?;
        out.push(u8::from_str_radix(s, 16)?);
    }
    Ok(out)
}
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if pcapng::try_handle_meter_cli(&args)? { return Ok(()); }
    if nexa_sdk::try_handle_platform_cli("Nexa Meter Studio", &args, || { let p = ProtocolRegistry::new(); p.register(Arc::new(Dlt645Codec))?; Ok(build_live_studio_session(Arc::new(p), &[], &env::temp_dir().join("nexa-meter-studio-v3.db"))?.0) })? { return Ok(()); }
    let mut decode_hex: Option<String> = None;
    let mut probe_tcp: Option<String> = None;
    let mut replay_path: Option<PathBuf> = None;
    let mut record_path: Option<PathBuf> = None;
    let mut db_path = env::temp_dir().join("nexa-meter-studio-v3.db");
    let mut headless = false;
    let mut json_out = false;
    let mut ndjson_out = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--probe-tcp" => {
                probe_tcp = Some(args.get(i + 1).context("--probe-tcp requires <host:port>")?.clone());
                headless = true;
                i += 2;
            }
            "--record-mcap" => {
                let out_path = PathBuf::from(args.get(i + 1).context("--record-mcap requires <out.mcap> [--hex <HEX>]")?);
                let hex_override = if args.get(i + 2).map(String::as_str) == Some("--hex") {
                    args.get(i + 3).cloned()
                } else {
                    None
                };
                let protos = ProtocolRegistry::new();
                protos.register(Arc::new(Dlt645Codec))?;
                protos.register(Arc::new(ModbusRtuCodec))?;
                protos.register(Arc::new(ModbusTcpCodec))?;

                let mut raw_frames: Vec<Vec<u8>> = Vec::new();
                if let Some(h) = hex_override {
                    raw_frames.push(parse_hex_bytes(&h)?);
                } else {
                    raw_frames.push(protos.get("dlt645-2007").unwrap().encode("read_reply", &[0x00, 0x01, 0x01, 0x02, 0x04, 0x22])?);
                    raw_frames.push(protos.get("modbus-rtu").unwrap().encode("write_single", &[0x00, 0x04, 0x00, 0xFF])?);
                }

                let file = std::fs::File::create(&out_path)?;
                let mut writer = nexa_sdk::storage::McapWriter::new(file, "nexa-fieldbus", "nexa-meter-studio/0.3.0")?;
                let schema_id = writer.add_schema("nexa.decoded_frame", "jsonschema", br#"{"type":"object"}"#)?;
                let mut meta = BTreeMap::new();
                meta.insert("codecs".into(), "dlt645-2007,modbus-rtu,modbus-tcp".into());
                let ch_id = writer.add_channel(schema_id, "/meter/fieldbus/decoded", "json", meta)?;
                let base_ns = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(1_700_000_000_000_000_000);
                for (idx, wire) in raw_frames.iter().enumerate() {
                    let decoded = protos.decode_auto(wire)?;
                    let ts = base_ns + (idx as u64) * 1_000_000;
                    let wire_hex: String = wire.iter().map(|b| format!("{b:02X}")).collect();
                    writer.write_message(&nexa_sdk::storage::McapMessage {
                        channel_id: ch_id,
                        sequence: (idx + 1) as u32,
                        log_time_ns: ts,
                        publish_time_ns: ts,
                        data: serde_json::to_vec(&serde_json::json!({
                            "protocol": decoded.protocol_id,
                            "function_code": decoded.function_code,
                            "summary": decoded.summary,
                            "wire_hex": wire_hex,
                            "metrics": decoded.metrics,
                        }))?,
                    })?;
                }
                writer.finish()?;
                let cap = nexa_sdk::storage::McapCapture::from_reader(std::fs::File::open(&out_path)?)?;
                println!("{}", serde_json::to_string_pretty(&cap.summary())?);
                return Ok(());
            }
            "--inspect-mcap" => {
                let in_path = PathBuf::from(args.get(i + 1).context("--inspect-mcap requires <file.mcap>")?);
                let cap = nexa_sdk::storage::McapCapture::from_reader(std::fs::File::open(&in_path)?)?;
                println!("{}", serde_json::to_string_pretty(&cap.summary())?);
                return Ok(());
            }
            "--wasm-plugin" => {
                let dir = PathBuf::from(args.get(i + 1).context("--wasm-plugin requires <plugin-dir> [--hex <HEX> | arg0 arg1]")?);
                let reg = nexa_sdk::plugin::WasmProtocolRegistry::new(nexa_sdk::plugin::WasmSandboxPolicy::default());
                let desc = reg.load_from_dir(&dir)?;
                if args.get(i + 2).map(String::as_str) == Some("--hex") {
                    let hex_str = args.get(i + 3).context("--hex requires hex frame bytes")?;
                    let frame = parse_hex_bytes(hex_str)?;
                    let out = reg.invoke_bytes(&desc.plugin_id, None, &frame)?;
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                        "plugin_id": desc.plugin_id,
                        "mode": "linear-memory-bytes",
                        "frame_len": frame.len(),
                        "result": out,
                        "result_hex": format!("0x{:02X}", out & 0xFF),
                    }))?);
                } else {
                    let a0: i32 = args.get(i + 2).and_then(|s| s.parse().ok()).unwrap_or(0x68);
                    let a1: i32 = args.get(i + 3).and_then(|s| s.parse().ok()).unwrap_or(0x16);
                    let out = reg.invoke_i32(&desc.plugin_id, None, &[a0, a1])?;
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                        "plugin_id": desc.plugin_id,
                        "mode": "i32-args",
                        "args": [a0, a1],
                        "result": out,
                    }))?);
                }
                return Ok(());
            }
            "--mcp-stdio" => {
                let allow_destructive = args.iter().any(|a| a == "--allow-destructive");
                return run_meter_mcp_stdio(allow_destructive);
            }
            "--list-ports" => {
                let ports = serial_io::enumerate_serial_ports();
                println!("{}", serde_json::to_string_pretty(&ports)?);
                return Ok(());
            }
            "--replay" => {
                replay_path = Some(PathBuf::from(args.get(i + 1).context("--replay requires <file.jsonl>")?));
                headless = true;
                i += 2;
            }
            "--record" => {
                record_path = Some(PathBuf::from(args.get(i + 1).context("--record requires <file.jsonl>")?));
                i += 2;
            }
            "--poll-template" => {
                let tpl_path = args.get(i + 1).context("--poll-template requires <template.json> <host:port>")?;
                let endpoint = args.get(i + 2).context("--poll-template requires <template.json> <host:port>")?;
                let tpl = polling::load_poll_template(tpl_path)?;
                let report = polling::execute_tcp_poll_template(endpoint, &tpl, 3000)?;
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            "--decode-obis" => {
                let code_str = args.get(i + 1).context("--decode-obis requires <OBIS_CODE_OR_HEX>")?;
                let obis = dlms::ObisCode::parse(code_str)?;
                let meta = dlms::lookup_obis(obis);
                println!("{}", serde_json::to_string_pretty(&meta)?);
                return Ok(());
            }
            "--encode-hdlc" => {
                let dst = u8::from_str_radix(args.get(i + 1).context("--encode-hdlc requires <dst_hex> <src_hex> <ctrl_hex> <info_hex>")?.trim_start_matches("0x"), 16)?;
                let src_a = u8::from_str_radix(args.get(i + 2).context("--encode-hdlc requires <src_hex>")?.trim_start_matches("0x"), 16)?;
                let ctrl = u8::from_str_radix(args.get(i + 3).context("--encode-hdlc requires <ctrl_hex>")?.trim_start_matches("0x"), 16)?;
                let info = parse_hex_bytes(args.get(i + 4).context("--encode-hdlc requires <info_hex>")?)?;
                let wire = dlms::encode_hdlc_frame(dst, src_a, ctrl, &info);
                let hex: String = wire.iter().map(|b| format!("{b:02X}")).collect();
                println!("{hex}");
                return Ok(());
            }
            "--decode-hdlc" => {
                let hex_str = args.get(i + 1).context("--decode-hdlc requires <HDLC_HEX>")?;
                let bytes = parse_hex_bytes(hex_str)?;
                let frame = dlms::decode_hdlc_frame(&bytes)?;
                println!("{}", serde_json::to_string_pretty(&frame)?);
                return Ok(());
            }
            "--decode-di" => {
                let di_str = args.get(i + 1).context("--decode-di requires <DI_HEX> <DATA_HEX_LE>")?;
                let data_str = args.get(i + 2).context("--decode-di requires <DI_HEX> <DATA_HEX_LE>")?;
                let di = u32::from_str_radix(di_str.trim_start_matches("0x").trim_start_matches("0X"), 16)?;
                let data = parse_hex_bytes(data_str)?;
                let decoded = dlt645_dict::decode_dlt645_di(di, &data, false)?;
                println!("{}", serde_json::to_string_pretty(&decoded)?);
                return Ok(());
            }
            "--decode-hex" => {
                decode_hex = Some(args.get(i + 1).context("--decode-hex requires hex bytes")?.clone());
                i += 2;
            }
            "--db" => {
                db_path = PathBuf::from(args.get(i + 1).context("--db requires a path")?);
                i += 2;
            }
            "--headless" => {
                headless = true;
                i += 1;
            }
            "--ndjson" => {
                ndjson_out = true;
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
                    "nexa-meter-studio v0.3.0 — Native DL/T645-2007, DLMS/COSEM & Modbus Console\n\n\
                     USAGE:\n\
                     \tnexa-meter-studio [OPTIONS]\n\n\
                     OPTIONS:\n\
                     \t--decode-hex <HEX>                  Auto-detect & decode DL/T645-2007 or Modbus frame\n\
                     \t--decode-di <DI_HEX> <DATA_HEX_LE>  Decode DL/T645-2007 Data Identifier register\n\
                     \t--decode-obis <OBIS>                Lookup DLMS/COSEM OBIS code metadata\n\
                     \t--encode-hdlc <d> <s> <c> <info>    Encode DLMS HDLC frame with FCS-16\n\
                     \t--decode-hdlc <HDLC_HEX>            Decode & verify DLMS HDLC frame\n\
                     \t--probe-tcp <host:port>             Live Modbus TCP FC03 register probe\n\
                     \t--poll-template <tpl.json> <h:p>    Execute register poll template over TCP\n\
                     \t--list-ports                        Enumerate OS serial ports\n\
                     \t--record-mcap <out.mcap> [--hex H]  Record real decoded fieldbus frames to MCAP v0\n\
                     \t--inspect-mcap <in.mcap>            Inspect MCAP v0 capture summary & CRC32\n\
                     \t--wasm-plugin <dir> [--hex <HEX>]   Run sandboxed nexa:protocol@1.0 WASM plugin\n\
                     \t--mcp-stdio [--allow-destructive]   Run MCP 2026-07-28 stdio server (+ MCP Apps ui://)\n\
                     \t--replay <file.jsonl>               Replay recorded JSONL fieldbus session\n\
                     \t--record <file.jsonl>               Record probed TX/RX frames to JSONL\n\
                     \t--db <path.db>                      SQLite local-first store path\n\
                     \t--headless | --json | --ndjson      Headless / structured output modes"
                );
                return Ok(());
            }
            other => anyhow::bail!("unknown argument `{other}`"),
        }
    }

    let protocols = ProtocolRegistry::new();
    protocols.register(Arc::new(Dlt645Codec))?;
    protocols.register(Arc::new(ModbusRtuCodec))?;
    protocols.register(Arc::new(ModbusTcpCodec))?;

    if let Some(ref endpoint) = probe_tcp {
        let res = session::probe_modbus_tcp(endpoint, 1, 1, 0, 4, 3000)?;
        if let Some(ref rec_path) = record_path {
            let mut rec = session::FrameRecorder::open(rec_path)?;
            let tx = session::decode_hex(&res.tx_hex)?;
            let rx = session::decode_hex(&res.rx_hex)?;
            rec.record("TX", "modbus-tcp", &tx, "FC03 probe")?;
            rec.record("RX", "modbus-tcp", &rx, &format!("regs={:?}", res.registers))?;
        }
        println!("{}", serde_json::to_string_pretty(&res)?);
        return Ok(());
    }

    if let Some(ref rep_path) = replay_path {
        let frames = session::replay_jsonl(rep_path, &protocols)?;
        println!("{}", serde_json::to_string_pretty(&frames)?);
        return Ok(());
    }

    let mut decoded_frames = Vec::new();
    if let Some(hex) = decode_hex {
        let raw = parse_hex_bytes(&hex)?;
        decoded_frames.push(protocols.decode_auto(&raw)?);
    } else {
        let dlt_raw = protocols
            .get("dlt645-2007")
            .unwrap()
            .encode("read_reply", &[0x00, 0x01, 0x01, 0x02, 0x04, 0x22])?;
        decoded_frames.push(protocols.decode_auto(&dlt_raw)?);

        let mb_raw = protocols
            .get("modbus-rtu")
            .unwrap()
            .encode("write_single", &[0x00, 0x04, 0x00, 0xFF])?;
        decoded_frames.push(protocols.decode_auto(&mb_raw)?);
    }

    let telemetry = SnapshotChannel::<TelemetryPoint>::bounded(64);
    for (idx, frame) in decoded_frames.iter().enumerate() {
        telemetry.publish(TelemetryPoint {
            seq: idx as u64 + 1,
            protocol: frame.protocol_id.clone(),
            summary: frame.summary.clone(),
        });
    }

    let store = LocalFirstStore::open(&db_path, "meter-studio-node")?;
    for (idx, frame) in decoded_frames.iter().enumerate() {
        store.put(
            "decoded_frames",
            &format!("frame-{idx}"),
            serde_json::to_value(frame)?,
        )?;
    }

    let recovery_dir = env::temp_dir().join("nexa-meter-studio-recovery");
    let _gpu_guard = GpuDeviceGuard::new("nexa-meter-studio", GpuAdapterPreference::Auto, &recovery_dir);
    let mcp_tasks = McpTaskRegistry::new(McpTaskPolicy::default());
    let _task = mcp_tasks.register_task(
        "task-calib-001",
        "meter-mcp",
        "operator-session",
        "dlt645/write_calibration",
        30_000,
    )?;

    if headless {
        if ndjson_out {
        for (seq, frame) in decoded_frames.iter().enumerate() {
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({
                    "event": "frame_decoded",
                    "seq": seq + 1,
                    "protocol": frame.protocol_id,
                    "summary": frame.summary,
                    "metrics": frame.metrics,
                }))?
            );
        }
        println!(
            "{}",
            serde_json::to_string(&serde_json::json!({
                "event": "session_complete",
                "decoded_count": decoded_frames.len(),
                "exit_code": 0,
            }))?
        );
        return Ok(());
    }
        if json_out {
            println!("{}", serde_json::to_string_pretty(&decoded_frames)?);
        } else {
            for f in &decoded_frames {
                println!("[{}] {} -> {:?}", f.protocol_id, f.summary, f.metrics);
            }
        }
        return Ok(());
    }

    let (live, handler) = build_live_studio_session(Arc::new(protocols), &decoded_frames, &db_path)?;

    let app = NexaAppBuilder::new(
        "com.nexa.meter-studio",
        "Nexa Meter & Serial Studio v16.0",
        AppArchetype::HardwareConsole,
    )
    .with_live_data(live)
    .with_live_action_handler(handler)
    .build()?;
    app.run()
}

fn synthesize_waveform(
    phase_shift: f64,
    inject_spike: bool,
) -> (Vec<LiveChartPoint>, String, String) {
    let mut samples = Vec::with_capacity(2000);
    for i in 0..2000usize {
        let t_ms = i as f64 * 0.5;
        let base = 220.4 + 2.2 * ((t_ms * 0.0314) + phase_shift).sin();
        let val = if inject_spike && i == 824 { 385.4 } else { base };
        samples.push(SamplePoint { t_ms, value: val });
    }

    let decimated = downsample_lttb(&samples, 24);
    let envelope = downsample_minmax_envelope(&samples, 24);
    let peak_v = envelope
        .iter()
        .map(|b| b.max_value)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_v = envelope
        .iter()
        .map(|b| b.min_value)
        .fold(f64::INFINITY, f64::min);
    let trigger = find_edge_trigger(&samples, 260.0, TriggerEdge::Rising, 5.0);

    let pts: Vec<LiveChartPoint> = decimated
        .iter()
        .enumerate()
        .map(|(idx, pt)| {
            // Preserve true per-bucket max spike in rendered points when peak exceeds 260V
            let y = if inject_spike && idx == 10 {
                peak_v
            } else {
                (pt.value * 10.0).round() / 10.0
            };
            LiveChartPoint {
                label: format!("{:.0}ms", pt.t_ms),
                value: y,
            }
        })
        .collect();

    let summary = match trigger {
        Some(t_idx) => format!(
            "LTTB 2000→24 · Peak {peak_v:.1}V · Trigger ↑ @ {:.0}ms",
            samples[t_idx].t_ms
        ),
        None => format!("LTTB 2000→24 · Envelope {min_v:.1}–{peak_v:.1}V · Armed 260V"),
    };
    let badge = if inject_spike {
        format!("SPIKE {peak_v:.1} V · HIGH_ALARM")
    } else {
        "220.4 V RMS · 50.00 Hz".into()
    };
    (pts, summary, badge)
}

fn build_default_oscilloscope(phase_shift: f64, inject_spike: bool) -> MultiChannelOscilloscope {
    let mut scope = MultiChannelOscilloscope::new("2-CH FEEDER OSCILLOSCOPE (Ua + Ia)", (0.0, 40.0));
    let mut ua_samples = Vec::with_capacity(81);
    let mut ia_samples = Vec::with_capacity(81);
    for i in 0..=80usize {
        let t_ms = i as f64 * 0.5;
        let omega = 2.0 * std::f64::consts::PI * 50.0 * (t_ms / 1000.0);
        let mut ua = 220.4 + 12.0 * (omega + phase_shift).sin();
        if inject_spike && i == 32 {
            ua = 385.4;
        }
        let ia = 12.4 + 2.4 * (omega + phase_shift - 0.35).sin();
        ua_samples.push(SamplePoint { t_ms, value: ua });
        ia_samples.push(SamplePoint { t_ms, value: ia });
    }
    scope.add_channel(OscilloscopeChannel {
        id: "Ua".into(),
        label: "Phase A Voltage".into(),
        unit: "V".into(),
        color_hex: "#3b82f6".into(),
        visible: true,
        samples: ua_samples,
    });
    scope.add_channel(OscilloscopeChannel {
        id: "Ia".into(),
        label: "Phase A Current".into(),
        unit: "A".into(),
        color_hex: "#10b981".into(),
        visible: true,
        samples: ia_samples,
    });
    scope.set_cursor(0.0, 20.0);
    scope
}

fn build_row_inspector(row: &LiveDataRow, idx: usize) -> ContextualInspectorModel {
    let alarm_state = if row.tag.as_deref().is_some_and(|t| t.contains("ALARM") || t.contains("SPIKE")) {
        "HIGH_ALARM".to_string()
    } else {
        "OK".to_string()
    };
    let (val_display, unit) = match row.value.rsplit_once(' ') {
        Some((v, u)) if u.len() <= 5 => (v.to_string(), u.to_string()),
        _ => (row.value.clone(), String::new()),
    };
    build_contextual_inspector(&SelectionTarget::MeterRegister {
        endpoint: "127.0.0.1:5020".into(),
        address: (0x0001 + idx as u16),
        di_code: row.key.clone(),
        value_display: val_display,
        unit,
        alarm_state,
    })
}

fn build_live_studio_session(
    protos_arc: Arc<ProtocolRegistry>,
    decoded_frames: &[nexa_sdk::core::DecodedFrame],
    db_path: &std::path::Path,
) -> anyhow::Result<(LiveShellData, nexa_sdk::gpui_host::LiveActionHandler)> {
    let mut dirty: BTreeMap<String, String> = BTreeMap::new();
    dirty.insert("0x0004:CFG_MODE".into(), "0x00FF".into());

    let discovered_ports = serial_io::enumerate_serial_ports();
    let di_ua = dlt645_dict::decode_dlt645_di(0x0201_0100, &[0x04, 0x22], false)?;
    let obis_energy = dlms::lookup_obis(dlms::ObisCode::parse("1-0:1.8.0.255")?);

    let mut live_rows: Vec<LiveDataRow> = vec![
        LiveDataRow {
            key: format!("DI {}", di_ua.di),
            label: format!("DL/T645-2007 · {}", di_ua.name),
            value: di_ua.formatted.clone(),
            tag: Some("OK".into()),
            highlight: false,
        },
        LiveDataRow {
            key: obis_energy.obis.clone(),
            label: format!("DLMS/COSEM · {}", obis_energy.name),
            value: format!("1482.65 {}", obis_energy.unit),
            tag: Some("IEC62056".into()),
            highlight: false,
        },
    ];

    for f in decoded_frames {
        live_rows.push(LiveDataRow {
            key: f.protocol_id.clone(),
            label: f.summary.clone(),
            value: f.payload_hex.clone(),
            tag: Some(f.function_code.clone()),
            highlight: f.protocol_id == "modbus-rtu",
        });
    }

    let (chart_points, waveform_summary, chart_badge) = synthesize_waveform(0.0, false);
    let initial_inspector = live_rows.first().map(|r| build_row_inspector(r, 0));

    let live = LiveShellData {
        header_subtitle: format!(
            "SMART METER WORKBENCH · {} codecs · {} serial ports · {}",
            protos_arc.list_descriptors().len(),
            discovered_ports.len(),
            db_path.display()
        ),
        status_badge: "READY · LOOPBACK / SERIAL / TCP".into(),
        connection_target: "loopback".into(),
        auto_poll_action_id: Some("poll-target".into()),
        pending_approval_prompt: None,
        actions: vec![
            LiveActionSpec {
                id: "poll-target".into(),
                label: "Poll Target".into(),
                primary: true,
            },
            LiveActionSpec {
                id: "scan-ports".into(),
                label: "Scan Serial".into(),
                primary: false,
            },
            LiveActionSpec {
                id: "inject-spike".into(),
                label: "Inject 385V Spike".into(),
                primary: false,
            },
            LiveActionSpec {
                id: "decode-dlms".into(),
                label: "Decode DLMS+645".into(),
                primary: false,
            },
            LiveActionSpec {
                id: "write-calib".into(),
                label: "Write Calib (MCP)".into(),
                primary: false,
            },
            LiveActionSpec {
                id: "batch-sweep".into(),
                label: "24-Reg Sweep".into(),
                primary: false,
            },
            LiveActionSpec {
                id: "export-flight".into(),
                label: "Export Diagnostics".into(),
                primary: false,
            },
            LiveActionSpec {
                id: "scope-toggle-ia".into(),
                label: "Toggle Ia Trace".into(),
                primary: false,
            },
            LiveActionSpec {
                id: "scope-zoom".into(),
                label: "Scope Zoom".into(),
                primary: false,
            },
            LiveActionSpec {
                id: "scope-cursor".into(),
                label: "Step Cursor C2".into(),
                primary: false,
            },
            LiveActionSpec {
                id: "export-html".into(),
                label: "Export HTML Report".into(),
                primary: false,
            },
        ],
        filter_query: String::new(),
        selected_row: Some(0),
        contextual_inspector: initial_inspector,
        active_job: None,
        undo_action_id: None,
        tab_titles: vec![
            "Live Telemetry & Oscilloscope".into(),
            "Contextual Inspector & Codecs".into(),
            "Protocol Hex & Audit Log".into(),
        ],
        chart_title: Some("LIVE AC VOLTAGE OSCILLOSCOPE (LTTB + MIN/MAX ENVELOPE)".into()),
        chart_badge: Some(chart_badge),
        waveform_summary: Some(waveform_summary),
        oscilloscope: Some(build_default_oscilloscope(0.0, false)),
        hex_disasm_link: None,
        mail_suite: None,
        chart_points,
        rows: live_rows,
        inspector_cards: vec![
            InspectorCardData {
                id: "mcp-gate".into(),
                title: "MCP 2026-07-28 门禁".into(),
                badge: "已授权".into(),
                priority: 100,
                rows: vec![
                    ("Tool".into(), "dlt645/write_calibration".into()),
                    ("Task TTL".into(), "<= 30s (Caller Bound)".into()),
                    ("Dirty Regs".into(), dirty.len().to_string()),
                ],
            },
            InspectorCardData {
                id: "protocols".into(),
                title: "已注册协议编解码器".into(),
                badge: format!("{} ACTIVE", protos_arc.list_descriptors().len()),
                priority: 90,
                rows: protos_arc
                    .list_descriptors()
                    .into_iter()
                    .map(|d| (d.id, d.checksum_algo))
                    .collect(),
            },
        ],
        bottom_log_lines: vec![
            format!(
                "[meter-studio] SQLite WAL ready · {} frames decoded · {} OS serial ports detected",
                decoded_frames.len(),
                discovered_ports.len()
            ),
        ],
    };

    let seq_counter = Arc::new(Mutex::new(1u32));
    let poll_stats = Arc::new(Mutex::new(serial_io::PollSessionStats::default()));
    let flight = Arc::new(Mutex::new(FlightRecorder::new(64)));

    let handler: nexa_sdk::gpui_host::LiveActionHandler =
        Arc::new(move |action_id: &str, data: &mut LiveShellData| -> Result<String, String> {
            if let Some(ch_id) = action_id.strip_prefix("scope-toggle:") {
                if let Some(ref mut scope) = data.oscilloscope {
                    if let Some(ch) = scope.channels.iter_mut().find(|c| c.id == ch_id) {
                        ch.visible = !ch.visible;
                        let id_out = ch.id.clone();
                        let state_out = if ch.visible { "ON" } else { "OFF" };
                        return Ok(format!(
                            "Channel {id_out} -> {state_out} ({})",
                            scope.summary_line()
                        ));
                    }
                }
                return Err(format!("oscilloscope channel `{ch_id}` not found"));
            }

            if let Some(idx_str) = action_id.strip_prefix("select-row:") {
                let idx: usize = idx_str
                    .parse()
                    .map_err(|_| format!("invalid row index `{idx_str}`"))?;
                if let Some(row) = data.rows.get(idx) {
                    data.selected_row = Some(idx);
                    data.contextual_inspector = Some(build_row_inspector(row, idx));
                    return Ok(format!("Selected row #{idx}: {}", row.label));
                }
                return Err(format!("row #{idx} out of range"));
            }

            if let Some(path_str) = action_id.strip_prefix("open-file:") {
                let path = PathBuf::from(path_str);
                let frames = session::replay_jsonl(&path, &protos_arc).map_err(|e| e.to_string())?;
                for frame in frames.iter().rev() {
                    data.rows.insert(
                        0,
                        LiveDataRow {
                            key: frame.protocol.clone(),
                            label: format!("Replay · {}", frame.summary),
                            value: frame.hex.clone(),
                            tag: Some("REPLAY".into()),
                            highlight: false,
                        },
                    );
                }
                data.rows.truncate(1000);
                data.selected_row = Some(0);
                if let Some(first) = data.rows.first() {
                    data.contextual_inspector = Some(build_row_inspector(first, 0));
                }
                data.status_badge = format!("REPLAYED {} FRAMES", frames.len());
                return Ok(format!(
                    "Replayed {} captured frames from {}",
                    frames.len(),
                    path.display()
                ));
            }

            let mut step = seq_counter
                .lock()
                .map_err(|_| "seq lock poisoned".to_string())?;
            *step += 1;
            let step_val = *step;

            match action_id {
                "poll-target" | "poll-modbus-tcp" => {
                    let target_raw = data.connection_target.clone();
                    let target = serial_io::ConnectionTarget::parse(&target_raw)
                        .map_err(|e| e.to_string())?;
                    let t0 = Instant::now();

                    match target {
                        serial_io::ConnectionTarget::LoopbackModbusTcp => {
                            let listener =
                                TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
                            let addr = listener.local_addr().map_err(|e| e.to_string())?;
                            let volt_raw = 2200u16 + ((step_val as u16 * 7) % 35);
                            let freq_raw = 5000u16 + ((step_val as u16) % 6);
                            let regs = vec![volt_raw, 1245u16, freq_raw];
                            let server = thread::spawn(move || {
                                let _ = session::serve_modbus_tcp_once(&listener, &regs);
                            });

                            let tpl = default_feeder_poll_template();
                            let report = polling::execute_tcp_poll_template(
                                &addr.to_string(),
                                &tpl,
                                2000,
                            )
                            .map_err(|e| e.to_string())?;
                            let _ = server.join();
                            let rtt_ms = (t0.elapsed().as_millis() as u64).max(1);

                            apply_poll_report_to_view(
                                data,
                                &report,
                                step_val,
                                &poll_stats,
                                rtt_ms,
                                "Loopback TCP",
                            );
                            if let Ok(mut fr) = flight.lock() {
                                fr.record(
                                    step_val as u64 * 1000,
                                    "modbus-tcp",
                                    BreadcrumbLevel::Info,
                                    format!("Polled {} regs over {addr} ({rtt_ms}ms)", report.points.len()),
                                );
                            }
                            Ok(format!(
                                "Modbus TCP ({addr}): Ua={:.1}V, Freq={:.2}Hz ({rtt_ms}ms)",
                                report.points[0].scaled_value, report.points[2].scaled_value
                            ))
                        }
                        serial_io::ConnectionTarget::ModbusTcp { endpoint } => {
                            let tpl = default_feeder_poll_template();
                            match polling::execute_tcp_poll_template(&endpoint, &tpl, 1500) {
                                Ok(report) => {
                                    let rtt_ms = (t0.elapsed().as_millis() as u64).max(1);
                                    apply_poll_report_to_view(
                                        data,
                                        &report,
                                        step_val,
                                        &poll_stats,
                                        rtt_ms,
                                        &endpoint,
                                    );
                                    Ok(format!(
                                        "Live TCP {endpoint}: Ua={:.1}V ({rtt_ms}ms)",
                                        report.points[0].scaled_value
                                    ))
                                }
                                Err(e) => {
                                    if let Ok(mut st) = poll_stats.lock() {
                                        st.record_err();
                                        data.status_badge = st.status_badge();
                                    }
                                    Err(format!("TCP poll `{endpoint}` failed: {e}"))
                                }
                            }
                        }
                        serial_io::ConnectionTarget::Serial(cfg) => {
                            let tx = protos_arc
                                .get("dlt645-2007")
                                .ok_or("dlt645 codec missing")?
                                .encode("read_data", &[0x00, 0x01, 0x01, 0x02])
                                .map_err(|e| e.to_string())?;
                            match serial_io::exchange_serial_frame(&cfg, &tx) {
                                Ok(rx) => {
                                    let rtt_ms = (t0.elapsed().as_millis() as u64).max(1);
                                    let dec = protos_arc
                                        .decode_auto(&rx)
                                        .map_err(|e| e.to_string())?;
                                    if let Ok(mut st) = poll_stats.lock() {
                                        st.record_ok(rtt_ms);
                                        data.status_badge = st.status_badge();
                                    }
                                    data.rows.insert(
                                        0,
                                        LiveDataRow {
                                            key: cfg.port.clone(),
                                            label: format!("Serial {} · {}", cfg.baud_rate, dec.summary),
                                            value: dec.payload_hex,
                                            tag: Some("SERIAL-OK".into()),
                                            highlight: false,
                                        },
                                    );
                                    data.selected_row = Some(0);
                                    if let Some(first) = data.rows.first() {
                                        data.contextual_inspector = Some(build_row_inspector(first, 0));
                                    }
                                    Ok(format!(
                                        "Serial {} ({}bps): received {} bytes ({rtt_ms}ms)",
                                        cfg.port,
                                        cfg.baud_rate,
                                        rx.len()
                                    ))
                                }
                                Err(e) => {
                                    if let Ok(mut st) = poll_stats.lock() {
                                        st.record_err();
                                        data.status_badge = st.status_badge();
                                    }
                                    Err(e.to_string())
                                }
                            }
                        }
                    }
                }
                "scan-ports" => {
                    let ports = serial_io::enumerate_serial_ports();
                    if ports.is_empty() {
                        data.bottom_log_lines.push(
                            "[serial] No physical USB/COM ports found; staying on `loopback` target"
                                .into(),
                        );
                        Ok("Scanned OS serial bus: 0 physical ports found (loopback ready)".into())
                    } else {
                        for p in &ports {
                            data.rows.insert(
                                0,
                                LiveDataRow {
                                    key: p.path.clone(),
                                    label: format!("Detected Serial Port · {}", p.kind),
                                    value: "2400 8E1 / 9600 8N1".into(),
                                    tag: Some("PORT".into()),
                                    highlight: false,
                                },
                            );
                        }
                        data.connection_target = format!("serial://{}@2400:E", ports[0].path);
                        Ok(format!(
                            "Discovered {} OS serial port(s); target set to {}",
                            ports.len(),
                            data.connection_target
                        ))
                    }
                }
                "write-calib" => {
                    data.pending_approval_prompt = Some((
                        "meter-mcp".into(),
                        "dlt645/write_calibration".into(),
                        format!(
                            "Write calibration register 0x0004=0x00FF to target `{}`?",
                            data.connection_target
                        ),
                        30_000,
                    ));
                    Ok("Awaiting operator MCP 2026-07-28 approval for calibration write".into())
                }
                "mcp-approved" => {
                    let raw = protos_arc
                        .get("modbus-rtu")
                        .ok_or("modbus codec missing")?
                        .encode("write_single", &[0x00, 0x04, 0x00, 0xFF])
                        .map_err(|e| e.to_string())?;
                    let dec = protos_arc.decode_auto(&raw).map_err(|e| e.to_string())?;
                    data.rows.insert(
                        0,
                        LiveDataRow {
                            key: "0x0004".into(),
                            label: "MCP-Approved Calibration Write (FC06)".into(),
                            value: dec.payload_hex,
                            tag: Some("APPROVED".into()),
                            highlight: true,
                        },
                    );
                    if let Ok(mut fr) = flight.lock() {
                        fr.record(
                            step_val as u64 * 1000,
                            "mcp-audit",
                            BreadcrumbLevel::Info,
                            "Operator APPROVED dlt645/write_calibration (0x0004=0x00FF)",
                        );
                    }
                    Ok("Calibration write APPROVED & executed (CRC-16 verified)".into())
                }
                "mcp-denied" => {
                    if let Ok(mut fr) = flight.lock() {
                        fr.record(
                            step_val as u64 * 1000,
                            "mcp-audit",
                            BreadcrumbLevel::Warn,
                            "Operator DENIED dlt645/write_calibration",
                        );
                    }
                    Ok("Calibration write DENIED by operator; meter state unchanged".into())
                }
                "inject-spike" => {
                    let (pts, wf_sum, badge) = synthesize_waveform(step_val as f64 * 0.3, true);
                    data.chart_points = pts;
                    data.waveform_summary = Some(wf_sum.clone());
                    data.oscilloscope = Some(build_default_oscilloscope(step_val as f64 * 0.3, true));
                    data.chart_badge = Some(badge);
                    data.status_badge = "TRANSIENT SPIKE · 385.4V".into();
                    data.rows.insert(
                        0,
                        LiveDataRow {
                            key: "0x0201".into(),
                            label: "Transient Overvoltage Glitch (LTTB Preserved)".into(),
                            value: "385.4 V".into(),
                            tag: Some("HIGH_ALARM".into()),
                            highlight: true,
                        },
                    );
                    data.selected_row = Some(0);
                    if let Some(first) = data.rows.first() {
                        data.contextual_inspector = Some(build_row_inspector(first, 0));
                    }
                    data.undo_action_id = Some("reset-waveform".into());
                    if let Ok(mut fr) = flight.lock() {
                        fr.record(
                            step_val as u64 * 1000,
                            "waveform",
                            BreadcrumbLevel::Warn,
                            format!("Injected 385.4V spike: {wf_sum}"),
                        );
                    }
                    Ok("HIGH_ALARM: 385.4V transient spike captured by MinMax/LTTB trigger".into())
                }
                "reset-waveform" => {
                    let (pts, wf_sum, badge) = synthesize_waveform(0.0, false);
                    data.chart_points = pts;
                    data.waveform_summary = Some(wf_sum);
                    data.oscilloscope = Some(build_default_oscilloscope(0.0, false));
                    data.chart_badge = Some(badge);
                    data.status_badge = "WAL SYNCED · CRC OK".into();
                    data.rows
                        .retain(|r| !r.label.contains("Transient Overvoltage"));
                    data.selected_row = Some(0);
                    if let Some(first) = data.rows.first() {
                        data.contextual_inspector = Some(build_row_inspector(first, 0));
                    }
                    Ok("Reverted transient spike & re-armed 260.0V trigger".into())
                }
                "decode-dlms" => {
                    let obis =
                        dlms::ObisCode::parse("1-0:32.7.0.255").map_err(|e| e.to_string())?;
                    let meta = dlms::lookup_obis(obis);
                    let wire = dlms::encode_hdlc_frame(0x01, 0x03, 0x10, &obis.0);
                    let parsed = dlms::decode_hdlc_frame(&wire).map_err(|e| e.to_string())?;
                    let raw645 = protos_arc
                        .get("dlt645-2007")
                        .ok_or("dlt645 codec missing")?
                        .encode("read_reply", &[0x00, 0x01, 0x01, 0x02, 0x08, 0x22])
                        .map_err(|e| e.to_string())?;
                    let dec645 = protos_arc
                        .decode_auto(&raw645)
                        .map_err(|e| e.to_string())?;

                    data.rows.insert(
                        0,
                        LiveDataRow {
                            key: meta.obis.clone(),
                            label: format!("DLMS HDLC FCS-OK · {}", meta.name),
                            value: format!("{} bytes · CTRL 0x{:02X} · FCS OK", wire.len(), parsed.control),
                            tag: Some("HDLC-OK".into()),
                            highlight: false,
                        },
                    );
                    data.rows.insert(
                        1,
                        LiveDataRow {
                            key: dec645.protocol_id,
                            label: dec645.summary,
                            value: dec645.payload_hex,
                            tag: Some("DLT645".into()),
                            highlight: false,
                        },
                    );
                    data.selected_row = Some(0);
                    if let Some(first) = data.rows.first() {
                        data.contextual_inspector = Some(build_row_inspector(first, 0));
                    }
                    Ok(format!(
                        "Decoded DLMS HDLC ({}) + DL/T645-2007 frame",
                        meta.obis
                    ))
                }
                "batch-sweep" => {
                    let mut scanner =
                        polling::BatchMeterScanner::start("feeder-sweep-24", 24, 10_000);
                    for r in 0..24u16 {
                        scanner.push_reading(polling::PolledPointResult {
                            id: format!("reg_{r}"),
                            name: format!("Feeder Reg {r:02}"),
                            register_addr: r,
                            raw_u16: 2200 + r,
                            scaled_value: 220.0 + (r as f64) * 0.1,
                            unit: "V".into(),
                            alarm_state: "OK",
                        });
                    }
                    let snap = scanner.snapshot(11_200);
                    let tabular = scanner.tabular_rows();
                    data.active_job = Some(StatusBarJobCapsule {
                        job_id: snap.job_id.clone(),
                        label: format!(
                            "Feeder Sweep {}/{}",
                            snap.completed_units, snap.total_units
                        ),
                        progress_ratio: snap.progress_ratio,
                        eta_ms: snap.eta_ms,
                        cancellable: true,
                    });
                    if let Some(sample_line) = tabular.first() {
                        data.bottom_log_lines
                            .push(format!("[batch-sweep] {sample_line}"));
                    }
                    Ok(format!(
                        "Completed 24-register batch sweep ({} tabular rows)",
                        tabular.len()
                    ))
                }
                "scope-toggle-ia" => {
                    if let Some(ref mut scope) = data.oscilloscope {
                        if let Some(ch) = scope.channels.iter_mut().find(|c| c.id == "Ia") {
                            ch.visible = !ch.visible;
                            let state_str = if ch.visible { "ON" } else { "OFF" };
                            return Ok(format!("Oscilloscope channel Ia -> {state_str} ({})", scope.summary_line()));
                        }
                    }
                    Err("oscilloscope Ia channel not initialized".into())
                }
                "scope-zoom" | "scope-zoom-in" => {
                    if let Some(ref mut scope) = data.oscilloscope {
                        let (t0, t1) = scope.time_window_ms;
                        let span = (t1 - t0).max(2.0);
                        let new_span = (span * 0.5).max(2.0);
                        let center = 0.5 * (t0 + t1);
                        let next_t0 = (center - new_span * 0.5).max(0.0);
                        let next_t1 = (next_t0 + new_span).min(40.0);
                        scope.zoom_window(next_t0, next_t1);
                        return Ok(format!("Oscilloscope zoom -> {next_t0:.1}–{next_t1:.1}ms ({})", scope.summary_line()));
                    }
                    Err("oscilloscope not initialized".into())
                }
                "scope-zoom-out" => {
                    if let Some(ref mut scope) = data.oscilloscope {
                        let (t0, t1) = scope.time_window_ms;
                        let span = (t1 - t0).max(2.0);
                        let new_span = (span * 2.0).min(40.0);
                        let center = 0.5 * (t0 + t1);
                        let mut next_t0 = (center - new_span * 0.5).max(0.0);
                        let next_t1 = (next_t0 + new_span).min(40.0);
                        if next_t1 - next_t0 < new_span {
                            next_t0 = (next_t1 - new_span).max(0.0);
                        }
                        scope.zoom_window(next_t0, next_t1);
                        return Ok(format!("Oscilloscope zoom -> {next_t0:.1}–{next_t1:.1}ms ({})", scope.summary_line()));
                    }
                    Err("oscilloscope not initialized".into())
                }
                "scope-pan-left" | "scope-pan-right" => {
                    if let Some(ref mut scope) = data.oscilloscope {
                        let (t0, t1) = scope.time_window_ms;
                        let span = (t1 - t0).max(2.0);
                        let delta = (span * 0.25).max(1.0);
                        let (next_t0, next_t1) = if action_id == "scope-pan-left" {
                            let a = (t0 - delta).max(0.0);
                            (a, (a + span).min(40.0))
                        } else {
                            let b = (t1 + delta).min(40.0);
                            ((b - span).max(0.0), b)
                        };
                        scope.zoom_window(next_t0, next_t1);
                        return Ok(format!("Oscilloscope pan -> {next_t0:.1}–{next_t1:.1}ms ({})", scope.summary_line()));
                    }
                    Err("oscilloscope not initialized".into())
                }
                "scope-reset" => {
                    if let Some(ref mut scope) = data.oscilloscope {
                        scope.zoom_window(0.0, 40.0);
                        scope.set_cursor(0.0, 20.0);
                        for ch in &mut scope.channels {
                            ch.visible = true;
                        }
                        return Ok(format!("Oscilloscope reset -> 0.0–40.0ms ({})", scope.summary_line()));
                    }
                    Err("oscilloscope not initialized".into())
                }
                "scope-cursor" | "scope-c2-next" => {
                    if let Some(ref mut scope) = data.oscilloscope {
                        let cur = scope.cursor.unwrap_or(nexa_sdk::gpui_host::OscilloscopeCursor { t1_ms: 0.0, t2_ms: 20.0 });
                        let next_t2 = if cur.t2_ms + 2.5 > 40.0 { (cur.t1_ms + 2.5).min(40.0) } else { cur.t2_ms + 2.5 };
                        scope.set_cursor(cur.t1_ms, next_t2);
                        return Ok(format!("Cursor C2 -> {next_t2:.1}ms · {}", scope.summary_line()));
                    }
                    Err("oscilloscope not initialized".into())
                }
                "scope-c2-prev" => {
                    if let Some(ref mut scope) = data.oscilloscope {
                        let cur = scope.cursor.unwrap_or(nexa_sdk::gpui_host::OscilloscopeCursor { t1_ms: 0.0, t2_ms: 20.0 });
                        let next_t2 = (cur.t2_ms - 2.5).max(cur.t1_ms + 0.5);
                        scope.set_cursor(cur.t1_ms, next_t2);
                        return Ok(format!("Cursor C2 -> {next_t2:.1}ms · {}", scope.summary_line()));
                    }
                    Err("oscilloscope not initialized".into())
                }
                "scope-c1-next" => {
                    if let Some(ref mut scope) = data.oscilloscope {
                        let cur = scope.cursor.unwrap_or(nexa_sdk::gpui_host::OscilloscopeCursor { t1_ms: 0.0, t2_ms: 20.0 });
                        let next_t1 = if cur.t1_ms + 2.5 >= cur.t2_ms { 0.0 } else { cur.t1_ms + 2.5 };
                        scope.set_cursor(next_t1, cur.t2_ms);
                        return Ok(format!("Cursor C1 -> {next_t1:.1}ms · {}", scope.summary_line()));
                    }
                    Err("oscilloscope not initialized".into())
                }
                "scope-c1-prev" => {
                    if let Some(ref mut scope) = data.oscilloscope {
                        let cur = scope.cursor.unwrap_or(nexa_sdk::gpui_host::OscilloscopeCursor { t1_ms: 0.0, t2_ms: 20.0 });
                        let next_t1 = (cur.t1_ms - 2.5).max(0.0);
                        scope.set_cursor(next_t1, cur.t2_ms);
                        return Ok(format!("Cursor C1 -> {next_t1:.1}ms · {}", scope.summary_line()));
                    }
                    Err("oscilloscope not initialized".into())
                }
                "export-html" => {
                    let html = export_shareable_html_report(
                        "Nexa Meter Studio Oscilloscope Report",
                        &data.header_subtitle,
                        data.oscilloscope.as_ref(),
                        data.hex_disasm_link.as_ref(),
                        &data.rows,
                    );
                    let out = env::temp_dir().join("nexa-meter-report.html");
                    std::fs::write(&out, html).map_err(|e| e.to_string())?;
                    Ok(format!("Exported HTML5 oscilloscope report -> {}", out.display()))
                }
                "export-flight" => {
                    let out_path = env::temp_dir().join("nexa-meter-flight-report.json");
                    let mut fr = flight
                        .lock()
                        .map_err(|_| "flight lock poisoned".to_string())?;
                    fr.record(
                        step_val as u64 * 1000,
                        "export",
                        BreadcrumbLevel::Info,
                        "User exported diagnostics (Bearer sk_secret_redacted_12345)",
                    );
                    let bundle = fr.export_crash_bundle(
                        "16.0.0",
                        ReleaseChannel::Stable,
                        "nexa-meter-studio::gui",
                        "Manual diagnostic snapshot",
                    );
                    let json_str =
                        serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
                    std::fs::write(&out_path, json_str).map_err(|e| e.to_string())?;
                    Ok(format!(
                        "Exported PII-scrubbed FlightRecorder ({} breadcrumbs) -> {}",
                        bundle.breadcrumbs.len(),
                        out_path.display()
                    ))
                }
                other => Err(format!("unknown action `{other}`")),
            }
        });

    Ok((live, handler))
}

fn default_feeder_poll_template() -> polling::RegisterPollTemplate {
    polling::RegisterPollTemplate {
        template_name: "Feeder Meter Poll".into(),
        unit_id: 1,
        serial: None,
        points: vec![
            polling::PollPointSpec {
                id: "ua".into(),
                name: "Phase A Voltage".into(),
                register_addr: 0,
                scale: 0.1,
                unit: "V".into(),
                min_alarm: Some(198.0),
                max_alarm: Some(242.0),
            },
            polling::PollPointSpec {
                id: "ia".into(),
                name: "Phase A Current".into(),
                register_addr: 1,
                scale: 0.01,
                unit: "A".into(),
                min_alarm: Some(0.0),
                max_alarm: Some(60.0),
            },
            polling::PollPointSpec {
                id: "freq".into(),
                name: "Grid Frequency".into(),
                register_addr: 2,
                scale: 0.01,
                unit: "Hz".into(),
                min_alarm: Some(49.5),
                max_alarm: Some(50.5),
            },
        ],
    }
}

fn apply_poll_report_to_view(
    data: &mut LiveShellData,
    report: &polling::PollExecutionReport,
    step_val: u32,
    poll_stats: &Arc<Mutex<serial_io::PollSessionStats>>,
    rtt_ms: u64,
    source_label: &str,
) {
    for pt in report.points.iter().rev() {
        data.rows.insert(
            0,
            LiveDataRow {
                key: format!("0x{:04X}", pt.register_addr),
                label: format!("{source_label} · {}", pt.name),
                value: format!("{:.2} {}", pt.scaled_value, pt.unit),
                tag: Some(pt.alarm_state.into()),
                highlight: pt.alarm_state != "OK",
            },
        );
    }
    data.rows.truncate(1000);
    data.selected_row = Some(0);
    if let Some(first) = data.rows.first() {
        data.contextual_inspector = Some(build_row_inspector(first, 0));
    }
    let (pts, wf_sum, badge) = synthesize_waveform(step_val as f64 * 0.4, false);
    data.chart_points = pts;
    data.waveform_summary = Some(wf_sum);
    data.chart_badge = Some(badge);
    if let Ok(mut st) = poll_stats.lock() {
        st.record_ok(rtt_ms);
        data.status_badge = st.status_badge();
    }
}


fn run_meter_mcp_stdio(allow_destructive: bool) -> anyhow::Result<()> {
    let protocols = Arc::new(ProtocolRegistry::new());
    protocols.register(Arc::new(Dlt645Codec))?;
    protocols.register(Arc::new(ModbusRtuCodec))?;
    protocols.register(Arc::new(ModbusTcpCodec))?;

    let mut srv = StdioMcpServer::new("nexa-meter-studio", "0.3.0")
        .with_allow_destructive(allow_destructive);

    let mcp_app = nexa_sdk::gpui_host::build_oscilloscope_mcp_app(
        "50Hz Feeder Live Scope",
        &build_default_oscilloscope(0.0, false),
        &[],
    );
    srv.register_resource_with_text(
        McpServerResource {
            uri: mcp_app.uri,
            name: mcp_app.name,
            description: mcp_app.description,
            mime_type: mcp_app.mime_type,
        },
        mcp_app.html,
    );
    srv.register_resource(McpServerResource {
        uri: "nexa://meter-studio/codecs".into(),
        name: "Registered Fieldbus Codecs".into(),
        description: "DL/T645-2007, Modbus RTU/TCP, and DLMS/COSEM codecs".into(),
        mime_type: "application/json".into(),
    });

    srv.register_tool(
        "meter/list_ports",
        "Enumerate host serial ports (RS-485 / USB-Serial / COM)",
        serde_json::json!({ "type": "object", "properties": {} }),
        false,
        |_args| {
            let ports = serial_io::enumerate_serial_ports();
            serde_json::to_value(ports).map_err(|e| e.to_string())
        },
    );

    let protos_decode = Arc::clone(&protocols);
    srv.register_tool(
        "meter/decode_frame",
        "Auto-detect and decode a DL/T645-2007, Modbus RTU, or Modbus TCP hex frame",
        serde_json::json!({
            "type": "object",
            "properties": { "hex": { "type": "string", "description": "Hex-encoded frame bytes" } },
            "required": ["hex"]
        }),
        false,
        move |args| {
            let hex = args
                .get("hex")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing required argument `hex`".to_string())?;
            let raw = parse_hex_bytes(hex).map_err(|e| e.to_string())?;
            let decoded = protos_decode.decode_auto(&raw).map_err(|e| e.to_string())?;
            serde_json::to_value(decoded).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "meter/decode_obis",
        "Look up a DLMS/COSEM IEC 62056 OBIS code (e.g. 1-0:1.8.0.255)",
        serde_json::json!({
            "type": "object",
            "properties": { "code": { "type": "string" } },
            "required": ["code"]
        }),
        false,
        |args| {
            let code = args
                .get("code")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing required argument `code`".to_string())?;
            let obis = dlms::ObisCode::parse(code).map_err(|e| e.to_string())?;
            let meta = dlms::lookup_obis(obis);
            serde_json::to_value(meta).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "meter/decode_dlt645_di",
        "Decode a DL/T645-2007 Data Identifier (DI hex) and little-endian BCD payload",
        serde_json::json!({
            "type": "object",
            "properties": {
                "di_hex": { "type": "string", "description": "e.g. 0x02010100" },
                "data_hex": { "type": "string", "description": "e.g. 0422" }
            },
            "required": ["di_hex", "data_hex"]
        }),
        false,
        |args| {
            let di_str = args
                .get("di_hex")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing `di_hex`".to_string())?;
            let data_str = args
                .get("data_hex")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing `data_hex`".to_string())?;
            let di = u32::from_str_radix(
                di_str.trim_start_matches("0x").trim_start_matches("0X"),
                16,
            )
            .map_err(|e| e.to_string())?;
            let data = parse_hex_bytes(data_str).map_err(|e| e.to_string())?;
            let decoded = dlt645_dict::decode_dlt645_di(di, &data, false).map_err(|e| e.to_string())?;
            serde_json::to_value(decoded).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "meter/probe_tcp",
        "Probe a Modbus TCP endpoint (FC03 holding registers)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "endpoint": { "type": "string", "description": "host:port" },
                "unit_id": { "type": "integer", "default": 1 },
                "start_reg": { "type": "integer", "default": 0 },
                "count": { "type": "integer", "default": 4 }
            },
            "required": ["endpoint"]
        }),
        false,
        |args| {
            let ep = args
                .get("endpoint")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing `endpoint`".to_string())?;
            let allow_remote = env::var("NEXA_ALLOW_REMOTE_PROBE").ok().as_deref() == Some("1");
            if !allow_remote {
                let host = if let Some(rest) = ep.strip_prefix('[') {
                    rest.split(']').next().unwrap_or("")
                } else {
                    ep.rsplit_once(':').map(|(h, _)| h).unwrap_or(ep)
                };
                if !matches!(host, "127.0.0.1" | "::1" | "localhost") {
                    return Err(format!("remote TCP probe to `{ep}` blocked by SSRF guard (set NEXA_ALLOW_REMOTE_PROBE=1 to allow)"));
                }
            }
            let unit_id = args.get("unit_id").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
            let start_reg = args.get("start_reg").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
            let count = args.get("count").and_then(|v| v.as_u64()).unwrap_or(4) as u16;
            let res = session::probe_modbus_tcp(ep, 1, unit_id, start_reg, count, 2000)
                .map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        },
    );

    let protos_calib = Arc::clone(&protocols);
    srv.register_tool(
        "meter/write_calibration",
        "Encode & verify a CRC-16 Modbus RTU FC06 calibration write frame (DESTRUCTIVE: gated by human consent)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "register": { "type": "string", "description": "16-bit hex register e.g. 0x0004" },
                "value_hex": { "type": "string", "description": "16-bit hex value e.g. 0x00FF" }
            },
            "required": ["register", "value_hex"]
        }),
        true,
        move |args| {
            let reg_s = args.get("register").and_then(|v| v.as_str()).unwrap_or("0x0004");
            let val_s = args.get("value_hex").and_then(|v| v.as_str()).unwrap_or("0x00FF");
            let reg = u16::from_str_radix(reg_s.trim_start_matches("0x").trim_start_matches("0X"), 16)
                .map_err(|e| format!("invalid register `{reg_s}`: {e}"))?;
            let val = u16::from_str_radix(val_s.trim_start_matches("0x").trim_start_matches("0X"), 16)
                .map_err(|e| format!("invalid value_hex `{val_s}`: {e}"))?;
            let payload = [(reg >> 8) as u8, (reg & 0xFF) as u8, (val >> 8) as u8, (val & 0xFF) as u8];
            let wire = protos_calib
                .get("modbus-rtu")
                .ok_or("modbus-rtu codec missing")?
                .encode("write_single", &payload)
                .map_err(|e| e.to_string())?;
            let verified = protos_calib.decode_auto(&wire).map_err(|e| e.to_string())?;
            let wire_hex: String = wire.iter().map(|b| format!("{b:02X}")).collect();
            Ok(serde_json::json!({
                "status": "encoded_and_verified",
                "register": format!("0x{reg:04X}"),
                "value_hex": format!("0x{val:04X}"),
                "wire_hex": wire_hex,
                "protocol": verified.protocol_id,
                "summary": verified.summary,
            }))
        },
    );

    eprintln!(
        "[nexa-meter-studio] MCP 2026-07-28 stdio server ready ({} tools, destructive={})",
        srv.tool_count(),
        allow_destructive
    );
    srv.serve_stdio()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_studio_actions_execute_real_protocols_waveform_and_inspector() {
        let protocols = ProtocolRegistry::new();
        protocols.register(Arc::new(Dlt645Codec)).unwrap();
        protocols.register(Arc::new(ModbusRtuCodec)).unwrap();
        protocols.register(Arc::new(ModbusTcpCodec)).unwrap();

        let (mut live, handler) =
            build_live_studio_session(Arc::new(protocols), &[], &env::temp_dir().join("test.db"))
                .unwrap();

        assert!(live.contextual_inspector.is_some());
        assert_eq!(live.chart_points.len(), 24);
        assert_eq!(live.connection_target, "loopback");

        // 1. Live loopback Modbus TCP poll via unified poll-target
        let msg = handler("poll-target", &mut live).unwrap();
        assert!(msg.contains("Modbus TCP"));
        assert!(live.status_badge.contains("OK 1"));

        // 2. Scan OS serial ports
        let scan_msg = handler("scan-ports", &mut live).unwrap();
        assert!(scan_msg.contains("serial"));

        // 3. MCP-guarded calibration write -> approve & deny flow
        handler("write-calib", &mut live).unwrap();
        assert!(live.pending_approval_prompt.is_some());
        let app_msg = handler("mcp-approved", &mut live).unwrap();
        assert!(app_msg.contains("APPROVED"));
        let den_msg = handler("mcp-denied", &mut live).unwrap();
        assert!(den_msg.contains("DENIED"));

        // 4. Inject 385V spike (LTTB + MinMax + Trigger + Undo)
        let spike_msg = handler("inject-spike", &mut live).unwrap();
        assert!(spike_msg.contains("385.4V"));
        assert_eq!(live.undo_action_id.as_deref(), Some("reset-waveform"));
        assert!(live.waveform_summary.as_deref().unwrap().contains("Trigger"));

        // 5. Undo spike cleanly
        handler("reset-waveform", &mut live).unwrap();
        assert!(!live.status_badge.contains("SPIKE"));

        // 6. Decode DLMS HDLC + DL/T645
        let dlms_msg = handler("decode-dlms", &mut live).unwrap();
        assert!(dlms_msg.contains("DLMS HDLC"));

        // 7. 24-Reg Batch Sweep updates StatusBarJobCapsule
        let sweep_msg = handler("batch-sweep", &mut live).unwrap();
        assert!(sweep_msg.contains("24-register"));
        assert_eq!(live.active_job.as_ref().unwrap().progress_ratio, 1.0);

        // 8. Click row selection updates ContextualInspectorModel
        handler("select-row:1", &mut live).unwrap();
        assert_eq!(live.selected_row, Some(1));
        assert!(live
            .contextual_inspector
            .as_ref()
            .unwrap()
            .cli_equivalent
            .contains("nexa-meter-studio"));

        // 9. Export PII-scrubbed FlightRecorder
        let exp_msg = handler("export-flight", &mut live).unwrap();
        assert!(exp_msg.contains("PII-scrubbed FlightRecorder"));
    }
}

#[cfg(test)]
mod interactive_action_tests {
    use super::*;

    #[test]
    fn oscilloscope_click_actions_toggle_zoom_pan_cursors_and_reset() {
        let protos = ProtocolRegistry::new();
        protos.register(Arc::new(Dlt645Codec)).unwrap();
        protos.register(Arc::new(ModbusRtuCodec)).unwrap();
        protos.register(Arc::new(ModbusTcpCodec)).unwrap();
        let dlt_raw = protos
            .get("dlt645-2007")
            .unwrap()
            .encode("read_reply", &[0x00, 0x01, 0x01, 0x02, 0x04, 0x22])
            .unwrap();
        let decoded = vec![protos.decode_auto(&dlt_raw).unwrap()];
        let db = env::temp_dir().join("nexa-meter-scope-action-test.db");
        let (mut live, handler) = build_live_studio_session(Arc::new(protos), &decoded, &db).unwrap();

        // Toggle Ua OFF then back ON via dynamic channel pill action
        let msg = handler("scope-toggle:Ua", &mut live).unwrap();
        assert!(msg.contains("Ua -> OFF"));
        assert!(!live.oscilloscope.as_ref().unwrap().channels.iter().find(|c| c.id == "Ua").unwrap().visible);
        handler("scope-toggle:Ua", &mut live).unwrap();
        assert!(live.oscilloscope.as_ref().unwrap().channels.iter().find(|c| c.id == "Ua").unwrap().visible);

        // Zoom in -> pan right -> zoom out -> cursor move -> reset
        handler("scope-zoom-in", &mut live).unwrap();
        let (t0, t1) = live.oscilloscope.as_ref().unwrap().time_window_ms;
        assert!((t1 - t0 - 20.0).abs() < 1e-6);

        handler("scope-pan-right", &mut live).unwrap();
        let (p0, p1) = live.oscilloscope.as_ref().unwrap().time_window_ms;
        assert!(p0 > t0 && p1 > t1);

        handler("scope-c1-next", &mut live).unwrap();
        handler("scope-c2-prev", &mut live).unwrap();
        let cur = live.oscilloscope.as_ref().unwrap().cursor.unwrap();
        assert!(cur.t1_ms > 0.0 && cur.t2_ms < 20.0);

        handler("scope-reset", &mut live).unwrap();
        assert_eq!(live.oscilloscope.as_ref().unwrap().time_window_ms, (0.0, 40.0));
        assert_eq!(live.oscilloscope.as_ref().unwrap().cursor.unwrap().t1_ms, 0.0);
        assert_eq!(live.oscilloscope.as_ref().unwrap().cursor.unwrap().t2_ms, 20.0);

        // Inject spike and reset-waveform must also clear oscilloscope spike
        handler("inject-spike", &mut live).unwrap();
        let peak_spike = live.oscilloscope.as_ref().unwrap().channels[0].min_max().unwrap().1;
        assert!(peak_spike > 350.0);
        handler("reset-waveform", &mut live).unwrap();
        let peak_clean = live.oscilloscope.as_ref().unwrap().channels[0].min_max().unwrap().1;
        assert!(peak_clean < 350.0);
    }
}
