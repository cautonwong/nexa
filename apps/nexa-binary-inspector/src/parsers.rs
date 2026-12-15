//! Zero-copy native binary & packet parsers for PCAP, ELF64, and Intel HEX.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum InspectError {
    #[error("truncated binary buffer: need {needed} bytes, got {actual}")]
    Truncated { needed: usize, actual: usize },
    #[error("invalid magic header: {0}")]
    InvalidMagic(String),
    #[error("Intel HEX checksum mismatch on line {line}: expected 0x{expected:02X}, got 0x{actual:02X}")]
    IntelHexChecksum {
        line: usize,
        expected: u8,
        actual: u8,
    },
    #[error("malformed Intel HEX line {line}: {reason}")]
    IntelHexFormat { line: usize, reason: String },
}

/// Parsed summary of a single captured PCAP packet (Ethernet + IPv4 + TCP/UDP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcapPacketSummary {
    pub index: usize,
    pub ts_sec: u32,
    pub ts_usec: u32,
    pub incl_len: u32,
    pub orig_len: u32,
    pub protocol: String,
    pub src: String,
    pub dst: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcapSummary {
    pub version_major: u16,
    pub version_minor: u16,
    pub snaplen: u32,
    pub network: u32,
    pub packets: Vec<PcapPacketSummary>,
}

/// Parses a classic PCAP binary slice (both little-endian and big-endian magic).
pub fn parse_pcap(data: &[u8]) -> Result<PcapSummary, InspectError> {
    if data.len() < 24 {
        return Err(InspectError::Truncated {
            needed: 24,
            actual: data.len(),
        });
    }
    let magic = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let little_endian = match magic {
        0xD4C3_B2A1 => true,  // little-endian 0xa1b2c3d4 on wire
        0xA1B2_C3D4 => false, // big-endian
        other => return Err(InspectError::InvalidMagic(format!("0x{other:08X}"))),
    };

    let read_u16 = |off: usize| -> u16 {
        if little_endian {
            u16::from_le_bytes([data[off], data[off + 1]])
        } else {
            u16::from_be_bytes([data[off], data[off + 1]])
        }
    };
    let read_u32 = |off: usize| -> u32 {
        if little_endian {
            u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
        } else {
            u32::from_be_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
        }
    };

    let version_major = read_u16(4);
    let version_minor = read_u16(6);
    let snaplen = read_u32(16);
    let network = read_u32(20);

    let mut offset = 24usize;
    let mut packets = Vec::new();
    while offset + 16 <= data.len() {
        let ts_sec = read_u32(offset);
        let ts_usec = read_u32(offset + 4);
        let incl_len = read_u32(offset + 8);
        let orig_len = read_u32(offset + 12);
        offset += 16;
        let end = offset.saturating_add(incl_len as usize);
        if end > data.len() {
            break;
        }
        let pkt = &data[offset..end];
        let (protocol, src, dst) = dissect_eth_ipv4(pkt);
        packets.push(PcapPacketSummary {
            index: packets.len(),
            ts_sec,
            ts_usec,
            incl_len,
            orig_len,
            protocol,
            src,
            dst,
        });
        offset = end;
    }

    Ok(PcapSummary {
        version_major,
        version_minor,
        snaplen,
        network,
        packets,
    })
}

fn dissect_eth_ipv4(pkt: &[u8]) -> (String, String, String) {
    if pkt.len() < 34 {
        return ("RAW".into(), "-".into(), "-".into());
    }
    let ethertype = u16::from_be_bytes([pkt[12], pkt[13]]);
    if ethertype != 0x0800 {
        return (format!("ETH(0x{ethertype:04X})"), "-".into(), "-".into());
    }
    let ip = &pkt[14..];
    let ihl = ((ip[0] & 0x0F) as usize) * 4;
    if ip.len() < ihl || ihl < 20 {
        return ("IPv4(malformed)".into(), "-".into(), "-".into());
    }
    let proto_num = ip[9];
    let src_ip = format!("{}.{}.{}.{}", ip[12], ip[13], ip[14], ip[15]);
    let dst_ip = format!("{}.{}.{}.{}", ip[16], ip[17], ip[18], ip[19]);
    let l4 = &ip[ihl..];
    match proto_num {
        6 if l4.len() >= 4 => {
            let sp = u16::from_be_bytes([l4[0], l4[1]]);
            let dp = u16::from_be_bytes([l4[2], l4[3]]);
            ("TCP".into(), format!("{src_ip}:{sp}"), format!("{dst_ip}:{dp}"))
        }
        17 if l4.len() >= 4 => {
            let sp = u16::from_be_bytes([l4[0], l4[1]]);
            let dp = u16::from_be_bytes([l4[2], l4[3]]);
            ("UDP".into(), format!("{src_ip}:{sp}"), format!("{dst_ip}:{dp}"))
        }
        1 => ("ICMP".into(), src_ip, dst_ip),
        other => (format!("IP({other})"), src_ip, dst_ip),
    }
}

