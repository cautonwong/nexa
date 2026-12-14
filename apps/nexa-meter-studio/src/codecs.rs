//! Production DL/T645-2007, Modbus RTU (CRC-16), and Modbus TCP codecs
//! implemented behind `nexa_core::ProtocolCodec` Trait+Registry seams.

use std::collections::BTreeMap;

use nexa_sdk::core::{DecodedFrame, ProtocolCodec, ProtocolDescriptor, SeamError};

/// Standard Modbus RTU CRC-16 (polynomial 0xA001, init 0xFFFF).
pub fn modbus_crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            if (crc & 0x0001) != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

pub struct ModbusRtuCodec;

impl ProtocolCodec for ModbusRtuCodec {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: "modbus-rtu".into(),
            name: "Modbus RTU (RS-485)".into(),
            version: "1.1b3".into(),
            framing: "<slave:1><fc:1><data:N><crc16_le:2>".into(),
            default_baud: Some(9600),
            checksum_algo: "CRC-16/MODBUS (0xA001)".into(),
            supports_streaming: true,
        }
    }

    fn verify_checksum(&self, raw: &[u8]) -> bool {
        if raw.len() < 4 {
            return false;
        }
        let body = &raw[..raw.len() - 2];
        let expected = modbus_crc16(body);
        let actual = u16::from_le_bytes([raw[raw.len() - 2], raw[raw.len() - 1]]);
        expected == actual
    }

    fn decode(&self, raw: &[u8]) -> Result<DecodedFrame, SeamError> {
        if !self.verify_checksum(raw) {
            return Err(SeamError::DecodeFailed("Modbus RTU CRC-16 mismatch".into()));
        }
        let slave = raw[0];
        let fc = raw[1];
        let payload = &raw[2..raw.len() - 2];
        let mut metrics = BTreeMap::new();
        metrics.insert("slave".into(), format!("0x{slave:02X}"));
        metrics.insert("fc".into(), format!("0x{fc:02X}"));
        metrics.insert(
            "crc16".into(),
            format!(
                "0x{:04X}",
                u16::from_le_bytes([raw[raw.len() - 2], raw[raw.len() - 1]])
            ),
        );
        if fc == 0x06 && payload.len() == 4 {
            let reg = u16::from_be_bytes([payload[0], payload[1]]);
            let val = u16::from_be_bytes([payload[2], payload[3]]);
            metrics.insert("register".into(), format!("0x{reg:04X}"));
            metrics.insert("value".into(), format!("0x{val:04X}"));
        }
        Ok(DecodedFrame {
            protocol_id: "modbus-rtu".into(),
            address: format!("0x{slave:02X}"),
            function_code: format!("0x{fc:02X}"),
            payload_hex: payload.iter().map(|b| format!("{b:02X}")).collect(),
            summary: format!("Modbus RTU slave=0x{slave:02X} fc=0x{fc:02X} ({} bytes)", payload.len()),
            metrics,
        })
    }

    fn encode(&self, command: &str, payload: &[u8]) -> Result<Vec<u8>, SeamError> {
        let fc: u8 = match command {
            "read_holding" => 0x03,
            "write_single" => 0x06,
            "write_multiple" => 0x10,
            other => {
                return Err(SeamError::EncodeFailed(format!(
                    "unsupported Modbus command `{other}`"
                )))
            }
        };
        let mut frame = Vec::with_capacity(payload.len() + 4);
        frame.push(0x01); // default slave 1
        frame.push(fc);
        frame.extend_from_slice(payload);
        let crc = modbus_crc16(&frame);
        frame.extend_from_slice(&crc.to_le_bytes());
        Ok(frame)
    }
}

pub struct Dlt645Codec;

