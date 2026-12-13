mod analysis;
mod mem_map;
mod cortex_m;
mod parsers;
mod symbols;

use std::env;
use std::fs;
use std::path::PathBuf;

use anyhow::Context;
use nexa_sdk::core::{AppArchetype, InspectorCardData};
use nexa_sdk::gpui_host::{LiveActionSpec, LiveDataRow, LiveShellData};
use std::sync::{Arc, Mutex};
use nexa_sdk::NexaAppBuilder;
use parsers::{format_hex_window, parse_elf64, parse_elf64_sections, parse_intel_hex, parse_macho_header, parse_pcap, parse_pcapng, parse_pe_header};

fn print_usage() {
    println!(
        "nexa-binary-inspector — Native Zero-Copy PCAP / ELF64 / Intel HEX / Binary Inspector\n\n\
         USAGE:\n\
         \tnexa-binary-inspector <file-path> [--offset <bytes>] [--rows <N>] [--headless] [--json]\n\
         \tnexa-binary-inspector --help"
    );
}

fn inspect_file_to_live_data(
    path: &PathBuf,
    offset: usize,
    max_rows: usize,
) -> anyhow::Result<(LiveShellData, serde_json::Value)> {
    let raw = fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("binary")
        .to_string();

    let mut rows = Vec::new();
    let mut cards = Vec::new();
    let format_kind: String;
    let summary_json: serde_json::Value;

    if raw.len() >= 4 && &raw[0..4] == b"\x7FELF" && raw.get(4) == Some(&2) {
        let hdr = parse_elf64(&raw)?;
        let sections = parse_elf64_sections(&raw).unwrap_or_default();
        let _ = parse_pcapng(&[]);
        format_kind = format!("ELF64 · {}", hdr.machine);
        cards.push(InspectorCardData {
            id: "elf64".into(),
            title: "ELF64 BINARY HEADER".into(),
            badge: hdr.machine.clone(),
            priority: 100,
            rows: vec![
                ("Endianness".into(), if hdr.little_endian { "Little-Endian" } else { "Big-Endian" }.into()),
                ("Entry Point".into(), format!("0x{:016X}", hdr.entry_point)),
                ("Program Headers".into(), format!("{} @ 0x{:X}", hdr.ph_count, hdr.ph_offset)),
                ("Section Headers".into(), format!("{} ({} named)", hdr.sh_count, sections.iter().filter(|s| !s.name.is_empty()).count())),
                ("File Size".into(), format!("{} bytes", raw.len())),
            ],
        });
        for line in format_hex_window(&raw, offset, max_rows) {
            let (addr, rest) = line.split_at(8);
            rows.push(LiveDataRow {
                key: format!("0x{addr}"),
                label: rest.trim().to_string(),
                value: "ELF64".into(),
                tag: None,
                highlight: addr == "00000000",
            });
        }
        summary_json = serde_json::json!({
            "file": path.display().to_string(),
            "format": "ELF64",
            "bytes": raw.len(),
            "header": hdr,
            "hex_preview": format_hex_window(&raw, offset, max_rows),
        });
    } else if raw.len() >= 0x40 && &raw[0..2] == b"MZ" {
        let pe = parse_pe_header(&raw)?;
        format_kind = format!("{} · {}", if pe.is_pe32_plus { "PE32+" } else { "PE32" }, pe.machine);
        cards.push(InspectorCardData {
            id: "pe".into(),
            title: "WINDOWS PE EXECUTABLE".into(),
            badge: pe.machine.clone(),
            priority: 100,
            rows: vec![
                ("Format".into(), if pe.is_pe32_plus { "PE32+ (64-bit)" } else { "PE32 (32-bit)" }.into()),
                ("Entry Point RVA".into(), format!("0x{:08X}", pe.entry_point_rva)),
                ("Sections".into(), format!("{} ({})", pe.section_count, pe.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", "))),
            ],
        });
        for line in format_hex_window(&raw, offset, max_rows) {
            let (addr, rest) = line.split_at(8);
            rows.push(LiveDataRow {
                key: format!("0x{addr}"),
                label: rest.trim().to_string(),
                value: "PE".into(),
                tag: None,
                highlight: addr == "00000000",
            });
        }
        summary_json = serde_json::json!({ "format": "pe", "header": pe, "size_bytes": raw.len() });
    } else if raw.len() >= 28 && (raw[0..4] == [0xCF, 0xFA, 0xED, 0xFE] || raw[0..4] == [0xFE, 0xED, 0xFA, 0xCF] || raw[0..4] == [0xCA, 0xFE, 0xBA, 0xBE]) {
        let mo = parse_macho_header(&raw)?;
        format_kind = format!("{} · {}", mo.kind, mo.cpu_arch);
        cards.push(InspectorCardData {
            id: "macho".into(),
            title: "MACOS MACH-O BINARY".into(),
            badge: mo.cpu_arch.clone(),
            priority: 100,
            rows: vec![
                ("Kind".into(), mo.kind.into()),
                ("Architecture".into(), mo.cpu_arch.clone()),
                ("Load Commands".into(), mo.ncmds.to_string()),
            ],
        });
        for line in format_hex_window(&raw, offset, max_rows) {
            let (addr, rest) = line.split_at(8);
            rows.push(LiveDataRow {
                key: format!("0x{addr}"),
                label: rest.trim().to_string(),
                value: "Mach-O".into(),
                tag: None,
                highlight: addr == "00000000",
            });
        }
        summary_json = serde_json::json!({ "format": "macho", "header": mo, "size_bytes": raw.len() });
    } else if raw.len() >= 24
        && matches!(
            u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]),
            0xD4C3_B2A1 | 0xA1B2_C3D4
        )
    {
        let pcap = parse_pcap(&raw)?;
        format_kind = format!("PCAP v{}.{} · {} pkts", pcap.version_major, pcap.version_minor, pcap.packets.len());
        cards.push(InspectorCardData {
            id: "pcap".into(),
            title: "PCAP CAPTURE METADATA".into(),
            badge: format!("{} PKTS", pcap.packets.len()),
            priority: 100,
            rows: vec![
                ("Version".into(), format!("{}.{}", pcap.version_major, pcap.version_minor)),
                ("SnapLen".into(), format!("{} bytes", pcap.snaplen)),
                ("LinkType".into(), pcap.network.to_string()),
                ("File Size".into(), format!("{} bytes", raw.len())),
            ],
        });
        for pkt in pcap.packets.iter().take(max_rows) {
            rows.push(LiveDataRow {
                key: format!("#{:04}", pkt.index),
                label: format!("{} -> {}", pkt.src, pkt.dst),
                value: format!("{} B", pkt.incl_len),
                tag: Some(pkt.protocol.clone()),
                highlight: pkt.protocol == "TCP",
            });
        }
        summary_json = serde_json::json!({
            "file": path.display().to_string(),
            "format": "PCAP",
            "bytes": raw.len(),
            "pcap": pcap,
        });
    } else if raw.starts_with(b":") {
        let text = String::from_utf8_lossy(&raw);
        let segs = parse_intel_hex(&text)?;
        let total_bytes: usize = segs.iter().map(|s| s.bytes.len()).sum();
        format_kind = format!("Intel HEX · {} segments", segs.len());
        cards.push(InspectorCardData {
            id: "ihex".into(),
            title: "INTEL HEX FIRMWARE".into(),
            badge: "CS VERIFIED".into(),
            priority: 100,
            rows: vec![
                ("Segments".into(), segs.len().to_string()),
                ("Payload Bytes".into(), total_bytes.to_string()),
                (
                    "Base Address".into(),
                    segs.first()
                        .map(|s| format!("0x{:08X}", s.address))
                        .unwrap_or_else(|| "-".into()),
                ),
            ],
        });
        for seg in segs.iter().take(max_rows) {
            let hex: String = seg.bytes.iter().map(|b| format!("{b:02X} ")).collect();
            rows.push(LiveDataRow {
                key: format!("0x{:08X}", seg.address),
                label: hex.trim().to_string(),
                value: format!("{} B", seg.bytes.len()),
                tag: Some("IHEX".into()),
                highlight: false,
            });
        }
        summary_json = serde_json::json!({
            "file": path.display().to_string(),
            "format": "IntelHEX",
            "segments": segs.len(),
            "payload_bytes": total_bytes,
            "first_segment": segs.first(),
        });
    } else {
        format_kind = format!("RAW BINARY · {} bytes", raw.len());
        cards.push(InspectorCardData {
            id: "raw".into(),
            title: "RAW BINARY SLICE".into(),
            badge: "ZERO-COPY".into(),
            priority: 100,
            rows: vec![
                ("File".into(), file_name.clone()),
                ("Total Size".into(), format!("{} bytes", raw.len())),
                ("Window Offset".into(), format!("0x{offset:08X}")),
            ],
        });
        for line in format_hex_window(&raw, offset, max_rows) {
            let (addr, rest) = line.split_at(8);
            rows.push(LiveDataRow {
                key: format!("0x{addr}"),
                label: rest.trim().to_string(),
                value: "RAW".into(),
                tag: None,
                highlight: false,
            });
        }
        summary_json = serde_json::json!({
            "file": path.display().to_string(),
            "format": "RAW",
            "bytes": raw.len(),
            "hex_preview": format_hex_window(&raw, offset, max_rows),
        });
    }

    let live = LiveShellData {
        header_subtitle: format!("{file_name} · {format_kind}"),
        status_badge: "ZERO-COPY VERIFIED".into(),
        actions: vec![
            LiveActionSpec { id: "prev-page".into(), label: "Prev Page".into(), primary: false },
            LiveActionSpec { id: "next-page".into(), label: "Next Page (+192B)".into(), primary: true },
            LiveActionSpec { id: "jump-zero".into(), label: "Jump 0x0".into(), primary: false },
        ],
        filter_query: String::new(),
        selected_row: Some(0),
        tab_titles: vec![
            format!("{file_name} ({format_kind})"),
            "Hex Viewport".into(),
            "Structure Inspector".into(),
        ],
        chart_title: None,
        chart_badge: None,
        chart_points: vec![],
        rows,
        inspector_cards: cards,
        bottom_log_lines: vec![
            format!("[binary-inspector] opened {} ({} bytes)", path.display(), raw.len()),
            format!("[binary-inspector] detected format: {format_kind}"),
        ],
        ..Default::default()
    };

    Ok((live, summary_json))
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        return Ok(());
    }

    if let Some(first) = args.first().map(|s| s.as_str()) {
        match first {
            "--entropy" => {
                let target = PathBuf::from(args.get(1).context("--entropy requires <file>")?);
                let raw = fs::read(&target)?;
                let blocks = analysis::compute_entropy_blocks(&raw, 4096);
                println!("{}", serde_json::to_string_pretty(&blocks)?);
                return Ok(());
            }
            "--strings" => {
                let target = PathBuf::from(args.get(1).context("--strings requires <file>")?);
                let raw = fs::read(&target)?;
                let strings = analysis::extract_strings(&raw, 6, 200);
                println!("{}", serde_json::to_string_pretty(&strings)?);
                return Ok(());
            }
            "--mem-map" => {
                let target = PathBuf::from(args.get(1).context("--mem-map requires <elf-file> [--flash-kb <N>] [--sram-kb <N>]")?);
                let mut flash_kb = 512u64;
                let mut sram_kb = 128u64;
                let mut k = 2;
                while k < args.len() {
                    match args[k].as_str() {
                        "--flash-kb" => {
                            flash_kb = args.get(k + 1).context("--flash-kb requires integer")?.parse()?;
                            k += 2;
                        }
                        "--sram-kb" => {
                            sram_kb = args.get(k + 1).context("--sram-kb requires integer")?.parse()?;
                            k += 2;
                        }
                        _ => k += 1,
                    }
                }
                let raw = fs::read(&target)?;
                let report = mem_map::analyze_elf64_memory_map(&raw, flash_kb, sram_kb, 10)?;
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            "--cortex-m" => {
                let target = PathBuf::from(args.get(1).context("--cortex-m requires <firmware.bin> [--base <hex>]")?);
                let base_addr = if args.get(2).map(|s| s.as_str()) == Some("--base") {
                    let s = args.get(3).context("--base requires hex address like 0x08000000")?;
                    u32::from_str_radix(s.trim_start_matches("0x").trim_start_matches("0X"), 16)?
                } else {
                    0x0800_0000
                };
                let raw = fs::read(&target)?;
                let report = cortex_m::analyze_cortex_m_firmware(&raw, base_addr, 16)?;
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            "--symbols" => {
                let target = PathBuf::from(args.get(1).context("--symbols requires <elf-file> [--filter <q>]")?);
                let filter = if args.get(2).map(|s| s.as_str()) == Some("--filter") {
                    args.get(3).map(|s| s.as_str())
                } else {
                    None
                };
                let raw = fs::read(&target)?;
                let all = symbols::parse_elf64_symbols(&raw)?;
                let matched = symbols::search_symbols(&all, filter, 100);
                println!("{}", serde_json::to_string_pretty(&matched)?);
                return Ok(());
            }
            "--disasm" => {
                let target = PathBuf::from(args.get(1).context("--disasm requires <file> [--offset <hex>] [--count <n>]")?);
                let raw = fs::read(&target)?;
                let mut off = 0usize;
                let mut count = 32usize;
                let mut k = 2;
                while k < args.len() {
                    match args[k].as_str() {
                        "--offset" => {
                            let s = args.get(k + 1).context("--offset requires hex/dec value")?;
                            off = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                                usize::from_str_radix(h, 16)?
                            } else {
                                s.parse()?
                            };
                            k += 2;
                        }
                        "--count" => {
                            count = args.get(k + 1).context("--count requires value")?.parse()?;
                            k += 2;
                        }
                        other => anyhow::bail!("unknown --disasm flag `{other}`"),
                    }
                }
                let slice = raw.get(off..).unwrap_or(&[]);
                let insns = symbols::disassemble_x86_64(slice, off as u64, count);
                println!("{}", serde_json::to_string_pretty(&insns)?);
                return Ok(());
            }
            "--diff" => {
                let a = fs::read(args.get(1).context("--diff requires <file-a> <file-b>")?)?;
                let b = fs::read(args.get(2).context("--diff requires <file-a> <file-b>")?)?;
                let report = analysis::diff_binaries(&a, &b);
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            _ => {}
        }
    }
    let mut file_path: Option<PathBuf> = None;
    let mut offset = 0usize;
    let mut max_rows = 12usize;
    let mut headless = false;
    let mut json_out = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--offset" => {
                offset = args.get(i + 1).context("--offset requires a value")?.parse()?;
                i += 2;
            }
            "--rows" => {
                max_rows = args.get(i + 1).context("--rows requires a value")?.parse()?;
                i += 2;
            }
            "--headless" => {
                headless = true;
                i += 1;
            }
            "--json" => {
                json_out = true;
                headless = true;
                i += 1;
            }
            other if !other.starts_with('-') && file_path.is_none() => {
                file_path = Some(PathBuf::from(other));
                i += 1;
            }
            other => anyhow::bail!("unknown argument `{other}`. Run with --help."),
        }
    }

    // Default to inspecting our own compiled ELF binary when launched with no args
    let target = match file_path {
        Some(p) => p,
        None => env::current_exe().context("failed to locate current executable")?,
    };

    let (live, summary_json) = inspect_file_to_live_data(&target, offset, max_rows)?;

    if headless {
        if json_out {
            println!("{}", serde_json::to_string_pretty(&summary_json)?);
        } else {
            println!("=== {} [{}] ===", live.header_subtitle, live.status_badge);
            for row in &live.rows {
                println!("{}  {}  {}", row.key, row.label, row.value);
            }
        }
        return Ok(());
    }

    let target_for_handler = target.clone();
    let cursor = Arc::new(Mutex::new(offset));
    let handler = Arc::new(move |action_id: &str, data: &mut LiveShellData| -> Result<String, String> {
        let mut off = cursor.lock().map_err(|_| "cursor lock poisoned".to_string())?;
        match action_id {
            "next-page" => *off = off.saturating_add(max_rows * 16),
            "prev-page" => *off = off.saturating_sub(max_rows * 16),
            "jump-zero" => *off = 0,
            other => return Err(format!("unknown action `{other}`")),
        }
        let (refreshed, _) = inspect_file_to_live_data(&target_for_handler, *off, max_rows)
            .map_err(|e| e.to_string())?;
        data.header_subtitle = refreshed.header_subtitle;
        data.rows = refreshed.rows;
        data.inspector_cards = refreshed.inspector_cards;
        Ok(format!("Viewport moved to offset 0x{:08X}", *off))
    });

    let app = NexaAppBuilder::new(
        "com.nexa.binary-inspector",
        "Nexa Binary & Packet Inspector v3.2",
        AppArchetype::Workbench,
    )
    .with_live_data(live)
    .with_live_action_handler(handler)
    .build()?;
    app.run()
}