/// Parsed ELF64 executable/firmware header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elf64Header {
    pub little_endian: bool,
    pub machine: String,
    pub entry_point: u64,
    pub ph_offset: u64,
    pub sh_offset: u64,
    pub ph_count: u16,
    pub sh_count: u16,
}

pub fn parse_elf64(data: &[u8]) -> Result<Elf64Header, InspectError> {
    if data.len() < 64 {
        return Err(InspectError::Truncated {
            needed: 64,
            actual: data.len(),
        });
    }
    if &data[0..4] != b"\x7FELF" || data[4] != 2 {
        return Err(InspectError::InvalidMagic("expected ELF64 (\\x7fELF class=2)".into()));
    }
    let little_endian = data[5] == 1;
    let r16 = |o: usize| -> u16 {
        if little_endian {
            u16::from_le_bytes([data[o], data[o + 1]])
        } else {
            u16::from_be_bytes([data[o], data[o + 1]])
        }
    };
    let r64 = |o: usize| -> u64 {
        let b = [
            data[o],
            data[o + 1],
            data[o + 2],
            data[o + 3],
            data[o + 4],
            data[o + 5],
            data[o + 6],
            data[o + 7],
        ];
        if little_endian {
            u64::from_le_bytes(b)
        } else {
            u64::from_be_bytes(b)
        }
    };

    let machine_id = r16(18);
    let machine = match machine_id {
        0x3E => "x86_64",
        0xB7 => "AArch64",
        0xF3 => "RISC-V",
        0x28 => "ARM",
        _ => "Unknown",
    }
    .to_string();

    Ok(Elf64Header {
        little_endian,
        machine,
        entry_point: r64(24),
        ph_offset: r64(32),
        sh_offset: r64(40),
        ph_count: r16(56),
        sh_count: r16(60),
    })
}

/// Parsed Intel HEX firmware segment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntelHexSegment {
    pub address: u32,
    pub bytes: Vec<u8>,
}

/// Parses and checksum-verifies an Intel HEX firmware image (supports record types 00, 01, 04).
pub fn parse_intel_hex(text: &str) -> Result<Vec<IntelHexSegment>, InspectError> {
    let mut upper_addr: u32 = 0;
    let mut segments = Vec::new();

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if !line.starts_with(':') || line.len() < 11 || (line.len() - 1) % 2 != 0 {
            return Err(InspectError::IntelHexFormat {
                line: line_no,
                reason: "invalid prefix or odd hex length".into(),
            });
        }
        let hex_str = &line[1..];
        let mut bytes = Vec::with_capacity(hex_str.len() / 2);
        for chunk in hex_str.as_bytes().chunks_exact(2) {
            let s = std::str::from_utf8(chunk).map_err(|_| InspectError::IntelHexFormat {
                line: line_no,
                reason: "non-UTF8 hex digit".into(),
            })?;
            let val = u8::from_str_radix(s, 16).map_err(|_| InspectError::IntelHexFormat {
                line: line_no,
                reason: format!("invalid hex byte `{s}`"),
            })?;
            bytes.push(val);
        }

        let count = bytes[0] as usize;
        if bytes.len() != count + 5 {
            return Err(InspectError::IntelHexFormat {
                line: line_no,
                reason: format!("byte count mismatch (declared {count}, got {})", bytes.len() - 5),
            });
        }
        let sum: u8 = bytes[..bytes.len() - 1]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_add(b));
        let expected_cs = (!sum).wrapping_add(1);
        let actual_cs = bytes[bytes.len() - 1];
        if expected_cs != actual_cs {
            return Err(InspectError::IntelHexChecksum {
                line: line_no,
                expected: expected_cs,
                actual: actual_cs,
            });
        }

        let addr = u16::from_be_bytes([bytes[1], bytes[2]]) as u32;
        let rec_type = bytes[3];
        let payload = &bytes[4..4 + count];
        match rec_type {
            0x00 => segments.push(IntelHexSegment {
                address: upper_addr | addr,
                bytes: payload.to_vec(),
            }),
            0x01 => break, // EOF
            0x04 if payload.len() == 2 => {
                upper_addr = (u16::from_be_bytes([payload[0], payload[1]]) as u32) << 16;
            }
            _ => {}
        }
    }

    Ok(segments)
}

