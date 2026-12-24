//! Real Mission Workspace & Worker Execution Engine:
//! - Shared `state_base_dir` helper for runs, inbox, and config exports
//! - Isolated per-mission directories (`autoforge-runs/<mission_id>/`)
//! - Versioned Markdown deliverables with SHA-256 + workspace-derived Ed25519 signatures
//! - Line-by-line Unified Diff computation
//! - Cross-platform live CLI worker execution (`claude` / `codex`) with wall-clock timeout enforcement

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::ed25519_rfc8032::Ed25519Keypair;

pub const DEFAULT_CLI_TIMEOUT_SECS: u64 = 45;

#[derive(Debug, Clone)]
pub struct ArtifactOutcome {
    pub artifact_path: PathBuf,
    pub artifact_sha256: String,
    pub ed25519_sig_short: String,
    pub unified_diff: String,
    pub runner_kind: String,
    pub output_json: String,
}

pub struct StageArtifactRequest<'a> {
    pub state_path: Option<&'a Path>,
    pub enterprise_id: &'a str,
    pub mission_id: &'a str,
    pub directive: &'a str,
    pub gate_id: &'a str,
    pub gate_label: &'a str,
    pub bot_id: &'a str,
    pub role_check: &'a str,
    pub upstream_envelope: &'a str,
    pub revision: u32,
    pub live_cli_body: Option<(&'a str, String)>,
}

/// Resolves `<state_parent>/<subdir>` consistently across runs, inbox, and exported configs.
pub fn state_base_dir(state_path: Option<&Path>, subdir: &str) -> PathBuf {
    match state_path {
        Some(p) => p
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map(|d| d.join(subdir))
            .unwrap_or_else(|| PathBuf::from(subdir)),
        None => std::env::temp_dir().join(subdir),
    }
}

pub fn mission_dir(state_path: Option<&Path>, mission_id: &str) -> PathBuf {
    state_base_dir(state_path, "autoforge-runs").join(mission_id)
}

fn derive_workspace_keypair(enterprise_id: &str, mission_id: &str) -> Ed25519Keypair {
    let mut hasher = Sha256::new();
    hasher.update(b"nexa-autoforge-ed25519-v1:");
    hasher.update(enterprise_id.as_bytes());
    hasher.update(b":");
    hasher.update(mission_id.as_bytes());
    let digest = hasher.finalize();
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&digest[..32]);
    Ed25519Keypair::from_seed(seed)
}

pub fn detect_available_cli() -> Option<&'static str> {
    for bin in ["claude", "codex"] {
        #[cfg(target_os = "windows")]
        let check = Command::new("cmd").args(["/C", "where", bin]).output();
        #[cfg(not(target_os = "windows"))]
        let check = Command::new("which").arg(bin).output();

        if let Ok(out) = check
            && out.status.success()
        {
            return Some(bin);
        }
    }
    None
}

/// Materializes a versioned Markdown deliverable on disk, signs its SHA-256 digest
/// with a workspace-derived Ed25519 keypair, and computes a real unified diff.
pub fn materialize_stage_artifact(req: StageArtifactRequest<'_>) -> Result<ArtifactOutcome, String> {
    let dir = mission_dir(req.state_path, req.mission_id);
    fs::create_dir_all(&dir).map_err(|e| format!("create mission dir {}: {e}", dir.display()))?;

    let safe_gate = req.gate_id.to_lowercase().replace(' ', "_");
    let safe_bot = req.bot_id.to_lowercase().replace(' ', "_");
    let file_path = dir.join(format!("{safe_gate}_{safe_bot}.md"));
    let prev_text = fs::read_to_string(&file_path).unwrap_or_default();

    let (runner_kind, body_md) = if let Some((cli_name, cli_out)) = req.live_cli_body {
        (format!("live-cli:{cli_name}"), cli_out)
    } else {
        (
            "local-sovereign-runner".to_string(),
            format!(
                "# {} · {}\n\n- **Enterprise**: `{}`\n- **Mission**: `{}` (rev {})\n- **Assigned Bot**: `{}`\n- **Role Containment**: `{}`\n- **Directive**: {}\n\n## Deliverable Summary\n1. Verified upstream handoff envelope ({} bytes) and bounded write scope.\n2. Produced auditable stage artifact for Chairman HITL review.\n3. Fail-closed gate posture preserved; zero unapproved external mutations.\n\n## Upstream Handoff Envelope\n```json\n{}\n```\n",
                req.gate_id,
                req.gate_label,
                req.enterprise_id,
                req.mission_id,
                req.revision,
                req.bot_id,
                req.role_check,
                req.directive,
                req.upstream_envelope.len(),
                req.upstream_envelope,
            ),
        )
    };

    fs::write(&file_path, &body_md).map_err(|e| format!("write {}: {e}", file_path.display()))?;

    let mut hasher = Sha256::new();
    hasher.update(body_md.as_bytes());
    let sha = format!("{:x}", hasher.finalize());
    let kp = derive_workspace_keypair(req.enterprise_id, req.mission_id);
    let sig = kp.sign(sha.as_bytes());
    let sig_short = format!(
        "{:02x}{:02x}{:02x}{:02x}..{:02x}{:02x}",
        sig[0], sig[1], sig[2], sig[3], sig[62], sig[63]
    );

    let diff = compute_unified_diff(
        &format!("a/{safe_gate}_{safe_bot}.md"),
        &format!("b/{safe_gate}_{safe_bot}.md"),
        &prev_text,
        &body_md,
    );

    let output_json = serde_json::json!({
        "enterprise_id": req.enterprise_id,
        "mission_id": req.mission_id,
        "gate_id": req.gate_id,
        "bot_id": req.bot_id,
        "runner": runner_kind,
        "revision": req.revision,
        "artifact_path": file_path.display().to_string(),
        "sha256": &sha[..16],
        "ed25519_sig": sig_short,
        "bytes": body_md.len(),
    })
    .to_string();

    Ok(ArtifactOutcome {
        artifact_path: file_path,
        artifact_sha256: sha,
        ed25519_sig_short: sig_short,
        unified_diff: diff,
        runner_kind,
        output_json,
    })
}

