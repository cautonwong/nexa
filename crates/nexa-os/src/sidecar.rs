//! Lazy out-of-process Sidecar manager (zero startup cost until demanded).
//!
//! Inspired by `opencode-rune`'s isolated `apps/browser-engine` and `apps/office-engine`
//! sidecars: heavy engines stay out of the main binary and workspace, are SHA-256 verified
//! before launch, spawned lazily on first demand, and automatically terminated on `Drop` or
//! idle timeout.

use crate::vault::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SidecarError {
    #[error("sidecar `{0}` is not registered")]
    NotRegistered(String),
    #[error("sidecar binary missing at `{0}`")]
    BinaryMissing(String),
    #[error("sidecar `{id}` SHA-256 mismatch: expected {expected}, got {actual}")]
    IntegrityMismatch {
        id: String,
        expected: String,
        actual: String,
    },
    #[error("sidecar `{id}` has invalid sandbox policy: {reason}")]
    InvalidSandboxPolicy { id: String, reason: String },
    #[error("failed to spawn sidecar `{id}`: {reason}")]
    SpawnFailed { id: String, reason: String },
}

/// Declarative sidecar specification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidecarSpec {
    pub id: String,
    pub revision: String,
    pub binary_path: PathBuf,
    /// Optional lowercase hex SHA-256 digest verified before every spawn.
    pub expected_sha256: Option<String>,
    pub args: Vec<String>,
    pub idle_shutdown_secs: u64,
    #[serde(default)]
    pub sandbox_policy: Option<crate::sandbox_os::ProcessSandboxPolicy>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidecarStatus {
    pub id: String,
    pub revision: String,
    pub running: bool,
    pub pid: Option<u32>,
}

struct RunningSidecar {
    child: Child,
    last_used: Instant,
    _sandbox: Option<crate::sandbox_os::ChildSandboxGuard>,
}

/// Manages lazily spawned, integrity-checked out-of-process sidecars.
#[derive(Default)]
pub struct SidecarManager {
    specs: HashMap<String, SidecarSpec>,
    running: HashMap<String, RunningSidecar>,
}

