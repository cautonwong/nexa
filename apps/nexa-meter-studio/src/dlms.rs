//! IEC 62056 DLMS/COSEM HDLC Type-3 Framing (CRC-16/X.25 FCS) & OBIS Code Dictionary.
//!
//! Brings global smart-meter interoperability (IEC 62056-46 HDLC + IEC 62056-61 OBIS)
//! alongside DL/T645-2007 and Modbus RTU/TCP inside `nexa-meter-studio`.

use anyhow::bail;
use serde::{Deserialize, Serialize};

/// Computes CRC-16/X.25 (ISO/IEC 13239 / IEC 62056-46 FCS):
/// poly `0x8408` (reflected `0x1021`), init `0xFFFF`, final XOR `0xFFFF`.
pub fn crc16_x25(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= byte as u16;
        for _ in 0..8 {
            if (crc & 0x0001) != 0 {
                crc = (crc >> 1) ^ 0x8408;
            } else {
                crc >>= 1;
            }
        }
    }
    crc ^ 0xFFFF
}

/// 6-byte OBIS (Object Identification System, IEC 62056-61) code `A-B:C.D.E.F`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObisCode(pub [u8; 6]);

impl ObisCode {
    /// Parses either dotted/canonical text (`1-0:1.8.0.255` or `1.0.1.8.0.255`)
    /// or 12-char raw hex (`0100010800FF`).
    pub fn parse(input: &str) -> anyhow::Result<Self> {
        let trimmed = input.trim();
        if trimmed.len() == 12 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
            let mut bytes = [0u8; 6];
            for i in 0..6 {
                bytes[i] = u8::from_str_radix(&trimmed[i * 2..i * 2 + 2], 16)?;
            }
            return Ok(Self(bytes));
        }
        let parts: Vec<&str> = trimmed
            .split(|c| c == '-' || c == ':' || c == '.' || c == '*')
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() != 6 {
            bail!("invalid OBIS code `{trimmed}` (expected 6 groups like 1-0:1.8.0.255 or 12 hex chars)");
        }
        let mut bytes = [0u8; 6];
        for (i, part) in parts.iter().enumerate() {
            bytes[i] = part.parse::<u8>()?;
        }
        Ok(Self(bytes))
    }

    pub fn to_canonical(&self) -> String {
        let [a, b, c, d, e, f] = self.0;
        format!("{a}-{b}:{c}.{d}.{e}.{f}")
    }

    pub fn to_hex(&self) -> String {
        let [a, b, c, d, e, f] = self.0;
        format!("{a:02X}{b:02X}{c:02X}{d:02X}{e:02X}{f:02X}")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObisMetadata {
    pub obis: String,
    pub hex: String,
    pub class_id: u16,
    pub name: String,
    pub unit: String,
}

/// Resolves standard IEC 62056-61 utility meter OBIS codes into human-readable metadata.
pub fn lookup_obis(code: ObisCode) -> ObisMetadata {
    let (class_id, name, unit) = match code.0 {
        [0, 0, 1, 0, 0, 255] => (8, "Meter Real-Time Clock", "datetime"),
        [0, 0, 96, 1, 0, 255] => (1, "Meter Serial Number", "string"),
        [1, 0, 1, 8, 0, 255] => (3, "Active Energy Import (+A) Total", "kWh"),
        [1, 0, 2, 8, 0, 255] => (3, "Active Energy Export (-A) Total", "kWh"),
        [1, 0, 3, 8, 0, 255] => (3, "Reactive Energy Import (+R) Total", "kvarh"),
        [1, 0, 14, 7, 0, 255] => (3, "Supply Frequency", "Hz"),
        [1, 0, 31, 7, 0, 255] => (3, "Phase A Instantaneous Current", "A"),
        [1, 0, 32, 7, 0, 255] => (3, "Phase A Instantaneous Voltage", "V"),
        [1, 0, 51, 7, 0, 255] => (3, "Phase B Instantaneous Current", "A"),
        [1, 0, 52, 7, 0, 255] => (3, "Phase B Instantaneous Voltage", "V"),
        [1, 0, 71, 7, 0, 255] => (3, "Phase C Instantaneous Current", "A"),
        [1, 0, 72, 7, 0, 255] => (3, "Phase C Instantaneous Voltage", "V"),
        [1, 0, 13, 7, 0, 255] => (3, "Total Power Factor", "PF"),
        _ => (1, "Custom / Vendor COSEM Object", "raw"),
    };
    ObisMetadata {
        obis: code.to_canonical(),
        hex: code.to_hex(),
        class_id,
        name: name.to_string(),
        unit: unit.to_string(),
    }
}

/// Decoded IEC 62056-46 HDLC Type-3 frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HdlcFrame {
    pub segmented: bool,
    pub dest_addr: u8,
    pub src_addr: u8,
    pub control: u8,
    pub info_hex: String,
    pub hcs_ok: bool,
    pub fcs_ok: bool,
}

/// Encodes a single-byte-address HDLC Type-3 frame (`0x7E [FMT(2)] [DST] [SRC] [CTRL] [HCS(2)?] [INFO] [FCS(2)] 0x7E`).
pub fn encode_hdlc_frame(dest_addr: u8, src_addr: u8, control: u8, info: &[u8]) -> Vec<u8> {
    let has_info = !info.is_empty();
    let frame_len = if has_info {
        2 + 1 + 1 + 1 + 2 + info.len() + 2
    } else {
        2 + 1 + 1 + 1 + 2
    };
    let fmt: u16 = 0xA000 | (frame_len as u16 & 0x07FF);
    let mut inner = Vec::with_capacity(frame_len);
    inner.extend_from_slice(&fmt.to_be_bytes());
    inner.push(dest_addr);
    inner.push(src_addr);
    inner.push(control);

    if has_info {
        let hcs = crc16_x25(&inner);
        inner.extend_from_slice(&hcs.to_le_bytes());
        inner.extend_from_slice(info);
    }
    let fcs = crc16_x25(&inner);
    inner.extend_from_slice(&fcs.to_le_bytes());

    let mut out = Vec::with_capacity(inner.len() + 2);
    out.push(0x7E);
    out.extend_from_slice(&inner);
    out.push(0x7E);
    out
}

