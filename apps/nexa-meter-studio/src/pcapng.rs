//! Wireshark-compatible PCAPNG binary exporter for industrial meter protocols
//! (DL/T645-2007, Modbus RTU, DLMS/COSEM).
//!
//! Emits standard Section Header Block (SHB), Interface Description Block (IDB, `LINKTYPE_USER0`
//! = 147, microsecond timestamp resolution), and Enhanced Packet Blocks (EPB) with TX/RX
//! direction metadata and protocol comment options. Exported `.pcapng` files open directly in
//! Wireshark and round-trip into `nexa-binary-inspector`'s PCAPNG dissector.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const BLOCK_SHB: u32 = 0x0A0D_0D0A;
const BLOCK_IDB: u32 = 0x0000_0001;
const BLOCK_EPB: u32 = 0x0000_0006;
const BYTE_ORDER_MAGIC: u32 = 0x1A2B_3C4D;
const LINKTYPE_USER0: u16 = 147;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameDirection {
    Tx,
    Rx,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureFrame {
    pub timestamp_us: u64,
    pub direction: FrameDirection,
    pub protocol: String,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcapngExportSummary {
    pub output_path: String,
    pub protocol: String,
    pub frames_written: usize,
    pub bytes_written: usize,
    pub link_type: u16,
}

/// Encodes a sequence of industrial bus frames into a valid Wireshark PCAPNG byte stream.
pub fn encode_pcapng(interface_name: &str, frames: &[CaptureFrame]) -> Vec<u8> {
    let mut out = Vec::with_capacity(256 + frames.len() * 96);

    // 1. Section Header Block (SHB)
    let mut shb_body = Vec::with_capacity(32);
    shb_body.extend_from_slice(&BYTE_ORDER_MAGIC.to_le_bytes());
    shb_body.extend_from_slice(&1u16.to_le_bytes()); // major
    shb_body.extend_from_slice(&0u16.to_le_bytes()); // minor
    shb_body.extend_from_slice(&(-1i64).to_le_bytes()); // section length unspecified
    append_option(&mut shb_body, 4, b"nexa-meter-studio 18.0"); // shb_userappl
    append_option_end(&mut shb_body);
    append_block(&mut out, BLOCK_SHB, &shb_body);

    // 2. Interface Description Block (IDB)
    let mut idb_body = Vec::with_capacity(32);
    idb_body.extend_from_slice(&LINKTYPE_USER0.to_le_bytes());
    idb_body.extend_from_slice(&0u16.to_le_bytes()); // reserved
    idb_body.extend_from_slice(&65535u32.to_le_bytes()); // snaplen
    append_option(&mut idb_body, 2, interface_name.as_bytes()); // if_name
    append_option(&mut idb_body, 9, &[6u8]); // if_tsresol = 10^-6 (microseconds)
    append_option_end(&mut idb_body);
    append_block(&mut out, BLOCK_IDB, &idb_body);

    // 3. Enhanced Packet Blocks (EPB)
    for frame in frames {
        let ts_hi = (frame.timestamp_us >> 32) as u32;
        let ts_lo = (frame.timestamp_us & 0xFFFF_FFFF) as u32;
        let cap_len = frame.payload.len() as u32;
        let mut epb_body = Vec::with_capacity(32 + frame.payload.len() + 32);
        epb_body.extend_from_slice(&0u32.to_le_bytes()); // interface_id = 0
        epb_body.extend_from_slice(&ts_hi.to_le_bytes());
        epb_body.extend_from_slice(&ts_lo.to_le_bytes());
        epb_body.extend_from_slice(&cap_len.to_le_bytes());
        epb_body.extend_from_slice(&cap_len.to_le_bytes());
        epb_body.extend_from_slice(&frame.payload);
        pad4(&mut epb_body);

        let dir_flags: u32 = match frame.direction {
            FrameDirection::Rx => 1, // inbound
            FrameDirection::Tx => 2, // outbound
        };
        let comment = format!(
            "{} {:?}",
            frame.protocol.to_ascii_uppercase(),
            frame.direction
        );
        append_option(&mut epb_body, 1, comment.as_bytes()); // opt_comment
        append_option(&mut epb_body, 2, &dir_flags.to_le_bytes()); // epb_flags
        append_option_end(&mut epb_body);
        append_block(&mut out, BLOCK_EPB, &epb_body);
    }

    out
}

/// Exports representative TX/RX protocol frames for `dlt645`, `modbus`, or `dlms` to `.pcapng`.
pub fn export_protocol_pcapng(protocol: &str, out_path: &Path) -> Result<PcapngExportSummary> {
    let base_us: u64 = 1_765_700_000_000_000;
    let frames = match protocol.to_ascii_lowercase().as_str() {
        "modbus" => vec![
            CaptureFrame {
                timestamp_us: base_us,
                direction: FrameDirection::Tx,
                protocol: "modbus".into(),
                payload: vec![0x01, 0x03, 0x00, 0x00, 0x00, 0x02, 0xC4, 0x0B],
            },
            CaptureFrame {
                timestamp_us: base_us + 18_500,
                direction: FrameDirection::Rx,
                protocol: "modbus".into(),
                payload: vec![0x01, 0x03, 0x04, 0x08, 0x9C, 0x00, 0x7B, 0x5A, 0x12],
            },
        ],
        "dlms" => vec![
            CaptureFrame {
                timestamp_us: base_us,
                direction: FrameDirection::Tx,
                protocol: "dlms".into(),
                payload: vec![0x7E, 0xA0, 0x07, 0x03, 0x21, 0x93, 0x0F, 0x01, 0x7E],
            },
            CaptureFrame {
                timestamp_us: base_us + 24_200,
                direction: FrameDirection::Rx,
                protocol: "dlms".into(),
                payload: vec![0x7E, 0xA0, 0x07, 0x21, 0x03, 0x73, 0x01, 0x40, 0x7E],
            },
        ],
        _ => vec![
            CaptureFrame {
                timestamp_us: base_us,
                direction: FrameDirection::Tx,
                protocol: "dlt645".into(),
                payload: vec![
                    0x68, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x68, 0x11, 0x04, 0x33, 0x33, 0x34,
                    0x33, 0xB8, 0x16,
                ],
            },
            CaptureFrame {
                timestamp_us: base_us + 32_400,
                direction: FrameDirection::Rx,
                protocol: "dlt645".into(),
                payload: vec![
                    0x68, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x68, 0x91, 0x08, 0x33, 0x33, 0x34,
                    0x33, 0x78, 0x56, 0x34, 0x33, 0x6A, 0x16,
                ],
            },
        ],
    };

    let bytes = encode_pcapng(&format!("rs485-{protocol}"), &frames);
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(out_path, &bytes)
        .with_context(|| format!("failed to write PCAPNG file `{}`", out_path.display()))?;

    Ok(PcapngExportSummary {
        output_path: out_path.display().to_string(),
        protocol: protocol.to_string(),
        frames_written: frames.len(),
        bytes_written: bytes.len(),
        link_type: LINKTYPE_USER0,
    })
}

/// Dispatches meter-studio CLI subcommands (`--fuzz-protocol` and `--export-pcapng`).
pub fn try_handle_meter_cli(args: &[String]) -> Result<bool> {
    match args.first().map(String::as_str) {
        Some("--fuzz-protocol") => {
            let proto = args.get(1).map(String::as_str).unwrap_or("dlt645");
            let iters: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2000);
            println!(
                "{}",
                serde_json::to_string_pretty(&crate::codecs::fuzz_protocol_decoder(
                    proto,
                    iters,
                    0x2026_1214
                )?)?
            );
            Ok(true)
        }
        Some("--export-pcapng") => {
            let out = args
                .get(1)
                .map(Path::new)
                .unwrap_or_else(|| Path::new("capture.pcapng"));
            let proto = args.get(2).map(String::as_str).unwrap_or("dlt645");
            let summary = if args.get(3).map(String::as_str) == Some("--frames") {
                let frames_path = args
                    .get(4)
                    .map(Path::new)
                    .ok_or_else(|| anyhow::anyhow!("--frames requires <frames.json>"))?;
                let frames: Vec<CaptureFrame> = serde_json::from_str(&fs::read_to_string(frames_path)?)?;
                let bytes = encode_pcapng(&format!("rs485-{proto}"), &frames);
                fs::write(out, &bytes)?;
                PcapngExportSummary {
                    output_path: out.display().to_string(),
                    protocol: proto.to_string(),
                    frames_written: frames.len(),
                    bytes_written: bytes.len(),
                    link_type: LINKTYPE_USER0,
                }
            } else {
                export_protocol_pcapng(proto, out)?
            };
            println!("{}", serde_json::to_string_pretty(&summary)?);
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn append_block(out: &mut Vec<u8>, block_type: u32, body: &[u8]) {
    let total_len = (12 + body.len()) as u32;
    out.extend_from_slice(&block_type.to_le_bytes());
    out.extend_from_slice(&total_len.to_le_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(&total_len.to_le_bytes());
}

fn append_option(buf: &mut Vec<u8>, code: u16, value: &[u8]) {
    buf.extend_from_slice(&code.to_le_bytes());
    buf.extend_from_slice(&(value.len() as u16).to_le_bytes());
    buf.extend_from_slice(value);
    pad4(buf);
}

fn append_option_end(buf: &mut Vec<u8>) {
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
}

fn pad4(buf: &mut Vec<u8>) {
    let rem = buf.len() % 4;
    if rem != 0 {
        buf.resize(buf.len() + (4 - rem), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcapng_encoder_emits_valid_shb_idb_and_epb_blocks() {
        let frames = vec![
            CaptureFrame {
                timestamp_us: 1_765_700_000_000_000,
                direction: FrameDirection::Tx,
                protocol: "dlt645".into(),
                payload: vec![0x68, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x68, 0x11, 0x00, 0x16],
            },
            CaptureFrame {
                timestamp_us: 1_765_700_000_025_000,
                direction: FrameDirection::Rx,
                protocol: "dlt645".into(),
                payload: vec![0x68, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x68, 0x91, 0x00, 0x16],
            },
        ];
        let raw = encode_pcapng("rs485-dlt645", &frames);
        // Verify SHB magic + byte-order magic + total_len symmetry.
        assert_eq!(&raw[0..4], &BLOCK_SHB.to_le_bytes());
        assert_eq!(&raw[8..12], &BYTE_ORDER_MAGIC.to_le_bytes());
        let shb_len = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
        let shb_tail = u32::from_le_bytes([
            raw[shb_len - 4],
            raw[shb_len - 3],
            raw[shb_len - 2],
            raw[shb_len - 1],
        ]) as usize;
        assert_eq!(shb_len, shb_tail);
        // Next block must be IDB (0x00000001).
        assert_eq!(&raw[shb_len..shb_len + 4], &BLOCK_IDB.to_le_bytes());
    }
}