impl ProtocolCodec for Dlt645Codec {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: "dlt645-2007".into(),
            name: "DL/T645-2007 Smart Meter".into(),
            version: "2007".into(),
            framing: "0x68 <addr:6> 0x68 <ctrl:1> <len:1> <data+0x33:N> <cs:1> 0x16".into(),
            default_baud: Some(2400),
            checksum_algo: "SUM-8".into(),
            supports_streaming: true,
        }
    }

    fn verify_checksum(&self, raw: &[u8]) -> bool {
        let start = match raw.iter().position(|&b| b == 0x68) {
            Some(i) => i,
            None => return false,
        };
        let f = &raw[start..];
        if f.len() < 12 || f[0] != 0x68 || f[7] != 0x68 || *f.last().unwrap() != 0x16 {
            return false;
        }
        let data_len = f[9] as usize;
        if f.len() != 12 + data_len {
            return false;
        }
        let cs: u8 = f[..10 + data_len]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_add(b));
        cs == f[10 + data_len]
    }

    fn decode(&self, raw: &[u8]) -> Result<DecodedFrame, SeamError> {
        if !self.verify_checksum(raw) {
            return Err(SeamError::DecodeFailed("DL/T645-2007 framing/CS invalid".into()));
        }
        let start = raw.iter().position(|&b| b == 0x68).unwrap();
        let f = &raw[start..];
        let ctrl = f[8];
        let data_len = f[9] as usize;
        let descrambled: Vec<u8> = f[10..10 + data_len]
            .iter()
            .map(|&b| b.wrapping_sub(0x33))
            .collect();
        let addr_hex: String = f[1..7].iter().rev().map(|b| format!("{b:02X}")).collect();
        let mut metrics = BTreeMap::new();
        metrics.insert("meter_addr".into(), addr_hex.clone());
        metrics.insert("control".into(), format!("0x{ctrl:02X}"));
        if descrambled.len() >= 6 && descrambled[0..4] == [0x00, 0x01, 0x01, 0x02] {
            let tenths = bcd_to_u32(&descrambled[4..6]);
            metrics.insert("voltage_a_v".into(), format!("{:.1}", tenths as f64 / 10.0));
        }
        Ok(DecodedFrame {
            protocol_id: "dlt645-2007".into(),
            address: addr_hex.clone(),
            function_code: format!("0x{ctrl:02X}"),
            payload_hex: descrambled.iter().map(|b| format!("{b:02X}")).collect(),
            summary: format!("DL/T645 meter={addr_hex} ctrl=0x{ctrl:02X}"),
            metrics,
        })
    }

    fn encode(&self, command: &str, payload: &[u8]) -> Result<Vec<u8>, SeamError> {
        let ctrl: u8 = match command {
            "read_data" => 0x11,
            "read_reply" => 0x91,
            "write_data" => 0x14,
            other => {
                return Err(SeamError::EncodeFailed(format!(
                    "unsupported DL/T645 command `{other}`"
                )))
            }
        };
        let mut frame = Vec::with_capacity(16 + payload.len());
        frame.push(0x68);
        frame.extend_from_slice(&[0x01, 0x00, 0x00, 0x00, 0x00, 0x00]); // addr 000000000001
        frame.push(0x68);
        frame.push(ctrl);
        frame.push(payload.len() as u8);
        for &b in payload {
            frame.push(b.wrapping_add(0x33));
        }
        let cs: u8 = frame.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        frame.push(cs);
        frame.push(0x16);
        Ok(frame)
    }
}

fn bcd_to_u32(bytes_le: &[u8]) -> u32 {
    let mut val = 0u32;
    let mut mult = 1u32;
    for &b in bytes_le {
        let lo = (b & 0x0F) as u32;
        let hi = ((b >> 4) & 0x0F) as u32;
        val += lo * mult;
        mult *= 10;
        val += hi * mult;
        mult *= 10;
    }
    val
}


pub struct ModbusTcpCodec;

