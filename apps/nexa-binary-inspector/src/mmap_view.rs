//! M5 GA Zero-Copy `mmap` Paging, Hex/ASCII/Symbol Split-View, Visual Flash/RAM Bar,
//! and PCAPng Dissector Workspace for `nexa-binary-inspector`.

use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use memmap2::Mmap;
use nexa_sdk::core::InspectorCardData;
use nexa_sdk::gpui_host::{
    HexDisasmLinkView, LinkedSectionEntry,
    ContextualInspectorModel, LiveActionSpec, LiveChartPoint, LiveDataRow, LiveShellData,
    SelectionTarget, StatusBarJobCapsule, build_contextual_inspector,
};

use crate::analysis::{EntropyBlock, compute_entropy_blocks};
use crate::cortex_m::analyze_cortex_m_firmware;
use crate::mem_map::{FirmwareMemoryMapReport, analyze_elf64_memory_map};
use crate::parsers::{
    Elf64Section, parse_elf64, parse_elf64_sections, parse_intel_hex, parse_macho_header, parse_pcap,
    parse_pcapng, parse_pe_header,
};
use crate::symbols::{ElfSymbol, disassemble_x86_64, parse_elf64_symbols, search_symbols};

/// Zero-copy memory-mapped binary file handle capable of paging 2GB+ firmware/PCAP files.
pub struct MappedBinary {
    pub path: PathBuf,
    mmap: Option<Mmap>,
    len: usize,
}

impl MappedBinary {
    pub fn open(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let path_buf = path.as_ref().to_path_buf();
        let file = File::open(&path_buf)
            .with_context(|| format!("failed to open binary {}", path_buf.display()))?;
        let meta = file.metadata()?;
        let len = meta.len() as usize;
        if len == 0 {
            return Ok(Self {
                path: path_buf,
                mmap: None,
                len: 0,
            });
        }
        // SAFETY: The file is opened read-only and never mutated through this mapping.
        let mmap = unsafe { Mmap::map(&file) }
            .with_context(|| format!("mmap failed for {}", path_buf.display()))?;
        Ok(Self {
            path: path_buf,
            mmap: Some(mmap),
            len,
        })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn as_slice(&self) -> &[u8] {
        self.mmap.as_deref().unwrap_or(&[])
    }

    pub fn read_window(&self, offset: usize, max_bytes: usize) -> &[u8] {
        let slice = self.as_slice();
        if offset >= slice.len() {
            return &[];
        }
        let end = offset.saturating_add(max_bytes).min(slice.len());
        &slice[offset..end]
    }

    /// Zero-copy forward byte pattern search starting at `start_offset`.
    pub fn find_bytes(&self, needle: &[u8], start_offset: usize) -> Option<usize> {
        if needle.is_empty() {
            return None;
        }
        let slice = self.as_slice();
        if start_offset >= slice.len() || needle.len() > slice.len() - start_offset {
            return None;
        }
        slice[start_offset..]
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|rel| start_offset + rel)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GotoTarget {
    Offset(usize),
    HexBytes(Vec<u8>),
    AsciiText(String),
}

/// Parses `Cmd+G` / target-bar input into a direct offset jump, hex-byte search, or ASCII search.
pub fn parse_goto_target(input: &str) -> anyhow::Result<GotoTarget> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("enter an offset (0x1000), hex pattern (hex:7F454C46), or string (str:ELF)");
    }
    if let Some(hex_body) = trimmed
        .strip_prefix("hex:")
        .or_else(|| trimmed.strip_prefix("HEX:"))
    {
        let clean: String = hex_body
            .chars()
            .filter(|c| !c.is_whitespace() && *c != ':')
            .collect();
        if clean.is_empty() || clean.len() % 2 != 0 {
            bail!("hex search requires even number of hex digits");
        }
        let mut bytes = Vec::with_capacity(clean.len() / 2);
        for chunk in clean.as_bytes().chunks_exact(2) {
            let s = std::str::from_utf8(chunk)?;
            bytes.push(u8::from_str_radix(s, 16)?);
        }
        return Ok(GotoTarget::HexBytes(bytes));
    }
    if let Some(text) = trimmed
        .strip_prefix("str:")
        .or_else(|| trimmed.strip_prefix("ascii:"))
    {
        if text.is_empty() {
            bail!("string search cannot be empty");
        }
        return Ok(GotoTarget::AsciiText(text.to_string()));
    }
    let addr_raw = trimmed
        .strip_prefix("goto:")
        .unwrap_or(trimmed)
        .trim();
    if let Some(hex) = addr_raw
        .strip_prefix("0x")
        .or_else(|| addr_raw.strip_prefix("0X"))
    {
        let off = usize::from_str_radix(hex, 16)
            .with_context(|| format!("invalid hex offset `{addr_raw}`"))?;
        return Ok(GotoTarget::Offset(off));
    }
    if let Ok(dec) = addr_raw.parse::<usize>() {
        return Ok(GotoTarget::Offset(dec));
    }
    Ok(GotoTarget::AsciiText(trimmed.to_string()))
}

