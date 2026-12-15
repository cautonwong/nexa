//! Cross-platform Serial Port Enumeration, Endpoint Parsing & Framed Fieldbus I/O (M2).
//!
//! Supports real OS serial devices (`/dev/ttyUSB*`, `/dev/ttyACM*`, `/dev/cu.usb*`, `COM1..COM32`)
//! with DL/T645-2007 (`2400 8E1`) and Modbus RTU (`9600/115200 8N1`) framing, plus unified
//! connection-target parsing (`loopback`, `tcp://host:port`, `serial:///dev/ttyUSB0@2400:E`).

use std::fs::OpenOptions;
use std::io::{Read, Write};
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::process::Command;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

use crate::polling::{SerialParity, SerialPortConfig};

/// Parsed live connection target from the GUI Connection Bar or CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionTarget {
    /// Built-in in-process loopback Modbus TCP meter (zero external hardware needed).
    LoopbackModbusTcp,
    /// Real remote Modbus TCP endpoint (`host:port`).
    ModbusTcp { endpoint: String },
    /// Real OS serial port (`COM3` / `/dev/ttyUSB0`) with baud & parity config.
    Serial(SerialPortConfig),
}

impl ConnectionTarget {
    /// Parses user-editable connection strings:
    /// - `"loopback"` or empty -> `LoopbackModbusTcp`
    /// - `"tcp://192.168.1.50:502"` or `"192.168.1.50:502"` -> `ModbusTcp`
    /// - `"serial:///dev/ttyUSB0@2400:E"` or `"COM3@9600:N"` -> `Serial`
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        let s = raw.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("loopback") {
            return Ok(Self::LoopbackModbusTcp);
        }
        if let Some(rest) = s.strip_prefix("tcp://") {
            if rest.trim().is_empty() || !rest.contains(':') {
                bail!("invalid TCP target `{s}` (expected tcp://host:port)");
            }
            return Ok(Self::ModbusTcp {
                endpoint: rest.trim().to_string(),
            });
        }
        if let Some(rest) = s.strip_prefix("serial://") {
            return Self::parse_serial_spec(rest);
        }
        if s.starts_with("/dev/") || s.to_ascii_uppercase().starts_with("COM") {
            return Self::parse_serial_spec(s);
        }
        if s.contains(':') {
            return Ok(Self::ModbusTcp {
                endpoint: s.to_string(),
            });
        }
        bail!(
            "unrecognized target `{s}` (use `loopback`, `tcp://host:port`, or `serial:///dev/ttyUSB0@2400:E`)"
        )
    }

    fn parse_serial_spec(spec: &str) -> anyhow::Result<Self> {
        let (port, params) = match spec.split_once('@') {
            Some((p, cfg)) => (p.trim(), Some(cfg.trim())),
            None => (spec.trim(), None),
        };
        let mut cfg = SerialPortConfig {
            port: port.to_string(),
            baud_rate: 2400,
            data_bits: 8,
            parity: SerialParity::Even,
            stop_bits: 1,
            timeout_ms: 1500,
        };
        if let Some(pstr) = params {
            let mut parts = pstr.split(':');
            if let Some(baud_str) = parts.next() {
                if !baud_str.is_empty() {
                    cfg.baud_rate = baud_str
                        .parse::<u32>()
                        .with_context(|| format!("invalid baud rate `{baud_str}`"))?;
                }
            }
            if let Some(par_str) = parts.next() {
                cfg.parity = match par_str.to_ascii_uppercase().as_str() {
                    "E" | "EVEN" | "8E1" => SerialParity::Even,
                    "O" | "ODD" | "8O1" => SerialParity::Odd,
                    "N" | "NONE" | "8N1" => SerialParity::None,
                    other => bail!("unsupported parity `{other}` (use E, O, or N)"),
                };
            }
        }
        cfg.validate()?;
        Ok(Self::Serial(cfg))
    }

    #[allow(dead_code)]
    pub fn display_label(&self) -> String {
        match self {
            Self::LoopbackModbusTcp => "loopback (in-process Modbus TCP)".into(),
            Self::ModbusTcp { endpoint } => format!("tcp://{endpoint}"),
            Self::Serial(cfg) => {
                let p = match cfg.parity {
                    SerialParity::Even => 'E',
                    SerialParity::Odd => 'O',
                    SerialParity::None => 'N',
                };
                format!("serial://{}@{}:{}", cfg.port, cfg.baud_rate, p)
            }
        }
    }
}

