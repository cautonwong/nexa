//! Local hardware bridge daemon for M3-PR1: Serial / PSU / HIL traits,
//! deterministic `SimHilDriver`, reserved physical backends, and Ed25519-signed evidence envelopes.

#![cfg_attr(not(test), allow(dead_code))]

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ed25519_rfc8032::{b64_decode, b64_encode, sha256_hex, verify, Ed25519Keypair};
use crate::protocol::HardwareBridge;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum HilError {
    #[error("hardware backend not connected: {0}")]
    BackendNotConnected(String),
    #[error("serial port not open")]
    PortClosed,
    #[error("power supply is OFF")]
    PowerOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerSample {
    pub voltage_mv: u32,
    pub current_ma: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopbackResult {
    pub passed: bool,
    pub tx_frame: String,
    pub rx_frame: String,
    pub latency_us: u32,
}

pub trait SerialPortDriver {
    fn port_name(&self) -> &str;
    fn open(&mut self) -> Result<(), HilError>;
    fn send_command(&mut self, cmd: &str) -> Result<String, HilError>;
    fn read_logs(&self) -> Result<Vec<String>, HilError>;
    fn close(&mut self);
}

pub trait PowerSupplyDriver {
    fn power_on(&mut self) -> Result<(), HilError>;
    fn power_off(&mut self);
    fn is_powered(&self) -> bool;
    fn sample_telemetry(&self) -> Result<PowerSample, HilError>;
    fn overcurrent_limit_ma(&self) -> u32;
}

pub trait HilBenchDriver {
    fn flash_firmware(&mut self, firmware_bytes: &[u8]) -> Result<String, HilError>;
    fn run_loopback_selftest(&mut self) -> Result<LoopbackResult, HilError>;
    fn bench_id(&self) -> &str;
}

pub struct SerialBackendSlot {
    pub port_path: String,
}

impl SerialPortDriver for SerialBackendSlot {
    fn port_name(&self) -> &str {
        &self.port_path
    }
    fn open(&mut self) -> Result<(), HilError> {
        Err(HilError::BackendNotConnected(format!("serial:{}", self.port_path)))
    }
    fn send_command(&mut self, _cmd: &str) -> Result<String, HilError> {
        Err(HilError::BackendNotConnected(format!("serial:{}", self.port_path)))
    }
    fn read_logs(&self) -> Result<Vec<String>, HilError> {
        Err(HilError::BackendNotConnected(format!("serial:{}", self.port_path)))
    }
    fn close(&mut self) {}
}

pub struct ScpiPsuBackendSlot {
    pub visa_addr: String,
    pub limit_ma: u32,
}

impl PowerSupplyDriver for ScpiPsuBackendSlot {
    fn power_on(&mut self) -> Result<(), HilError> {
        Err(HilError::BackendNotConnected(format!("scpi-psu:{}", self.visa_addr)))
    }
    fn power_off(&mut self) {}
    fn is_powered(&self) -> bool {
        false
    }
    fn sample_telemetry(&self) -> Result<PowerSample, HilError> {
        Err(HilError::BackendNotConnected(format!("scpi-psu:{}", self.visa_addr)))
    }
    fn overcurrent_limit_ma(&self) -> u32 {
        self.limit_ma
    }
}

#[derive(Debug, Clone)]
pub struct SimHilConfig {
    pub bench_id: String,
    pub port_name: String,
    pub nominal_voltage_mv: u32,
    pub simulated_current_ma: u32,
    pub overcurrent_limit_ma: u32,
    pub force_loopback_fail: bool,
}

impl Default for SimHilConfig {
    fn default() -> Self {
        Self {
            bench_id: "sim-hil-bench-01".into(),
            port_name: "SIM://UART0".into(),
            nominal_voltage_mv: 3300,
            simulated_current_ma: 145,
            overcurrent_limit_ma: 500,
            force_loopback_fail: false,
        }
    }
}

pub struct SimHilDriver {
    cfg: SimHilConfig,
    port_open: bool,
    powered: bool,
    logs: Vec<String>,
    last_firmware_sha256: Option<String>,
}

impl SimHilDriver {
    pub fn new(cfg: SimHilConfig) -> Self {
        Self {
            cfg,
            port_open: false,
            powered: false,
            logs: Vec::new(),
            last_firmware_sha256: None,
        }
    }
}

impl SerialPortDriver for SimHilDriver {
    fn port_name(&self) -> &str {
        &self.cfg.port_name
    }

    fn open(&mut self) -> Result<(), HilError> {
        self.port_open = true;
        self.logs.push(format!("[serial] open {}", self.cfg.port_name));
        Ok(())
    }

    fn send_command(&mut self, cmd: &str) -> Result<String, HilError> {
        if !self.port_open {
            return Err(HilError::PortClosed);
        }
        self.logs.push(format!("[tx] {cmd}"));
        let resp = if cmd == "PING" && !self.cfg.force_loopback_fail {
            "PONG"
        } else if cmd == "PING" {
            "ERR_LOOPBACK_TIMEOUT"
        } else {
            "OK"
        };
        self.logs.push(format!("[rx] {resp}"));
        Ok(resp.to_string())
    }

    fn read_logs(&self) -> Result<Vec<String>, HilError> {
        if !self.port_open {
            return Err(HilError::PortClosed);
        }
        Ok(self.logs.clone())
    }

    fn close(&mut self) {
        if self.port_open {
            self.logs.push(format!("[serial] close {}", self.cfg.port_name));
            self.port_open = false;
        }
    }
}

impl PowerSupplyDriver for SimHilDriver {
    fn power_on(&mut self) -> Result<(), HilError> {
        self.powered = true;
        self.logs.push(format!(
            "[psu] ON {} mV (limit {} mA)",
            self.cfg.nominal_voltage_mv, self.cfg.overcurrent_limit_ma
        ));
        Ok(())
    }

    fn power_off(&mut self) {
        if self.powered {
            self.powered = false;
            self.logs.push("[psu] OFF".into());
        }
    }

    fn is_powered(&self) -> bool {
        self.powered
    }

    fn sample_telemetry(&self) -> Result<PowerSample, HilError> {
        if !self.powered {
            return Err(HilError::PowerOff);
        }
        Ok(PowerSample {
            voltage_mv: self.cfg.nominal_voltage_mv,
            current_ma: self.cfg.simulated_current_ma,
        })
    }

    fn overcurrent_limit_ma(&self) -> u32 {
        self.cfg.overcurrent_limit_ma
    }
}

impl HilBenchDriver for SimHilDriver {
    fn flash_firmware(&mut self, firmware_bytes: &[u8]) -> Result<String, HilError> {
        if !self.powered {
            return Err(HilError::PowerOff);
        }
        let digest = sha256_hex(firmware_bytes);
        self.last_firmware_sha256 = Some(digest.clone());
        self.logs.push(format!(
            "[hil] flashed {} bytes sha256={digest}",
            firmware_bytes.len()
        ));
        Ok(digest)
    }

    fn run_loopback_selftest(&mut self) -> Result<LoopbackResult, HilError> {
        if !self.powered {
            return Err(HilError::PowerOff);
        }
        let rx = self.send_command("PING")?;
        let passed = rx == "PONG" && self.last_firmware_sha256.is_some();
        Ok(LoopbackResult {
            passed,
            tx_frame: "PING".into(),
            rx_frame: rx,
            latency_us: 420,
        })
    }

    fn bench_id(&self) -> &str {
        &self.cfg.bench_id
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HilEvidenceStatus {
    Passed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HilEvidenceReport {
    pub evidence_id: String,
    pub bench_id: String,
    pub firmware_sha256: String,
    pub serial_log_sha256: String,
    pub voltage_mv: u32,
    pub current_ma: u32,
    pub loopback_passed: bool,
    pub overcurrent_tripped: bool,
    pub status: HilEvidenceStatus,
    pub timestamp_utc: String,
    pub signer_pubkey_b64: String,
    pub signature_ed25519_b64: String,
}

impl HilEvidenceReport {
    pub fn canonical_signing_bytes(&self) -> Vec<u8> {
        let payload = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{:?}|{}",
            self.evidence_id,
            self.bench_id,
            self.firmware_sha256,
            self.serial_log_sha256,
            self.voltage_mv,
            self.current_ma,
            self.loopback_passed,
            self.overcurrent_tripped,
            self.status,
            self.timestamp_utc
        );
        payload.into_bytes()
    }

    pub fn verify_signature(&self) -> bool {
        let Some(pk_vec) = b64_decode(&self.signer_pubkey_b64) else {
            return false;
        };
        let Some(sig_vec) = b64_decode(&self.signature_ed25519_b64) else {
            return false;
        };
        let Ok(pk): Result<[u8; 32], _> = pk_vec.try_into() else {
            return false;
        };
        let Ok(sig): Result<[u8; 64], _> = sig_vec.try_into() else {
            return false;
        };
        verify(&pk, &self.canonical_signing_bytes(), &sig)
    }
}

pub struct HilBridgeDaemon<D> {
    driver: D,
    connected: bool,
}

impl<D> HilBridgeDaemon<D>
where
    D: SerialPortDriver + PowerSupplyDriver + HilBenchDriver,
{
    pub fn new(driver: D) -> Self {
        Self {
            driver,
            connected: true,
        }
    }

    pub fn is_powered(&self) -> bool {
        self.driver.is_powered()
    }

    pub fn run_verification_cycle(
        &mut self,
        evidence_id: &str,
        firmware_bytes: &[u8],
        timestamp_utc: &str,
        keypair: &Ed25519Keypair,
    ) -> Result<HilEvidenceReport, HilError> {
        self.driver.open()?;
        self.driver.power_on()?;

        let sample = self.driver.sample_telemetry()?;
        let limit = self.driver.overcurrent_limit_ma();
        let mut overcurrent_tripped = false;
        let mut loopback_passed = false;
        let fw_sha256: String;

        if sample.current_ma > limit {
            overcurrent_tripped = true;
            self.driver.power_off();
            fw_sha256 = sha256_hex(firmware_bytes);
        } else {
            fw_sha256 = self.driver.flash_firmware(firmware_bytes)?;
            let lb = self.driver.run_loopback_selftest()?;
            loopback_passed = lb.passed;
            if !loopback_passed {
                self.driver.power_off();
            }
        }

        let serial_logs = self.driver.read_logs()?;
        let serial_log_sha256 = sha256_hex(serial_logs.join("\n").as_bytes());
        self.driver.close();

        let status = if !overcurrent_tripped && loopback_passed {
            HilEvidenceStatus::Passed
        } else {
            HilEvidenceStatus::Failed
        };

        let mut report = HilEvidenceReport {
            evidence_id: evidence_id.to_string(),
            bench_id: self.driver.bench_id().to_string(),
            firmware_sha256: fw_sha256,
            serial_log_sha256,
            voltage_mv: sample.voltage_mv,
            current_ma: sample.current_ma,
            loopback_passed,
            overcurrent_tripped,
            status,
            timestamp_utc: timestamp_utc.to_string(),
            signer_pubkey_b64: keypair.public_key_b64(),
            signature_ed25519_b64: String::new(),
        };
        let sig = keypair.sign(&report.canonical_signing_bytes());
        report.signature_ed25519_b64 = b64_encode(&sig);
        Ok(report)
    }
}

impl<D> HardwareBridge for HilBridgeDaemon<D> {
    fn is_connected(&self) -> bool {
        self.connected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_hil_full_cycle_passes_and_verifies_ed25519() {
        let driver = SimHilDriver::new(SimHilConfig::default());
        let mut daemon = HilBridgeDaemon::new(driver);
        assert!(daemon.is_connected());
        let kp = Ed25519Keypair::from_seed([42u8; 32]);
        let report = daemon
            .run_verification_cycle(
                "HIL-EVT-001",
                b"autoforge-fw-v0.1.0-sim",
                "2026-12-20T14:00:00Z",
                &kp,
            )
            .expect("sim HIL cycle should complete");
        assert_eq!(report.status, HilEvidenceStatus::Passed);
        assert!(report.loopback_passed);
        assert!(!report.overcurrent_tripped);
        assert_eq!(report.voltage_mv, 3300);
        assert_eq!(report.current_ma, 145);
        assert!(report.verify_signature());

        let mut tampered = report.clone();
        tampered.current_ma = 999;
        assert!(!tampered.verify_signature());
    }

    #[test]
    fn sim_hil_overcurrent_cuts_power_and_refuses_passed() {
        let cfg = SimHilConfig {
            simulated_current_ma: 820,
            overcurrent_limit_ma: 500,
            ..SimHilConfig::default()
        };
        let mut daemon = HilBridgeDaemon::new(SimHilDriver::new(cfg));
        let kp = Ed25519Keypair::from_seed([9u8; 32]);
        let report = daemon
            .run_verification_cycle(
                "HIL-OCP-002",
                b"autoforge-fw-overcurrent",
                "2026-12-20T14:01:00Z",
                &kp,
            )
            .expect("overcurrent cycle should return signed FAILED evidence");
        assert!(!daemon.is_powered(), "PSU must be cut immediately on overcurrent");
        assert!(report.overcurrent_tripped);
        assert!(!report.loopback_passed);
        assert_eq!(report.status, HilEvidenceStatus::Failed);
        assert!(report.verify_signature());
    }

    #[test]
    fn sim_hil_loopback_failure_refuses_passed() {
        let cfg = SimHilConfig {
            force_loopback_fail: true,
            ..SimHilConfig::default()
        };
        let mut daemon = HilBridgeDaemon::new(SimHilDriver::new(cfg));
        let kp = Ed25519Keypair::from_seed([11u8; 32]);
        let report = daemon
            .run_verification_cycle(
                "HIL-LB-003",
                b"autoforge-fw-bad-loopback",
                "2026-12-20T14:02:00Z",
                &kp,
            )
            .expect("loopback fail cycle should return signed FAILED evidence");
        assert!(!report.loopback_passed);
        assert_eq!(report.status, HilEvidenceStatus::Failed);
        assert!(report.verify_signature());
    }

    #[test]
    fn reserved_physical_backends_fail_closed() {
        let mut serial = SerialBackendSlot {
            port_path: "COM3".into(),
        };
        assert_eq!(serial.port_name(), "COM3");
        assert!(matches!(
            serial.open(),
            Err(HilError::BackendNotConnected(_))
        ));
        let mut psu = ScpiPsuBackendSlot {
            visa_addr: "USB0::0x0957::0x1799::INSTR".into(),
            limit_ma: 500,
        };
        assert!(matches!(psu.power_on(), Err(HilError::BackendNotConnected(_))));
    }
}
