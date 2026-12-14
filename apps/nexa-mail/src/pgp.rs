//! OpenPGP/MIME desktop bridge via local GnuPG 2.x (`gpg`), matching Flectar Mail's
//! desktop OpenPGP architecture with zero panics and graceful fallback when `gpg` is absent.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpgStatus {
    pub available: bool,
    pub version_line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PgpVerifyResult {
    pub gpg_available: bool,
    pub valid: bool,
    pub details: String,
}

pub fn probe_gpg() -> GpgStatus {
    match Command::new("gpg").arg("--version").output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let first = stdout.lines().next().unwrap_or("gpg").trim().to_string();
            GpgStatus {
                available: true,
                version_line: first,
            }
        }
        _ => GpgStatus {
            available: false,
            version_line: "GnuPG not installed on PATH".into(),
        },
    }
}

/// Clearsigns plaintext using the local GnuPG keyring (optional `local_user` key id).
pub fn clearsign_text(plaintext: &str, local_user: Option<&str>) -> Result<String, String> {
    let mut cmd = Command::new("gpg");
    cmd.args(["--batch", "--yes", "--clearsign", "--armor"]);
    if let Some(u) = local_user {
        cmd.args(["--local-user", u]);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn gpg: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(plaintext.as_bytes())
            .map_err(|e| format!("gpg stdin write failed: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("gpg wait failed: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Verifies an OpenPGP signed message or clearsigned payload via local `gpg --verify`.
pub fn verify_signed_text(signed_text: &str) -> PgpVerifyResult {
    let status = probe_gpg();
    if !status.available {
        return PgpVerifyResult {
            gpg_available: false,
            valid: false,
            details: status.version_line,
        };
    }
    let mut child = match Command::new("gpg")
        .args(["--batch", "--verify"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return PgpVerifyResult {
                gpg_available: false,
                valid: false,
                details: format!("failed to invoke gpg: {e}"),
            };
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(signed_text.as_bytes());
    }
    match child.wait_with_output() {
        Ok(out) => PgpVerifyResult {
            gpg_available: true,
            valid: out.status.success(),
            details: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        },
        Err(e) => PgpVerifyResult {
            gpg_available: true,
            valid: false,
            details: format!("gpg verify failed: {e}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_gpg_never_panics_and_reports_clean_status() {
        let st = probe_gpg();
        assert!(!st.version_line.is_empty());
    }
}