/// Discovered OS serial port metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredSerialPort {
    pub path: String,
    pub kind: String,
}

/// Enumerates real available serial ports on the current OS without blocking.
pub fn enumerate_serial_ports() -> Vec<DiscoveredSerialPort> {
    let mut found = Vec::new();
    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/dev") {
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| {
                    n.starts_with("ttyUSB")
                        || n.starts_with("ttyACM")
                        || n.starts_with("rfcomm")
                        || n.starts_with("ttyAMA")
                })
                .collect();
            names.sort();
            for name in names {
                let kind = if name.starts_with("ttyUSB") {
                    "USB-RS485/TTL"
                } else if name.starts_with("ttyACM") {
                    "USB-CDC ACM"
                } else {
                    "UART"
                };
                found.push(DiscoveredSerialPort {
                    path: format!("/dev/{name}"),
                    kind: kind.into(),
                });
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(entries) = std::fs::read_dir("/dev") {
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.starts_with("cu.usb") || n.starts_with("cu.SLAB"))
                .collect();
            names.sort();
            for name in names {
                found.push(DiscoveredSerialPort {
                    path: format!("/dev/{name}"),
                    kind: "macOS USB Serial".into(),
                });
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        for n in 1..=32u8 {
            let dev = format!(r"\\.\COM{n}");
            if OpenOptions::new().read(true).write(true).open(&dev).is_ok() {
                found.push(DiscoveredSerialPort {
                    path: format!("COM{n}"),
                    kind: "Windows COM Port".into(),
                });
            }
        }
    }
    found
}

/// Configures a POSIX TTY device with `stty` (raw mode, baud rate, parity, read timeout)
/// and performs a framed request/response exchange.
#[cfg(unix)]
pub fn exchange_serial_frame(cfg: &SerialPortConfig, tx: &[u8]) -> anyhow::Result<Vec<u8>> {
    cfg.validate()?;
    let port_path = Path::new(&cfg.port);
    if !port_path.exists() {
        bail!("serial device `{}` does not exist", cfg.port);
    }

    let parity_args: &[&str] = match cfg.parity {
        SerialParity::Even => &["parenb", "-parodd"],
        SerialParity::Odd => &["parenb", "parodd"],
        SerialParity::None => &["-parenb"],
    };
    let data_bits_arg = if cfg.data_bits == 7 { "cs7" } else { "cs8" };
    let stop_bits_arg = if cfg.stop_bits == 2 { "cstopb" } else { "-cstopb" };
    let deciseconds = ((cfg.timeout_ms / 100).clamp(1, 255)).to_string();
    let baud_str = cfg.baud_rate.to_string();

    let mut cmd = Command::new("stty");
    let flag = if cfg!(target_os = "macos") { "-f" } else { "-F" };
    cmd.args([flag, &cfg.port, &baud_str, data_bits_arg, stop_bits_arg, "raw", "-echo"]);
    cmd.args(parity_args);
    cmd.args(["min", "0", "time", &deciseconds]);
    let status = cmd
        .status()
        .with_context(|| format!("failed to invoke stty for {}", cfg.port))?;
    if !status.success() {
        bail!("stty failed configuring {} (exit {:?})", cfg.port, status.code());
    }

    let mut dev = OpenOptions::new()
        .read(true)
        .write(true)
        .open(port_path)
        .with_context(|| format!("failed to open serial port {}", cfg.port))?;
    dev.write_all(tx)?;
    dev.flush()?;

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(cfg.timeout_ms.max(50));
    let mut acc = Vec::with_capacity(64);
    let mut chunk = [0u8; 256];
    while std::time::Instant::now() < deadline && acc.len() < 4096 {
        let n = dev.read(&mut chunk)?;
        if n == 0 {
            if !acc.is_empty() {
                break;
            }
            continue;
        }
        acc.extend_from_slice(&chunk[..n]);
        if acc.contains(&0x16) {
            break;
        }
    }
    if acc.is_empty() {
        bail!(
            "serial read timeout after {}ms on {}",
            cfg.timeout_ms,
            cfg.port
        );
    }
    Ok(acc)
}

