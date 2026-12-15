use anyhow::bail;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ElfSymbol {
    pub name: String,
    pub address: u64,
    pub size: u64,
    pub binding: &'static str,
    pub kind: &'static str,
}

/// Parses ELF64 `.symtab` (SHT_SYMTAB=2) and `.dynsym` (SHT_DYNSYM=11) symbol tables along with their linked string tables.
pub fn parse_elf64_symbols(bytes: &[u8]) -> anyhow::Result<Vec<ElfSymbol>> {
    if bytes.len() < 64 || &bytes[0..4] != b"\x7FELF" || bytes[4] != 2 {
        bail!("not a valid ELF64 binary");
    }
    let le = bytes[5] == 1;
    let rd16 = |off: usize| -> u16 {
        let b = [bytes[off], bytes[off + 1]];
        if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }
    };
    let rd32 = |off: usize| -> u32 {
        let b = [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]];
        if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }
    };
    let rd64 = |off: usize| -> u64 {
        let b = [
            bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3],
            bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7],
        ];
        if le { u64::from_le_bytes(b) } else { u64::from_be_bytes(b) }
    };

    let shoff = rd64(40) as usize;
    let shentsize = rd16(58) as usize;
    let shnum = rd16(60) as usize;
    let Some(sh_table_end) = shentsize.checked_mul(shnum).and_then(|sz| shoff.checked_add(sz)) else {
        return Ok(Vec::new());
    };
    if shoff == 0 || shentsize < 64 || sh_table_end > bytes.len() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for i in 0..shnum {
        let Some(sh) = i.checked_mul(shentsize).and_then(|d| shoff.checked_add(d)) else {
            break;
        };
        if sh.checked_add(64).is_none_or(|end| end > bytes.len()) {
            break;
        }
        let sh_type = rd32(sh + 4);
        if sh_type != 2 && sh_type != 11 {
            continue;
        }
        let sym_off = rd64(sh + 24) as usize;
        let sym_size = rd64(sh + 32) as usize;
        let str_idx = rd32(sh + 40) as usize;
        let entsize = rd64(sh + 56) as usize;
        let Some(sym_end) = sym_off.checked_add(sym_size) else {
            continue;
        };
        if entsize < 24 || str_idx >= shnum || bytes.get(sym_off..sym_end).is_none() {
            continue;
        }
        let Some(str_sh) = str_idx.checked_mul(shentsize).and_then(|d| shoff.checked_add(d)) else {
            continue;
        };
        if str_sh.checked_add(64).is_none_or(|end| end > bytes.len()) {
            continue;
        }
        let str_off = rd64(str_sh + 24) as usize;
        let str_size = rd64(str_sh + 32) as usize;
        let Some(strtab) = str_off.checked_add(str_size).and_then(|end| bytes.get(str_off..end)) else {
            continue;
        };

        let count = sym_size / entsize;
        for j in 0..count {
            let Some(e) = j.checked_mul(entsize).and_then(|d| sym_off.checked_add(d)) else {
                break;
            };
            if e.checked_add(24).is_none_or(|end| end > sym_end) {
                break;
            }
            let st_name = rd32(e) as usize;
            let st_info = bytes[e + 4];
            let st_value = rd64(e + 8);
            let st_size = rd64(e + 16);
            if st_name == 0 || st_name >= strtab.len() {
                continue;
            }
            let end = strtab[st_name..]
                .iter()
                .position(|&b| b == 0)
                .map(|p| st_name + p)
                .unwrap_or(strtab.len());
            let name = String::from_utf8_lossy(&strtab[st_name..end]).into_owned();
            if name.is_empty() {
                continue;
            }
            let binding = match st_info >> 4 {
                0 => "LOCAL",
                1 => "GLOBAL",
                2 => "WEAK",
                _ => "OTHER",
            };
            let kind = match st_info & 0x0F {
                0 => "NOTYPE",
                1 => "OBJECT",
                2 => "FUNC",
                3 => "SECTION",
                4 => "FILE",
                _ => "OTHER",
            };
            out.push(ElfSymbol {
                name,
                address: st_value,
                size: st_size,
                binding,
                kind,
            });
        }
    }
    Ok(out)
}

