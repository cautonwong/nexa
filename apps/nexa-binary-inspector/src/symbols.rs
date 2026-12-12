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
    if shoff == 0 || shentsize < 64 || shoff + shentsize * shnum > bytes.len() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for i in 0..shnum {
        let sh = shoff + i * shentsize;
        let sh_type = rd32(sh + 4);
        if sh_type != 2 && sh_type != 11 {
            continue;
        }
        let sym_off = rd64(sh + 24) as usize;
        let sym_size = rd64(sh + 32) as usize;
        let str_idx = rd32(sh + 40) as usize;
        let entsize = rd64(sh + 56) as usize;
        if entsize < 24 || str_idx >= shnum || sym_off + sym_size > bytes.len() {
            continue;
        }
        let str_sh = shoff + str_idx * shentsize;
        let str_off = rd64(str_sh + 24) as usize;
        let str_size = rd64(str_sh + 32) as usize;
        if str_off + str_size > bytes.len() {
            continue;
        }
        let strtab = &bytes[str_off..str_off + str_size];

        let count = sym_size / entsize;
        for j in 0..count {
            let e = sym_off + j * entsize;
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
        let addr = base_addr + pc as u64;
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
            let target = (addr as i64 + 5 + rel) as u64;
            (5, format!("call 0x{target:016x}"))
        } else if rem[0] == 0xE9 && rem.len() >= 5 {
            let rel = i32::from_le_bytes([rem[1], rem[2], rem[3], rem[4]]) as i64;
            let target = (addr as i64 + 5 + rel) as u64;
            (5, format!("jmp 0x{target:016x}"))
        } else if rem[0] == 0xEB && rem.len() >= 2 {
            let rel = rem[1] as i8 as i64;
            let target = (addr as i64 + 2 + rel) as u64;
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
}
