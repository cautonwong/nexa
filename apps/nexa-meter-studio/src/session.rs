use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use nexa_sdk::core::ProtocolRegistry;
use serde::{Deserialize, Serialize};

/// A single captured TX/RX industrial protocol frame persisted in JSONL format.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FrameRecord {
    pub seq: u64,
    pub timestamp_ms: u128,
    pub direction: String,
    pub protocol: String,
    pub hex: String,
    pub summary: String,
}

/// Append-only JSONL frame recorder flushing every frame for crash-safe field captures.
pub struct FrameRecorder {
    file: File,
    next_seq: u64,
}

impl FrameRecorder {
    pub fn open(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path.as_ref())
            .with_context(|| format!("failed to open capture file {}", path.as_ref().display()))?;
        Ok(Self { file, next_seq: 1 })
    }

    pub fn record(&mut self, direction: &str, protocol: &str, raw: &[u8], summary: &str) -> anyhow::Result<FrameRecord> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let rec = FrameRecord {
            seq: self.next_seq,
            timestamp_ms: ts,
            direction: direction.to_string(),
            protocol: protocol.to_string(),
            hex: encode_hex_upper(raw),
            summary: summary.to_string(),
        };
        self.next_seq += 1;
        let line = serde_json::to_string(&rec)?;
        writeln!(self.file, "{line}")?;
        self.file.flush()?;
        Ok(rec)
    }
}

/// Loads recorded JSONL frames and optionally re-decodes each frame through `ProtocolRegistry`.
pub fn replay_jsonl(path: impl AsRef<Path>, registry: &ProtocolRegistry) -> anyhow::Result<Vec<FrameRecord>> {
    let f = File::open(path.as_ref())
        .with_context(|| format!("failed to open replay file {}", path.as_ref().display()))?;
    let reader = BufReader::new(f);
    let mut out = Vec::new();
    for (idx, line) in reader.lines().enumerate() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut rec: FrameRecord = serde_json::from_str(trimmed)
            .with_context(|| format!("invalid JSONL frame at line {}", idx + 1))?;
        if let Ok(bytes) = decode_hex(&rec.hex) {
            if let Ok(decoded) = registry.decode_auto(&bytes) {
                rec.protocol = decoded.protocol_id;
                rec.summary = decoded.summary;
            }
        }
        out.push(rec);
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct ModbusTcpProbeResult {
    pub endpoint: String,
    pub transaction_id: u16,
    pub unit_id: u8,
    pub function_code: u8,
    pub registers: Vec<u16>,
    pub tx_hex: String,
    pub rx_hex: String,
}

/// Sends a real Modbus TCP FC03 (Read Holding Registers) MBAP frame over TCP and parses the response.
pub fn probe_modbus_tcp(
    addr: &str,
    transaction_id: u16,
    unit_id: u8,
    start_reg: u16,
    quantity: u16,
    timeout_ms: u64,
) -> anyhow::Result<ModbusTcpProbeResult> {
    if quantity == 0 || quantity > 125 {
        bail!("Modbus FC03 quantity must be in 1..=125 (got {quantity})");
    }
    let sock: SocketAddr = addr
        .to_socket_addrs()
        .with_context(|| format!("failed to resolve Modbus TCP address `{addr}`"))?
        .next()
        .context("address resolved to empty socket list")?;
    let timeout = Duration::from_millis(timeout_ms);
    let mut stream = TcpStream::connect_timeout(&sock, timeout)
        .with_context(|| format!("failed to connect to Modbus TCP slave at {addr}"))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;

    // 7-byte MBAP header + 5-byte FC03 PDU
    let mut tx = Vec::with_capacity(12);
    tx.extend_from_slice(&transaction_id.to_be_bytes());
    tx.extend_from_slice(&0u16.to_be_bytes()); // Protocol ID = 0
    tx.extend_from_slice(&6u16.to_be_bytes()); // Length = UnitID(1) + PDU(5)
    tx.push(unit_id);
    tx.push(0x03);
    tx.extend_from_slice(&start_reg.to_be_bytes());
    tx.extend_from_slice(&quantity.to_be_bytes());

    stream.write_all(&tx)?;
    stream.flush()?;

    // Read 7-byte MBAP header
    let mut mbap = [0u8; 7];
    stream.read_exact(&mut mbap).context("failed reading MBAP header")?;
    let rx_tx_id = u16::from_be_bytes([mbap[0], mbap[1]]);
    let proto_id = u16::from_be_bytes([mbap[2], mbap[3]]);
    let length = u16::from_be_bytes([mbap[4], mbap[5]]) as usize;
    let rx_unit = mbap[6];
    if proto_id != 0 || length < 2 || length > 260 {
        bail!("invalid Modbus TCP MBAP header (proto={proto_id}, len={length})");
    }
    let pdu_len = length - 1;
    let mut pdu = vec![0u8; pdu_len];
    stream.read_exact(&mut pdu).context("failed reading Modbus PDU")?;

    let mut rx = Vec::with_capacity(7 + pdu_len);
    rx.extend_from_slice(&mbap);
    rx.extend_from_slice(&pdu);

    let fc = pdu[0];
    if fc & 0x80 != 0 {
        let exc = pdu.get(1).copied().unwrap_or(0);
        bail!("Modbus slave exception: fc=0x{fc:02X}, code=0x{exc:02X}");
    }
    if fc != 0x03 || pdu.len() < 2 {
        bail!("unexpected Modbus function code 0x{fc:02X}");
    }
    let byte_count = pdu[1] as usize;
    if pdu.len() < 2 + byte_count || byte_count % 2 != 0 {
        bail!("truncated Modbus FC03 register payload");
    }
    let mut registers = Vec::with_capacity(byte_count / 2);
    for pair in pdu[2..2 + byte_count].chunks_exact(2) {
        registers.push(u16::from_be_bytes([pair[0], pair[1]]));
    }

    Ok(ModbusTcpProbeResult {
        endpoint: addr.to_string(),
        transaction_id: rx_tx_id,
        unit_id: rx_unit,
        function_code: fc,
        registers,
        tx_hex: encode_hex_upper(&tx),
        rx_hex: encode_hex_upper(&rx),
    })
}

#[cfg(test)]
pub fn serve_modbus_tcp_once(listener: &std::net::TcpListener, holding_regs: &[u16]) -> anyhow::Result<()> {
    let (mut stream, _) = listener.accept()?;
    let mut req = [0u8; 12];
    stream.read_exact(&mut req)?;
    let tx_id = u16::from_be_bytes([req[0], req[1]]);
    let unit_id = req[6];
    let fc = req[7];
    let start = u16::from_be_bytes([req[8], req[9]]) as usize;
    let qty = u16::from_be_bytes([req[10], req[11]]) as usize;

    let mut resp = Vec::new();
    if fc != 0x03 || start + qty > holding_regs.len() {
        resp.extend_from_slice(&tx_id.to_be_bytes());
        resp.extend_from_slice(&0u16.to_be_bytes());
        resp.extend_from_slice(&3u16.to_be_bytes());
        resp.push(unit_id);
        resp.push(fc | 0x80);
        resp.push(0x02); // Illegal Data Address
    } else {
        let byte_count = (qty * 2) as u8;
        let mbap_len = (1 + 2 + qty * 2) as u16;
        resp.extend_from_slice(&tx_id.to_be_bytes());
        resp.extend_from_slice(&0u16.to_be_bytes());
        resp.extend_from_slice(&mbap_len.to_be_bytes());
        resp.push(unit_id);
        resp.push(0x03);
        resp.push(byte_count);
        for &val in &holding_regs[start..start + qty] {
            resp.extend_from_slice(&val.to_be_bytes());
        }
    }
    stream.write_all(&resp)?;
    stream.flush()?;
    Ok(())
}

pub fn encode_hex_upper(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02X}"));
    }
    out
}