/// Renders a crisp monospace Flash/SRAM utilization bar for the inspector card.
pub fn render_usage_bar(used_bytes: u64, budget_bytes: u64, width: usize) -> String {
    let pct = if budget_bytes == 0 {
        0.0
    } else {
        (used_bytes as f64 / budget_bytes as f64) * 100.0
    };
    let filled = ((pct / 100.0) * width as f64).round().clamp(0.0, width as f64) as usize;
    let empty = width.saturating_sub(filled);
    let bar = format!("{}{}", "█".repeat(filled), "░".repeat(empty));
    let used_kb = used_bytes as f64 / 1024.0;
    let budget_kb = budget_bytes as f64 / 1024.0;
    format!("[{bar}] {pct:5.1}% ({used_kb:.1} / {budget_kb:.0} KiB)")
}

/// Formats a zero-copy byte slice into 16-byte Hex + ASCII split rows.
pub fn format_hex_ascii_rows(
    window: &[u8],
    base_offset: usize,
    max_rows: usize,
    highlight_offset: Option<usize>,
) -> Vec<LiveDataRow> {
    let mut rows = Vec::new();
    for (row_idx, chunk) in window.chunks(16).take(max_rows).enumerate() {
        let addr = base_offset + row_idx * 16;
        let mut hex_part = String::with_capacity(48);
        for (i, b) in chunk.iter().enumerate() {
            if i == 8 {
                hex_part.push(' ');
            }
            hex_part.push_str(&format!("{b:02X} "));
        }
        let ascii_part: String = chunk
            .iter()
            .map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' })
            .collect();
        let is_hit = highlight_offset
            .map(|h| h >= addr && h < addr + 16)
            .unwrap_or(addr == 0);
        rows.push(LiveDataRow {
            key: format!("0x{addr:08X}"),
            label: hex_part.trim_end().to_string(),
            value: format!("|{ascii_part}|"),
            tag: Some(format!("{} B", chunk.len())),
            highlight: is_hit,
        });
    }
    rows
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorViewMode {
    HexAscii,
    Symbols,
    MemoryMap,
    Disasm,
    CortexM,
    Packets,
}

pub struct BinaryWorkspaceState {
    pub mapped: MappedBinary,
    pub offset: usize,
    pub max_rows: usize,
    pub view_mode: InspectorViewMode,
    pub last_hit_offset: Option<usize>,
    pub flash_kb: u64,
    pub sram_kb: u64,
    pub target_query: String,
    pub cached_entropy: Vec<EntropyBlock>,
    pub cached_sections: Vec<Elf64Section>,
    pub cached_mem_map: Option<FirmwareMemoryMapReport>,
    pub cached_symbols: Option<Vec<ElfSymbol>>,
}

impl BinaryWorkspaceState {
    fn compute_caches(
        raw: &[u8],
        flash_kb: u64,
        sram_kb: u64,
    ) -> (Vec<EntropyBlock>, Vec<Elf64Section>, Option<FirmwareMemoryMapReport>, Option<Vec<ElfSymbol>>) {
        let block_size = (raw.len() / 64).max(4096);
        let entropy = compute_entropy_blocks(raw, block_size);
        let is_elf64 = raw.len() >= 5 && &raw[0..4] == b"\x7FELF" && raw[4] == 2;
        let sections = if is_elf64 {
            parse_elf64_sections(raw).unwrap_or_default()
        } else {
            Vec::new()
        };
        let mem_map = if is_elf64 {
            analyze_elf64_memory_map(raw, flash_kb, sram_kb, 32).ok()
        } else {
            None
        };
        let symbols = if is_elf64 {
            parse_elf64_symbols(raw).ok()
        } else {
            None
        };
        (entropy, sections, mem_map, symbols)
    }

    pub fn open(path: impl AsRef<Path>, offset: usize, max_rows: usize) -> anyhow::Result<Self> {
        let mapped = MappedBinary::open(path)?;
        let raw = mapped.as_slice();
        let initial_mode = if is_pcap_or_pcapng(raw) {
            InspectorViewMode::Packets
        } else {
            InspectorViewMode::HexAscii
        };
        let flash_kb = 512;
        let sram_kb = 128;
        let (cached_entropy, cached_sections, cached_mem_map, cached_symbols) =
            Self::compute_caches(raw, flash_kb, sram_kb);
        Ok(Self {
            mapped,
            offset,
            max_rows: max_rows.max(16),
            view_mode: initial_mode,
            last_hit_offset: None,
            flash_kb,
            sram_kb,
            target_query: format!("0x{offset:08X}"),
            cached_entropy,
            cached_sections,
            cached_mem_map,
            cached_symbols,
        })
    }

    pub fn hot_open(&mut self, path: impl AsRef<Path>) -> anyhow::Result<String> {
        let mapped = MappedBinary::open(path)?;
        let size = mapped.len();
        let name = mapped.path.display().to_string();
        let is_pkt = is_pcap_or_pcapng(mapped.as_slice());
        let (cached_entropy, cached_sections, cached_mem_map, cached_symbols) =
            Self::compute_caches(mapped.as_slice(), self.flash_kb, self.sram_kb);
        self.mapped = mapped;
        self.offset = 0;
        self.last_hit_offset = None;
        self.view_mode = if is_pkt {
            InspectorViewMode::Packets
        } else {
            InspectorViewMode::HexAscii
        };
        self.target_query = "0x00000000".into();
        self.cached_entropy = cached_entropy;
        self.cached_sections = cached_sections;
        self.cached_mem_map = cached_mem_map;
        self.cached_symbols = cached_symbols;
        Ok(format!("Mapped `{name}` ({size} bytes via zero-copy mmap)"))
    }

    pub fn goto_or_search(&mut self, input: &str) -> anyhow::Result<String> {
        self.target_query = input.trim().to_string();
        match parse_goto_target(input)? {
            GotoTarget::Offset(off) => {
                if off >= self.mapped.len() && self.mapped.len() > 0 {
                    bail!(
                        "offset 0x{off:X} exceeds file size ({} bytes)",
                        self.mapped.len()
                    );
                }
                self.offset = off & !0xF;
                self.last_hit_offset = Some(off);
                self.view_mode = InspectorViewMode::HexAscii;
                Ok(format!("Jumped to 0x{off:08X}"))
            }
            GotoTarget::HexBytes(needle) => {
                let start = self.last_hit_offset.map(|h| h + 1).unwrap_or(0);
                let found = self
                    .mapped
                    .find_bytes(&needle, start)
                    .or_else(|| self.mapped.find_bytes(&needle, 0))
                    .context("hex pattern not found in binary")?;
                self.offset = found & !0xF;
                self.last_hit_offset = Some(found);
                self.view_mode = InspectorViewMode::HexAscii;
                Ok(format!("Found hex pattern at 0x{found:08X}"))
            }
            GotoTarget::AsciiText(text) => {
                let start = self.last_hit_offset.map(|h| h + 1).unwrap_or(0);
                let found = self
                    .mapped
                    .find_bytes(text.as_bytes(), start)
                    .or_else(|| self.mapped.find_bytes(text.as_bytes(), 0))
                    .with_context(|| format!("ASCII string `{text}` not found"))?;
                self.offset = found & !0xF;
                self.last_hit_offset = Some(found);
                self.view_mode = InspectorViewMode::HexAscii;
                Ok(format!("Found `{text}` at 0x{found:08X}"))
            }
        }
    }

    pub fn build_live_and_json(&self) -> anyhow::Result<(LiveShellData, serde_json::Value)> {
        let raw = self.mapped.as_slice();
        let file_name = self
            .mapped
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("binary")
            .to_string();

        let mut cards = Vec::new();
        let format_kind: String;
        let summary_json: serde_json::Value;

        if raw.len() >= 4 && &raw[0..4] == b"\x7FELF" && raw.get(4) == Some(&2) {
            let hdr = parse_elf64(raw)?;
            let sections = &self.cached_sections;
            format_kind = format!("ELF64 · {}", hdr.machine);
            cards.push(InspectorCardData {
                id: "elf64".into(),
                title: "ELF64 二进制头".into(),
                badge: hdr.machine.clone(),
                priority: 120,
                rows: vec![
                    (
                        "Endianness".into(),
                        if hdr.little_endian { "Little-Endian" } else { "Big-Endian" }.into(),
                    ),
                    ("Entry Point".into(), format!("0x{:016X}", hdr.entry_point)),
                    (
                        "Sections".into(),
                        format!(
                            "{} ({} named)",
                            hdr.sh_count,
                            sections.iter().filter(|s| !s.name.is_empty()).count()
                        ),
                    ),
                    ("File Size (mmap)".into(), format!("{} bytes", raw.len())),
                ],
            });
            if let Some(ref mm) = self.cached_mem_map {
                let mut mm_rows = vec![
                    (
                        "Flash".into(),
                        render_usage_bar(mm.flash_used_bytes, mm.flash_budget_bytes, 14),
                    ),
                    (
                        "SRAM".into(),
                        render_usage_bar(mm.sram_used_bytes, mm.sram_budget_bytes, 14),
                    ),
                ];
                for sec in mm.top_sections.iter().take(4) {
                    mm_rows.push((
                        sec.name.clone(),
                        format!("{} B @ 0x{:X} ({:?})", sec.size_bytes, sec.vaddr, sec.region),
                    ));
                }
                cards.push(InspectorCardData {
                    id: "flash-ram-map".into(),
                    title: "Flash / SRAM 内存映射".into(),
                    badge: if mm.flash_overflow || mm.sram_overflow {
                        "OVERFLOW".into()
                    } else {
                        format!("{:.1}% FLASH", mm.flash_usage_pct)
                    },
                    priority: 115,
                    rows: mm_rows,
                });
            }
            summary_json = serde_json::json!({
                "file": self.mapped.path.display().to_string(),
                "format": "ELF64",
                "bytes": raw.len(),
                "mmap_zero_copy": true,
                "header": hdr,
                "hex_preview": crate::parsers::format_hex_window(raw, self.offset, 8),
            });
        } else if raw.len() >= 12 && &raw[0..4] == &[0x0A, 0x0D, 0x0D, 0x0A] {
            let ng = parse_pcapng(raw)?;
            format_kind = format!("PCAPng · {} blocks / {} pkts", ng.total_blocks, ng.enhanced_packets);
            cards.push(InspectorCardData {
                id: "pcapng".into(),
                title: "PCAPNG 协议解析".into(),
                badge: format!("{} PKTS", ng.enhanced_packets),
                priority: 120,
                rows: vec![
                    ("Enhanced Packets".into(), ng.enhanced_packets.to_string()),
                    ("Total Blocks".into(), ng.total_blocks.to_string()),
                    ("File Size (mmap)".into(), format!("{} bytes", raw.len())),
                ],
            });
            summary_json = serde_json::json!({
                "file": self.mapped.path.display().to_string(),
                "format": "PCAPng",
                "bytes": raw.len(),
                "pcapng": ng,
            });
        } else if raw.len() >= 24
            && matches!(
                u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]),
                0xD4C3_B2A1 | 0xA1B2_C3D4
            )
        {
            let pcap = parse_pcap(raw)?;
            format_kind = format!(
                "PCAP v{}.{} · {} pkts",
                pcap.version_major,
                pcap.version_minor,
                pcap.packets.len()
            );
            cards.push(InspectorCardData {
                id: "pcap".into(),
                title: "PCAP 协议解析".into(),
                badge: format!("{} PKTS", pcap.packets.len()),
                priority: 120,
                rows: vec![
                    (
                        "Version".into(),
                        format!("{}.{}", pcap.version_major, pcap.version_minor),
                    ),
                    ("SnapLen".into(), format!("{} bytes", pcap.snaplen)),
                    ("LinkType".into(), pcap.network.to_string()),
                    ("File Size (mmap)".into(), format!("{} bytes", raw.len())),
                ],
            });
            summary_json = serde_json::json!({
                "file": self.mapped.path.display().to_string(),
                "format": "PCAP",
                "bytes": raw.len(),
                "pcap": pcap,
            });
        } else if raw.len() >= 0x40 && &raw[0..2] == b"MZ" {
            let pe = parse_pe_header(raw)?;
            format_kind = format!(
                "{} · {}",
                if pe.is_pe32_plus { "PE32+" } else { "PE32" },
                pe.machine
            );
            cards.push(InspectorCardData {
                id: "pe".into(),
                title: "Windows PE 可执行文件".into(),
                badge: pe.machine.clone(),
                priority: 120,
                rows: vec![
                    ("Entry Point RVA".into(), format!("0x{:08X}", pe.entry_point_rva)),
                    ("Sections".into(), pe.section_count.to_string()),
                    ("File Size (mmap)".into(), format!("{} bytes", raw.len())),
                ],
            });
            summary_json = serde_json::json!({ "format": "pe", "header": pe, "size_bytes": raw.len() });
        } else if raw.len() >= 28
            && (raw[0..4] == [0xCF, 0xFA, 0xED, 0xFE]
                || raw[0..4] == [0xFE, 0xED, 0xFA, 0xCF]
                || raw[0..4] == [0xCA, 0xFE, 0xBA, 0xBE])
        {
            let mo = parse_macho_header(raw)?;
            format_kind = format!("{} · {}", mo.kind, mo.cpu_arch);
            cards.push(InspectorCardData {
                id: "macho".into(),
                title: "MACOS MACH-O BINARY".into(),
                badge: mo.cpu_arch.clone(),
                priority: 120,
                rows: vec![
                    ("Kind".into(), mo.kind.into()),
                    ("Architecture".into(), mo.cpu_arch.clone()),
                    ("Load Commands".into(), mo.ncmds.to_string()),
                ],
            });
            summary_json = serde_json::json!({ "format": "macho", "header": mo, "size_bytes": raw.len() });
        } else if raw.starts_with(b":") {
            let text = String::from_utf8_lossy(raw);
            let segs = parse_intel_hex(&text)?;
            let total_bytes: usize = segs.iter().map(|s| s.bytes.len()).sum();
            format_kind = format!("Intel HEX · {} segments", segs.len());
            cards.push(InspectorCardData {
                id: "ihex".into(),
                title: "INTEL HEX FIRMWARE".into(),
                badge: "CS VERIFIED".into(),
                priority: 120,
                rows: vec![
                    ("Segments".into(), segs.len().to_string()),
                    ("Payload Bytes".into(), total_bytes.to_string()),
                ],
            });
            summary_json = serde_json::json!({
                "file": self.mapped.path.display().to_string(),
                "format": "IntelHEX",
                "segments": segs.len(),
                "payload_bytes": total_bytes,
            });
        } else {
            format_kind = format!("RAW BINARY · {} bytes", raw.len());
            cards.push(InspectorCardData {
                id: "raw".into(),
                title: "ZERO-COPY MMAP SLICE".into(),
                badge: "MMAP2".into(),
                priority: 120,
                rows: vec![
                    ("File".into(), file_name.clone()),
                    ("Total Size".into(), format!("{} bytes", raw.len())),
                    ("Window Offset".into(), format!("0x{:08X}", self.offset)),
                ],
            });
            summary_json = serde_json::json!({
                "file": self.mapped.path.display().to_string(),
                "format": "RAW",
                "bytes": raw.len(),
                "mmap_zero_copy": true,
            });
        }

        // Compute rows according to active view mode
        let rows: Vec<LiveDataRow> = match self.view_mode {
            InspectorViewMode::HexAscii => {
                let win = self.mapped.read_window(self.offset, self.max_rows * 16);
                format_hex_ascii_rows(win, self.offset, self.max_rows, self.last_hit_offset)
            }
            InspectorViewMode::Symbols => match self.cached_symbols.as_deref() {
                Some(syms) => search_symbols(syms, None, 200)
                    .into_iter()
                    .map(|s| LiveDataRow {
                        key: format!("0x{:08X}", s.address),
                        label: s.name,
                        value: format!("{} B · {}", s.size, s.binding),
                        tag: Some(s.kind.to_string()),
                        highlight: s.size >= 1024,
                    })
                    .collect(),
                None => vec![LiveDataRow {
                    key: "INFO".into(),
                    label: "No ELF64 symbol table in current file".into(),
                    value: "Switch to Hex + ASCII or open an ELF64 binary".into(),
                    tag: Some("SYMTAB".into()),
                    highlight: false,
                }],
            },
            InspectorViewMode::MemoryMap => match self.cached_mem_map.as_ref() {
                Some(mm) => mm
                    .top_sections
                    .iter()
                    .map(|s| LiveDataRow {
                        key: format!("0x{:08X}", s.vaddr),
                        label: s.name.clone(),
                        value: format!("{} bytes", s.size_bytes),
                        tag: Some(format!("{:?}", s.region)),
                        highlight: s.size_bytes >= 8192,
                    })
                    .collect(),
                None => vec![LiveDataRow {
                    key: "INFO".into(),
                    label: "Flash/SRAM memory map requires ELF64 section headers".into(),
                    value: format!("Total file size: {} bytes", raw.len()),
                    tag: Some("MMAP".into()),
                    highlight: false,
                }],
            },
            InspectorViewMode::Disasm => {
                let slice = self.mapped.read_window(self.offset, 256);
                disassemble_x86_64(slice, self.offset as u64, 48)
                    .into_iter()
                    .map(|ins| LiveDataRow {
                        key: ins.address,
                        label: ins.mnemonic.clone(),
                        value: ins.bytes,
                        tag: Some("x86_64".into()),
                        highlight: ins.mnemonic == "call" || ins.mnemonic == "ret",
                    })
                    .collect()
            }
            InspectorViewMode::CortexM => match analyze_cortex_m_firmware(raw, 0x0800_0000, 16) {
                Ok(cm) => {
                    let mut out = vec![
                        LiveDataRow {
                            key: "MSP".into(),
                            label: "Initial Main Stack Pointer".into(),
                            value: cm.initial_msp,
                            tag: Some(if cm.msp_in_sram { "SRAM OK" } else { "WARN" }.into()),
                            highlight: !cm.msp_in_sram,
                        },
                        LiveDataRow {
                            key: "RESET".into(),
                            label: "Reset_Handler Entry".into(),
                            value: cm.reset_handler,
                            tag: Some(if cm.reset_thumb_valid { "THUMB" } else { "WARN" }.into()),
                            highlight: true,
                        },
                    ];
                    for v in cm.vectors.into_iter().take(24) {
                        out.push(LiveDataRow {
                            key: format!("IRQ#{:02}", v.index),
                            label: v.name,
                            value: v.target_addr,
                            tag: Some(if v.thumb_bit_valid { "T=1" } else { "T=0" }.into()),
                            highlight: false,
                        });
                    }
                    out
                }
                Err(e) => vec![LiveDataRow {
                    key: "CORTEX-M".into(),
                    label: format!("Not a raw Cortex-M vector image: {e}"),
                    value: "Open a .bin firmware image".into(),
                    tag: Some("ARM".into()),
                    highlight: false,
                }],
            },
            InspectorViewMode::Packets => {
                if raw.len() >= 12 && &raw[0..4] == &[0x0A, 0x0D, 0x0D, 0x0A] {
                    parse_pcapng(raw)
                        .map(|ng| {
                            vec![LiveDataRow {
                                key: "PCAPNG".into(),
                                label: format!("{} total blocks · {} enhanced packets", ng.total_blocks, ng.enhanced_packets),
                                value: format!("{} bytes (mmap)", raw.len()),
                                tag: Some("PCAPNG".into()),
                                highlight: true,
                            }]
                        })
                        .unwrap_or_default()
                } else if let Ok(pcap) = parse_pcap(raw) {
                    pcap.packets
                        .into_iter()
                        .take(200)
                        .map(|p| LiveDataRow {
                            key: format!("#{:04}", p.index),
                            label: format!("{} -> {}", p.src, p.dst),
                            value: format!("{} B", p.incl_len),
                            tag: Some(p.protocol.clone()),
                            highlight: p.protocol == "TCP",
                        })
                        .collect()
                } else {
                    let win = self.mapped.read_window(self.offset, self.max_rows * 16);
                    format_hex_ascii_rows(win, self.offset, self.max_rows, self.last_hit_offset)
                }
            }
        };

        // Shannon entropy chart (cached on open/hot_open for 120Hz paging)
        let entropy_blocks = &self.cached_entropy;
        let chart_points: Vec<LiveChartPoint> = entropy_blocks
            .iter()
            .take(64)
            .map(|b| LiveChartPoint {
                label: format!("0x{:X}", b.offset),
                value: b.shannon_entropy,
            })
            .collect();

        let contextual: ContextualInspectorModel = build_contextual_inspector(
            &SelectionTarget::ElfSymbol {
                binary_path: self.mapped.path.display().to_string(),
                name: format!("offset_0x{:08X}", self.offset),
                vaddr: self.offset as u64,
                size: raw.len() as u64,
                section: format!("{format_kind} ({:?})", self.view_mode),
            },
        );

        let mut linked_entries: Vec<LinkedSectionEntry> = Vec::new();
        if let Some(syms) = self.cached_symbols.as_deref() {
            for sym in syms.iter().filter(|s| !s.name.is_empty()).take(8) {
                let Some(off) = crate::symbols::elf64_vaddr_to_file_offset(self.mapped.as_slice(), sym.address) else {
                    continue;
                };
                let slice = self.mapped.read_window(off, 16);
                let hex_part = slice.iter().take(16).map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
                let ascii_part: String = slice.iter().take(16).map(|&b| if (0x20..=0x7e).contains(&b) { b as char } else { '.' }).collect();
                let hex_preview = format!("{hex_part}  |{ascii_part}|");
                let disasm_list: Vec<String> = crate::symbols::disassemble_x86_64(slice, sym.address, 3)
                    .into_iter()
                    .map(|ins| ins.mnemonic)
                    .collect();
                let disasm_preview = if disasm_list.is_empty() { "(data)".into() } else { disasm_list.join(" ; ") };
                let ent = entropy_blocks
                    .iter()
                    .min_by_key(|b| b.offset.abs_diff(off))
                    .map(|b| b.shannon_entropy)
                    .unwrap_or(0.0);
                linked_entries.push(LinkedSectionEntry {
                    section_name: format!("{format_kind}"),
                    symbol_name: sym.name.clone(),
                    file_offset: off as u64,
                    vaddr: sym.address,
                    hex_preview,
                    disasm_preview,
                    entropy: ent,
                });
            }
        }
        if linked_entries.is_empty() {
            let block_count = entropy_blocks.len().clamp(1, 6);
            for b in entropy_blocks.iter().take(block_count) {
                let slice = self.mapped.read_window(b.offset, 16);
                let hex_part = slice.iter().take(16).map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ");
                let ascii_part: String = slice.iter().take(16).map(|&x| if (0x20..=0x7e).contains(&x) { x as char } else { '.' }).collect();
                let hex_preview = format!("{hex_part}  |{ascii_part}|");
                let disasm_list: Vec<String> = crate::symbols::disassemble_x86_64(slice, b.offset as u64, 3)
                    .into_iter()
                    .map(|ins| ins.mnemonic)
                    .collect();
                let disasm_preview = if disasm_list.is_empty() { "(data)".into() } else { disasm_list.join(" ; ") };
                linked_entries.push(LinkedSectionEntry {
                    section_name: format!("{format_kind}"),
                    symbol_name: format!("blk_0x{:06X}", b.offset),
                    file_offset: b.offset as u64,
                    vaddr: b.offset as u64,
                    hex_preview,
                    disasm_preview,
                    entropy: b.shannon_entropy,
                });
            }
        }
        let mut hex_disasm_link = HexDisasmLinkView::new(file_name.clone(), linked_entries);
        hex_disasm_link.select_offset(self.offset as u64);

        let live = LiveShellData {
            header_subtitle: format!("{file_name} · {format_kind} · {:?}", self.view_mode),
            status_badge: format!("MMAP ZERO-COPY · 0x{:08X}", self.offset),
            tab_titles: vec![
                format!("Hex/ASCII @ 0x{:X}", self.offset),
                "ELF Symbols".into(),
                "Flash/RAM Map".into(),
                "Disasm / PCAP".into(),
            ],
            actions: vec![
                LiveActionSpec {
                    id: "goto-target".into(),
                    label: "Go / Find (Enter)".into(),
                    primary: true,
                },
                LiveActionSpec {
                    id: "prev-page".into(),
                    label: "Prev Page".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "next-page".into(),
                    label: "Next Page".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "view-hex".into(),
                    label: "Hex+ASCII".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "view-symbols".into(),
                    label: "Symbols".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "view-memmap".into(),
                    label: "Flash/RAM".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "view-disasm".into(),
                    label: "Disasm".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "view-cortexm".into(),
                    label: "Cortex-M".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "link-prev".into(),
                    label: "Prev Symbol".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "link-next".into(),
                    label: "Next Symbol".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "export-html".into(),
                    label: "Export HTML Report".into(),
                    primary: false,
                },
            ],
            filter_query: String::new(),
            chart_title: if chart_points.len() >= 2 {
                Some("SHANNON ENTROPY PROFILE (bits/byte)".into())
            } else {
                None
            },
            chart_badge: if chart_points.len() >= 2 {
                Some(format!("{} BLOCKS", chart_points.len()))
            } else {
                None
            },
            waveform_summary: Some(format!(
                "Target syntax: 0x1000 | hex:7F454C46 | str:ELF · Mode: {:?}",
                self.view_mode
            )),
            oscilloscope: None,
            hex_disasm_link: Some(hex_disasm_link),
            mail_suite: None,
            chart_points,
            rows,
            selected_row: Some(0),
            contextual_inspector: Some(contextual),
            active_job: Some(StatusBarJobCapsule {
                job_id: "mmap-pager".into(),
                label: format!("mmap {} B @ 0x{:X}", raw.len(), self.offset),
                progress_ratio: if raw.is_empty() {
                    1.0
                } else {
                    (self.offset as f64 / raw.len() as f64).clamp(0.0, 1.0)
                },
                eta_ms: None,
                cancellable: false,
            }),
            undo_action_id: Some("prev-page".into()),
            connection_target: self.target_query.clone(),
            auto_poll_action_id: Some("goto-target".into()),
            pending_approval_prompt: None,
            inspector_cards: cards,
            bottom_log_lines: vec![
                format!(
                    "[binary-inspector] mmap opened {} ({} bytes)",
                    self.mapped.path.display(),
                    raw.len()
                ),
                format!("[binary-inspector] format={format_kind} mode={:?}", self.view_mode),
            ],
        };

        Ok((live, summary_json))
    }
}

