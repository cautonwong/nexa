//! Cross-platform OS serial port discovery, transport abstraction, and UART stream framing.
//!
//! Solves two real-world industrial/embedded desktop pain points:
//! 1. Deterministic enumeration of serial devices (`/dev/ttyUSB*`, `/dev/ttyACM*`,
//!    `/dev/ttyS*`, `/dev/cu.*`) with testable directory injection.
//! 2. Stateful `Dlt645StreamFramer` that reassembles fragmented UART reads, skips
//!    leading `0xFE` wakeup preambles or line noise, and validates CS + `0x16` stop byte.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SerialError {
    #[error("serial I/O error: {0}")]
    Io(String),
    #[error("serial port `{0}` is not open")]
    NotOpen(String),
    #[error("read timeout on `{0}`")]
    Timeout(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialPortKind {
    UsbSerial,
    UsbAcm,
    HardwareUart,
    MacOsCallout,
    PseudoTerminal,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredSerialPort {
    pub path: PathBuf,
    pub name: String,
    pub kind: SerialPortKind,
}

fn classify_port_name(name: &str) -> Option<SerialPortKind> {
    if name.starts_with("ttyUSB") {
        Some(SerialPortKind::UsbSerial)
    } else if name.starts_with("ttyACM") {
        Some(SerialPortKind::UsbAcm)
    } else if name.starts_with("ttyS") && name[4..].chars().all(|c| c.is_ascii_digit()) && name.len() > 4 {
        Some(SerialPortKind::HardwareUart)
    } else if name.starts_with("cu.") || name.starts_with("tty.usb") {
        Some(SerialPortKind::MacOsCallout)
    } else if name.starts_with("pts") {
        Some(SerialPortKind::PseudoTerminal)
    } else {
        None
    }
}

/// Enumerates serial device nodes under `dev_dir` (e.g. `/dev`), sorted deterministically by name.
pub fn discover_serial_ports_in(dev_dir: impl AsRef<Path>) -> Result<Vec<DiscoveredSerialPort>, SerialError> {
    let entries = fs::read_dir(dev_dir.as_ref()).map_err(|e| SerialError::Io(e.to_string()))?;
    let mut ports = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(kind) = classify_port_name(&name) {
            ports.push(DiscoveredSerialPort {
                path: entry.path(),
                name,
                kind,
            });
        }
    }
    ports.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(ports)
}

/// Discovers native serial ports on the current Unix host (`/dev`).
pub fn discover_serial_ports() -> Result<Vec<DiscoveredSerialPort>, SerialError> {
    discover_serial_ports_in("/dev")
}

/// Platform-neutral byte-stream serial transport trait.
pub trait SerialTransport: Send {
    fn port_name(&self) -> &str;
    fn write_bytes(&mut self, data: &[u8]) -> Result<usize, SerialError>;
    fn read_bytes(&mut self, buf: &mut [u8]) -> Result<usize, SerialError>;
}

/// In-memory loopback transport for deterministic protocol and framing tests.
#[derive(Debug, Default)]
pub struct LoopbackSerialTransport {
    name: String,
    rx_queue: VecDeque<u8>,
    tx_log: Vec<Vec<u8>>,
}

impl LoopbackSerialTransport {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            rx_queue: VecDeque::new(),
            tx_log: Vec::new(),
        }
    }

    pub fn inject_rx(&mut self, bytes: &[u8]) {
        self.rx_queue.extend(bytes);
    }

    pub fn tx_history(&self) -> &[Vec<u8>] {
        &self.tx_log
    }
}

impl SerialTransport for LoopbackSerialTransport {
    fn port_name(&self) -> &str {
        &self.name
    }

    fn write_bytes(&mut self, data: &[u8]) -> Result<usize, SerialError> {
        self.tx_log.push(data.to_vec());
        Ok(data.len())
    }

    fn read_bytes(&mut self, buf: &mut [u8]) -> Result<usize, SerialError> {
        let mut n = 0;
        while n < buf.len() {
            let Some(b) = self.rx_queue.pop_front() else {
                break;
            };
            buf[n] = b;
            n += 1;
        }
        Ok(n)
    }
}

/// Incremental UART stream framer for DL/T645-2007 frames:
/// `0x68 [A0..A5] 0x68 [C] [L] [DATA(L)] [CS] 0x16`
///
/// Handles arbitrary chunk boundaries, leading `0xFE` wakeup bytes, and line noise.
#[derive(Debug, Default)]
pub struct Dlt645StreamFramer {
    buf: Vec<u8>,
}

