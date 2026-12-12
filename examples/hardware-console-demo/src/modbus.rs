//! Production Modbus RTU protocol encoder/decoder with standard CRC-16 (`0xA001`).

use thiserror::Error;

pub const FC_READ_HOLDING_REGISTERS: u8 = 0x03;
pub const FC_WRITE_SINGLE_REGISTER: u8 = 0x06;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ModbusError {
    #[error("frame too short (len={0})")]
    TooShort(usize),
    #[error("CRC-16 mismatch: expected 0x{expected:04X}, got 0x{actual:04X}")]
    CrcMismatch { expected: u16, actual: u16 },
}

/// Computes standard Modbus RTU CRC-16 (poly 0xA001, init 0xFFFF).
pub fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= b as u16;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModbusRtuFrame {
    pub slave_id: u8,
    pub function_code: u8,
    pub payload: Vec<u8>,
}

impl ModbusRtuFrame {
    pub fn read_holding_registers(slave_id: u8, start_addr: u16, count: u16) -> Self {
        Self {
            slave_id,
            function_code: FC_READ_HOLDING_REGISTERS,
            payload: vec![
                (start_addr >> 8) as u8,
                (start_addr & 0xFF) as u8,
                (count >> 8) as u8,
                (count & 0xFF) as u8,
            ],
        }
    }

    pub fn write_single_register(slave_id: u8, reg_addr: u16, value: u16) -> Self {
        Self {
            slave_id,
            function_code: FC_WRITE_SINGLE_REGISTER,
            payload: vec![
                (reg_addr >> 8) as u8,
                (reg_addr & 0xFF) as u8,
                (value >> 8) as u8,
                (value & 0xFF) as u8,
            ],
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.payload.len() + 4);
        out.push(self.slave_id);
        out.push(self.function_code);
        out.extend_from_slice(&self.payload);
        let crc = crc16_modbus(&out);
        out.push((crc & 0xFF) as u8); // CRC Lo
        out.push((crc >> 8) as u8);   // CRC Hi
        out
    }

    pub fn decode(raw: &[u8]) -> Result<Self, ModbusError> {
        if raw.len() < 4 {
            return Err(ModbusError::TooShort(raw.len()));
        }
        let body = &raw[..raw.len() - 2];
        let expected = crc16_modbus(body);
        let actual = u16::from_le_bytes([raw[raw.len() - 2], raw[raw.len() - 1]]);
        if expected != actual {
            return Err(ModbusError::CrcMismatch { expected, actual });
        }
        Ok(Self {
            slave_id: body[0],
            function_code: body[1],
            payload: body[2..].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_decodes_and_verifies_modbus_rtu_crc16() {
        let req = ModbusRtuFrame::read_holding_registers(0x01, 0x0004, 0x0002);
        let wire = req.encode();
        let decoded = ModbusRtuFrame::decode(&wire).unwrap();
        assert_eq!(decoded, req);

        // Write single register round-trip.
        let wr = ModbusRtuFrame::write_single_register(0x01, 0x0004, 0x00FF);
        assert_eq!(ModbusRtuFrame::decode(&wr.encode()).unwrap(), wr);

        // Bit flip caught by CRC-16.
        let mut bad = wire.clone();
        bad[3] ^= 0x80;
        assert!(matches!(
            ModbusRtuFrame::decode(&bad),
            Err(ModbusError::CrcMismatch { .. })
        ));
    }
}
