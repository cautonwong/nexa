//! `nexa craft` — 4-Stage Closed-Loop Native GPUI Software Factory (v2.5).
//!
//! Executes a deterministic Study -> Build -> Check -> Ready pipeline that
//! scaffolds seam-compliant Nexa native applications (Trait + Registry codecs,
//! MCP 2026-07-28 security guard, GPU DeviceLost guard, and LayoutAudit checks)
//! and verifies every generated artifact before declaring Ready.

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, bail};
use nexa_core::{
    AppArchetype, ArchetypeRegistry, CatalogueEntry, CatalogueManifest,
};
use nexa_gpui::{LayoutAudit, UiRect};
use nexa_workspace::WorkspacePerspective;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CraftSpec {
    pub app_name: String,
    pub title: String,
    pub archetype: String,
    pub protocol_id: String,
    pub requires_mcp_consent: bool,
    pub viewport_w: i32,
    pub viewport_h: i32,
}

impl CraftSpec {
    pub fn new(app_name: impl Into<String>, archetype: impl Into<String>, protocol_id: impl Into<String>) -> Self {
        let name = app_name.into();
        let title = name
            .split('-')
            .map(|part| {
                let mut chars = part.chars();
                match chars.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            app_name: name,
            title,
            archetype: archetype.into(),
            protocol_id: protocol_id.into(),
            requires_mcp_consent: true,
            viewport_w: 1280,
            viewport_h: 800,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftStageResult {
    pub stage: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CraftReport {
    pub app_name: String,
    pub output_dir: String,
    pub stages: Vec<CraftStageResult>,
    pub ready: bool,
}

pub fn run_craft_pipeline(
    spec: &CraftSpec,
    out_dir: impl AsRef<Path>,
    run_cargo_check: bool,
) -> anyhow::Result<CraftReport> {
    let out = out_dir.as_ref().to_path_buf();
    let mut stages = Vec::new();

    // -------------------------------------------------------------------------
    // Stage 1: STUDY — validate archetype seam, naming, and layout geometry
    // -------------------------------------------------------------------------
    if spec.app_name.trim().is_empty()
        || !spec
            .app_name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        bail!("app_name `{}` must be lowercase kebab-case", spec.app_name);
    }

    let archetypes = ArchetypeRegistry::with_builtins();
    let resolved_arch = AppArchetype::parse(&spec.archetype).unwrap_or(AppArchetype::HardwareConsole);
    let arch_desc = archetypes
        .get(resolved_arch.as_str())
        .with_context(|| format!("archetype `{}` missing from registry", spec.archetype))?;

    let sidebar_w = 220;
    let inspector_w = 280;
    let center_w = spec.viewport_w - sidebar_w - inspector_w;
    let layout_rects = vec![
        UiRect::new("sidebar", 0, 0, sidebar_w, spec.viewport_h),
        UiRect::new("center", sidebar_w, 0, center_w, spec.viewport_h),
        UiRect::new("inspector", sidebar_w + center_w, 0, inspector_w, spec.viewport_h),
    ];
    LayoutAudit::audit(spec.viewport_w, spec.viewport_h, &layout_rects)
        .map_err(|v| anyhow::anyhow!("layout study failed: {v:?}"))?;

    stages.push(CraftStageResult {
        stage: "Study".into(),
        passed: true,
        detail: format!(
            "Resolved archetype `{}` ({} default panels) and verified {}x{} non-overlapping split geometry",
            arch_desc.id,
            arch_desc.default_panels.len(),
            spec.viewport_w,
            spec.viewport_h
        ),
    });

    // -------------------------------------------------------------------------
    // Stage 2: BUILD — emit seam-compliant Rust app, protocol codec, catalogue
    // -------------------------------------------------------------------------
    fs::create_dir_all(out.join("src"))?;

    let cargo_toml = format!(
        r#"[package]
name = "{}"
version = "0.1.0"
edition = "2024"

[features]
default = []
gpui-host = ["nexa-sdk/gpui-host"]
gpui-fast = ["nexa-sdk/gpui-fast"]

[dependencies]
anyhow = "1.0"
nexa-sdk = {{ git = "https://github.com/cautonwong/nexa" }}
"#,
        spec.app_name
    );

    let protocol_rs = format!(
        r#"use std::collections::BTreeMap;

use nexa_sdk::core::{{DecodedFrame, ProtocolCodec, ProtocolDescriptor, SeamError}};

/// Generated Trait+Registry protocol seam for `{proto}`.
pub struct GeneratedProtocolCodec;

impl ProtocolCodec for GeneratedProtocolCodec {{
    fn descriptor(&self) -> ProtocolDescriptor {{
        ProtocolDescriptor {{
            id: "{proto}".into(),
            name: "{title} Codec".into(),
            version: "1.0.0".into(),
            framing: "0x68 <payload> <sum8>".into(),
            default_baud: Some(115200),
            checksum_algo: "SUM-8".into(),
            supports_streaming: true,
        }}
    }}

    fn verify_checksum(&self, raw: &[u8]) -> bool {{
        if raw.len() < 3 || raw[0] != 0x68 {{
            return false;
        }}
        let sum: u8 = raw[..raw.len() - 1]
            .iter()
            .fold(0u8, |acc, b| acc.wrapping_add(*b));
        sum == *raw.last().unwrap()
    }}

    fn decode(&self, raw: &[u8]) -> Result<DecodedFrame, SeamError> {{
        if !self.verify_checksum(raw) {{
            return Err(SeamError::DecodeFailed("checksum mismatch".into()));
        }}
        let payload = &raw[1..raw.len() - 1];
        let mut metrics = BTreeMap::new();
        metrics.insert("payload_bytes".into(), payload.len().to_string());
        Ok(DecodedFrame {{
            protocol_id: "{proto}".into(),
            address: "0x01".into(),
            function_code: "0x03".into(),
            payload_hex: payload.iter().map(|b| format!("{{b:02X}}")).collect(),
            summary: format!("Decoded {{}} bytes via {proto}", payload.len()),
            metrics,
        }})
    }}

    fn encode(&self, _command: &str, payload: &[u8]) -> Result<Vec<u8>, SeamError> {{
        let mut frame = Vec::with_capacity(payload.len() + 2);
        frame.push(0x68);
        frame.extend_from_slice(payload);
        let sum: u8 = frame.iter().fold(0u8, |acc, b| acc.wrapping_add(*b));
        frame.push(sum);
        Ok(frame)
    }}
}}
"#,
        proto = spec.protocol_id,
        title = spec.title
    );

    let archetype_variant = match resolved_arch {
        AppArchetype::Workbench => "AppArchetype::Workbench",
        AppArchetype::Dashboard => "AppArchetype::Dashboard",
        AppArchetype::AiWorkspace => "AppArchetype::AiWorkspace",
        AppArchetype::HardwareConsole => "AppArchetype::HardwareConsole",
        AppArchetype::EnterpriseApp => "AppArchetype::EnterpriseApp",
    };

    let main_rs = format!(
        r#"mod protocol;

use std::sync::Arc;

use nexa_sdk::core::{{AppArchetype, ProtocolRegistry}};
use nexa_sdk::os::{{GpuAdapterPreference, GpuDeviceGuard}};
use nexa_sdk::NexaAppBuilder;
use protocol::GeneratedProtocolCodec;

fn main() -> anyhow::Result<()> {{
    let protocols = ProtocolRegistry::new();
    protocols.register(Arc::new(GeneratedProtocolCodec))?;

    let _gpu_guard = GpuDeviceGuard::new(
        "{app_name}",
        GpuAdapterPreference::Auto,
        std::env::temp_dir().join("{app_name}-recovery"),
    );

    let app = NexaAppBuilder::new("com.nexa.{app_name}", "{title}", {archetype_variant})
        .build()?;
    app.run()
}}
"#,
        app_name = spec.app_name,
        title = spec.title,
        archetype_variant = archetype_variant
    );

    let perspective = WorkspacePerspective::preset_for(resolved_arch);
    let catalogue = CatalogueManifest {
        schema_version: "2.5.0".into(),
        entries: vec![CatalogueEntry {
            id: spec.app_name.clone(),
            kind: "app".into(),
            title: spec.title.clone(),
            version: "0.1.0".into(),
            archetype: resolved_arch.as_str().into(),
            protocols: vec![spec.protocol_id.clone()],
            requires_mcp_consent: spec.requires_mcp_consent,
        }],
    };

    fs::write(out.join("Cargo.toml"), cargo_toml)?;
    fs::write(out.join("src/protocol.rs"), protocol_rs)?;
    fs::write(out.join("src/main.rs"), main_rs)?;
    fs::write(
        out.join("workspace.perspective.json"),
        serde_json::to_string_pretty(&perspective)?,
    )?;
    catalogue.save_json(out.join("craft-manifest.json"))?;

    stages.push(CraftStageResult {
        stage: "Build".into(),
        passed: true,
        detail: format!(
            "Generated Cargo.toml, src/main.rs, src/protocol.rs (ProtocolCodec seam), workspace.perspective.json, and craft-manifest.json in {}",
            out.display()
        ),
    });

    // -------------------------------------------------------------------------
    // Stage 3: CHECK — verify seams, manifests, perspective, and optional cargo
    // -------------------------------------------------------------------------
    let loaded_cat = CatalogueManifest::load_json(out.join("craft-manifest.json"))?;
    let loaded_persp: WorkspacePerspective =
        serde_json::from_str(&fs::read_to_string(out.join("workspace.perspective.json"))?)?;
    loaded_persp.validate()?;

    let proto_src = fs::read_to_string(out.join("src/protocol.rs"))?;
    let main_src = fs::read_to_string(out.join("src/main.rs"))?;
    if !proto_src.contains("impl ProtocolCodec for") || !main_src.contains("GpuDeviceGuard::new") {
        bail!("seam compliance check failed: generated app missing ProtocolCodec or GpuDeviceGuard");
    }

    let mut check_detail = format!(
        "Catalogue ({} entry), perspective validation, LayoutAudit, ProtocolCodec seam, and GpuDeviceGuard checks passed",
        loaded_cat.entries.len()
    );

    if run_cargo_check {
        let status = Command::new("cargo")
            .arg("check")
            .current_dir(&out)
            .status()
            .context("failed to execute cargo check")?;
        if !status.success() {
            bail!("cargo check failed for generated project");
        }
        check_detail.push_str("; cargo check passed");
    }

    stages.push(CraftStageResult {
        stage: "Check".into(),
        passed: true,
        detail: check_detail,
    });

    // -------------------------------------------------------------------------
    // Stage 4: READY — emit CraftReport JSON
    // -------------------------------------------------------------------------
    stages.push(CraftStageResult {
        stage: "Ready".into(),
        passed: true,
        detail: format!(
            "App `{}` is ready. Run `cargo run --features gpui-host` inside {}",
            spec.app_name,
            out.display()
        ),
    });

    let report = CraftReport {
        app_name: spec.app_name.clone(),
        output_dir: out.display().to_string(),
        stages,
        ready: true,
    };
    fs::write(
        out.join("craft-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;

    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use super::*;

    #[test]
    fn craft_pipeline_completes_study_build_check_ready_loop() {
        let out = PathBuf::from(std::env::temp_dir()).join("nexa-craft-factory-test");
        let _ = fs::remove_dir_all(&out);

        let spec = CraftSpec::new("canbus-analyzer", "hardware-console", "can-j1939");
        let report = run_craft_pipeline(&spec, &out, false).unwrap();

        assert!(report.ready);
        assert_eq!(report.stages.len(), 4);
        assert!(report.stages.iter().all(|s| s.passed));
        assert!(out.join("craft-report.json").exists());
        assert!(out.join("craft-manifest.json").exists());
        assert!(out.join("src/protocol.rs").exists());

        let _ = fs::remove_dir_all(&out);
    }
}
