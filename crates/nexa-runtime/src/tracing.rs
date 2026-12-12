//! Zero-dependency W3C TraceContext (`traceparent`) propagator and OTLP-compatible JSONL span collector.
//!
//! Conforms to the W3C Trace Context Level 1 specification:
//! `traceparent = "00" "-" <32-hex-trace-id> "-" <16-hex-parent-id> "-" <2-hex-trace-flags>`
//! Rejecting all-zero trace IDs, all-zero span IDs, or invalid version `"ff"`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

static SPAN_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TraceContextError {
    #[error("invalid traceparent format (expected 4 '-' separated fields)")]
    InvalidFormat,
    #[error("unsupported traceparent version `{0}`")]
    UnsupportedVersion(String),
    #[error("invalid trace_id `{0}` (must be 32 lowercase hex chars and non-zero)")]
    InvalidTraceId(String),
    #[error("invalid span_id `{0}` (must be 16 lowercase hex chars and non-zero)")]
    InvalidSpanId(String),
    #[error("invalid trace_flags `{0}` (must be 2 hex chars)")]
    InvalidFlags(String),
}

fn is_valid_hex(s: &str, expected_len: usize) -> bool {
    s.len() == expected_len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_all_zero(s: &str) -> bool {
    s.bytes().all(|b| b == b'0')
}

fn next_id_64() -> u64 {
    let seq = SPAN_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15);
    // SplitMix64 avalanche for non-zero unique 64-bit IDs
    let mut z = nanos.wrapping_add(seq.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    let out = z ^ (z >> 31);
    if out == 0 { 1 } else { out }
}

/// Parsed W3C TraceContext (`traceparent`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceContext {
    pub trace_id: String,
    pub span_id: String,
    pub trace_flags: u8,
}

impl TraceContext {
    /// Generates a brand-new root W3C TraceContext (sampled by default: flags = `0x01`).
    pub fn new_root() -> Self {
        let hi = next_id_64();
        let lo = next_id_64();
        let span = next_id_64();
        Self {
            trace_id: format!("{hi:016x}{lo:016x}"),
            span_id: format!("{span:016x}"),
            trace_flags: 0x01,
        }
    }

    /// Parses a W3C `traceparent` HTTP header value.
    pub fn parse_traceparent(header: &str) -> Result<Self, TraceContextError> {
        let parts: Vec<&str> = header.trim().split('-').collect();
        if parts.len() != 4 {
            return Err(TraceContextError::InvalidFormat);
        }
        let (ver, trace_id, span_id, flags_hex) = (parts[0], parts[1], parts[2], parts[3]);
        if ver != "00" {
            return Err(TraceContextError::UnsupportedVersion(ver.to_string()));
        }
        if !is_valid_hex(trace_id, 32) || is_all_zero(trace_id) {
            return Err(TraceContextError::InvalidTraceId(trace_id.to_string()));
        }
        if !is_valid_hex(span_id, 16) || is_all_zero(span_id) {
            return Err(TraceContextError::InvalidSpanId(span_id.to_string()));
        }
        if !is_valid_hex(flags_hex, 2) {
            return Err(TraceContextError::InvalidFlags(flags_hex.to_string()));
        }
        let trace_flags = u8::from_str_radix(flags_hex, 16)
            .map_err(|_| TraceContextError::InvalidFlags(flags_hex.to_string()))?;

        Ok(Self {
            trace_id: trace_id.to_string(),
            span_id: span_id.to_string(),
            trace_flags,
        })
    }

    /// Formats this context as a W3C `traceparent` header value.
    pub fn to_traceparent(&self) -> String {
        format!("00-{}-{}-{:02x}", self.trace_id, self.span_id, self.trace_flags)
    }

    /// Derives a child `TraceContext` preserving `trace_id` and `trace_flags` with a fresh `span_id`.
    pub fn child(&self) -> Self {
        Self {
            trace_id: self.trace_id.clone(),
            span_id: format!("{:016x}", next_id_64()),
            trace_flags: self.trace_flags,
        }
    }

    pub fn is_sampled(&self) -> bool {
        (self.trace_flags & 0x01) != 0
    }
}

/// OTLP-compatible span record exported as JSONL for local & cloud observability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanRecord {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub name: String,
    pub duration_us: u64,
    pub ok: bool,
    pub attributes: BTreeMap<String, String>,
}

/// Thread-safe bounded ring collector of completed spans with JSONL export.
#[derive(Debug)]
pub struct SpanCollector {
    max_spans: usize,
    spans: Mutex<Vec<SpanRecord>>,
}

impl SpanCollector {
    pub fn new(max_spans: usize) -> Self {
        Self {
            max_spans: max_spans.max(1),
            spans: Mutex::new(Vec::new()),
        }
    }

    pub fn record(&self, span: SpanRecord) {
        let mut guard = self.spans.lock().expect("span collector lock poisoned");
        if guard.len() >= self.max_spans {
            guard.remove(0);
        }
        guard.push(span);
    }

    pub fn snapshot(&self) -> Vec<SpanRecord> {
        self.spans.lock().expect("span collector lock poisoned").clone()
    }

    pub fn export_jsonl(&self) -> String {
        let spans = self.snapshot();
        let mut out = String::new();
        for s in spans {
            if let Ok(line) = serde_json::to_string(&s) {
                out.push_str(&line);
                out.push('\n');
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_propagates_w3c_traceparent_and_exports_jsonl_spans() {
        let incoming = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        let parent = TraceContext::parse_traceparent(incoming).unwrap();
        assert_eq!(parent.trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(parent.span_id, "00f067aa0ba902b7");
        assert!(parent.is_sampled());
        assert_eq!(parent.to_traceparent(), incoming);

        // Child preserves trace_id but generates a distinct span_id
        let child = parent.child();
        assert_eq!(child.trace_id, parent.trace_id);
        assert_ne!(child.span_id, parent.span_id);
        assert!(TraceContext::parse_traceparent(&child.to_traceparent()).is_ok());

        // Rejects all-zero trace_id and invalid version
        assert!(matches!(
            TraceContext::parse_traceparent("00-00000000000000000000000000000000-00f067aa0ba902b7-01"),
            Err(TraceContextError::InvalidTraceId(_))
        ));
        assert!(matches!(
            TraceContext::parse_traceparent("ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01"),
            Err(TraceContextError::UnsupportedVersion(_))
        ));

        // Span collector & JSONL export
        let collector = SpanCollector::new(16);
        let mut attrs = BTreeMap::new();
        attrs.insert("http.route".into(), "/mcp/gateway".into());
        collector.record(SpanRecord {
            trace_id: child.trace_id.clone(),
            span_id: child.span_id.clone(),
            parent_span_id: Some(parent.span_id.clone()),
            name: "http.request".into(),
            duration_us: 420,
            ok: true,
            attributes: attrs,
        });
        let jsonl = collector.export_jsonl();
        assert!(jsonl.contains("4bf92f3577b34da6a3ce929d0e0e4736"));
        assert!(jsonl.contains("/mcp/gateway"));
    }
}