/// Zero-copy O(1)-slice virtual-scroll hex dump renderer (16 bytes per row).
pub fn format_hex_window(data: &[u8], start_offset: usize, max_rows: usize) -> Vec<String> {
    let mut rows = Vec::with_capacity(max_rows);
    let mut off = start_offset;
    for _ in 0..max_rows {
        if off >= data.len() {
            break;
        }
        let end = (off + 16).min(data.len());
        let slice = &data[off..end];
        let hex_part: String = slice
            .iter()
            .map(|b| format!("{b:02X} "))
            .collect();
        let ascii_part: String = slice
            .iter()
            .map(|&b| if (0x20..=0x7E).contains(&b) { b as char } else { '.' })
            .collect();
        rows.push(format!("{off:08X}  {hex_part:<48} |{ascii_part}|"));
        off += 16;
    }
    rows
}


/// Parsed ELF64 section header with resolved name from `.shstrtab`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elf64Section {
    pub name: String,
    pub sh_type: u32,
    pub addr: u64,
    pub offset: u64,
    pub size: u64,
}

pub fn parse_elf64_sections(data: &[u8]) -> Result<Vec<Elf64Section>, InspectError> {
    let hdr = parse_elf64(data)?;
    let r16 = |o: usize| -> u16 {
        if hdr.little_endian {
            u16::from_le_bytes([data[o], data[o + 1]])
        } else {
            u16::from_be_bytes([data[o], data[o + 1]])
        }
    };
    let r32 = |o: usize| -> u32 {
        let b = [data[o], data[o + 1], data[o + 2], data[o + 3]];
        if hdr.little_endian { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }
    };
    let r64 = |o: usize| -> u64 {
        let b = [data[o], data[o + 1], data[o + 2], data[o + 3], data[o + 4], data[o + 5], data[o + 6], data[o + 7]];
        if hdr.little_endian { u64::from_le_bytes(b) } else { u64::from_be_bytes(b) }
    };

    let sh_entsize = r16(58) as usize;
    let shstrndx = r16(62) as usize;
    let sh_off = hdr.sh_offset as usize;
    let sh_num = hdr.sh_count as usize;
    if sh_off == 0 || sh_num == 0 || sh_entsize < 64 {
        return Ok(Vec::new());
    }

    let strtab_slice: &[u8] = if shstrndx < sh_num {
        shstrndx
            .checked_mul(sh_entsize)
            .and_then(|delta| sh_off.checked_add(delta))
            .filter(|&entry_off| entry_off.checked_add(64).is_some_and(|end| end <= data.len()))
            .and_then(|entry_off| {
                let str_off = r64(entry_off + 24) as usize;
                let str_size = r64(entry_off + 32) as usize;
                str_off.checked_add(str_size).and_then(|end| data.get(str_off..end))
            })
            .unwrap_or(&[])
    } else {
        &[]
    };

    let mut sections = Vec::new();
    for i in 0..sh_num {
        let Some(off) = i.checked_mul(sh_entsize).and_then(|d| sh_off.checked_add(d)) else {
            break;
        };
        if off.checked_add(64).is_none_or(|end| end > data.len()) {
            break;
        }
        let name_off = r32(off) as usize;
        let name = if name_off < strtab_slice.len() {
            let end = strtab_slice[name_off..]
                .iter()
                .position(|&b| b == 0)
                .map(|p| name_off + p)
                .unwrap_or(strtab_slice.len());
            String::from_utf8_lossy(&strtab_slice[name_off..end]).to_string()
        } else {
            format!(".sec{i}")
        };
        sections.push(Elf64Section {
            name,
            sh_type: r32(off + 4),
            addr: r64(off + 16),
            offset: r64(off + 24),
            size: r64(off + 32),
        });
    }
    Ok(sections)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcapngSummary {
    pub total_blocks: usize,
    pub enhanced_packets: usize,
}

/// Parses PCAPng block stream (Section Header Block 0x0A0D0D0A + Enhanced Packet Block 0x00000006).
pub fn parse_pcapng(data: &[u8]) -> Result<PcapngSummary, InspectError> {
    if data.len() < 28 {
        return Err(InspectError::Truncated { needed: 28, actual: data.len() });
    }
    let first_type = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    if first_type != 0x0A0D_0D0A {
        return Err(InspectError::InvalidMagic(format!("expected PCAPng SHB 0x0A0D0D0A, got 0x{first_type:08X}")));
    }
    let mut off = 0usize;
    let mut total_blocks = 0usize;
    let mut enhanced_packets = 0usize;
    while off + 12 <= data.len() {
        let block_type = u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]);
        let block_len = u32::from_le_bytes([data[off + 4], data[off + 5], data[off + 6], data[off + 7]]) as usize;
        if block_len < 12 || off + block_len > data.len() {
            break;
        }
        total_blocks += 1;
        if block_type == 0x0000_0006 {
            enhanced_packets += 1;
        }
        off += block_len;
    }
    Ok(PcapngSummary { total_blocks, enhanced_packets })
}


