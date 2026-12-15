//! STM32CubeIDE Build-Analyzer-Style ELF64 Flash & SRAM Memory-Map Budget Analyzer.
//!
//! Classifies `SHF_ALLOC` ELF64 sections into embedded **Flash** (`.text`, `.rodata`,
//! `.isr_vector`, `.init`, `.fini`, plus `.data` load image) and **SRAM** (`.data`, `.bss`,
//! `.noinit`, `.heap`, `.stack`), computes exact byte utilization against target MCU
//! `--flash-kb` / `--sram-kb` budgets, detects overflow conditions before flashing,
//! and ranks the top-N heaviest sections.

use anyhow::{Context, bail};
use serde::Serialize;

const SHT_NOBITS: u32 = 8;
const SHF_WRITE: u64 = 0x1;
const SHF_ALLOC: u64 = 0x2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryRegion {
    Flash,
    Sram,
    FlashAndSram,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionMemoryEntry {
    pub name: String,
    pub vaddr: u64,
    pub size_bytes: u64,
    pub region: MemoryRegion,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FirmwareMemoryMapReport {
    pub flash_used_bytes: u64,
    pub flash_budget_bytes: u64,
    pub flash_usage_pct: f64,
    pub flash_overflow: bool,
    pub sram_used_bytes: u64,
    pub sram_budget_bytes: u64,
    pub sram_usage_pct: f64,
    pub sram_overflow: bool,
    pub section_count: usize,
    pub top_sections: Vec<SectionMemoryEntry>,
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(off..off.checked_add(2)?)?.try_into().ok()?))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(off..off.checked_add(4)?)?.try_into().ok()?))
}

fn read_u64_le(bytes: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(off..off.checked_add(8)?)?.try_into().ok()?))
}

