//! Pure-Rust ELF64 `.symtab` / `.dynsym` symbol-level size diff & bloat attribution.
//!
//! Pinpoints exact functions and static symbols responsible for `.text` / `.rodata` / `.bss`
//! firmware size regressions between two ELF64 builds.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

const SHT_SYMTAB: u32 = 2;
const SHT_DYNSYM: u32 = 11;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolSizeDelta {
    pub name: String,
    pub old_bytes: u64,
    pub new_bytes: u64,
    pub delta_bytes: i64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElfSymbolDiffReport {
    pub old_symbol_count: usize,
    pub new_symbol_count: usize,
    pub net_symbol_delta_bytes: i64,
    pub top_regressions: Vec<SymbolSizeDelta>,
    pub top_savings: Vec<SymbolSizeDelta>,
}

/// Extracts `(symbol_name -> total_size_bytes)` from an ELF64 little-endian binary's `.symtab`
/// (falling back to `.dynsym` when `.symtab` is stripped).
pub fn extract_elf64_symbol_sizes(elf: &[u8]) -> Result<BTreeMap<String, u64>> {
    if elf.len() < 64 || &elf[0..4] != b"\x7fELF" {
        bail!("not a valid ELF binary");
    }
    if elf[4] != 2 || elf[5] != 1 {
        bail!("only ELF64 little-endian binaries are supported for symbol diff");
    }
    let e_shoff = read_u64(elf, 40)? as usize;
    let e_shentsize = read_u16(elf, 58)? as usize;
    let e_shnum = read_u16(elf, 60)? as usize;
    if e_shoff == 0 || e_shentsize < 64 || e_shnum == 0 {
        bail!("ELF64 binary has no section header table");
    }

    let mut symtab_sec: Option<(usize, usize, usize)> = None;
    let mut dynsym_sec: Option<(usize, usize, usize)> = None;

    for i in 0..e_shnum {
        let Some(off) = i.checked_mul(e_shentsize).and_then(|d| e_shoff.checked_add(d)) else {
            break;
        };
        if off.checked_add(64).is_none_or(|end| end > elf.len()) {
            break;
        }
        let sh_type = read_u32(elf, off + 4)?;
        let sh_offset = read_u64(elf, off + 24)? as usize;
        let sh_size = read_u64(elf, off + 32)? as usize;
        let sh_link = read_u32(elf, off + 40)? as usize;
        if sh_type == SHT_SYMTAB {
            symtab_sec = Some((sh_offset, sh_size, sh_link));
        } else if sh_type == SHT_DYNSYM {
            dynsym_sec = Some((sh_offset, sh_size, sh_link));
        }
    }

    let (sym_off, sym_size, strtab_idx) = symtab_sec
        .or(dynsym_sec)
        .ok_or_else(|| anyhow::anyhow!("ELF64 contains neither .symtab nor .dynsym"))?;

    if strtab_idx >= e_shnum {
        bail!("invalid .strtab sh_link index {strtab_idx}");
    }
    let str_hdr = strtab_idx
        .checked_mul(e_shentsize)
        .and_then(|d| e_shoff.checked_add(d))
        .ok_or_else(|| anyhow::anyhow!("ELF64 .strtab header offset overflow"))?;
    let str_off = read_u64(elf, str_hdr.checked_add(24).ok_or_else(|| anyhow::anyhow!("offset overflow"))?)? as usize;
    let str_size = read_u64(elf, str_hdr.checked_add(32).ok_or_else(|| anyhow::anyhow!("offset overflow"))?)? as usize;
    let str_end = str_off.checked_add(str_size).ok_or_else(|| anyhow::anyhow!("ELF64 .strtab range overflow"))?;
    let strtab = elf
        .get(str_off..str_end)
        .ok_or_else(|| anyhow::anyhow!("ELF64 .strtab out of bounds"))?;
    let sym_end = sym_off.checked_add(sym_size).ok_or_else(|| anyhow::anyhow!("ELF64 .symtab range overflow"))?;
    let symtab = elf
        .get(sym_off..sym_end)
        .ok_or_else(|| anyhow::anyhow!("ELF64 .symtab out of bounds"))?;

    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    let entry_count = symtab.len() / 24;
    for idx in 0..entry_count {
        let base = idx * 24;
        let st_name = read_u32(symtab, base)? as usize;
        let st_size = read_u64(symtab, base + 16)?;
        if st_size == 0 || st_name >= strtab.len() {
            continue;
        }
        let end = strtab[st_name..]
            .iter()
            .position(|&b| b == 0)
            .map(|p| st_name + p)
            .unwrap_or(strtab.len());
        let name = String::from_utf8_lossy(&strtab[st_name..end]).into_owned();
        if !name.is_empty() {
            *sizes.entry(name).or_insert(0) += st_size;
        }
    }
    Ok(sizes)
}

/// Computes symbol-level size regressions and savings between two ELF64 binaries.
pub fn diff_elf64_symbol_sizes(
    old_elf: &[u8],
    new_elf: &[u8],
    top_n: usize,
) -> Result<ElfSymbolDiffReport> {
    let old_syms = extract_elf64_symbol_sizes(old_elf)?;
    let new_syms = extract_elf64_symbol_sizes(new_elf)?;

    let mut all_names = BTreeMap::new();
    for (k, &v) in &old_syms {
        all_names.insert(k.clone(), (v, 0u64));
    }
    for (k, &v) in &new_syms {
        all_names.entry(k.clone()).or_insert((0, 0)).1 = v;
    }

    let mut regressions = Vec::new();
    let mut savings = Vec::new();
    let mut net_delta: i64 = 0;

    for (name, (old_b, new_b)) in all_names {
        let delta = (new_b as i64) - (old_b as i64);
        net_delta += delta;
        if delta == 0 {
            continue;
        }
        let status = if old_b == 0 {
            "added"
        } else if new_b == 0 {
            "removed"
        } else if delta > 0 {
            "grew"
        } else {
            "shrunk"
        }
        .to_string();
        let item = SymbolSizeDelta {
            name,
            old_bytes: old_b,
            new_bytes: new_b,
            delta_bytes: delta,
            status,
        };
        if delta > 0 {
            regressions.push(item);
        } else {
            savings.push(item);
        }
    }

    regressions.sort_by(|a, b| b.delta_bytes.cmp(&a.delta_bytes));
    savings.sort_by(|a, b| a.delta_bytes.cmp(&b.delta_bytes));
    let limit = top_n.max(1);
    regressions.truncate(limit);
    savings.truncate(limit);

    Ok(ElfSymbolDiffReport {
        old_symbol_count: old_syms.len(),
        new_symbol_count: new_syms.len(),
        net_symbol_delta_bytes: net_delta,
        top_regressions: regressions,
        top_savings: savings,
    })
}

fn read_u16(buf: &[u8], off: usize) -> Result<u16> {
    let s = buf
        .get(off..off + 2)
        .ok_or_else(|| anyhow::anyhow!("EOF reading u16"))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(buf: &[u8], off: usize) -> Result<u32> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| anyhow::anyhow!("EOF reading u32"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(buf: &[u8], off: usize) -> Result<u64> {
    let s = buf
        .get(off..off + 8)
        .ok_or_else(|| anyhow::anyhow!("EOF reading u64"))?;
    Ok(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_elf64_with_syms(syms: &[(&str, u64)]) -> Vec<u8> {
        let mut strtab = vec![0u8];
        let mut symtab = vec![0u8; 24]; // null symbol 0
        for (name, size) in syms {
            let name_off = strtab.len() as u32;
            strtab.extend_from_slice(name.as_bytes());
            strtab.push(0);
            let mut ent = [0u8; 24];
            ent[0..4].copy_from_slice(&name_off.to_le_bytes());
            ent[4] = 0x12; // STB_GLOBAL | STT_FUNC
            ent[6..8].copy_from_slice(&1u16.to_le_bytes());
            ent[16..24].copy_from_slice(&size.to_le_bytes());
            symtab.extend_from_slice(&ent);
        }

        let str_off = 64u64;
        let sym_off = str_off + strtab.len() as u64;
        let sh_off = sym_off + symtab.len() as u64;

        let mut elf = vec![0u8; 64];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2; // ELF64
        elf[5] = 1; // LE
        elf[40..48].copy_from_slice(&sh_off.to_le_bytes());
        elf[58..60].copy_from_slice(&64u16.to_le_bytes());
        elf[60..62].copy_from_slice(&3u16.to_le_bytes()); // null + strtab + symtab

        elf.extend_from_slice(&strtab);
        elf.extend_from_slice(&symtab);

        // Section 0: SHT_NULL
        elf.extend_from_slice(&[0u8; 64]);
        // Section 1: SHT_STRTAB (3)
        let mut sh1 = [0u8; 64];
        sh1[4..8].copy_from_slice(&3u32.to_le_bytes());
        sh1[24..32].copy_from_slice(&str_off.to_le_bytes());
        sh1[32..40].copy_from_slice(&(strtab.len() as u64).to_le_bytes());
        elf.extend_from_slice(&sh1);
        // Section 2: SHT_SYMTAB (2), sh_link = 1
        let mut sh2 = [0u8; 64];
        sh2[4..8].copy_from_slice(&SHT_SYMTAB.to_le_bytes());
        sh2[24..32].copy_from_slice(&sym_off.to_le_bytes());
        sh2[32..40].copy_from_slice(&(symtab.len() as u64).to_le_bytes());
        sh2[40..44].copy_from_slice(&1u32.to_le_bytes());
        elf.extend_from_slice(&sh2);
        elf
    }

    #[test]
    fn elf64_symbol_diff_attributes_regressions_and_savings() {
        let old_elf = build_elf64_with_syms(&[
            ("meter_poll_loop", 1024),
            ("legacy_crc", 512),
        ]);
        let new_elf = build_elf64_with_syms(&[
            ("meter_poll_loop", 2048),
            ("dlms_cipher", 256),
        ]);
        let rep = diff_elf64_symbol_sizes(&old_elf, &new_elf, 5).expect("symbol diff");
        assert_eq!(rep.net_symbol_delta_bytes, 1024 + 256 - 512);
        assert_eq!(rep.top_regressions[0].name, "meter_poll_loop");
        assert_eq!(rep.top_regressions[0].delta_bytes, 1024);
        assert_eq!(rep.top_savings[0].name, "legacy_crc");
        assert_eq!(rep.top_savings[0].delta_bytes, -512);
    }
}