fn is_pcap_or_pcapng(raw: &[u8]) -> bool {
    if raw.len() >= 12 && &raw[0..4] == &[0x0A, 0x0D, 0x0D, 0x0A] {
        return true;
    }
    raw.len() >= 24
        && matches!(
            u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]),
            0xD4C3_B2A1 | 0xA1B2_C3D4
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mmap_paging_goto_and_byte_search_work_zero_copy() {
        let tmp = std::env::temp_dir().join("nexa-m5-mmap-test.bin");
        let mut payload = vec![0x00u8; 4096];
        payload[0..4].copy_from_slice(b"\x7FELF");
        payload[0x240..0x248].copy_from_slice(b"NEXA_GA!");
        std::fs::write(&tmp, &payload).unwrap();

        let mut ws = BinaryWorkspaceState::open(&tmp, 0, 16).unwrap();
        assert_eq!(ws.mapped.len(), 4096);

        let msg = ws.goto_or_search("str:NEXA_GA!").unwrap();
        assert!(msg.contains("0x00000240"));
        assert_eq!(ws.offset, 0x240);

        let msg_hex = ws.goto_or_search("hex:7F 45 4C 46").unwrap();
        assert!(msg_hex.contains("0x00000000"));

        let bar = render_usage_bar(256 * 1024, 512 * 1024, 10);
        assert!(bar.contains("50.0%"));
        assert!(bar.contains("█████░░░░░"));

        let (live, _) = ws.build_live_and_json().unwrap();
        assert_eq!(live.auto_poll_action_id.as_deref(), Some("goto-target"));
        assert!(!live.rows.is_empty());

        let _ = std::fs::remove_file(&tmp);
    }
}