pub fn decode_hex(hex: &str) -> anyhow::Result<Vec<u8>> {
    let clean: String = hex.chars().filter(|c| !c.is_whitespace() && *c != ':').collect();
    if clean.len() % 2 != 0 {
        bail!("hex string must have even length");
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for chunk in clean.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(chunk)?;
        out.push(u8::from_str_radix(s, 16)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codecs::{Dlt645Codec, ModbusRtuCodec, ModbusTcpCodec};
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn probes_real_loopback_modbus_tcp_slave_and_replays_jsonl_capture() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let regs = vec![2315u16, 1280u16, 5000u16, 998u16]; // 231.5V, 12.80A, 50.00Hz, PF 0.998
        let regs_clone = regs.clone();
        let handle = thread::spawn(move || serve_modbus_tcp_once(&listener, &regs_clone).unwrap());

        let res = probe_modbus_tcp(&addr.to_string(), 0x0042, 1, 0, 4, 2000).unwrap();
        handle.join().unwrap();

        assert_eq!(res.transaction_id, 0x0042);
        assert_eq!(res.unit_id, 1);
        assert_eq!(res.registers, regs);

        let cap_path = std::env::temp_dir().join("nexa-meter-session-test.jsonl");
        let _ = std::fs::remove_file(&cap_path);
        let mut rec = FrameRecorder::open(&cap_path).unwrap();
        let tx_bytes = decode_hex(&res.tx_hex).unwrap();
        let rx_bytes = decode_hex(&res.rx_hex).unwrap();
        rec.record("TX", "modbus-tcp", &tx_bytes, "FC03 read 4 regs").unwrap();
        rec.record("RX", "modbus-tcp", &rx_bytes, "4 regs received").unwrap();

        let registry = ProtocolRegistry::new();
        registry.register(Arc::new(Dlt645Codec)).unwrap();
        registry.register(Arc::new(ModbusRtuCodec)).unwrap();
        registry.register(Arc::new(ModbusTcpCodec)).unwrap();

        let replayed = replay_jsonl(&cap_path, &registry).unwrap();
        assert_eq!(replayed.len(), 2);
        assert_eq!(replayed[0].protocol, "modbus-tcp");
        assert_eq!(replayed[1].direction, "RX");
        assert!(replayed[1].summary.contains("Modbus TCP"));

        let _ = std::fs::remove_file(&cap_path);
    }
}