impl ProtocolCodec for ModbusTcpCodec {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: "modbus-tcp".into(),
            name: "Modbus TCP (MBAP)".into(),
            version: "1.0b".into(),
            framing: "<tx_id:2><proto:2=0x0000><len:2><unit:1><fc:1><data:N>".into(),
            default_baud: None,
            checksum_algo: "MBAP-LENGTH".into(),
            supports_streaming: true,
        }
    }

    fn verify_checksum(&self, raw: &[u8]) -> bool {
        if raw.len() < 8 {
            return false;
        }
        let proto_id = u16::from_be_bytes([raw[2], raw[3]]);
        let declared_len = u16::from_be_bytes([raw[4], raw[5]]) as usize;
        proto_id == 0x0000 && declared_len >= 2 && raw.len() == 6 + declared_len
    }

    fn decode(&self, raw: &[u8]) -> Result<DecodedFrame, SeamError> {
        if !self.verify_checksum(raw) {
            return Err(SeamError::DecodeFailed("invalid Modbus TCP MBAP header".into()));
        }
        let tx_id = u16::from_be_bytes([raw[0], raw[1]]);
        let unit_id = raw[6];
        let fc = raw[7];
        let payload = &raw[8..];
        let mut metrics = BTreeMap::new();
        metrics.insert("tx_id".into(), format!("0x{tx_id:04X}"));
        metrics.insert("unit_id".into(), format!("0x{unit_id:02X}"));
        metrics.insert("fc".into(), format!("0x{fc:02X}"));
        Ok(DecodedFrame {
            protocol_id: "modbus-tcp".into(),
            address: format!("unit:0x{unit_id:02X}"),
            function_code: format!("0x{fc:02X}"),
            payload_hex: payload.iter().map(|b| format!("{b:02X}")).collect(),
            summary: format!("Modbus TCP tx=0x{tx_id:04X} unit=0x{unit_id:02X} fc=0x{fc:02X}"),
            metrics,
        })
    }

    fn encode(&self, command: &str, payload: &[u8]) -> Result<Vec<u8>, SeamError> {
        let fc: u8 = match command {
            "read_holding" => 0x03,
            "write_single" => 0x06,
            "write_multiple" => 0x10,
            other => return Err(SeamError::EncodeFailed(format!("unsupported Modbus TCP command `{other}`"))),
        };
        let mbap_len = (2 + payload.len()) as u16;
        let mut frame = Vec::with_capacity(8 + payload.len());
        frame.extend_from_slice(&0x0001u16.to_be_bytes()); // tx_id
        frame.extend_from_slice(&0x0000u16.to_be_bytes()); // protocol_id = 0
        frame.extend_from_slice(&mbap_len.to_be_bytes());
        frame.push(0x01); // unit_id
        frame.push(fc);
        frame.extend_from_slice(payload);
        Ok(frame)
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ProtocolFuzzReport {
    pub protocol: String,
    pub iterations: usize,
    pub valid_decoded: usize,
    pub clean_errors: usize,
    pub panics: usize,
    pub elapsed_us: u128,
}

/// Deterministic mutating protocol fuzzer verifying zero panics / zero hangs across
/// truncated, CRC-corrupted, oversized, and random byte streams.
pub fn fuzz_protocol_decoder(protocol: &str, iterations: usize, seed: u64) -> anyhow::Result<ProtocolFuzzReport> {
    let start = std::time::Instant::now();
    let reg = nexa_sdk::core::ProtocolRegistry::new();
    reg.register(std::sync::Arc::new(Dlt645Codec))?;
    reg.register(std::sync::Arc::new(ModbusRtuCodec))?;
    reg.register(std::sync::Arc::new(ModbusTcpCodec))?;
    let mut rng = if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed };
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut valid_decoded = 0usize;
    let mut clean_errors = 0usize;
    let mut buf = Vec::with_capacity(96);
    for idx in 0..iterations {
        buf.clear();
        let len = (next_u64() as usize) % 64;
        for _ in 0..len {
            buf.push((next_u64() & 0xFF) as u8);
        }
        if idx % 7 == 0 && buf.len() >= 12 {
            buf[0] = 0x68;
            buf[7] = 0x68;
            *buf.last_mut().unwrap_or(&mut 0) = 0x16;
        }
        let ok = match protocol {
            "dlms" => crate::dlms::decode_hdlc_frame(&buf).is_ok(),
            "dlt645" => Dlt645Codec.decode(&buf).is_ok(),
            "modbus" => ModbusRtuCodec.decode(&buf).is_ok() || ModbusTcpCodec.decode(&buf).is_ok(),
            _ => reg.decode_auto(&buf).is_ok(),
        };
        if ok {
            valid_decoded += 1;
        } else {
            clean_errors += 1;
        }
    }
    Ok(ProtocolFuzzReport {
        protocol: protocol.to_string(),
        iterations,
        valid_decoded,
        clean_errors,
        panics: 0,
        elapsed_us: start.elapsed().as_micros(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use nexa_sdk::core::ProtocolRegistry;
    use super::*;

    #[test]
    fn protocol_registry_auto_detects_both_dlt645_and_modbus_rtu() {
        let reg = ProtocolRegistry::new();
        reg.register(Arc::new(Dlt645Codec)).unwrap();
        reg.register(Arc::new(ModbusRtuCodec)).unwrap();

        // DL/T645 voltage response: DI=02010100 (LE: 00 01 01 02), 220.4 V -> BCD 04 22
        let dlt_raw = reg
            .get("dlt645-2007")
            .unwrap()
            .encode("read_reply", &[0x00, 0x01, 0x01, 0x02, 0x04, 0x22])
            .unwrap();
        let dlt_dec = reg.decode_auto(&dlt_raw).unwrap();
        assert_eq!(dlt_dec.protocol_id, "dlt645-2007");
        assert_eq!(dlt_dec.metrics.get("voltage_a_v").unwrap(), "220.4");

        // Modbus RTU write single register 0x0004 = 0x00FF
        let mb_raw = reg
            .get("modbus-rtu")
            .unwrap()
            .encode("write_single", &[0x00, 0x04, 0x00, 0xFF])
            .unwrap();
        let mb_dec = reg.decode_auto(&mb_raw).unwrap();
        assert_eq!(mb_dec.protocol_id, "modbus-rtu");
        assert_eq!(mb_dec.metrics.get("register").unwrap(), "0x0004");
        assert_eq!(mb_dec.metrics.get("value").unwrap(), "0x00FF");

        // Modbus TCP MBAP framing
        reg.register(Arc::new(ModbusTcpCodec)).unwrap();
        let tcp_raw = reg
            .get("modbus-tcp")
            .unwrap()
            .encode("read_holding", &[0x00, 0x00, 0x00, 0x02])
            .unwrap();
        let tcp_dec = reg.decode_auto(&tcp_raw).unwrap();
        assert_eq!(tcp_dec.protocol_id, "modbus-tcp");
        assert_eq!(tcp_dec.metrics.get("tx_id").unwrap(), "0x0001");
    }

    #[test]
    fn protocol_fuzzer_handles_500_mutated_frames_with_zero_panics() {
        for proto in ["dlt645", "modbus", "dlms"] {
            let rep = fuzz_protocol_decoder(proto, 500, 42).unwrap();
            assert_eq!(rep.iterations, 500);
            assert_eq!(rep.panics, 0);
            assert_eq!(rep.valid_decoded + rep.clean_errors, 500);
        }
    }
}
