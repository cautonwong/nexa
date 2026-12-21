//! Real POSIX TTY/PTY serial transport for DL/T645-2007 smart meters.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

use crate::dlt645::Dlt645Frame;

/// Real serial port handle operating on `/dev/tty*` or `/dev/pts/*` devices.
pub struct SerialPortTransport {
    device_path: PathBuf,
    file: File,
}

impl SerialPortTransport {
    /// Opens a real TTY/PTY device and configures baud rate + DL/T645 even parity (8E1) via `stty`.
    pub fn open(device_path: impl AsRef<Path>, baud_rate: u32, even_parity: bool) -> anyhow::Result<Self> {
        let path = device_path.as_ref().to_path_buf();
        #[cfg(not(unix))]
        let _ = (baud_rate, even_parity);
        #[cfg(unix)]
        {
            let flag = if cfg!(target_os = "macos") { "-f" } else { "-F" };
            let parity = if even_parity { "parenb" } else { "-parenb" };
            let _ = Command::new("stty")
                .args([flag, &path.to_string_lossy(), "raw", "-echo"])
                .stderr(std::process::Stdio::null())
                .status();
            let _ = Command::new("stty")
                .args([
                    flag,
                    &path.to_string_lossy(),
                    &baud_rate.to_string(),
                    "cs8",
                    parity,
                    "-parodd",
                    "-cstopb",
                ])
                .stderr(std::process::Stdio::null())
                .status();
        }
        let file = OpenOptions::new().read(true).write(true).open(&path)?;
        Ok(Self {
            device_path: path,
            file,
        })
    }

    pub fn device_path(&self) -> &Path {
        &self.device_path
    }

    /// Transmits a DL/T645-2007 request frame and reads until the `0x16` end delimiter.
    pub fn exchange_dlt645(&mut self, request: &Dlt645Frame) -> anyhow::Result<Dlt645Frame> {
        let wire = request.encode(true);
        self.file.write_all(&wire)?;
        self.file.flush()?;

        let mut buf = Vec::with_capacity(64);
        let mut byte = [0u8; 1];
        for _ in 0..256 {
            let n = self.file.read(&mut byte)?;
            if n == 0 {
                break;
            }
            buf.push(byte[0]);
            if byte[0] == 0x16 && buf.contains(&0x68) {
                if let Ok(frame) = Dlt645Frame::decode(&buf) {
                    return Ok(frame);
                }
            }
        }
        Dlt645Frame::decode(&buf).map_err(Into::into)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    use super::*;
    use crate::dlt645::{CTRL_READ_DATA_RESP, DI_PHASE_A_VOLTAGE};

    #[test]
    #[cfg(target_os = "linux")]
    fn exchanges_real_dlt645_frames_over_linux_kernel_pty() {
        // Spawn a simulated DL/T645-2007 smart meter attached to a real kernel PTY pair.
        let meter_sim = r#"
import os, pty, select, sys, time
master, slave = pty.openpty()
slave_name = os.ttyname(slave)
sys.stdout.write(slave_name + "\n")
sys.stdout.flush()
buf = bytearray()
while True:
    r, _, _ = select.select([master], [], [], 5.0)
    if not r:
        break
    chunk = os.read(master, 128)
    if not chunk:
        break
    buf.extend(chunk)
    if 0x16 in buf and 0x68 in buf:
        start = buf.index(0x68)
        addr = buf[start+1:start+7]
        # Build real DL/T645-2007 response for 220.4V: DI=[00,01,01,02] + BCD [04,22]
        raw_data = bytes([0x00, 0x01, 0x01, 0x02, 0x04, 0x22])
        scrambled = bytes((b + 0x33) & 0xFF for b in raw_data)
        body = bytes([0x68]) + bytes(addr) + bytes([0x68, 0x91, len(scrambled)]) + scrambled
        cs = sum(body) & 0xFF
        os.write(master, bytes([0xFE, 0xFE, 0xFE, 0xFE]) + body + bytes([cs, 0x16]))
        time.sleep(0.2)
        break
os.close(master)
os.close(slave)
"#;
        let mut child = Command::new("python3")
            .args(["-u", "-c", meter_sim])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut pty_path = String::new();
        reader.read_line(&mut pty_path).unwrap();
        let pty_path = pty_path.trim();

        let mut serial = SerialPortTransport::open(pty_path, 2400, true).unwrap();
        let addr = [0x01, 0x00, 0x00, 0x00, 0x00, 0x20];
        let req = Dlt645Frame::read_request(addr, DI_PHASE_A_VOLTAGE);
        let resp = serial.exchange_dlt645(&req).unwrap();

        assert_eq!(resp.control, CTRL_READ_DATA_RESP);
        assert_eq!(resp.address, addr);
        let voltage = resp.decode_bcd_value(1).unwrap();
        assert!((voltage - 220.4).abs() < 1e-6);

        let _ = child.wait();
    }
}
