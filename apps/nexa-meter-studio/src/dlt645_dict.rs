use anyhow::bail;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Dlt645DiSpec {
    pub di: u32,
    pub code: &'static str,
    pub name: &'static str,
    pub unit: &'static str,
    pub byte_len: usize,
    pub decimals: u32,
    pub signed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DecodedDiValue {
    pub di: String,
    pub name: String,
    pub value: f64,
    pub unit: String,
    pub formatted: String,
}

const DLT645_SPECS: &[Dlt645DiSpec] = &[
    Dlt645DiSpec { di: 0x0001_0000, code: "00010000", name: "正向有功总电能", unit: "kWh", byte_len: 4, decimals: 2, signed: false },
    Dlt645DiSpec { di: 0x0002_0000, code: "00020000", name: "反向有功总电能", unit: "kWh", byte_len: 4, decimals: 2, signed: false },
    Dlt645DiSpec { di: 0x0201_0100, code: "02010100", name: "A相电压", unit: "V", byte_len: 2, decimals: 1, signed: false },
    Dlt645DiSpec { di: 0x0201_0200, code: "02010200", name: "B相电压", unit: "V", byte_len: 2, decimals: 1, signed: false },
    Dlt645DiSpec { di: 0x0201_0300, code: "02010300", name: "C相电压", unit: "V", byte_len: 2, decimals: 1, signed: false },
    Dlt645DiSpec { di: 0x0202_0100, code: "02020100", name: "A相电流", unit: "A", byte_len: 3, decimals: 3, signed: true },
    Dlt645DiSpec { di: 0x0202_0200, code: "02020200", name: "B相电流", unit: "A", byte_len: 3, decimals: 3, signed: true },
    Dlt645DiSpec { di: 0x0202_0300, code: "02020300", name: "C相电流", unit: "A", byte_len: 3, decimals: 3, signed: true },
    Dlt645DiSpec { di: 0x0203_0000, code: "02030000", name: "瞬时总有功功率", unit: "kW", byte_len: 3, decimals: 4, signed: true },
    Dlt645DiSpec { di: 0x0206_0000, code: "02060000", name: "总功率因数", unit: "", byte_len: 2, decimals: 3, signed: true },
    Dlt645DiSpec { di: 0x0280_0002, code: "02800002", name: "电网频率", unit: "Hz", byte_len: 2, decimals: 2, signed: false },
];

pub fn lookup_di(di: u32) -> Option<&'static Dlt645DiSpec> {
    DLT645_SPECS.iter().find(|s| s.di == di)
}

/// Decodes little-endian DL/T645-2007 BCD data bytes into a physical engineering value.
/// When `wire_scrambled` is true, subtracts `0x33` (wrapping) from each byte before BCD decoding.
pub fn decode_dlt645_di(di: u32, raw_le: &[u8], wire_scrambled: bool) -> anyhow::Result<DecodedDiValue> {
    let spec = lookup_di(di).ok_or_else(|| anyhow::anyhow!("unknown DL/T645 DI 0x{di:08X}"))?;
    if raw_le.len() != spec.byte_len {
        bail!(
            "DL/T645 DI {} expects {} bytes, got {}",
            spec.code,
            spec.byte_len,
            raw_le.len()
        );
    }

    let mut bytes: Vec<u8> = raw_le
        .iter()
        .map(|&b| if wire_scrambled { b.wrapping_sub(0x33) } else { b })
        .collect();

    let mut negative = false;
    if spec.signed {
        let msb = bytes.last_mut().unwrap();
        if *msb & 0x80 != 0 {
            negative = true;
            *msb &= 0x7F;
        }
    }

    let mut int_val: u64 = 0;
    let mut mult: u64 = 1;
    for &b in &bytes {
        let lo = b & 0x0F;
        let hi = (b >> 4) & 0x0F;
        if lo > 9 || hi > 9 {
            bail!("invalid BCD byte 0x{b:02X} for DI {}", spec.code);
        }
        int_val += (lo as u64) * mult;
        mult *= 10;
        int_val += (hi as u64) * mult;
        mult *= 10;
    }

    let scale = 10f64.powi(spec.decimals as i32);
    let mut value = (int_val as f64) / scale;
    if negative {
        value = -value;
    }
    let formatted = if spec.unit.is_empty() {
        format!("{value:.*}", spec.decimals as usize)
    } else {
        format!("{value:.*} {}", spec.decimals as usize, spec.unit)
    };

    Ok(DecodedDiValue {
        di: spec.code.to_string(),
        name: spec.name.to_string(),
        value,
        unit: spec.unit.to_string(),
        formatted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_standard_dlt645_voltage_signed_current_and_energy_bcd() {
        // A-phase voltage 220.4 V -> LE BCD [0x04, 0x22]
        let v = decode_dlt645_di(0x0201_0100, &[0x04, 0x22], false).unwrap();
        assert!((v.value - 220.4).abs() < 1e-6);
        assert_eq!(v.formatted, "220.4 V");

        // Wire-scrambled (+0x33) A-phase voltage 220.4 V -> [0x37, 0x55]
        let v_wire = decode_dlt645_di(0x0201_0100, &[0x37, 0x55], true).unwrap();
        assert!((v_wire.value - 220.4).abs() < 1e-6);

        // Negative A-phase current -1.523 A -> LE signed BCD [0x23, 0x15, 0x80]
        let i_a = decode_dlt645_di(0x0202_0100, &[0x23, 0x15, 0x80], false).unwrap();
        assert!((i_a.value - (-1.523)).abs() < 1e-6);
        assert_eq!(i_a.formatted, "-1.523 A");

        // Forward active total energy 12345.67 kWh -> LE BCD [0x67, 0x45, 0x23, 0x01]
        let e = decode_dlt645_di(0x0001_0000, &[0x67, 0x45, 0x23, 0x01], false).unwrap();
        assert!((e.value - 12345.67).abs() < 1e-6);
        assert_eq!(e.formatted, "12345.67 kWh");

        // Invalid BCD nibbles must fail
        assert!(decode_dlt645_di(0x0201_0100, &[0xAB, 0x22], false).is_err());
    }
}