fn read_cstr(table: &[u8], off: usize) -> String {
    if off >= table.len() {
        return String::new();
    }
    let slice = &table[off..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

/// Parses an ELF64 little-endian binary's section headers and computes Flash vs. SRAM
/// memory utilization against target MCU budgets (in KiB).
pub fn analyze_elf64_memory_map(
    bytes: &[u8],
    flash_kb: u64,
    sram_kb: u64,
    top_n: usize,
) -> anyhow::Result<FirmwareMemoryMapReport> {
    if bytes.len() < 64 || &bytes[0..4] != b"\x7fELF" {
        bail!("not an ELF binary");
    }
    if bytes[4] != 2 || bytes[5] != 1 {
        bail!("only ELF64 little-endian binaries are supported by --mem-map");
    }

    let shoff = read_u64_le(bytes, 40).context("truncated e_shoff")? as usize;
    let shentsize = read_u16_le(bytes, 58).context("truncated e_shentsize")? as usize;
    let shnum = read_u16_le(bytes, 60).context("truncated e_shnum")? as usize;
    let shstrndx = read_u16_le(bytes, 62).context("truncated e_shstrndx")? as usize;

    if shoff == 0 || shnum == 0 || shentsize < 64 {
        bail!("ELF binary has no section header table");
    }

    // Locate .shstrtab
    let strtab_hdr_off = shstrndx
        .checked_mul(shentsize)
        .and_then(|d| shoff.checked_add(d))
        .context("shstrtab header offset overflow")?;
    let strtab_off = strtab_hdr_off
        .checked_add(24)
        .and_then(|o| read_u64_le(bytes, o))
        .context("bad shstrtab offset")? as usize;
    let strtab_size = strtab_hdr_off
        .checked_add(32)
        .and_then(|o| read_u64_le(bytes, o))
        .context("bad shstrtab size")? as usize;
    let strtab_end = strtab_off
        .checked_add(strtab_size)
        .context("shstrtab range overflow")?;
    let strtab = bytes
        .get(strtab_off..strtab_end)
        .context("shstrtab out of bounds")?;

    let mut flash_used: u64 = 0;
    let mut sram_used: u64 = 0;
    let mut entries: Vec<SectionMemoryEntry> = Vec::new();

    for i in 0..shnum {
        let Some(base) = i.checked_mul(shentsize).and_then(|d| shoff.checked_add(d)) else {
            break;
        };
        if base.checked_add(64).is_none_or(|end| end > bytes.len()) {
            break;
        }
        let Some(name_off) = read_u32_le(bytes, base) else {
            break;
        };
        let sh_type = read_u32_le(bytes, base + 4).unwrap_or(0);
        let sh_flags = read_u64_le(bytes, base + 8).unwrap_or(0);
        let sh_addr = read_u64_le(bytes, base + 16).unwrap_or(0);
        let sh_size = read_u64_le(bytes, base + 32).unwrap_or(0);

        if (sh_flags & SHF_ALLOC) == 0 || sh_size == 0 {
            continue;
        }

        let name = read_cstr(strtab, name_off as usize);
        let is_writable = (sh_flags & SHF_WRITE) != 0;
        let is_nobits = sh_type == SHT_NOBITS;

        let region = if is_nobits {
            // .bss / .noinit / stack / heap live strictly in SRAM.
            sram_used = sram_used.saturating_add(sh_size);
            MemoryRegion::Sram
        } else if is_writable {
            // Initialized writable sections (.data) occupy Flash (LMA) AND SRAM (VMA).
            flash_used = flash_used.saturating_add(sh_size);
            sram_used = sram_used.saturating_add(sh_size);
            MemoryRegion::FlashAndSram
        } else {
            // Read-only code/const sections (.text, .rodata, .isr_vector) live in Flash.
            flash_used = flash_used.saturating_add(sh_size);
            MemoryRegion::Flash
        };

        entries.push(SectionMemoryEntry {
            name,
            vaddr: sh_addr,
            size_bytes: sh_size,
            region,
        });
    }

    entries.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then_with(|| a.name.cmp(&b.name)));
    let section_count = entries.len();
    let top_sections = entries.into_iter().take(top_n.max(1)).collect();

    let flash_budget_bytes = flash_kb.saturating_mul(1024);
    let sram_budget_bytes = sram_kb.saturating_mul(1024);
    let flash_usage_pct = if flash_budget_bytes == 0 {
        0.0
    } else {
        (flash_used as f64 / flash_budget_bytes as f64) * 100.0
    };
    let sram_usage_pct = if sram_budget_bytes == 0 {
        0.0
    } else {
        (sram_used as f64 / sram_budget_bytes as f64) * 100.0
    };

    Ok(FirmwareMemoryMapReport {
        flash_used_bytes: flash_used,
        flash_budget_bytes,
        flash_usage_pct,
        flash_overflow: flash_budget_bytes > 0 && flash_used > flash_budget_bytes,
        sram_used_bytes: sram_used,
        sram_budget_bytes,
        sram_usage_pct,
        sram_overflow: sram_budget_bytes > 0 && sram_used > sram_budget_bytes,
        section_count,
        top_sections,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionBudgetDelta {
    pub name: String,
    pub old_bytes: u64,
    pub new_bytes: u64,
    pub delta_bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ElfBudgetDiff {
    pub flash_old_bytes: u64,
    pub flash_new_bytes: u64,
    pub flash_delta_bytes: i64,
    pub sram_old_bytes: u64,
    pub sram_new_bytes: u64,
    pub sram_delta_bytes: i64,
    pub flash_overflow: bool,
    pub sram_overflow: bool,
    pub top_section_deltas: Vec<SectionBudgetDelta>,
}

/// Compares two ELF64 firmware builds section-by-section to catch Flash/SRAM regressions in CI.
pub fn diff_elf64_memory_budgets(
    old_bytes: &[u8],
    new_bytes: &[u8],
    flash_kb: u64,
    sram_kb: u64,
    top_n: usize,
) -> anyhow::Result<ElfBudgetDiff> {
    let old_rep = analyze_elf64_memory_map(old_bytes, flash_kb, sram_kb, 256)?;
    let new_rep = analyze_elf64_memory_map(new_bytes, flash_kb, sram_kb, 256)?;
    let mut map: std::collections::BTreeMap<String, (u64, u64)> = std::collections::BTreeMap::new();
    for sec in &old_rep.top_sections {
        map.entry(sec.name.clone()).or_insert((0, 0)).0 += sec.size_bytes;
    }
    for sec in &new_rep.top_sections {
        map.entry(sec.name.clone()).or_insert((0, 0)).1 += sec.size_bytes;
    }
    let mut deltas: Vec<SectionBudgetDelta> = map
        .into_iter()
        .map(|(name, (o, n))| SectionBudgetDelta {
            name,
            old_bytes: o,
            new_bytes: n,
            delta_bytes: n as i64 - o as i64,
        })
        .collect();
    deltas.sort_by(|a, b| b.delta_bytes.abs().cmp(&a.delta_bytes.abs()));
    deltas.truncate(top_n);
    Ok(ElfBudgetDiff {
        flash_old_bytes: old_rep.flash_used_bytes,
        flash_new_bytes: new_rep.flash_used_bytes,
        flash_delta_bytes: new_rep.flash_used_bytes as i64 - old_rep.flash_used_bytes as i64,
        sram_old_bytes: old_rep.sram_used_bytes,
        sram_new_bytes: new_rep.sram_used_bytes,
        sram_delta_bytes: new_rep.sram_used_bytes as i64 - old_rep.sram_used_bytes as i64,
        flash_overflow: new_rep.flash_overflow,
        sram_overflow: new_rep.sram_overflow,
        top_section_deltas: deltas,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_real_current_elf64_binary_flash_sram_budget_and_overflow() {
        let exe_path = std::env::current_exe().unwrap();
        let bytes = std::fs::read(&exe_path).unwrap();
        if !bytes.starts_with(b"\x7fELF") || bytes.get(4) != Some(&2) {
            return;
        }

        // Generous budget (64 MiB Flash / 16 MiB SRAM) -> no overflow.
        let ok_rep = analyze_elf64_memory_map(&bytes, 65_536, 16_384, 5).unwrap();
        assert!(ok_rep.flash_used_bytes > 0);
        assert!(ok_rep.sram_used_bytes > 0);
        assert!(!ok_rep.flash_overflow);
        assert!(!ok_rep.sram_overflow);
        assert!(!ok_rep.top_sections.is_empty());

        // Tiny MCU budget (1 KiB Flash / 1 KiB SRAM) -> deterministically flags overflow.
        let ov_rep = analyze_elf64_memory_map(&bytes, 1, 1, 3).unwrap();
        assert!(ov_rep.flash_overflow);
        assert!(ov_rep.sram_overflow);
        assert_eq!(ov_rep.top_sections.len(), 3);
    }

    #[test]
    fn diff_elf64_memory_budgets_reports_zero_delta_for_identical_binary() {
        let exe = std::env::current_exe().unwrap();
        let bytes = std::fs::read(exe).unwrap();
        if bytes.starts_with(b"\x7fELF") {
            let diff = diff_elf64_memory_budgets(&bytes, &bytes, 4096, 1024, 5).unwrap();
            assert_eq!(diff.flash_delta_bytes, 0);
            assert_eq!(diff.sram_delta_bytes, 0);
        }
    }
}