#[derive(Debug, Clone, Serialize)]
pub struct PeSection {
    pub name: String,
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub raw_size: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct PeSummary {
    pub machine: String,
    pub is_pe32_plus: bool,
    pub entry_point_rva: u32,
    pub section_count: u16,
    pub sections: Vec<PeSection>,
}

/// Parses a Windows PE32 / PE32+ executable/DLL header (`MZ` -> `e_lfanew` -> `PE\0\0` COFF + Optional + Sections).
pub fn parse_pe_header(bytes: &[u8]) -> anyhow::Result<PeSummary> {
    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        anyhow::bail!("not a DOS/PE image (missing MZ magic)");
    }
    let e_lfanew = u32::from_le_bytes([bytes[0x3C], bytes[0x3D], bytes[0x3E], bytes[0x3F]]) as usize;
    if bytes.len() < e_lfanew + 24 || &bytes[e_lfanew..e_lfanew + 4] != b"PE\0\0" {
        anyhow::bail!("missing PE\\0\\0 signature at 0x{e_lfanew:X}");
    }
    let coff = e_lfanew + 4;
    let machine_id = u16::from_le_bytes([bytes[coff], bytes[coff + 1]]);
    let machine = match machine_id {
        0x8664 => "x86_64 (AMD64)".to_string(),
        0x014C => "x86 (I386)".to_string(),
        0xAA64 => "AArch64 (ARM64)".to_string(),
        other => format!("0x{other:04X}"),
    };
    let section_count = u16::from_le_bytes([bytes[coff + 2], bytes[coff + 3]]);
    let opt_size = u16::from_le_bytes([bytes[coff + 16], bytes[coff + 17]]) as usize;
    let opt_off = coff + 20;
    let (is_pe32_plus, entry_point_rva) = if opt_size >= 20 && bytes.len() >= opt_off + 20 {
        let magic = u16::from_le_bytes([bytes[opt_off], bytes[opt_off + 1]]);
        let ep = u32::from_le_bytes([
            bytes[opt_off + 16],
            bytes[opt_off + 17],
            bytes[opt_off + 18],
            bytes[opt_off + 19],
        ]);
        (magic == 0x20B, ep)
    } else {
        (false, 0)
    };

    let sec_table = opt_off + opt_size;
    let mut sections = Vec::new();
    for i in 0..(section_count as usize) {
        let off = sec_table + i * 40;
        if off + 40 > bytes.len() {
            break;
        }
        let raw_name = &bytes[off..off + 8];
        let name = String::from_utf8_lossy(raw_name)
            .trim_end_matches('\0')
            .to_string();
        let virtual_size = u32::from_le_bytes([bytes[off + 8], bytes[off + 9], bytes[off + 10], bytes[off + 11]]);
        let virtual_address = u32::from_le_bytes([bytes[off + 12], bytes[off + 13], bytes[off + 14], bytes[off + 15]]);
        let raw_size = u32::from_le_bytes([bytes[off + 16], bytes[off + 17], bytes[off + 18], bytes[off + 19]]);
        sections.push(PeSection {
            name,
            virtual_size,
            virtual_address,
            raw_size,
        });
    }