/// Decodes and validates an IEC 62056-46 HDLC Type-3 frame (format type, length, HCS, and FCS).
pub fn decode_hdlc_frame(raw: &[u8]) -> anyhow::Result<HdlcFrame> {
    if raw.len() < 9 || raw[0] != 0x7E || raw[raw.len() - 1] != 0x7E {
        bail!("invalid HDLC frame: missing 0x7E flag delimiters or too short");
    }
    let body = &raw[1..raw.len() - 1];
    let fmt = u16::from_be_bytes([body[0], body[1]]);
    if (fmt >> 12) != 0x0A {
        bail!("unsupported HDLC frame format type (expected Type 3 = 0xA)");
    }
    let segmented = ((fmt >> 11) & 1) == 1;
    let declared_len = (fmt & 0x07FF) as usize;
    if declared_len != body.len() {
        bail!("HDLC length mismatch: header declares {declared_len}, actual {}", body.len());
    }
    if body.len() != 7 && body.len() < 9 {
        bail!("invalid HDLC body length {}: expected 7 (no info) or >= 9 (with HCS+FCS)", body.len());
    }

    let dest_addr = body[2];
    let src_addr = body[3];
    let control = body[4];

    // Verify full-frame FCS (last 2 bytes LE)
    let fcs_offset = body.len() - 2;
    let expected_fcs = u16::from_le_bytes([body[fcs_offset], body[fcs_offset + 1]]);
    let actual_fcs = crc16_x25(&body[..fcs_offset]);
    let fcs_ok = expected_fcs == actual_fcs;
    if !fcs_ok {
        bail!("HDLC FCS mismatch: expected 0x{expected_fcs:04X}, computed 0x{actual_fcs:04X}");
    }

    let (hcs_ok, info) = if body.len() > 7 {
        let expected_hcs = u16::from_le_bytes([body[5], body[6]]);
        let actual_hcs = crc16_x25(&body[..5]);
        if expected_hcs != actual_hcs {
            bail!("HDLC HCS mismatch: expected 0x{expected_hcs:04X}, computed 0x{actual_hcs:04X}");
        }
        let info_slice = body
            .get(7..fcs_offset)
            .ok_or_else(|| anyhow::anyhow!("HDLC info field slice out of bounds"))?;
        (true, info_slice)
    } else {
        (true, &[][..])
    };

    let mut info_hex = String::with_capacity(info.len() * 2);
    for b in info {
        info_hex.push_str(&format!("{b:02X}"));
    }

    Ok(HdlcFrame {
        segmented,
        dest_addr,
        src_addr,
        control,
        info_hex,
        hcs_ok,
        fcs_ok,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_decodes_hdlc_type3_with_crc16_x25_and_resolves_obis() {
        // Standard CRC-16/X.25 check value for ASCII "123456789" is 0x906E
        assert_eq!(crc16_x25(b"123456789"), 0x906E);

        // Parse OBIS from both canonical text and 12-char hex
        let obis_v = ObisCode::parse("1-0:32.7.0.255").unwrap();
        let meta_v = lookup_obis(obis_v);
        assert_eq!(meta_v.name, "Phase A Instantaneous Voltage");
        assert_eq!(meta_v.unit, "V");
        assert_eq!(meta_v.hex, "0100200700FF");

        let obis_e = ObisCode::parse("0100010800FF").unwrap();
        let meta_e = lookup_obis(obis_e);
        assert_eq!(meta_e.obis, "1-0:1.8.0.255");
        assert_eq!(meta_e.unit, "kWh");

        // Encode & decode HDLC I-frame carrying LLC + DLMS GET.request payload
        let payload = [0xE6, 0xE6, 0x00, 0xC0, 0x01, 0xC1, 0x00, 0x03];
        let wire = encode_hdlc_frame(0x03, 0x21, 0x10, &payload);
        let decoded = decode_hdlc_frame(&wire).unwrap();
        assert_eq!(decoded.dest_addr, 0x03);
        assert_eq!(decoded.src_addr, 0x21);
        assert_eq!(decoded.control, 0x10);
        assert!(decoded.hcs_ok && decoded.fcs_ok);
        assert_eq!(decoded.info_hex, "E6E600C001C10003");

        // Corrupt a payload byte -> FCS check rejects frame
        let mut corrupted = wire.clone();
        corrupted[10] ^= 0xFF;
        assert!(decode_hdlc_frame(&corrupted).is_err());
    }

    #[test]
    fn rejects_10_byte_hdlc_frame_without_slice_panic() {
        // 10-byte raw frame -> 8-byte body (impossible: 7 bytes without HCS/info, >=9 with HCS+FCS)
        let mut inner = vec![0xA0, 0x08, 0x03, 0x21, 0x10, 0x00];
        let fcs = crc16_x25(&inner);
        inner.extend_from_slice(&fcs.to_le_bytes());
        let mut raw = vec![0x7E];
        raw.extend_from_slice(&inner);
        raw.push(0x7E);
        assert_eq!(raw.len(), 10);
        assert!(decode_hdlc_frame(&raw).is_err());
    }
}