/// Framed request/response exchange on Windows COM ports (`\\.\COMx`).
#[cfg(windows)]
pub fn exchange_serial_frame(cfg: &SerialPortConfig, tx: &[u8]) -> anyhow::Result<Vec<u8>> {
    cfg.validate()?;
    let dev_path = if cfg.port.starts_with(r"\\.\") {
        cfg.port.clone()
    } else {
        format!(r"\\.\{}", cfg.port)
    };
    let mut dev = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&dev_path)
        .with_context(|| format!("failed to open Windows serial port {}", cfg.port))?;
    dev.write_all(tx)?;
    dev.flush()?;
    let mut buf = [0u8; 512];
    let n = dev.read(&mut buf)?;
    if n == 0 {
        bail!("serial read returned 0 bytes on {}", cfg.port);
    }
    Ok(buf[..n].to_vec())
}

/// Continuous polling session counters displayed in the GUI status badge & job capsule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PollSessionStats {
    pub total_polls: u64,
    pub ok_polls: u64,
    pub error_polls: u64,
    pub last_rtt_ms: u64,
}

impl PollSessionStats {
    pub fn record_ok(&mut self, rtt_ms: u64) {
        self.total_polls += 1;
        self.ok_polls += 1;
        self.last_rtt_ms = rtt_ms;
    }

    pub fn record_err(&mut self) {
        self.total_polls += 1;
        self.error_polls += 1;
    }

    pub fn status_badge(&self) -> String {
        format!(
            "POLL #{} · OK {} / ERR {} · {}ms",
            self.total_polls, self.ok_polls, self.error_polls, self.last_rtt_ms
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_loopback_tcp_and_serial_connection_targets() {
        assert_eq!(
            ConnectionTarget::parse("loopback").unwrap(),
            ConnectionTarget::LoopbackModbusTcp
        );
        assert_eq!(
            ConnectionTarget::parse("tcp://10.0.0.12:502").unwrap(),
            ConnectionTarget::ModbusTcp {
                endpoint: "10.0.0.12:502".into()
            }
        );
        let ser = ConnectionTarget::parse("serial:///dev/ttyUSB0@2400:E").unwrap();
        match ser {
            ConnectionTarget::Serial(cfg) => {
                assert_eq!(cfg.port, "/dev/ttyUSB0");
                assert_eq!(cfg.baud_rate, 2400);
                assert_eq!(cfg.parity, SerialParity::Even);
            }
            other => panic!("expected Serial, got {other:?}"),
        }
        let win = ConnectionTarget::parse("COM4@115200:N").unwrap();
        match win {
            ConnectionTarget::Serial(cfg) => {
                assert_eq!(cfg.port, "COM4");
                assert_eq!(cfg.baud_rate, 115200);
                assert_eq!(cfg.parity, SerialParity::None);
            }
            other => panic!("expected Serial, got {other:?}"),
        }
    }

    #[test]
    fn enumerates_ports_without_panicking_and_tracks_poll_stats() {
        let _ports = enumerate_serial_ports();
        let mut stats = PollSessionStats::default();
        stats.record_ok(14);
        stats.record_ok(18);
        stats.record_err();
        assert_eq!(stats.total_polls, 3);
        assert!(stats.status_badge().contains("OK 2 / ERR 1"));
    }
}
