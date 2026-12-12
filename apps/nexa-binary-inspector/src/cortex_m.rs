//! ARM Cortex-M Firmware Vector Table Analyzer & 16-bit Thumb Disassembler.
//!
//! Handles real-world Cortex-M raw firmware images (STM32 / GD32 / NXP / nRF) where
//! entry 0 is the Initial Main Stack Pointer (`MSP`) and exception handler entries
//! have bit 0 set (`Thumb state bit`), masking `raw_ptr & !1` as the hardware does.

use anyhow::bail;
use serde::{Deserialize, Serialize};

const EXCEPTION_NAMES: [&str; 16] = [
    "Initial_SP",
    "Reset_Handler",
    "NMI_Handler",
    "HardFault_Handler",
    "MemManage_Handler",
    "BusFault_Handler",
    "UsageFault_Handler",
    "Reserved_7",
    "Reserved_8",
    "Reserved_9",
    "Reserved_10",
    "SVC_Handler",
    "DebugMon_Handler",
    "Reserved_13",
    "PendSV_Handler",
    "SysTick_Handler",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CortexMVectorEntry {
    pub index: usize,
    pub name: String,
    pub raw_value: String,
    pub target_addr: String,
    pub thumb_bit_valid: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThumbInstruction {
    pub addr: String,
    pub opcode: String,
    pub mnemonic: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CortexMFirmwareReport {
    pub base_addr: String,
    pub initial_msp: String,
    pub msp_in_sram: bool,
    pub reset_handler: String,
    pub reset_thumb_valid: bool,
    pub vectors: Vec<CortexMVectorEntry>,
    pub reset_disasm: Vec<ThumbInstruction>,
}

/// Parses a raw ARM Cortex-M firmware image starting at `base_addr` (e.g. `0x0800_0000` for STM32 Flash).
pub fn analyze_cortex_m_firmware(
    raw: &[u8],
    base_addr: u32,
    disasm_count: usize,
) -> anyhow::Result<CortexMFirmwareReport> {
    if raw.len() < 64 {
        bail!("Cortex-M image too short ({} bytes, need >= 64 bytes for 16 core vectors)", raw.len());
    }

    let initial_msp = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    // Cortex-M SRAM typically resides in 0x2000_0000..0x20FF_FFFF (or 0x1000_0000 CCM)
    let msp_in_sram = (0x2000_0000..=0x20FF_FFFF).contains(&initial_msp)
        || (0x1000_0000..=0x100F_FFFF).contains(&initial_msp);

    let mut vectors = Vec::with_capacity(16);
    let mut reset_raw = 0u32;

    for (i, name) in EXCEPTION_NAMES.iter().enumerate() {
        let off = i * 4;
        let val = u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]);
        if i == 1 {
            reset_raw = val;
        }
        let thumb_bit_valid = if i == 0 || val == 0 {
            true
        } else {
            (val & 1) == 1
        };
        let target = if i == 0 { val } else { val & !1 };
        vectors.push(CortexMVectorEntry {
            index: i,
            name: (*name).to_string(),
            raw_value: format!("0x{val:08X}"),
            target_addr: format!("0x{target:08X}"),
            thumb_bit_valid,
        });
    }

    let reset_thumb_valid = (reset_raw & 1) == 1;
    let reset_target = reset_raw & !1;
    let reset_disasm = if reset_target >= base_addr {
        let off = (reset_target - base_addr) as usize;
        if off < raw.len() {
            disassemble_thumb16(&raw[off..], reset_target, disasm_count)
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    Ok(CortexMFirmwareReport {
        base_addr: format!("0x{base_addr:08X}"),
        initial_msp: format!("0x{initial_msp:08X}"),
        msp_in_sram,
        reset_handler: format!("0x{reset_target:08X}"),
        reset_thumb_valid,
        vectors,
        reset_disasm,
    })
}

/// Decodes common 16-bit ARM Thumb instructions (Cortex-M0/M3/M4/M33).
pub fn disassemble_thumb16(code: &[u8], start_addr: u32, max_insns: usize) -> Vec<ThumbInstruction> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 2 <= code.len() && out.len() < max_insns {
        let hw = u16::from_le_bytes([code[pos], code[pos + 1]]);
        let addr = start_addr.wrapping_add(pos as u32);
        let mnemonic = match hw {
            0xBF00 => "nop".to_string(),
            0xB672 => "cpsid i".to_string(),
            0xB662 => "cpsie i".to_string(),
            0x4770 => "bx lr".to_string(),
            h if (h & 0xFF00) == 0xBE00 => format!("bkpt #0x{:02X}", h & 0xFF),
            h if (h & 0xFE00) == 0xB400 => {
                let lr = if (h & 0x0100) != 0 { ", lr" } else { "" };
                format!("push {{regmask=0x{:02X}{lr}}}", h & 0xFF)
            }
            h if (h & 0xFE00) == 0xBC00 => {
                let pc = if (h & 0x0100) != 0 { ", pc" } else { "" };
                format!("pop {{regmask=0x{:02X}{pc}}}", h & 0xFF)
            }
            h if (h & 0xF800) == 0x2000 => {
                let rd = (h >> 8) & 0x7;
                let imm8 = h & 0xFF;
                format!("movs r{rd}, #0x{imm8:02X}")
            }
            h if (h & 0xF800) == 0x3000 => {
                let rd = (h >> 8) & 0x7;
                let imm8 = h & 0xFF;
                format!("adds r{rd}, #0x{imm8:02X}")
            }
            h if (h & 0xFF80) == 0xB000 => format!("add sp, #0x{:02X}", (h & 0x7F) * 4),
            h if (h & 0xFF80) == 0xB080 => format!("sub sp, #0x{:02X}", (h & 0x7F) * 4),
            h if (h & 0xF800) == 0xE000 => {
                let mut imm11 = (h & 0x07FF) as i32;
                if (imm11 & 0x0400) != 0 {
                    imm11 |= !0x07FF;
                }
                let target = addr.wrapping_add(4).wrapping_add((imm11 * 2) as u32);
                format!("b 0x{target:08X}")
            }
            h => format!("thumb16 0x{h:04X}"),
        };
        out.push(ThumbInstruction {
            addr: format!("0x{addr:08X}"),
            opcode: format!("{hw:04X}"),
            mnemonic,
        });
        pos += 2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_cortex_m_vector_table_masks_thumb_bit_and_disassembles_reset() {
        let base = 0x0800_0000u32;
        let mut img = vec![0u8; 0x80];
        // Vector 0: Initial MSP = 0x2002_0000 (128 KiB SRAM top)
        img[0..4].copy_from_slice(&0x2002_0000u32.to_le_bytes());
        // Vector 1: Reset_Handler = 0x0800_0041 (odd address -> Thumb bit set, real addr 0x0800_0040)
        img[4..8].copy_from_slice(&0x0800_0041u32.to_le_bytes());
        // Vector 3: HardFault_Handler = 0x0800_0051
        img[12..16].copy_from_slice(&0x0800_0051u32.to_le_bytes());

        // Thumb-16 instructions at 0x40: cpsid i; push {r4, lr}; movs r0, #1; bx lr
        let insns: [u16; 4] = [0xB672, 0xB510, 0x2001, 0x4770];
        for (i, hw) in insns.iter().enumerate() {
            img[0x40 + i * 2..0x40 + i * 2 + 2].copy_from_slice(&hw.to_le_bytes());
        }

        let report = analyze_cortex_m_firmware(&img, base, 4).unwrap();
        assert!(report.msp_in_sram);
        assert_eq!(report.initial_msp, "0x20020000");
        assert!(report.reset_thumb_valid);
        assert_eq!(report.reset_handler, "0x08000040");
        assert_eq!(report.reset_disasm.len(), 4);
        assert_eq!(report.reset_disasm[0].mnemonic, "cpsid i");
        assert_eq!(report.reset_disasm[2].mnemonic, "movs r0, #0x01");
        assert_eq!(report.reset_disasm[3].mnemonic, "bx lr");
    }
}