pub fn search_symbols(symbols: &[ElfSymbol], filter: Option<&str>, limit: usize) -> Vec<ElfSymbol> {
    let q = filter.map(|s| s.to_ascii_lowercase());
    symbols
        .iter()
        .filter(|sym| match &q {
            None => true,
            Some(pat) if pat.is_empty() => true,
            Some(pat) => sym.name.to_ascii_lowercase().contains(pat),
        })
        .take(limit)
        .cloned()
        .collect()
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DisasmInsn {
    pub address: String,
    pub bytes: String,
    pub mnemonic: String,
}

const REG64: [&str; 8] = ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi"];

/// Lightweight pure-Rust x86_64 instruction decoder covering function prologues, calls, jumps, and syscalls.
pub fn disassemble_x86_64(code: &[u8], base_addr: u64, max_insns: usize) -> Vec<DisasmInsn> {
    let mut out = Vec::new();
    let mut pc = 0usize;

    while pc < code.len() && out.len() < max_insns {
        let addr = base_addr.wrapping_add(pc as u64);
        let rem = &code[pc..];
        let (len, mnemonic) = if rem.len() >= 4 && rem[0..4] == [0xF3, 0x0F, 0x1E, 0xFA] {
            (4, "endbr64".to_string())
        } else if rem.len() >= 3 && rem[0..3] == [0x48, 0x89, 0xE5] {
            (3, "mov rbp, rsp".to_string())
        } else if rem.len() >= 4 && rem[0..3] == [0x48, 0x83, 0xEC] {
            (4, format!("sub rsp, 0x{:02x}", rem[3]))
        } else if rem.len() >= 4 && rem[0..3] == [0x48, 0x83, 0xC4] {
            (4, format!("add rsp, 0x{:02x}", rem[3]))
        } else if rem.len() >= 2 && rem[0..2] == [0x31, 0xC0] {
            (2, "xor eax, eax".to_string())
        } else if rem.len() >= 2 && rem[0..2] == [0x0F, 0x05] {
            (2, "syscall".to_string())
        } else if rem[0] == 0x90 {
            (1, "nop".to_string())
        } else if rem[0] == 0xC3 {
            (1, "ret".to_string())
        } else if rem[0] == 0xCC {
            (1, "int3".to_string())
        } else if (0x50..=0x57).contains(&rem[0]) {
            (1, format!("push {}", REG64[(rem[0] - 0x50) as usize]))
        } else if (0x58..=0x5F).contains(&rem[0]) {
            (1, format!("pop {}", REG64[(rem[0] - 0x58) as usize]))
        } else if rem[0] == 0xE8 && rem.len() >= 5 {
            let rel = i32::from_le_bytes([rem[1], rem[2], rem[3], rem[4]]) as i64;
            let target = addr.wrapping_add(5).wrapping_add(rel as u64);
            (5, format!("call 0x{target:016x}"))
        } else if rem[0] == 0xE9 && rem.len() >= 5 {
            let rel = i32::from_le_bytes([rem[1], rem[2], rem[3], rem[4]]) as i64;
            let target = addr.wrapping_add(5).wrapping_add(rel as u64);
            (5, format!("jmp 0x{target:016x}"))
        } else if rem[0] == 0xEB && rem.len() >= 2 {
            let rel = rem[1] as i8 as i64;
            let target = addr.wrapping_add(2).wrapping_add(rel as u64);
            (2, format!("jmp short 0x{target:016x}"))
        } else {
            (1, format!("db 0x{:02x}", rem[0]))
        };

        let bytes_hex = code[pc..pc + len]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(" ");
        out.push(DisasmInsn {
            address: format!("0x{addr:016x}"),
            bytes: bytes_hex,
            mnemonic,
        });
        pc += len;
    }
    out
}


/// Translates an ELF64 virtual address (`vaddr`) to its exact raw file offset via `PT_LOAD`
/// program headers (`p_type == 1`: `p_offset + (vaddr - p_vaddr)`).
pub fn elf64_vaddr_to_file_offset(bytes: &[u8], vaddr: u64) -> Option<usize> {
    if bytes.len() < 64 || &bytes[0..4] != b"\x7fELF" || bytes[4] != 2 || bytes[5] != 1 {
        return None;
    }
    let e_phoff = u64::from_le_bytes(bytes[32..40].try_into().ok()?) as usize;
    let e_phentsize = u16::from_le_bytes(bytes[54..56].try_into().ok()?) as usize;
    let e_phnum = u16::from_le_bytes(bytes[56..58].try_into().ok()?) as usize;
    if e_phentsize < 56 || e_phnum == 0 {
        return None;
    }
    for i in 0..e_phnum {
        let off = e_phoff.checked_add(i.checked_mul(e_phentsize)?)?;
        if off.checked_add(56).is_none_or(|end| end > bytes.len()) {
            break;
        }
        let p_type = u32::from_le_bytes(bytes[off..off + 4].try_into().ok()?);
        if p_type != 1 {
            continue; // PT_LOAD = 1
        }
        let p_offset = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().ok()?);
        let p_vaddr = u64::from_le_bytes(bytes[off + 16..off + 24].try_into().ok()?);
        let p_filesz = u64::from_le_bytes(bytes[off + 32..off + 40].try_into().ok()?);
        if vaddr >= p_vaddr && vaddr < p_vaddr.saturating_add(p_filesz) {
            let file_off = p_offset.checked_add(vaddr - p_vaddr)? as usize;
            if file_off < bytes.len() {
                return Some(file_off);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_elf64_symbols_from_current_binary_and_disassembles_x86_64_function() {
        // Real x86_64 function: endbr64; push rbp; mov rbp, rsp; sub rsp, 0x20; xor eax, eax; add rsp, 0x20; pop rbp; ret
        let code: &[u8] = &[
            0xF3, 0x0F, 0x1E, 0xFA,
            0x55,
            0x48, 0x89, 0xE5,
            0x48, 0x83, 0xEC, 0x20,
            0x31, 0xC0,
            0x48, 0x83, 0xC4, 0x20,
            0x5D,
            0xC3,
        ];
        let insns = disassemble_x86_64(code, 0x401000, 16);
        let mnemonics: Vec<&str> = insns.iter().map(|i| i.mnemonic.as_str()).collect();
        assert_eq!(
            mnemonics,
            vec![
                "endbr64",
                "push rbp",
                "mov rbp, rsp",
                "sub rsp, 0x20",
                "xor eax, eax",
                "add rsp, 0x20",
                "pop rbp",
                "ret",
            ]
        );

        // Live Linux ELF64 symbol extraction on the current test binary itself
        if let Ok(exe) = std::env::current_exe() {
            if let Ok(raw) = std::fs::read(&exe) {
                if raw.starts_with(b"\x7FELF") && raw.get(4) == Some(&2) {
                    let syms = parse_elf64_symbols(&raw).unwrap();
                    assert!(!syms.is_empty());
                    let main_hits = search_symbols(&syms, Some("main"), 20);
                    assert!(!main_hits.is_empty());
                }
            }
        }
    }

    #[test]
    fn maps_elf64_pt_load_vaddr_to_exact_file_offset() {
        let mut elf = vec![0u8; 0x400];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2; // 64-bit
        elf[5] = 1; // little-endian
        elf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff = 64
        elf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize = 56
        elf[56..58].copy_from_slice(&1u16.to_le_bytes());  // e_phnum = 1
        // PT_LOAD at offset 64: p_offset=0x200, p_vaddr=0x08001000, p_filesz=0x100
        elf[64..68].copy_from_slice(&1u32.to_le_bytes());
        elf[72..80].copy_from_slice(&0x200u64.to_le_bytes());
        elf[80..88].copy_from_slice(&0x0800_1000u64.to_le_bytes());
        elf[96..104].copy_from_slice(&0x100u64.to_le_bytes());

        assert_eq!(elf64_vaddr_to_file_offset(&elf, 0x0800_1040), Some(0x240));
        assert_eq!(elf64_vaddr_to_file_offset(&elf, 0x0800_2000), None);
    }
}
