use std::fs;
use std::path::Path;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

use nexa_sdk::runtime::{SlowJobSnapshot, SlowJobTracker};

use crate::session::probe_modbus_tcp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SerialParity {
    None,
    Even,
    Odd,
}

/// Cross-platform serial port configuration (Linux `/dev/ttyUSB0` or Windows `COM3`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialPortConfig {
    pub port: String,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: SerialParity,
    pub stop_bits: u8,
    pub timeout_ms: u64,
}

impl SerialPortConfig {
    #[cfg(test)]
    pub fn dlt645_2007(port: impl Into<String>) -> Self {
        Self {
            port: port.into(),
            baud_rate: 2400,
            data_bits: 8,
            parity: SerialParity::Even,
            stop_bits: 1,
            timeout_ms: 1500,
        }
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        if self.port.trim().is_empty() {
            bail!("serial port name cannot be empty");
        }
        if ![1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200].contains(&self.baud_rate) {
            bail!("unsupported baud_rate {}", self.baud_rate);
        }
        if !matches!(self.data_bits, 7 | 8) {
            bail!("data_bits must be 7 or 8");
        }
        if !matches!(self.stop_bits, 1 | 2) {
            bail!("stop_bits must be 1 or 2");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PollPointSpec {
    pub id: String,
    pub name: String,
    pub register_addr: u16,
    pub scale: f64,
    pub unit: String,
    pub min_alarm: Option<f64>,
    pub max_alarm: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterPollTemplate {
    pub template_name: String,
    pub unit_id: u8,
    pub serial: Option<SerialPortConfig>,
    pub points: Vec<PollPointSpec>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PolledPointResult {
    pub id: String,
    pub name: String,
    pub register_addr: u16,
    pub raw_u16: u16,
    pub scaled_value: f64,
    pub unit: String,
    pub alarm_state: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct PollExecutionReport {
    pub template_name: String,
    pub endpoint: String,
    pub alarm_count: usize,
    pub points: Vec<PolledPointResult>,
}

pub fn load_poll_template(path: impl AsRef<Path>) -> anyhow::Result<RegisterPollTemplate> {
    let raw = fs::read_to_string(path.as_ref())
        .with_context(|| format!("failed to read poll template {}", path.as_ref().display()))?;
    let tpl: RegisterPollTemplate = serde_json::from_str(&raw)?;
    if let Some(ref s) = tpl.serial {
        s.validate()?;
    }
    if tpl.points.is_empty() {
        bail!("poll template `{}` has no points", tpl.template_name);
    }
    Ok(tpl)
}

/// Evaluates raw holding register values against a `RegisterPollTemplate`'s scaling and alarm thresholds.
pub fn evaluate_poll_points(
    template: &RegisterPollTemplate,
    base_addr: u16,
    registers: &[u16],
    endpoint: &str,
) -> anyhow::Result<PollExecutionReport> {
    let mut results = Vec::with_capacity(template.points.len());
    let mut alarm_count = 0usize;

    for pt in &template.points {
        let offset = pt
            .register_addr
            .checked_sub(base_addr)
            .ok_or_else(|| anyhow::anyhow!("register 0x{:04X} below base 0x{:04X}", pt.register_addr, base_addr))?
            as usize;
        let raw = *registers
            .get(offset)
            .ok_or_else(|| anyhow::anyhow!("register 0x{:04X} out of polled range", pt.register_addr))?;
        let val = ((raw as f64) * pt.scale * 1000.0).round() / 1000.0;
        let alarm_state = if pt.max_alarm.is_some_and(|hi| val > hi) {
            alarm_count += 1;
            "HIGH_ALARM"
        } else if pt.min_alarm.is_some_and(|lo| val < lo) {
            alarm_count += 1;
            "LOW_ALARM"
        } else {
            "OK"
        };
        results.push(PolledPointResult {
            id: pt.id.clone(),
            name: pt.name.clone(),
            register_addr: pt.register_addr,
            raw_u16: raw,
            scaled_value: val,
            unit: pt.unit.clone(),
            alarm_state,
        });
    }

    Ok(PollExecutionReport {
        template_name: template.template_name.clone(),
        endpoint: endpoint.to_string(),
        alarm_count,
        points: results,
    })
}

/// Executes a batch register poll template against a live Modbus TCP endpoint in one coalesced FC03 read.
pub fn execute_tcp_poll_template(
    endpoint: &str,
    template: &RegisterPollTemplate,
    timeout_ms: u64,
) -> anyhow::Result<PollExecutionReport> {
    if template.points.is_empty() {
        bail!("poll template `{}` has no points", template.template_name);
    }
    let min_reg = template
        .points
        .iter()
        .map(|p| p.register_addr)
        .min()
        .context("poll template has no registers")?;
    let max_reg = template
        .points
        .iter()
        .map(|p| p.register_addr)
        .max()
        .context("poll template has no registers")?;
    let span: u32 = (max_reg as u32) - (min_reg as u32) + 1;
    if span > 125 {
        bail!(
            "Modbus FC03 coalesced register span {span} (0x{min_reg:04X}..=0x{max_reg:04X}) exceeds 125-register protocol limit"
        );
    }
    let qty = span as u16;
    let probe = probe_modbus_tcp(endpoint, 0x0101, template.unit_id, min_reg, qty, timeout_ms)?;
    evaluate_poll_points(template, min_reg, &probe.registers, endpoint)
}


/// Formats a polled telemetry register using fixed-width `tabular-nums` alignment
/// so 20+ live registers refresh on screen without horizontal column jitter.
pub fn format_tabular_telemetry_row(pt: &PolledPointResult) -> String {
    format!(
        "0x{:04X} | {:<18} | {:>10.2} {:<4} | {:<10}",
        pt.register_addr, pt.name, pt.scaled_value, pt.unit, pt.alarm_state
    )
}

/// High-density batch meter scanner backed by `nexa-runtime::SlowJobTracker`,
/// streaming partial register readings with honest ETA and non-blocking cancel.
pub struct BatchMeterScanner {
    tracker: SlowJobTracker<PolledPointResult>,
}

impl BatchMeterScanner {
    pub fn start(job_id: impl Into<String>, total_registers: u64, started_ms: u64) -> Self {
        Self {
            tracker: SlowJobTracker::start(job_id, total_registers, started_ms),
        }
    }

    pub fn push_reading(&mut self, reading: PolledPointResult) {
        self.tracker.push_partial(1, reading);
    }

    #[allow(dead_code)]
    pub fn cancel(&mut self) {
        self.tracker.cancel();
    }

    pub fn snapshot(&self, now_ms: u64) -> SlowJobSnapshot {
        self.tracker.snapshot(now_ms)
    }

    pub fn tabular_rows(&self) -> Vec<String> {
        self.tracker
            .partial_results()
            .iter()
            .map(format_tabular_telemetry_row)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::serve_modbus_tcp_once;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn executes_coalesced_poll_template_over_tcp_and_triggers_overvoltage_alarm() {
        let serial = SerialPortConfig::dlt645_2007("/dev/ttyUSB0");
        assert!(serial.validate().is_ok());

        let tpl = RegisterPollTemplate {
            template_name: "Substation Feeder Meter".into(),
            unit_id: 1,
            serial: Some(serial),
            points: vec![
                PollPointSpec {
                    id: "ua".into(),
                    name: "Phase A Voltage".into(),
                    register_addr: 0,
                    scale: 0.1,
                    unit: "V".into(),
                    min_alarm: Some(198.0),
                    max_alarm: Some(242.0),
                },
                PollPointSpec {
                    id: "freq".into(),
                    name: "Grid Frequency".into(),
                    register_addr: 2,
                    scale: 0.01,
                    unit: "Hz".into(),
                    min_alarm: Some(49.5),
                    max_alarm: Some(50.5),
                },
            ],
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        // Reg 0 = 2510 (251.0 V -> HIGH_ALARM > 242.0 V), Reg 1 = 0, Reg 2 = 5002 (50.02 Hz -> OK)
        let regs = vec![2510u16, 0u16, 5002u16];
        let handle = thread::spawn(move || serve_modbus_tcp_once(&listener, &regs).unwrap());

        let report = execute_tcp_poll_template(&addr.to_string(), &tpl, 2000).unwrap();
        handle.join().unwrap();

        assert_eq!(report.alarm_count, 1);
        assert_eq!(report.points[0].scaled_value, 251.0);
        assert_eq!(report.points[0].alarm_state, "HIGH_ALARM");
        assert_eq!(report.points[1].scaled_value, 50.02);
        assert_eq!(report.points[1].alarm_state, "OK");
    }

    #[test]
    fn batch_meter_scanner_streams_tabular_rows_computes_eta_and_supports_cancel() {
        let mut scanner = BatchMeterScanner::start("feeder-sweep-24", 24, 10_000);
        for i in 0..6u16 {
            scanner.push_reading(PolledPointResult {
                id: format!("reg_{i}"),
                name: format!("Phase {i} Voltage"),
                register_addr: i,
                raw_u16: 2200 + i,
                scaled_value: 220.0 + (i as f64) * 0.1,
                unit: "V".into(),
                alarm_state: "OK",
            });
        }
        let snap = scanner.snapshot(12_000); // 2_000ms for 6/24 -> 6_000ms ETA
        assert_eq!(snap.completed_units, 6);
        assert_eq!(snap.eta_ms, Some(6_000));
        let rows = scanner.tabular_rows();
        assert_eq!(rows.len(), 6);
        // Verify fixed-width tabular alignment across all rows.
        let expected_len = rows[0].len();
        assert!(rows.iter().all(|r| r.len() == expected_len));

        scanner.cancel();
        assert!(scanner.snapshot(13_000).cancelled);
    }

    #[test]
    fn rejects_full_u16_register_span_without_overflow() {
        let tpl = RegisterPollTemplate {
            template_name: "Overflow Guard".into(),
            unit_id: 1,
            serial: None,
            points: vec![
                PollPointSpec {
                    id: "low".into(),
                    name: "Low".into(),
                    register_addr: 0x0000,
                    scale: 1.0,
                    unit: "V".into(),
                    min_alarm: None,
                    max_alarm: None,
                },
                PollPointSpec {
                    id: "high".into(),
                    name: "High".into(),
                    register_addr: 0xFFFF,
                    scale: 1.0,
                    unit: "V".into(),
                    min_alarm: None,
                    max_alarm: None,
                },
            ],
        };
        let err = execute_tcp_poll_template("127.0.0.1:1", &tpl, 50).unwrap_err();
        assert!(err.to_string().contains("125"));
    }
}