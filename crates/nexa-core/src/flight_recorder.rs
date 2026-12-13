//! Ring-Buffer Flight Recorder, Deterministic Crash Fingerprinting & PII Scrubber.
//!
//! Grounded in Zed's cross-platform Sentry stability architecture (which cut crash rates
//! from ~0.5% to ~0.1% via unified cross-OS grouping and per-channel release tracking):
//! - [`FlightRecorder`]: keeps the last `N` structured breadcrumbs in a bounded ring buffer
//!   with zero background telemetry pings (exported strictly on crash or explicit user action).
//! - [`scrub_pii`]: deterministically redacts Bearer tokens, API keys (`sk-...`), inline
//!   `password=`/`secret=`/`token=` values, email addresses, and IPv4 addresses before export.
//! - [`CrashReportBundle`]: computes a stable SHA-256 crash fingerprint from normalized
//!   location + message skeleton so duplicate crashes group cleanly across macOS/Linux/Windows.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseChannel {
    Nightly,
    Preview,
    Stable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BreadcrumbLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breadcrumb {
    pub timestamp_ms: u64,
    pub category: String,
    pub level: BreadcrumbLevel,
    pub message: String,
}

/// Privacy-scrubbed, fingerprinted crash bundle ready for local export or issue triage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashReportBundle {
    pub fingerprint: String,
    pub app_version: String,
    pub channel: ReleaseChannel,
    pub os: String,
    pub location: String,
    pub scrubbed_message: String,
    pub breadcrumbs: Vec<Breadcrumb>,
}

/// Bounded in-memory flight recorder capturing recent operational breadcrumbs.
#[derive(Debug, Clone)]
pub struct FlightRecorder {
    capacity: usize,
    ring: VecDeque<Breadcrumb>,
}

impl FlightRecorder {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            ring: VecDeque::with_capacity(capacity.max(1)),
        }
    }

    pub fn record(
        &mut self,
        timestamp_ms: u64,
        category: impl Into<String>,
        level: BreadcrumbLevel,
        message: impl Into<String>,
    ) {
        if self.ring.len() >= self.capacity {
            self.ring.pop_front();
        }
        self.ring.push_back(Breadcrumb {
            timestamp_ms,
            category: category.into(),
            level,
            message: message.into(),
        });
    }

    pub fn len(&self) -> usize {
        self.ring.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }

    /// Exports a PII-scrubbed, fingerprinted crash bundle without mutating the ring buffer.
    pub fn export_crash_bundle(
        &self,
        app_version: impl Into<String>,
        channel: ReleaseChannel,
        location: impl Into<String>,
        raw_error_message: &str,
    ) -> CrashReportBundle {
        let loc = location.into();
        let scrubbed_message = scrub_pii(raw_error_message);
        let fingerprint = compute_crash_fingerprint(&loc, &scrubbed_message);
        let breadcrumbs = self
            .ring
            .iter()
            .map(|b| Breadcrumb {
                timestamp_ms: b.timestamp_ms,
                category: b.category.clone(),
                level: b.level,
                message: scrub_pii(&b.message),
            })
            .collect();

        CrashReportBundle {
            fingerprint,
            app_version: app_version.into(),
            channel,
            os: std::env::consts::OS.to_string(),
            location: loc,
            scrubbed_message,
            breadcrumbs,
        }
    }
}

/// Deterministically scrubs secrets and PII from diagnostic strings before export.
pub fn scrub_pii(input: &str) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut prev_was_bearer = false;

    for raw in input.split_whitespace() {
        let clean = raw.trim_matches(|c: char| c == ',' || c == ';' || c == '"' || c == '\'');
        if prev_was_bearer {
            tokens.push("[REDACTED_TOKEN]".to_string());
            prev_was_bearer = false;
            continue;
        }
        if clean.eq_ignore_ascii_case("bearer") {
            tokens.push(raw.to_string());
            prev_was_bearer = true;
            continue;
        }
        if clean.starts_with("sk-") && clean.len() >= 10 {
            tokens.push("[REDACTED_API_KEY]".to_string());
            continue;
        }
        if let Some((k, _)) = clean.split_once('=') {
            let kl = k.to_ascii_lowercase();
            if kl.contains("password") || kl.contains("secret") || kl.contains("token") || kl.contains("apikey") {
                tokens.push(format!("{k}=[REDACTED]"));
                continue;
            }
        }
        if is_email_like(clean) {
            tokens.push("[REDACTED_EMAIL]".to_string());
            continue;
        }
        if is_ipv4_like(clean) {
            tokens.push("[REDACTED_IP]".to_string());
            continue;
        }
        tokens.push(raw.to_string());
    }

    tokens.join(" ")
}

fn is_email_like(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

fn is_ipv4_like(s: &str) -> bool {
    let host = s.split(':').next().unwrap_or(s);
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.parse::<u8>().is_ok())
}

/// Computes a stable 16-hex-char crash grouping fingerprint by normalizing hex addresses
/// and numeric IDs so 1,000 instances of the same bug collapse into one Sentry/triage group.
pub fn compute_crash_fingerprint(location: &str, message: &str) -> String {
    let normalized_msg: String = message
        .split_whitespace()
        .map(|w| {
            if w.starts_with("0x") || w.chars().all(|c| c.is_ascii_digit()) {
                "<N>"
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    let mut hasher = Sha256::new();
    hasher.update(location.as_bytes());
    hasher.update(b"::");
    hasher.update(normalized_msg.as_bytes());
    let digest = hasher.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flight_recorder_bounds_ring_scrubs_pii_and_groups_identical_crashes() {
        let mut fr = FlightRecorder::new(2);
        fr.record(100, "net", BreadcrumbLevel::Info, "dropped old entry");
        fr.record(
            200,
            "auth",
            BreadcrumbLevel::Info,
            "login alice@corp.example from 192.168.1.42 Bearer eyJhbGciOiJIUzI1NiJ9",
        );
        fr.record(
            300,
            "mcp",
            BreadcrumbLevel::Warn,
            "upstream key sk-prod123456789 password=TopSecret!",
        );

        // Ring bounded to 2 entries (oldest evicted).
        assert_eq!(fr.len(), 2);

        let b1 = fr.export_crash_bundle(
            "14.0.0",
            ReleaseChannel::Preview,
            "crates/nexa-os/src/serial.rs:88",
            "frame decode failed at offset 0x1040 for meter 9912",
        );
        let b2 = fr.export_crash_bundle(
            "14.0.0",
            ReleaseChannel::Preview,
            "crates/nexa-os/src/serial.rs:88",
            "frame decode failed at offset 0x2088 for meter 4401",
        );

        // Different memory offsets / meter IDs produce the EXACT same crash grouping fingerprint.
        assert_eq!(b1.fingerprint, b2.fingerprint);
        assert_eq!(b1.fingerprint.len(), 16);

        // All secrets and PII are scrubbed in exported breadcrumbs.
        let m0 = &b1.breadcrumbs[0].message;
        assert!(m0.contains("[REDACTED_EMAIL]"));
        assert!(m0.contains("[REDACTED_IP]"));
        assert!(m0.contains("[REDACTED_TOKEN]"));
        assert!(!m0.contains("alice@corp.example"));
        assert!(!m0.contains("eyJhbGciOiJIUzI1NiJ9"));

        let m1 = &b1.breadcrumbs[1].message;
        assert!(m1.contains("[REDACTED_API_KEY]"));
        assert!(m1.contains("password=[REDACTED]"));
        assert!(!m1.contains("TopSecret"));
    }
}
