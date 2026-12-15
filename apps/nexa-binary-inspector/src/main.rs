mod analysis;
mod cortex_m;
mod mem_map;
mod symbol_diff;
mod mmap_view;
mod parsers;
mod symbols;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Context;
use mmap_view::{BinaryWorkspaceState, InspectorViewMode};
use nexa_sdk::core::AppArchetype;
use nexa_sdk::gpui_host::{LiveShellData, export_shareable_html_report};
use nexa_sdk::NexaAppBuilder;
use nexa_sdk::mcp::{McpServerResource, StdioMcpServer};

fn print_usage() {
    println!(
        "nexa-binary-inspector — Native Zero-Copy mmap PCAP/PCAPng / ELF64 / Intel HEX / Cortex-M Inspector\n\n\
         USAGE:\n\
         \tnexa-binary-inspector <file-path> [--offset <bytes>] [--rows <N>] [--headless] [--json]\n\
         \tnexa-binary-inspector --mem-map <elf> [--flash-kb 512] [--sram-kb 128]\n\
         \tnexa-binary-inspector --cortex-m <fw.bin> [--base 0x08000000]\n\
         \tnexa-binary-inspector --symbols <elf> [--filter <q>]\n\
         \tnexa-binary-inspector --disasm <file> [--offset 0x0] [--count 32]\n\
         \tnexa-binary-inspector --entropy <file> | --strings <file> | --diff <a> <b>\n\
         \tnexa-binary-inspector --help"
    );
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        return Ok(());
    }
    if nexa_sdk::try_handle_platform_cli("Nexa Binary Inspector", &args, || {
        let target = env::current_exe().context("failed to locate current executable")?;
        let ws = BinaryWorkspaceState::open(&target, 0, 64)?;
        Ok(ws.build_live_and_json()?.0)
    })? {
        return Ok(());
    }

    if let Some(first) = args.first().map(|s| s.as_str()) {
        match first {
            "--mcp-stdio" => {
                return run_binary_mcp_stdio();
            }
            "--entropy" => {
                let target = PathBuf::from(args.get(1).context("--entropy requires <file>")?);
                let mapped = mmap_view::MappedBinary::open(&target)?;
                let blocks = analysis::compute_entropy_blocks(mapped.as_slice(), 4096);
                println!("{}", serde_json::to_string_pretty(&blocks)?);
                return Ok(());
            }
            "--strings" => {
                let target = PathBuf::from(args.get(1).context("--strings requires <file>")?);
                let mapped = mmap_view::MappedBinary::open(&target)?;
                let strings = analysis::extract_strings(mapped.as_slice(), 6, 200);
                println!("{}", serde_json::to_string_pretty(&strings)?);
                return Ok(());
            }
            "--symbol-diff" => {
                let old_path = PathBuf::from(args.get(1).context("--symbol-diff requires <old.elf> <new.elf> [top_n]")?);
                let new_path = PathBuf::from(args.get(2).context("--symbol-diff requires <old.elf> <new.elf> [top_n]")?);
                let top_n: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(15);
                let old_map = mmap_view::MappedBinary::open(&old_path)?;
                let new_map = mmap_view::MappedBinary::open(&new_path)?;
                let report = symbol_diff::diff_elf64_symbol_sizes(old_map.as_slice(), new_map.as_slice(), top_n)?;
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            "--budget-diff" => {
                let old_path = PathBuf::from(args.get(1).context("--budget-diff requires <old.elf> <new.elf>")?);
                let new_path = PathBuf::from(args.get(2).context("--budget-diff requires <old.elf> <new.elf>")?);
                let mut flash_kb = 512u64;
                let mut sram_kb = 128u64;
                let mut k = 3;
                while k < args.len() {
                    match args[k].as_str() {
                        "--flash-kb" => { flash_kb = args.get(k + 1).context("--flash-kb requires int")?.parse()?; k += 2; }
                        "--sram-kb" => { sram_kb = args.get(k + 1).context("--sram-kb requires int")?.parse()?; k += 2; }
                        _ => k += 1,
                    }
                }
                let old_map = mmap_view::MappedBinary::open(&old_path)?;
                let new_map = mmap_view::MappedBinary::open(&new_path)?;
                let diff = mem_map::diff_elf64_memory_budgets(old_map.as_slice(), new_map.as_slice(), flash_kb, sram_kb, 12)?;
                println!("{}", serde_json::to_string_pretty(&diff)?);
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
                let mapped = mmap_view::MappedBinary::open(&target)?;
                let report = mem_map::analyze_elf64_memory_map(mapped.as_slice(), flash_kb, sram_kb, 10)?;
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
                let mapped = mmap_view::MappedBinary::open(&target)?;
                let report = cortex_m::analyze_cortex_m_firmware(mapped.as_slice(), base_addr, 16)?;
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
                let mapped = mmap_view::MappedBinary::open(&target)?;
                let all = symbols::parse_elf64_symbols(mapped.as_slice())?;
                let matched = symbols::search_symbols(&all, filter, 100);
                println!("{}", serde_json::to_string_pretty(&matched)?);
                return Ok(());
            }
            "--disasm" => {
                let target = PathBuf::from(args.get(1).context("--disasm requires <file> [--offset <hex>] [--count <n>]")?);
                let mapped = mmap_view::MappedBinary::open(&target)?;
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
                let slice = mapped.read_window(off, count * 16);
                let insns = symbols::disassemble_x86_64(slice, off as u64, count);
                println!("{}", serde_json::to_string_pretty(&insns)?);
                return Ok(());
            }
            "--diff" => {
                let a = mmap_view::MappedBinary::open(args.get(1).context("--diff requires <file-a> <file-b>")?)?;
                let b = mmap_view::MappedBinary::open(args.get(2).context("--diff requires <file-a> <file-b>")?)?;
                let report = analysis::diff_binaries(a.as_slice(), b.as_slice());
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            _ => {}
        }
    }

    let mut file_path: Option<PathBuf> = None;
    let mut offset = 0usize;
    let mut max_rows = 32usize;
    let mut headless = false;
    let mut json_out = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--offset" => {
                let s = args.get(i + 1).context("--offset requires a value")?;
                offset = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                    usize::from_str_radix(h, 16)?
                } else {
                    s.parse()?
                };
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

    let target = match file_path {
        Some(p) => p,
        None => env::current_exe().context("failed to locate current executable")?,
    };

    let ws = BinaryWorkspaceState::open(&target, offset, max_rows)?;
    let (live, summary_json) = ws.build_live_and_json()?;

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

    let ws_arc = Arc::new(Mutex::new(ws));
    let handler = Arc::new(move |action_id: &str, data: &mut LiveShellData| -> Result<String, String> {
        let mut ws = ws_arc.lock().map_err(|_| "binary workspace lock poisoned".to_string())?;
        let msg = if let Some(off_str) = action_id.strip_prefix("jump-offset:") {
            let target_off: usize = off_str.parse().map_err(|_| format!("invalid offset `{off_str}`"))?;
            ws.offset = target_off.min(ws.mapped.len().saturating_sub(16));
            ws.target_query = format!("0x{:08X}", ws.offset);
            format!("Jumped 3-pane inspector -> 0x{:08X}", ws.offset)
        } else if let Some(path_str) = action_id.strip_prefix("open-file:") {
            ws.hot_open(path_str.trim()).map_err(|e| e.to_string())?
        } else {
            match action_id {
                "goto-target" => {
                    let q = data.connection_target.clone();
                    ws.goto_or_search(&q).map_err(|e| e.to_string())?
                }
                "next-page" => {
                    let step = ws.max_rows * 16;
                    let max_off = ws.mapped.len().saturating_sub(16);
                    ws.offset = ws.offset.saturating_add(step).min(max_off);
                    ws.view_mode = InspectorViewMode::HexAscii;
                    ws.target_query = format!("0x{:08X}", ws.offset);
                    format!("Paged forward to 0x{:08X}", ws.offset)
                }
                "prev-page" => {
                    let step = ws.max_rows * 16;
                    ws.offset = ws.offset.saturating_sub(step);
                    ws.view_mode = InspectorViewMode::HexAscii;
                    ws.target_query = format!("0x{:08X}", ws.offset);
                    format!("Paged back to 0x{:08X}", ws.offset)
                }
                "jump-zero" => {
                    ws.offset = 0;
                    ws.last_hit_offset = Some(0);
                    ws.view_mode = InspectorViewMode::HexAscii;
                    ws.target_query = "0x00000000".into();
                    "Jumped to 0x00000000".into()
                }
                "view-hex" => {
                    ws.view_mode = InspectorViewMode::HexAscii;
                    format!("Hex + ASCII view @ 0x{:08X}", ws.offset)
                }
                "view-symbols" => {
                    ws.view_mode = InspectorViewMode::Symbols;
                    "ELF64 Symbol Table view".into()
                }
                "view-memmap" => {
                    ws.view_mode = InspectorViewMode::MemoryMap;
                    "Flash / SRAM Memory Map view".into()
                }
                "view-disasm" => {
                    ws.view_mode = InspectorViewMode::Disasm;
                    format!("x86_64 Disassembly @ 0x{:08X}", ws.offset)
                }
                "view-cortexm" => {
                    ws.view_mode = InspectorViewMode::CortexM;
                    "ARM Cortex-M Vector Table view".into()
                }
                "link-next" | "link-prev" => {
                    if let Some(ref link) = data.hex_disasm_link {
                        if !link.entries.is_empty() {
                            let cur_idx = link
                                .entries
                                .iter()
                                .position(|e| e.file_offset == ws.offset as u64)
                                .unwrap_or(0);
                            let next_idx = if action_id == "link-next" {
                                (cur_idx + 1) % link.entries.len()
                            } else if cur_idx == 0 {
                                link.entries.len() - 1
                            } else {
                                cur_idx - 1
                            };
                            let target_entry = &link.entries[next_idx];
                            ws.offset = (target_entry.file_offset as usize).min(ws.mapped.len().saturating_sub(16));
                            ws.target_query = format!("0x{:08X}", ws.offset);
                            format!("Synced 3-pane inspector -> {} @ 0x{:08X}", target_entry.symbol_name, ws.offset)
                        } else {
                            "No linked symbols available".into()
                        }
                    } else {
                        "3-pane link not initialized".into()
                    }
                }
                "export-html" => {
                    let html = export_shareable_html_report(
                        "Nexa Binary Inspector Report",
                        &data.header_subtitle,
                        data.oscilloscope.as_ref(),
                        data.hex_disasm_link.as_ref(),
                        &data.rows,
                    );
                    let out = env::temp_dir().join("nexa-binary-report.html");
                    fs::write(&out, html).map_err(|e| e.to_string())?;
                    format!("Exported HTML5 interactive report -> {}", out.display())
                }
                other => return Err(format!("unknown action `{other}`")),
            }
        };

        let (mut refreshed, _) = ws.build_live_and_json().map_err(|e| e.to_string())?;
        refreshed.filter_query = data.filter_query.clone();
        *data = refreshed;
        Ok(msg)
    });

    let app = NexaAppBuilder::new(
        "com.nexa.binary-inspector",
        "Nexa Binary & Packet Inspector v1.0 GA",
        AppArchetype::Workbench,
    )
    .with_live_data(live)
    .with_live_action_handler(handler)
    .build()?;
    app.run()
}

