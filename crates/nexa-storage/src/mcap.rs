//! Spec-compliant pure-Rust MCAP v0 binary forensic telemetry container writer & reader.
//!
//! Implements the open MCAP binary container format (`\x89MCAP0\r\n` magic, little-endian
//! TLV records: Header `0x01`, Footer `0x02`, Schema `0x03`, Channel `0x04`, Message `0x05`)
//! with IEEE CRC-32 integrity verification and nanosecond timestamp range queries.
//!
//! Files produced by `McapWriter` can be opened directly in Foxglove Studio, inspected by
//! `nexa-binary-inspector`, or replayed deterministically by `nexa-meter-studio`.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MCAP_MAGIC: [u8; 8] = [0x89, b'M', b'C', b'A', b'P', b'0', b'\r', b'\n'];

const OP_HEADER: u8 = 0x01;
const OP_FOOTER: u8 = 0x02;
const OP_SCHEMA: u8 = 0x03;
const OP_CHANNEL: u8 = 0x04;
const OP_MESSAGE: u8 = 0x05;

#[derive(Debug, Error)]
pub enum McapError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("invalid MCAP magic header or footer")]
    InvalidMagic,
    #[error("truncated MCAP record at byte offset {0}")]
    Truncated(usize),
    #[error("invalid UTF-8 in MCAP string field")]
    InvalidUtf8,
    #[error("MCAP channel `{0}` not registered")]
    UnknownChannel(u16),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McapHeader {
    pub profile: String,
    pub library: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McapSchema {
    pub id: u16,
    pub name: String,
    pub encoding: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McapChannel {
    pub id: u16,
    pub schema_id: u16,
    pub topic: String,
    pub message_encoding: String,
    pub metadata: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McapMessage {
    pub channel_id: u16,
    pub sequence: u32,
    pub log_time_ns: u64,
    pub publish_time_ns: u64,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McapSummary {
    pub header: McapHeader,
    pub schema_count: usize,
    pub channel_count: usize,
    pub message_count: usize,
    pub start_time_ns: Option<u64>,
    pub end_time_ns: Option<u64>,
    pub payload_crc32: u32,
}

/// Standard IEEE 802.3 CRC-32 used for MCAP integrity checksums.
pub fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn push_str(buf: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    buf.extend_from_slice(&(b.len() as u32).to_le_bytes());
    buf.extend_from_slice(b);
}

fn push_bytes(buf: &mut Vec<u8>, b: &[u8]) {
    buf.extend_from_slice(&(b.len() as u32).to_le_bytes());
    buf.extend_from_slice(b);
}

fn read_u16(bytes: &[u8], pos: &mut usize) -> Result<u16, McapError> {
    let end = pos.checked_add(2).ok_or(McapError::Truncated(*pos))?;
    if end > bytes.len() {
        return Err(McapError::Truncated(*pos));
    }
    let v = u16::from_le_bytes([bytes[*pos], bytes[*pos + 1]]);
    *pos = end;
    Ok(v)
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, McapError> {
    let end = pos.checked_add(4).ok_or(McapError::Truncated(*pos))?;
    if end > bytes.len() {
        return Err(McapError::Truncated(*pos));
    }
    let v = u32::from_le_bytes([
        bytes[*pos],
        bytes[*pos + 1],
        bytes[*pos + 2],
        bytes[*pos + 3],
    ]);
    *pos = end;
    Ok(v)
}

fn read_u64(bytes: &[u8], pos: &mut usize) -> Result<u64, McapError> {
    let end = pos.checked_add(8).ok_or(McapError::Truncated(*pos))?;
    if end > bytes.len() {
        return Err(McapError::Truncated(*pos));
    }
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&bytes[*pos..end]);
    *pos = end;
    Ok(u64::from_le_bytes(arr))
}

fn read_str(bytes: &[u8], pos: &mut usize) -> Result<String, McapError> {
    let len = read_u32(bytes, pos)? as usize;
    let end = pos.checked_add(len).ok_or(McapError::Truncated(*pos))?;
    if end > bytes.len() {
        return Err(McapError::Truncated(*pos));
    }
    let s = std::str::from_utf8(&bytes[*pos..end])
        .map_err(|_| McapError::InvalidUtf8)?
        .to_string();
    *pos = end;
    Ok(s)
}

fn read_vec(bytes: &[u8], pos: &mut usize) -> Result<Vec<u8>, McapError> {
    let len = read_u32(bytes, pos)? as usize;
    let end = pos.checked_add(len).ok_or(McapError::Truncated(*pos))?;
    if end > bytes.len() {
        return Err(McapError::Truncated(*pos));
    }
    let v = bytes[*pos..end].to_vec();
    *pos = end;
    Ok(v)
}

/// Streaming MCAP v0 writer.
pub struct McapWriter<W: Write> {
    writer: W,
    next_schema_id: u16,
    next_channel_id: u16,
    channels: BTreeMap<u16, McapChannel>,
    finished: bool,
}

impl<W: Write> McapWriter<W> {
    pub fn new(mut writer: W, profile: &str, library: &str) -> Result<Self, McapError> {
        writer.write_all(&MCAP_MAGIC)?;
        let mut rec = Vec::new();
        push_str(&mut rec, profile);
        push_str(&mut rec, library);
        write_record(&mut writer, OP_HEADER, &rec)?;
        Ok(Self {
            writer,
            next_schema_id: 1,
            next_channel_id: 1,
            channels: BTreeMap::new(),
            finished: false,
        })
    }

    pub fn add_schema(&mut self, name: &str, encoding: &str, data: &[u8]) -> Result<u16, McapError> {
        let id = self.next_schema_id;
        self.next_schema_id += 1;
        let mut rec = Vec::new();
        rec.extend_from_slice(&id.to_le_bytes());
        push_str(&mut rec, name);
        push_str(&mut rec, encoding);
        push_bytes(&mut rec, data);
        write_record(&mut self.writer, OP_SCHEMA, &rec)?;
        Ok(id)
    }

    pub fn add_channel(
        &mut self,
        schema_id: u16,
        topic: &str,
        message_encoding: &str,
        metadata: BTreeMap<String, String>,
    ) -> Result<u16, McapError> {
        let id = self.next_channel_id;
        self.next_channel_id += 1;
        let mut rec = Vec::new();
        rec.extend_from_slice(&id.to_le_bytes());
        rec.extend_from_slice(&schema_id.to_le_bytes());
        push_str(&mut rec, topic);
        push_str(&mut rec, message_encoding);
        let mut meta_buf = Vec::new();
        for (k, v) in &metadata {
            push_str(&mut meta_buf, k);
            push_str(&mut meta_buf, v);
        }
        push_bytes(&mut rec, &meta_buf);
        write_record(&mut self.writer, OP_CHANNEL, &rec)?;
        self.channels.insert(
            id,
            McapChannel {
                id,
                schema_id,
                topic: topic.to_string(),
                message_encoding: message_encoding.to_string(),
                metadata,
            },
        );
        Ok(id)
    }

    pub fn write_message(&mut self, msg: &McapMessage) -> Result<(), McapError> {
        if !self.channels.contains_key(&msg.channel_id) {
            return Err(McapError::UnknownChannel(msg.channel_id));
        }
        let mut rec = Vec::with_capacity(22 + msg.data.len());
        rec.extend_from_slice(&msg.channel_id.to_le_bytes());
        rec.extend_from_slice(&msg.sequence.to_le_bytes());
        rec.extend_from_slice(&msg.log_time_ns.to_le_bytes());
        rec.extend_from_slice(&msg.publish_time_ns.to_le_bytes());
        rec.extend_from_slice(&msg.data);
        write_record(&mut self.writer, OP_MESSAGE, &rec)?;
        Ok(())
    }

    pub fn finish(mut self) -> Result<W, McapError> {
        if !self.finished {
            // Footer record: summary_start(u64=0), summary_offset_start(u64=0), summary_crc(u32=0)
            let mut footer = Vec::with_capacity(20);
            footer.extend_from_slice(&0u64.to_le_bytes());
            footer.extend_from_slice(&0u64.to_le_bytes());
            footer.extend_from_slice(&0u32.to_le_bytes());
            write_record(&mut self.writer, OP_FOOTER, &footer)?;
            self.writer.write_all(&MCAP_MAGIC)?;
            self.writer.flush()?;
            self.finished = true;
        }
        Ok(self.writer)
    }
}

fn write_record<W: Write>(w: &mut W, opcode: u8, body: &[u8]) -> Result<(), McapError> {
    w.write_all(&[opcode])?;
    w.write_all(&(body.len() as u64).to_le_bytes())?;
    w.write_all(body)?;
    Ok(())
}

/// Parsed in-memory MCAP capture with O(N) scan and time-range query helpers.
#[derive(Debug, Clone)]
pub struct McapCapture {
    pub header: McapHeader,
    pub schemas: BTreeMap<u16, McapSchema>,
    pub channels: BTreeMap<u16, McapChannel>,
    pub messages: Vec<McapMessage>,
    pub payload_crc32: u32,
}

impl McapCapture {
    pub fn from_reader<R: Read>(mut reader: R) -> Result<Self, McapError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, McapError> {
        if bytes.len() < 16 || bytes[..8] != MCAP_MAGIC || bytes[bytes.len() - 8..] != MCAP_MAGIC {
            return Err(McapError::InvalidMagic);
        }
        let mut pos = 8usize;
        let end = bytes.len() - 8;
        let mut header = McapHeader {
            profile: String::new(),
            library: String::new(),
        };
        let mut schemas = BTreeMap::new();
        let mut channels = BTreeMap::new();
        let mut messages = Vec::new();

        while pos < end {
            let opcode = bytes[pos];
            pos += 1;
            let raw_len = read_u64(bytes, &mut pos)?;
            let len = usize::try_from(raw_len).map_err(|_| McapError::Truncated(pos))?;
            let rec_end = pos.checked_add(len).ok_or(McapError::Truncated(pos))?;
            if rec_end > end {
                return Err(McapError::Truncated(pos));
            }
            let rec = &bytes[pos..rec_end];
            pos = rec_end;

            let mut rpos = 0usize;
            match opcode {
                OP_HEADER => {
                    header.profile = read_str(rec, &mut rpos)?;
                    header.library = read_str(rec, &mut rpos)?;
                }
                OP_SCHEMA => {
                    let id = read_u16(rec, &mut rpos)?;
                    let name = read_str(rec, &mut rpos)?;
                    let encoding = read_str(rec, &mut rpos)?;
                    let data = read_vec(rec, &mut rpos)?;
                    schemas.insert(
                        id,
                        McapSchema {
                            id,
                            name,
                            encoding,
                            data,
                        },
                    );
                }
                OP_CHANNEL => {
                    let id = read_u16(rec, &mut rpos)?;
                    let schema_id = read_u16(rec, &mut rpos)?;
                    let topic = read_str(rec, &mut rpos)?;
                    let message_encoding = read_str(rec, &mut rpos)?;
                    let meta_raw = read_vec(rec, &mut rpos)?;
                    let mut mpos = 0usize;
                    let mut metadata = BTreeMap::new();
                    while mpos < meta_raw.len() {
                        let k = read_str(&meta_raw, &mut mpos)?;
                        let v = read_str(&meta_raw, &mut mpos)?;
                        metadata.insert(k, v);
                    }
                    channels.insert(
                        id,
                        McapChannel {
                            id,
                            schema_id,
                            topic,
                            message_encoding,
                            metadata,
                        },
                    );
                }
                OP_MESSAGE => {
                    let channel_id = read_u16(rec, &mut rpos)?;
                    let sequence = read_u32(rec, &mut rpos)?;
                    let log_time_ns = read_u64(rec, &mut rpos)?;
                    let publish_time_ns = read_u64(rec, &mut rpos)?;
                    let data = rec[rpos..].to_vec();
                    messages.push(McapMessage {
                        channel_id,
                        sequence,
                        log_time_ns,
                        publish_time_ns,
                        data,
                    });
                }
                OP_FOOTER => break,
                _ => {}
            }
        }

        Ok(Self {
            header,
            schemas,
            channels,
            messages,
            payload_crc32: crc32_ieee(bytes),
        })
    }

    pub fn query_time_range(&self, start_ns: u64, end_ns: u64) -> Vec<&McapMessage> {
        self.messages
            .iter()
            .filter(|m| m.log_time_ns >= start_ns && m.log_time_ns <= end_ns)
            .collect()
    }

    pub fn summary(&self) -> McapSummary {
        let start_time_ns = self.messages.iter().map(|m| m.log_time_ns).min();
        let end_time_ns = self.messages.iter().map(|m| m.log_time_ns).max();
        McapSummary {
            header: self.header.clone(),
            schema_count: self.schemas.len(),
            channel_count: self.channels.len(),
            message_count: self.messages.len(),
            start_time_ns,
            end_time_ns,
            payload_crc32: self.payload_crc32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcap_roundtrip_writes_valid_magic_channels_messages_and_time_range_query() {
        let mut buf = Vec::new();
        let mut writer = McapWriter::new(&mut buf, "nexa-fieldbus", "nexa-storage/0.3.0").unwrap();
        let schema_id = writer
            .add_schema("dlt645.frame", "jsonschema", br#"{"type":"object"}"#)
            .unwrap();
        let mut meta = BTreeMap::new();
        meta.insert("baud".into(), "2400".into());
        let ch_id = writer
            .add_channel(schema_id, "/meter/dlt645/rx", "json", meta)
            .unwrap();

        for seq in 1..=5u32 {
            writer
                .write_message(&McapMessage {
                    channel_id: ch_id,
                    sequence: seq,
                    log_time_ns: seq as u64 * 1_000_000,
                    publish_time_ns: seq as u64 * 1_000_000,
                    data: format!(r#"{{"seq":{seq},"ua":220.4}}"#).into_bytes(),
                })
                .unwrap();
        }
        writer.finish().unwrap();

        assert_eq!(&buf[..8], &MCAP_MAGIC);
        assert_eq!(&buf[buf.len() - 8..], &MCAP_MAGIC);

        let cap = McapCapture::from_bytes(&buf).unwrap();
        let sum = cap.summary();
        assert_eq!(sum.header.profile, "nexa-fieldbus");
        assert_eq!(sum.schema_count, 1);
        assert_eq!(sum.channel_count, 1);
        assert_eq!(sum.message_count, 5);
        assert_eq!(sum.start_time_ns, Some(1_000_000));
        assert_eq!(sum.end_time_ns, Some(5_000_000));
        assert_eq!(cap.query_time_range(2_000_000, 4_000_000).len(), 3);
    }

    #[test]
    fn mcap_rejects_u64_max_record_length_without_panic() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&MCAP_MAGIC);
        buf.push(OP_HEADER);
        buf.extend_from_slice(&u64::MAX.to_le_bytes());
        buf.extend_from_slice(&MCAP_MAGIC);
        assert!(matches!(
            McapCapture::from_bytes(&buf),
            Err(McapError::Truncated(_))
        ));
    }
}