impl Dlt645StreamFramer {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn push_chunk(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(chunk);
        let mut frames = Vec::new();

        loop {
            let Some(start) = self.buf.iter().position(|&b| b == 0x68) else {
                self.buf.clear();
                break;
            };
            if start > 0 {
                self.buf.drain(..start);
            }
            // Minimum DL/T645 frame length is 12 bytes (L = 0)
            if self.buf.len() < 12 {
                break;
            }
            // Second 0x68 delimiter must appear at index 7
            if self.buf[7] != 0x68 {
                self.buf.remove(0);
                continue;
            }
            let data_len = self.buf[9] as usize;
            let frame_len = 12 + data_len;
            if self.buf.len() < frame_len {
                break;
            }
            let stop_byte = self.buf[frame_len - 1];
            let cs_byte = self.buf[frame_len - 2];
            let computed_cs: u8 = self.buf[..frame_len - 2]
                .iter()
                .fold(0u8, |acc, &b| acc.wrapping_add(b));

            if stop_byte == 0x16 && cs_byte == computed_cs {
                let frame: Vec<u8> = self.buf.drain(..frame_len).collect();
                frames.push(frame);
            } else {
                // False 0x68 inside noise: advance by 1 byte and resync
                self.buf.remove(0);
            }
        }
        frames
    }

    pub fn buffered_len(&self) -> usize {
        self.buf.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_dlt645_frame(addr: [u8; 6], ctrl: u8, data: &[u8]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(12 + data.len());
        frame.push(0x68);
        frame.extend_from_slice(&addr);
        frame.push(0x68);
        frame.push(ctrl);
        frame.push(data.len() as u8);
        frame.extend_from_slice(data);
        let cs: u8 = frame.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        frame.push(cs);
        frame.push(0x16);
        frame
    }

    #[test]
    fn discovers_serial_ports_deterministically_and_reassembles_fragmented_dlt645() {
        let mock_dev = std::env::temp_dir().join("nexa-os-mock-dev");
        let _ = fs::remove_dir_all(&mock_dev);
        fs::create_dir_all(&mock_dev).unwrap();
        for name in ["ttyUSB0", "ttyACM1", "ttyS0", "cu.usbserial-001", "random_file"] {
            fs::write(mock_dev.join(name), b"").unwrap();
        }

        let ports = discover_serial_ports_in(&mock_dev).unwrap();
        let _ = fs::remove_dir_all(&mock_dev);
        assert_eq!(ports.len(), 4);
        assert_eq!(ports[0].name, "cu.usbserial-001");
        assert_eq!(ports[0].kind, SerialPortKind::MacOsCallout);
        assert_eq!(ports[1].name, "ttyACM1");
        assert_eq!(ports[2].name, "ttyS0");
        assert_eq!(ports[3].name, "ttyUSB0");

        // Build two frames surrounded by 0xFE wakeups and line noise, split into tiny chunks
        let f1 = build_dlt645_frame([0x01, 0x00, 0x00, 0x00, 0x00, 0x20], 0x91, &[0x33, 0x34, 0x34, 0x35, 0x37, 0x55]);
        let f2 = build_dlt645_frame([0x02, 0x00, 0x00, 0x00, 0x00, 0x20], 0x91, &[0x33, 0x33, 0x33, 0x33]);

        let mut wire = Vec::new();
        wire.extend_from_slice(&[0xFE, 0xFE, 0xFE, 0xFE]);
        wire.extend_from_slice(&f1);
        wire.extend_from_slice(&[0xAA, 0x68, 0x00, 0xFF]); // noise with spurious 0x68
        wire.extend_from_slice(&f2);

        let mut transport = LoopbackSerialTransport::new("/dev/ttyUSB0");
        transport.write_bytes(&[0xFE, 0x68]).unwrap();
        assert_eq!(transport.tx_history().len(), 1);
        transport.inject_rx(&wire);

        let mut framer = Dlt645StreamFramer::new();
        let mut extracted = Vec::new();
        let mut chunk = [0u8; 5];
        loop {
            let n = transport.read_bytes(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            extracted.extend(framer.push_chunk(&chunk[..n]));
        }

        assert_eq!(extracted.len(), 2);
        assert_eq!(extracted[0], f1);
        assert_eq!(extracted[1], f2);
        assert_eq!(framer.buffered_len(), 0);
    }
}