impl SidecarManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, spec: SidecarSpec) {
        self.specs.insert(spec.id.clone(), spec);
    }

    /// Returns whether a sidecar is currently running without spawning it.
    pub fn is_running(&mut self, id: &str) -> bool {
        if let Some(entry) = self.running.get_mut(id) {
            match entry.child.try_wait() {
                Ok(None) => return true,
                _ => {
                    self.running.remove(id);
                }
            }
        }
        false
    }

    /// Lazily verifies and starts a sidecar on first demand, returning its OS PID.
    pub fn ensure_started(&mut self, id: &str) -> Result<u32, SidecarError> {
        if let Some(entry) = self.running.get_mut(id) {
            if matches!(entry.child.try_wait(), Ok(None)) {
                entry.last_used = Instant::now();
                return Ok(entry.child.id());
            }
            self.running.remove(id);
        }

        let spec = self
            .specs
            .get(id)
            .ok_or_else(|| SidecarError::NotRegistered(id.to_string()))?
            .clone();

        verify_binary(&spec)?;

        if let Some(ref pol) = spec.sandbox_policy {
            if let Err(errs) = crate::sandbox_os::validate_sandbox_policy(pol) {
                return Err(SidecarError::InvalidSandboxPolicy {
                    id: spec.id.clone(),
                    reason: errs.join("; "),
                });
            }
        }

        let mut cmd = Command::new(&spec.binary_path);
        cmd.args(&spec.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(target_os = "linux")]
        if let Some(ref pol) = spec.sandbox_policy {
            let apply_nnp = pol.no_new_privs;
            let prepared_ll = crate::sandbox_os::PreparedLinuxLandlock::from_policy(pol);
            if apply_nnp || prepared_ll.has_path_rules() {
                use std::os::unix::process::CommandExt;
                // SAFETY: `prctl` and raw Landlock syscalls with pre-allocated `CString`s are async-signal-safe.
                unsafe {
                    cmd.pre_exec(move || {
                        if apply_nnp {
                            let _ = crate::sandbox_os::apply_linux_no_new_privs();
                        }
                        if prepared_ll.has_path_rules() {
                            if let Err(code) =
                                crate::sandbox_os::apply_prepared_linux_landlock(&prepared_ll)
                            {
                                return Err(std::io::Error::from_raw_os_error(code));
                            }
                        }
                        Ok(())
                    });
                }
            }
        }
        let child = cmd.spawn().map_err(|e| SidecarError::SpawnFailed {
            id: spec.id.clone(),
            reason: e.to_string(),
        })?;
        let sandbox_guard = spec
            .sandbox_policy
            .as_ref()
            .map(|pol| crate::sandbox_os::attach_child_to_sandbox(&child, pol));
        let pid = child.id();
        self.running.insert(
            spec.id,
            RunningSidecar {
                child,
                last_used: Instant::now(),
                _sandbox: sandbox_guard,
            },
        );
        Ok(pid)
    }

    /// Stops a running sidecar cleanly.
    pub fn stop(&mut self, id: &str) -> bool {
        if let Some(mut entry) = self.running.remove(id) {
            let _ = entry.child.kill();
            let _ = entry.child.wait();
            return true;
        }
        false
    }

    /// Terminates any sidecars idle longer than their configured `idle_shutdown_secs`.
    pub fn reap_idle(&mut self) -> Vec<String> {
        let mut reaped = Vec::new();
        let ids: Vec<String> = self.running.keys().cloned().collect();
        for id in ids {
            let timeout = self
                .specs
                .get(&id)
                .map(|s| Duration::from_secs(s.idle_shutdown_secs))
                .unwrap_or(Duration::from_secs(300));
            let expired = self
                .running
                .get(&id)
                .map(|r| r.last_used.elapsed() >= timeout)
                .unwrap_or(false);
            if expired && self.stop(&id) {
                reaped.push(id);
            }
        }
        reaped
    }

    pub fn statuses(&mut self) -> Vec<SidecarStatus> {
        let mut out = Vec::new();
        let ids: Vec<String> = self.specs.keys().cloned().collect();
        for id in ids {
            let running = self.is_running(&id);
            let pid = self.running.get(&id).map(|r| r.child.id());
            if let Some(spec) = self.specs.get(&id) {
                out.push(SidecarStatus {
                    id: spec.id.clone(),
                    revision: spec.revision.clone(),
                    running,
                    pid,
                });
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }
}

impl Drop for SidecarManager {
    fn drop(&mut self) {
        let ids: Vec<String> = self.running.keys().cloned().collect();
        for id in ids {
            self.stop(&id);
        }
    }
}

fn verify_binary(spec: &SidecarSpec) -> Result<(), SidecarError> {
    let path: &Path = &spec.binary_path;
    if !path.is_file() {
        return Err(SidecarError::BinaryMissing(path.display().to_string()));
    }
    if let Some(expected) = &spec.expected_sha256 {
        let bytes = fs::read(path)
            .map_err(|_| SidecarError::BinaryMissing(path.display().to_string()))?;
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(SidecarError::IntegrityMismatch {
                id: spec.id.clone(),
                expected: expected.clone(),
                actual,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_rejects_sha256_mismatch_and_stays_lazy_until_demanded() {
        let mut mgr = SidecarManager::new();
        let fake_bin = std::env::current_exe().expect("current exe");
        mgr.register(SidecarSpec {
            id: "browser-engine".into(),
            revision: "1.0.0".into(),
            binary_path: fake_bin,
            expected_sha256: Some("0000000000000000".into()),
            args: vec![],
            idle_shutdown_secs: 60,
            sandbox_policy: Some(crate::sandbox_os::ProcessSandboxPolicy::default()),
        });

        assert!(!mgr.is_running("browser-engine"));
        let err = mgr
            .ensure_started("browser-engine")
            .expect_err("must reject bad sha256");
        assert!(matches!(err, SidecarError::IntegrityMismatch { .. }));
        assert!(!mgr.is_running("browser-engine"));
    }

    #[test]
    fn sidecar_rejects_invalid_sandbox_policy_and_spawns_valid_sandboxed_child() {
        let mut mgr = SidecarManager::new();
        let bin = if cfg!(windows) {
            PathBuf::from(r"C:\Windows\System32\cmd.exe")
        } else {
            PathBuf::from("/bin/sh")
        };
        if !bin.exists() {
            return;
        }
        let bad_pol = crate::sandbox_os::ProcessSandboxPolicy {
            read_write_paths: vec![PathBuf::from("/")],
            ..Default::default()
        };
        mgr.register(SidecarSpec {
            id: "bad-sb".into(),
            revision: "1".into(),
            binary_path: bin.clone(),
            expected_sha256: None,
            args: vec![],
            idle_shutdown_secs: 5,
            sandbox_policy: Some(bad_pol),
        });
        assert!(matches!(
            mgr.ensure_started("bad-sb"),
            Err(SidecarError::InvalidSandboxPolicy { .. })
        ));

        let good_pol = crate::sandbox_os::ProcessSandboxPolicy {
            read_only_paths: if cfg!(unix) {
                vec![PathBuf::from("/usr"), PathBuf::from("/bin"), PathBuf::from("/lib")]
            } else {
                vec![]
            },
            read_write_paths: vec![std::env::temp_dir()],
            ..Default::default()
        };
        let args = if cfg!(windows) {
            vec!["/C".into(), "exit 0".into()]
        } else {
            vec!["-c".into(), "true".into()]
        };
        mgr.register(SidecarSpec {
            id: "good-sb".into(),
            revision: "1".into(),
            binary_path: bin,
            expected_sha256: None,
            args,
            idle_shutdown_secs: 5,
            sandbox_policy: Some(good_pol),
        });
        let pid = mgr.ensure_started("good-sb").expect("valid sandboxed sidecar should spawn");
        assert!(pid > 0);
        let _ = mgr.stop("good-sb");
    }
}