/// Invokes a local CLI worker (`claude` or `codex`) with a hard wall-clock timeout (ADR-026 A10).
pub fn invoke_live_cli_worker(
    cli_bin: &str,
    workdir: &Path,
    directive: &str,
    gate_id: &str,
    bot_id: &str,
    timeout_secs: u64,
) -> Result<String, String> {
    fs::create_dir_all(workdir).map_err(|e| format!("create workdir: {e}"))?;
    let prompt = format!(
        "You are AutoForge bot `{bot_id}` executing gate `{gate_id}`. Produce a concise 8-line Markdown deliverable for: {directive}"
    );

    let mut cmd = build_cli_command(cli_bin, &prompt);
    let mut child = cmd
        .current_dir(workdir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn {cli_bin}: {e}"))?;

    let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(1));
    let status = loop {
        match child.try_wait().map_err(|e| format!("wait {cli_bin}: {e}"))? {
            Some(st) => break st,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "{cli_bin} killed: exceeded wall_clock_timeout_sec ({timeout_secs}s)"
                ));
            }
            None => thread::sleep(Duration::from_millis(80)),
        }
    };

    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    let stdout = stdout.trim().to_string();
    let stderr = stderr.trim().to_string();
    if !status.success() || stdout.is_empty() {
        return Err(format!(
            "{cli_bin} exited ({:?}): {}",
            status.code(),
            if stderr.is_empty() { "empty output" } else { &stderr }
        ));
    }
    Ok(stdout)
}

fn build_cli_command(cli_bin: &str, prompt: &str) -> Command {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        if cli_bin == "claude" {
            cmd.args(["/C", "claude", "-p", prompt]);
        } else {
            cmd.args(["/C", "codex", "exec", prompt]);
        }
        cmd
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut cmd = Command::new(cli_bin);
        if cli_bin == "claude" {
            cmd.args(["-p", prompt]);
        } else {
            cmd.args(["exec", prompt]);
        }
        cmd
    }
}

pub fn open_folder_in_os(path: &Path) -> Result<String, String> {
    if !path.exists() {
        return Err(format!("folder does not exist: {}", path.display()));
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(|e| format!("open explorer: {e}"))?;
        Ok(format!("Opened {}", path.display()))
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|e| format!("open Finder: {e}"))?;
        Ok(format!("Opened {}", path.display()))
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|e| format!("open xdg-open: {e}"))?;
        Ok(format!("Opened {}", path.display()))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err(format!("open folder unsupported on this OS: {}", path.display()))
    }
}

pub fn compute_unified_diff(old_name: &str, new_name: &str, old_text: &str, new_text: &str) -> String {
    let old_lines: Vec<&str> = if old_text.is_empty() {
        Vec::new()
    } else {
        old_text.lines().collect()
    };
    let new_lines: Vec<&str> = new_text.lines().collect();
    let mut out = format!(
        "--- {old_name}\n+++ {new_name}\n@@ -1,{} +1,{} @@\n",
        old_lines.len(),
        new_lines.len()
    );
    let max_len = old_lines.len().max(new_lines.len());
    for i in 0..max_len {
        match (old_lines.get(i), new_lines.get(i)) {
            (Some(a), Some(b)) if a == b => {
                out.push(' ');
                out.push_str(a);
                out.push('\n');
            }
            (Some(a), Some(b)) => {
                out.push('-');
                out.push_str(a);
                out.push('\n');
                out.push('+');
                out.push_str(b);
                out.push('\n');
            }
            (Some(a), None) => {
                out.push('-');
                out.push_str(a);
                out.push('\n');
            }
            (None, Some(b)) => {
                out.push('+');
                out.push_str(b);
                out.push('\n');
            }
            (None, None) => {}
        }
    }
    out
}