    Ok(PeSummary {
        machine,
        is_pe32_plus,
        entry_point_rva,
        section_count,
        sections,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct MachOSummary {
    pub kind: &'static str,
    pub cpu_arch: String,
    pub ncmds: u32,
}

/// Parses a macOS Mach-O 64-bit (`0xCFFAEDFE` / `0xFEEDFACF`) or Universal FAT (`0xCAFEBABE`) header.
pub fn parse_macho_header(bytes: &[u8]) -> anyhow::Result<MachOSummary> {
    if bytes.len() < 28 {
        anyhow::bail!("buffer too small for Mach-O header");
    }
    let magic_be = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if magic_be == 0xCAFE_BABE {
        let nfat = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        return Ok(MachOSummary {
            kind: "Mach-O Universal FAT",
            cpu_arch: format!("{nfat} architectures"),
            ncmds: nfat,
        });
    }
    let le = match magic_be {
        0xCFFA_EDFE => true,  // MH_MAGIC_64 little-endian on disk
        0xFEED_FACF => false, // MH_MAGIC_64 big-endian
        _ => anyhow::bail!("unrecognized Mach-O magic 0x{magic_be:08X}"),
    };
    let rd32 = |off: usize| -> u32 {
        let s = [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]];
        if le { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) }
    };
    let cputype = rd32(4);
    let cpu_arch = match cputype {
        0x0100_000C => "ARM64 (Apple Silicon)".into(),
        0x0100_0007 => "x86_64".into(),
        other => format!("0x{other:08X}"),
    };
    let ncmds = rd32(16);
    Ok(MachOSummary {
        kind: "Mach-O 64-bit",
        cpu_arch,
        ncmds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_pcap_ethernet_ipv4_tcp_packet() {
        let mut buf = Vec::new();
        // Little-endian PCAP global header
        buf.extend_from_slice(&0xA1B2_C3D4u32.to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&0i32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&65535u32.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes()); // LINKTYPE_ETHERNET

        // Synthetic Ethernet (14B) + IPv4 (20B) + TCP (4B ports) = 38 bytes
        let mut pkt = vec![0u8; 38];
        pkt[12] = 0x08;
        pkt[13] = 0x00; // IPv4
        pkt[14] = 0x45; // v4, IHL=20
        pkt[23] = 6; // TCP
        pkt[26..30].copy_from_slice(&[192, 168, 1, 10]);
        pkt[30..34].copy_from_slice(&[10, 0, 0, 5]);
        pkt[34..36].copy_from_slice(&502u16.to_be_bytes()); // Modbus TCP port
        pkt[36..38].copy_from_slice(&443u16.to_be_bytes());

        buf.extend_from_slice(&1_700_000_000u32.to_le_bytes());
        buf.extend_from_slice(&500u32.to_le_bytes());
        buf.extend_from_slice(&(pkt.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(pkt.len() as u32).to_le_bytes());
        buf.extend_from_slice(&pkt);

        let pcap = parse_pcap(&buf).unwrap();
        assert_eq!(pcap.packets.len(), 1);
        assert_eq!(pcap.packets[0].protocol, "TCP");
        assert_eq!(pcap.packets[0].src, "192.168.1.10:502");
        assert_eq!(pcap.packets[0].dst, "10.0.0.5:443");
    }

    #[test]
    fn parses_elf64_header_and_intel_hex_firmware_with_checksum() {
        let mut elf = vec![0u8; 64];
        elf[0..4].copy_from_slice(b"\x7FELF");
        elf[4] = 2; // 64-bit
        elf[5] = 1; // little-endian
        elf[18..20].copy_from_slice(&0xF3u16.to_le_bytes()); // RISC-V
        elf[24..32].copy_from_slice(&0x8000_0000u64.to_le_bytes());
        let hdr = parse_elf64(&elf).unwrap();
        assert_eq!(hdr.machine, "RISC-V");
        assert_eq!(hdr.entry_point, 0x8000_0000);

        let ihex = ":020000040800F2\n:04010000DEADBEEFC3\n:00000001FF\n";
        let segs = parse_intel_hex(ihex).unwrap();
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].address, 0x0800_0100);
        assert_eq!(segs[0].bytes, vec![0xDE, 0xAD, 0xBE, 0xEF]);

        let hex_rows = format_hex_window(&elf, 0, 2);
        assert_eq!(hex_rows.len(), 2);
        assert!(hex_rows[0].contains("7F 45 4C 46"));
    }

    #[test]
    fn parses_pcapng_shb_and_epb_blocks_and_real_elf64_sections() {
        // Minimal PCAPng: 28-byte SHB + 32-byte EPB
        let mut ng = Vec::new();
        ng.extend_from_slice(&0x0A0D_0D0Au32.to_le_bytes());
        ng.extend_from_slice(&28u32.to_le_bytes());
        ng.extend_from_slice(&0x1A2B_3C4Du32.to_le_bytes());
        ng.extend_from_slice(&1u16.to_le_bytes());
        ng.extend_from_slice(&0u16.to_le_bytes());
        ng.extend_from_slice(&(-1i64).to_le_bytes());
        ng.extend_from_slice(&28u32.to_le_bytes());

        ng.extend_from_slice(&0x0000_0006u32.to_le_bytes()); // EPB
        ng.extend_from_slice(&32u32.to_le_bytes());
        ng.extend_from_slice(&[0u8; 20]);
        ng.extend_from_slice(&32u32.to_le_bytes());

        let summary = parse_pcapng(&ng).unwrap();
        assert_eq!(summary.total_blocks, 2);
        assert_eq!(summary.enhanced_packets, 1);

        // Parse real ELF64 sections of our own test binary on Linux!
        if let Ok(exe) = std::env::current_exe() {
            if let Ok(bytes) = std::fs::read(exe) {
                if bytes.starts_with(b"\x7FELF") {
                    let secs = parse_elf64_sections(&bytes).unwrap();
                    assert!(secs.iter().any(|s| s.name == ".text"));
                }
            }
        }
    }

    #[test]
    fn parses_windows_pe32_plus_and_macos_macho64_headers() {
        // Minimal valid PE32+ image with 1 `.text` section
        let mut pe = vec![0u8; 0x140];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes()); // e_lfanew = 0x80
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes()); // AMD64
        pe[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // 1 section
        pe[0x94..0x96].copy_from_slice(&0x20u16.to_le_bytes()); // opt header size = 32
        let opt = 0x98;
        pe[opt..opt + 2].copy_from_slice(&0x20Bu16.to_le_bytes()); // PE32+
        pe[opt + 16..opt + 20].copy_from_slice(&0x1000u32.to_le_bytes()); // EntryPoint RVA
        let sec = opt + 0x20;
        pe[sec..sec + 5].copy_from_slice(b".text");
        pe[sec + 8..sec + 12].copy_from_slice(&0x400u32.to_le_bytes());
        pe[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[sec + 16..sec + 20].copy_from_slice(&0x200u32.to_le_bytes());

        let parsed_pe = parse_pe_header(&pe).unwrap();
        assert!(parsed_pe.is_pe32_plus);
        assert_eq!(parsed_pe.machine, "x86_64 (AMD64)");
        assert_eq!(parsed_pe.entry_point_rva, 0x1000);
        assert_eq!(parsed_pe.sections.len(), 1);
        assert_eq!(parsed_pe.sections[0].name, ".text");

        // Minimal valid Apple Silicon Mach-O 64-bit header
        let mut macho = vec![0u8; 32];
        macho[0..4].copy_from_slice(&0xCFFA_EDFEu32.to_be_bytes());
        macho[4..8].copy_from_slice(&0x0100_000Cu32.to_le_bytes()); // CPU_TYPE_ARM64
        macho[16..20].copy_from_slice(&14u32.to_le_bytes()); // 14 load commands
        let parsed_macho = parse_macho_header(&macho).unwrap();
        assert_eq!(parsed_macho.kind, "Mach-O 64-bit");
        assert_eq!(parsed_macho.cpu_arch, "ARM64 (Apple Silicon)");
        assert_eq!(parsed_macho.ncmds, 14);
    }

    #[test]
    fn elf64_section_parser_handles_overflowed_header_offsets_without_panicking() {
        let mut elf = vec![0u8; 64];
        elf[0..4].copy_from_slice(b"\x7FELF");
        elf[4] = 2; // 64-bit
        elf[5] = 1; // little-endian
        elf[40..48].copy_from_slice(&(u64::MAX - 16).to_le_bytes()); // e_shoff overflow
        elf[58..60].copy_from_slice(&64u16.to_le_bytes()); // e_shentsize
        elf[60..62].copy_from_slice(&4u16.to_le_bytes()); // e_shnum
        elf[62..64].copy_from_slice(&1u16.to_le_bytes()); // e_shstrndx
        let secs = parse_elf64_sections(&elf).unwrap();
        assert!(secs.is_empty());
    }
}
