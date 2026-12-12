//! Production DL/T645-2007 smart meter protocol encoder & decoder.
//!
//! Frame format:
//! `[0xFE..] 0x68 <A0..A5 (6B BCD addr LE)> 0x68 <C> <L> <DATA + 0x33> <CS (mod 256)> 0x16`

use thiserror::Error;

pub const CTRL_READ_DATA: u8 = 0x11;
pub const CTRL_READ_DATA_RESP: u8 = 0x91;
pub const CTRL_WRITE_DATA: u8 = 0x14;

/// Common DL/T645-2007 Data Identifiers (DI3..DI0).
pub const DI_PHASE_A_VOLTAGE: [u8; 4] = [0x02, 0x01, 0x01, 0x00];
pub const DI_PHASE_A_CURRENT: [u8; 4] = [0x02, 0x02, 0x01, 0x00];
pub const DI_TOTAL_ACTIVE_ENERGY: [u8; 4] = [0x00, 0x01, 0x00, 0x00];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Dlt645Error {
    #[error("missing 0x68 start delimiter")]
    MissingStart,
    #[error("frame truncated (expected {expected} bytes, got {actual})")]
    Truncated { expected: usize, actual: usize },
    #[error("missing second 0x68 delimiter at offset 7")]
    InvalidSecondDelimiter,
    #[error("checksum mismatch: expected 0x{expected:02X}, got 0x{actual:02X}")]
    ChecksumMismatch { expected: u8, actual: u8 },
    #[error("missing 0x16 end delimiter")]
    InvalidEndDelimiter,
    #[error("invalid BCD byte 0x{0:02X}")]
    InvalidBcd(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dlt645Frame {
    /// 6-byte BCD meter address in wire order (LSB first, A0..A5).
    pub address: [u8; 6],
    pub control: u8,
    /// Unscrambled (raw) data payload (before +0x33 wire scrambling).
    pub data: Vec<u8>,
}

impl Dlt645Frame {
    /// Builds a DL/T645-2007 Read Data (`C=0x11`) request for a 4-byte DI (DI3..DI0).
    pub fn read_request(address: [u8; 6], di_be: [u8; 4]) -> Self {
        // Wire order for DI is DI0..DI3 (little-endian).
        Self {
            address,
            control: CTRL_READ_DATA,
            data: vec![di_be[3], di_be[2], di_be[1], di_be[0]],
        }
    }

    /// Encodes frame with optional 4-byte `0xFE` wakeup preamble, `+0x33` data scrambling, and CS.
    pub fn encode(&self, with_wakeup_preamble: bool) -> Vec<u8> {
        let mut frame = Vec::with_capacity(self.data.len() + 16);
        if with_wakeup_preamble {
            frame.extend_from_slice(&[0xFE, 0xFE, 0xFE, 0xFE]);
        }
        let start_idx = frame.len();
        frame.push(0x68);
        frame.extend_from_slice(&self.address);
        frame.push(0x68);
        frame.push(self.control);
        frame.push(self.data.len() as u8);
        for &b in &self.data {
            frame.push(b.wrapping_add(0x33));
        }
        let cs = frame[start_idx..]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_add(b));
        frame.push(cs);
        frame.push(0x16);
        frame
    }

    /// Decodes a DL/T645-2007 frame from raw wire bytes (skipping leading `0xFE` wakeup bytes).
    pub fn decode(raw: &[u8]) -> Result<Self, Dlt645Error> {
        let start = raw
            .iter()
            .position(|&b| b == 0x68)
            .ok_or(Dlt645Error::MissingStart)?;
        let s = &raw[start..];
        if s.len() < 12 {
            return Err(Dlt645Error::Truncated {
                expected: 12,
                actual: s.len(),
            });
        }
        if s[7] != 0x68 {
            return Err(Dlt645Error::InvalidSecondDelimiter);
        }
        let data_len = s[9] as usize;
        let total_len = 12 + data_len;
        if s.len() < total_len {
            return Err(Dlt645Error::Truncated {
                expected: total_len,
                actual: s.len(),
            });
        }
        let expected_cs = s[..10 + data_len]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_add(b));
        let actual_cs = s[10 + data_len];
        if expected_cs != actual_cs {
            return Err(Dlt645Error::ChecksumMismatch {
                expected: expected_cs,
                actual: actual_cs,
            });
        }
        if s[11 + data_len] != 0x16 {
            return Err(Dlt645Error::InvalidEndDelimiter);
        }

        let mut address = [0u8; 6];
        address.copy_from_slice(&s[1..7]);
        let data: Vec<u8> = s[10..10 + data_len]
            .iter()
            .map(|&b| b.wrapping_sub(0x33))
            .collect();

        Ok(Self {
            address,
            control: s[8],
            data,
        })
    }

    /// Decodes a little-endian BCD value payload after the 4-byte DI header,
    /// scaling by `10^-decimals` (e.g. Phase A voltage `0x04, 0x22` -> `220.4 V`).
    pub fn decode_bcd_value(&self, decimals: u32) -> Result<f64, Dlt645Error> {
        if self.data.len() <= 4 {
            return Err(Dlt645Error::Truncated {
                expected: 5,
                actual: self.data.len(),
            });
        }
        let value_bytes = &self.data[4..];
        let mut integer_val: u64 = 0;
        let mut factor: u64 = 1;
        for &b in value_bytes {
            let lo = b & 0x0F;
            let hi = (b >> 4) & 0x0F;
            if lo > 9 || hi > 9 {
                return Err(Dlt645Error::InvalidBcd(b));
            }
            integer_val += (lo as u64) * factor;
            factor *= 10;
            integer_val += (hi as u64) * factor;
            factor *= 10;
        }
        Ok((integer_val as f64) / 10f64.powi(decimals as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_dlt645_voltage_frame_with_scrambling_and_checksum() {
        let addr = [0x01, 0x00, 0x00, 0x00, 0x00, 0x20];
        let req = Dlt645Frame::read_request(addr, DI_PHASE_A_VOLTAGE);
        let wire = req.encode(true);
        assert_eq!(&wire[..4], &[0xFE, 0xFE, 0xFE, 0xFE]);
        let decoded_req = Dlt645Frame::decode(&wire).unwrap();
        assert_eq!(decoded_req, req);

        // Simulated meter response: DI=[0x00,0x01,0x01,0x02], Voltage BCD=2204 (220.4V -> LE [0x04, 0x22])
        let resp = Dlt645Frame {
            address: addr,
            control: CTRL_READ_DATA_RESP,
            data: vec![0x00, 0x01, 0x01, 0x02, 0x04, 0x22],
        };
        let resp_wire = resp.encode(true);
        let parsed = Dlt645Frame::decode(&resp_wire).unwrap();
        let voltage = parsed.decode_bcd_value(1).unwrap();
        assert!((voltage - 220.4).abs() < 1e-6);

        // Corrupting 1 byte triggers checksum mismatch.
        let mut corrupted = resp_wire.clone();
        corrupted[12] ^= 0x01;
        assert!(matches!(
            Dlt645Frame::decode(&corrupted),
            Err(Dlt645Error::ChecksumMismatch { .. })
        ));
    }
}