fn run_binary_mcp_stdio() -> anyhow::Result<()> {
    let mut srv = StdioMcpServer::new("nexa-binary-inspector", "0.3.0");
    srv.register_resource(McpServerResource {
        uri: "nexa://binary-inspector/capabilities".into(),
        name: "Zero-Copy Binary Analysis Engine".into(),
        description: "ELF64, Cortex-M, Intel HEX, PCAPng, Shannon Entropy & Binary Diff".into(),
        mime_type: "application/json".into(),
    });

    srv.register_tool(
        "binary/inspect_header",
        "Inspect binary format header, file size, and initial hex/disasm preview",
        serde_json::json!({
            "type": "object",
            "properties": { "path": { "type": "string" } },
            "required": ["path"]
        }),
        false,
        |args| {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing `path`".to_string())?;
            let ws = BinaryWorkspaceState::open(&PathBuf::from(path), 0, 16)
                .map_err(|e| e.to_string())?;
            let (_live, summary) = ws.build_live_and_json().map_err(|e| e.to_string())?;
            Ok(summary)
        },
    );

    srv.register_tool(
        "binary/entropy_scan",
        "Compute Shannon entropy blocks across a binary file to detect packed/encrypted regions",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "block_size": { "type": "integer", "default": 4096 }
            },
            "required": ["path"]
        }),
        false,
        |args| {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing `path`".to_string())?;
            let block_size = args
                .get("block_size")
                .and_then(|v| v.as_u64())
                .unwrap_or(4096) as usize;
            let mapped = mmap_view::MappedBinary::open(&PathBuf::from(path))
                .map_err(|e| e.to_string())?;
            let blocks = analysis::compute_entropy_blocks(mapped.as_slice(), block_size.max(256));
            serde_json::to_value(blocks).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "binary/memory_map",
        "Analyze ELF64 Flash & SRAM section memory footprint against MCU budgets",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "flash_kb": { "type": "integer", "default": 512 },
                "sram_kb": { "type": "integer", "default": 128 }
            },
            "required": ["path"]
        }),
        false,
        |args| {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing `path`".to_string())?;
            let flash_kb = args.get("flash_kb").and_then(|v| v.as_u64()).unwrap_or(512);
            let sram_kb = args.get("sram_kb").and_then(|v| v.as_u64()).unwrap_or(128);
            let mapped = mmap_view::MappedBinary::open(&PathBuf::from(path))
                .map_err(|e| e.to_string())?;
            let report = mem_map::analyze_elf64_memory_map(mapped.as_slice(), flash_kb, sram_kb, 10)
                .map_err(|e| e.to_string())?;
            serde_json::to_value(report).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "binary/diff_files",
        "Compute byte-level diff summary between two binary firmware images",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path_a": { "type": "string" },
                "path_b": { "type": "string" }
            },
            "required": ["path_a", "path_b"]
        }),
        false,
        |args| {
            let a_path = args.get("path_a").and_then(|v| v.as_str()).ok_or("missing `path_a`")?;
            let b_path = args.get("path_b").and_then(|v| v.as_str()).ok_or("missing `path_b`")?;
            let a = mmap_view::MappedBinary::open(a_path).map_err(|e| e.to_string())?;
            let b = mmap_view::MappedBinary::open(b_path).map_err(|e| e.to_string())?;
            let report = analysis::diff_binaries(a.as_slice(), b.as_slice());
            serde_json::to_value(report).map_err(|e| e.to_string())
        },
    );

    eprintln!(
        "[nexa-binary-inspector] MCP 2026-07-28 stdio server ready ({} tools)",
        srv.tool_count()
    );
    srv.serve_stdio()?;
    Ok(())
}
