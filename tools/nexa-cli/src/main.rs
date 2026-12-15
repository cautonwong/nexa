mod craft;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use craft::{CraftSpec, run_craft_pipeline};
use nexa_core::{AppArchetype, ArchetypeRegistry, CatalogueManifest};
use nexa_gpui::{A11yNode, A11yRole, NativeFeelSpec, ThemeColorPalette, UiRect, audit_a11y_tree, audit_focus_not_obscured, audit_native_feel, audit_theme_contrast, verify_png_artifact};
use nexa_theme::ThemeTokens;
use nexa_plugin::{Capability, install_plugin_package, list_installed_plugins, pack_plugin, parse_semver, sha256_bytes_hex, uninstall_plugin_package, verify_plugin_package};
use nexa_workspace::WorkspacePerspective;

fn print_usage() {
    println!(
        "nexa-cli — Nexa Native GPUI Microkernel & Software Factory CLI\n\n\
         USAGE:\n\
         \tnexa-cli new <app-name> --archetype <workbench|dashboard|ai|hardware|enterprise> [--output <dir>]\n\
         \tnexa-cli craft <app-name> [--archetype <id>] [--protocol <id>] [--output <dir>] [--check]\n\
         \tnexa-cli verify --png <path> [--min-width 1280] [--min-height 800]\n\
         \tnexa-cli plugin pack <id> <name> <version> <wasm-path> --output <dir>\n\
         \tnexa-cli plugin verify <pkg-dir>\n\
         \tnexa-cli plugin install <pkg-dir> --registry <dir>\n\
         \tnexa-cli archetypes\n\
         \tnexa-cli --help"
    );
}

fn list_archetypes() {
    let reg = ArchetypeRegistry::with_builtins();
    for desc in reg.list() {
        println!(
            "- {:<18} {} (panels: {})",
            desc.id,
            desc.display_name,
            desc.default_panels.join(", ")
        );
    }
}

fn scaffold_project(app_name: &str, archetype: AppArchetype, out_dir: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(out_dir.join("src"))
        .with_context(|| format!("failed to create directory {}", out_dir.display()))?;

    let cargo_toml = format!(
        r#"[package]
name = "{app_name}"
version = "0.1.0"
edition = "2024"

[features]
default = []
gpui-host = ["nexa-sdk/gpui-host"]
gpui-fast = ["nexa-sdk/gpui-fast"]

[dependencies]
anyhow = "1.0"
nexa-sdk = {{ git = "https://github.com/cautonwong/nexa" }}
"#
    );

    let archetype_variant = match archetype {
        AppArchetype::Workbench => "AppArchetype::Workbench",
        AppArchetype::Dashboard => "AppArchetype::Dashboard",
        AppArchetype::AiWorkspace => "AppArchetype::AiWorkspace",
        AppArchetype::HardwareConsole => "AppArchetype::HardwareConsole",
        AppArchetype::EnterpriseApp => "AppArchetype::EnterpriseApp",
    };

    let main_rs = format!(
        r#"use nexa_sdk::core::AppArchetype;
use nexa_sdk::NexaAppBuilder;

fn main() -> anyhow::Result<()> {{
    let app = NexaAppBuilder::new("com.example.{app_name}", "{app_name}", {archetype_variant})
        .build()?;
    app.run()
}}
"#
    );

    let perspective = WorkspacePerspective::preset_for(archetype);
    let perspective_json = serde_json::to_string_pretty(&perspective)?;

    fs::write(out_dir.join("Cargo.toml"), cargo_toml)?;
    fs::write(out_dir.join("src/main.rs"), main_rs)?;
    fs::write(out_dir.join("workspace.perspective.json"), perspective_json)?;

    println!(
        "Scaffolded `{app_name}` ({}) at {}",
        archetype.as_str(),
        out_dir.display()
    );
    Ok(())
}





fn run_ux_audit_gate(spec: &NativeFeelSpec) -> anyhow::Result<serde_json::Value> {
    let native = audit_native_feel(spec);
    let dark_pal = ThemeColorPalette::from_tokens(&ThemeTokens::default_dark());
    let light_pal = ThemeColorPalette::from_tokens(&ThemeTokens::default_light());
    let dark_contrast = audit_theme_contrast(dark_pal.foreground, dark_pal.background, 4.5);
    let light_contrast = audit_theme_contrast(light_pal.foreground, light_pal.background, 4.5);
    let contrast_pair_ok = nexa_gpui::audit_dark_light_contrast_pair(
        dark_pal.foreground,
        dark_pal.background,
        light_pal.foreground,
        light_pal.background,
    );
    let atlas_guard = nexa_gpui::evaluate_atlas_memory_budget(48, &nexa_gpui::AtlasMemoryBudget::default());
    let clipboard_uri_safe = nexa_gpui::decode_clipboard_uri_list(
        "file:///tmp/safe.pcapng\r\nfile:///tmp/../etc/passwd\r\n"
    ).len() == 1;
    let hitbox_audit = nexa_gpui::audit_window_control_hitboxes(&[
        ("window.close", UiRect { id: "window.close".into(), x: 1240, y: 8, width: 28, height: 24 }),
        ("window.minimize", UiRect { id: "window.minimize".into(), x: 1180, y: 8, width: 28, height: 24 }),
        ("window.maximize", UiRect { id: "window.maximize".into(), x: 1210, y: 8, width: 28, height: 24 }),
    ]);

    let sample_a11y = vec![
        A11yNode {
            id: "cmd-palette".into(),
            role: A11yRole::Button,
            label: "Open Command Palette".into(),
            tab_stop: true,
            disabled: false,
            hidden: false,
            value: None,
            expanded: None,
        },
        A11yNode {
            id: "telemetry-grid".into(),
            role: A11yRole::Table,
            label: "Live Register Table".into(),
            tab_stop: true,
            disabled: false,
            hidden: false,
            value: None,
            expanded: None,
        },
    ];
    let a11y_violations = audit_a11y_tree(&sample_a11y).err().unwrap_or_default();

    let focused = UiRect {
        id: "telemetry-grid".into(),
        x: 240,
        y: 64,
        width: 800,
        height: 480,
    };
    let sticky_toolbar = UiRect {
        id: "top-toolbar".into(),
        x: 0,
        y: 0,
        width: 1280,
        height: 44,
    };
    let focus_check = audit_focus_not_obscured(
        "telemetry-grid",
        &focused,
        &[("top-toolbar", sticky_toolbar)],
    );

    let overall_passed = native.passed
        && dark_contrast.is_ok()
        && light_contrast.is_ok()
        && contrast_pair_ok
        && hitbox_audit.passed
        && atlas_guard != nexa_gpui::AtlasMemoryAction::RebuildCompactAtlas
        && clipboard_uri_safe
        && a11y_violations.is_empty()
        && focus_check.wcag_2_4_12_passed;

    let report = serde_json::json!({
        "app_name": spec.app_name,
        "overall_passed": overall_passed,
        "native_feel": native,
        "dark_theme_wcag_aa": dark_contrast.is_ok(),
        "light_theme_wcag_aa": light_contrast.is_ok(),
        "contrast_pair_passed": contrast_pair_ok,
        "window_control_hitboxes": hitbox_audit,
        "atlas_memory_guard": atlas_guard,
        "clipboard_uri_traversal_blocked": clipboard_uri_safe,
        "a11y_violations": a11y_violations.len(),
        "focus_not_obscured": focus_check,
    });

    if !overall_passed {
        bail!("UX release gate failed (score={}): {}", report["native_feel"]["score"], report);
    }
    Ok(report)
}

fn generate_release_manifest(version: &str, dist_dir: &Path) -> anyhow::Result<serde_json::Value> {
    parse_semver(version).map_err(|e| anyhow::anyhow!("invalid release version `{version}`: {e}"))?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(dist_dir)
        .with_context(|| format!("failed to read dist dir {}", dist_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let is_release_asset = name.ends_with(".tar.gz")
            || name.ends_with(".zip")
            || name.ends_with(".msi")
            || name.ends_with(".dmg")
            || name.ends_with(".AppImage")
            || name.ends_with(".nexadelta");
        if !is_release_asset {
            continue;
        }
        let bytes = fs::read(&path)?;
        let sha256 = sha256_bytes_hex(&bytes);
        let target = if name.contains("linux")
            || name.ends_with("AppDir.tar.gz")
            || name.ends_with(".AppImage")
        {
            "x86_64-unknown-linux-gnu"
        } else if name.contains("darwin") || name.ends_with(".dmg") {
            "aarch64-apple-darwin"
        } else if name.contains("windows") || name.ends_with(".msi") {
            "x86_64-pc-windows-msvc"
        } else {
            "unknown"
        };
        entries.push((name.to_string(), target.to_string(), bytes.len() as u64, sha256));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let sums_txt = entries
        .iter()
        .map(|(name, _, _, sha)| format!("{sha}  {name}"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(dist_dir.join("SHA256SUMS.txt"), format!("{sums_txt}\n"))?;

    let assets: Vec<serde_json::Value> = entries
        .into_iter()
        .map(|(name, target, size_bytes, sha256)| {
            serde_json::json!({
                "file": name,
                "target": target,
                "size_bytes": size_bytes,
                "sha256": sha256,
            })
        })
        .collect();
    let manifest = serde_json::json!({
        "schema": "nexa-release-manifest-v1",
        "version": version,
        "assets_count": assets.len(),
        "assets": assets,
    });
    fs::write(
        dist_dir.join("release-manifest.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;
    Ok(manifest)
}

fn build_mcp_2026_manifest() -> serde_json::Value {
    serde_json::json!({
        "protocol_version": "2026-07-28",
        "platform": "nexa",
        "version": env!("CARGO_PKG_VERSION"),
        "routing_headers": ["Mcp-Method", "Mcp-Name"],
        "tools": [
            {
                "name": "meter/probe_tcp",
                "binary": "nexa-meter-studio",
                "cli_args": ["--probe-tcp", "<host:port>"],
                "scope": "meter:read",
                "destructive": false,
                "ndjson_supported": true
            },
            {
                "name": "binary/entropy_scan",
                "binary": "nexa-binary-inspector",
                "cli_args": ["--entropy", "<file>"],
                "scope": "binary:inspect",
                "destructive": false,
                "ndjson_supported": false
            },
            {
                "name": "binary/diff",
                "binary": "nexa-binary-inspector",
                "cli_args": ["--diff", "<file-a>", "<file-b>"],
                "scope": "binary:inspect",
                "destructive": false,
                "ndjson_supported": false
            },
            {
                "name": "data/online_backup",
                "binary": "nexa-data-studio",
                "cli_args": ["<source.db>", "--backup", "<dest.db>"],
                "scope": "db:backup",
                "destructive": false,
                "ndjson_supported": false
            },
            {
                "name": "mission_control/serve",
                "binary": "nexa-agent-mission-control",
                "cli_args": ["--serve", "127.0.0.1:8787"],
                "scope": "agent:audit",
                "destructive": true,
                "ndjson_supported": false
            }
        ]
    })
}

fn collect_doctor_report() -> serde_json::Value {
    let rustc_ver = std::process::Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unavailable".into());
    let cargo_ver = std::process::Command::new("cargo")
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unavailable".into());
    let wayland = env::var("WAYLAND_DISPLAY").ok();
    let x11 = env::var("DISPLAY").ok();
    let vulkan_icd_dir = Path::new("/usr/share/vulkan/icd.d").exists();
    serde_json::json!({
        "nexa_cli_version": env!("CARGO_PKG_VERSION"),
        "os": env::consts::OS,
        "arch": env::consts::ARCH,
        "rustc": rustc_ver,
        "cargo": cargo_ver,
        "display": {
            "wayland": wayland,
            "x11": x11,
            "headless_mode_recommended": wayland.is_none() && x11.is_none(),
        },
        "gpu": {
            "vulkan_icd_dir_present": vulkan_icd_dir,
        }
    })
}

fn validate_catalogue_file(path: &Path) -> anyhow::Result<serde_json::Value> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read catalogue file {}", path.display()))?;
    let manifest: CatalogueManifest = serde_json::from_str(&raw)
        .with_context(|| format!("invalid catalogue JSON in {}", path.display()))?;
    manifest
        .validate()
        .map_err(|e| anyhow::anyhow!("catalogue validation failed: {e}"))?;
    parse_semver(&manifest.schema_version)
        .map_err(|e| anyhow::anyhow!("invalid schema_version: {e}"))?;
    for entry in &manifest.entries {
        parse_semver(&entry.version)
            .map_err(|e| anyhow::anyhow!("invalid version on `{}`: {e}", entry.id))?;
        let valid_arch = AppArchetype::parse(&entry.archetype).is_some();
        if !valid_arch {
            bail!("unknown archetype `{}` on catalogue entry `{}`", entry.archetype, entry.id);
        }
    }
    Ok(serde_json::json!({
        "valid": true,
        "path": path.display().to_string(),
        "schema_version": manifest.schema_version,
        "entries_count": manifest.entries.len(),
        "entry_ids": manifest.entries.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
    }))
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return Ok(());
    }

    match args[0].as_str() {
        "archetypes" => {
            list_archetypes();
            Ok(())
        }
        "new" => {
            if args.len() < 2 {
                bail!("missing <app-name>. Run `nexa-cli --help` for usage.");
            }
            let app_name = &args[1];
            let mut archetype = AppArchetype::Workbench;
            let mut output = PathBuf::from(app_name);

            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--archetype" => {
                        let raw = args.get(i + 1).context("--archetype requires a value")?;
                        archetype = AppArchetype::parse(raw)
                            .with_context(|| format!("unknown archetype `{raw}`"))?;
                        i += 2;
                    }
                    "--output" => {
                        let raw = args.get(i + 1).context("--output requires a value")?;
                        output = PathBuf::from(raw);
                        i += 2;
                    }
                    other => bail!("unknown flag `{other}`"),
                }
            }
            scaffold_project(app_name, archetype, output)
        }
        "craft" => {
            if args.len() < 2 {
                bail!("missing <app-name>. Usage: nexa-cli craft <app-name> [--archetype <id>] [--protocol <id>] [--output <dir>] [--check]");
            }
            let app_name = &args[1];
            let mut archetype = "hardware-console".to_string();
            let mut protocol = "custom-v1".to_string();
            let mut output = PathBuf::from(app_name);
            let mut run_check = false;

            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--archetype" => {
                        archetype = args.get(i + 1).context("--archetype requires a value")?.clone();
                        i += 2;
                    }
                    "--protocol" => {
                        protocol = args.get(i + 1).context("--protocol requires a value")?.clone();
                        i += 2;
                    }
                    "--output" => {
                        output = PathBuf::from(args.get(i + 1).context("--output requires a value")?);
                        i += 2;
                    }
                    "--check" => {
                        run_check = true;
                        i += 1;
                    }
                    other => bail!("unknown flag `{other}`"),
                }
            }

            let spec = CraftSpec::new(app_name, archetype, protocol);
            let report = run_craft_pipeline(&spec, &output, run_check)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        "verify" => {
            let mut png_path: Option<PathBuf> = None;
            let mut min_w = 1280u32;
            let mut min_h = 800u32;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--png" => {
                        png_path = Some(PathBuf::from(args.get(i + 1).context("--png requires a path")?));
                        i += 2;
                    }
                    "--min-width" => {
                        min_w = args.get(i + 1).context("--min-width requires a value")?.parse()?;
                        i += 2;
                    }
                    "--min-height" => {
                        min_h = args.get(i + 1).context("--min-height requires a value")?.parse()?;
                        i += 2;
                    }
                    other => bail!("unknown flag `{other}`"),
                }
            }
            let path = png_path.context("--png <path> is required")?;
            let info = verify_png_artifact(&path, min_w, min_h)?;
            println!("{}", serde_json::to_string_pretty(&info)?);
            Ok(())
        }
        "plugin" => {
            let sub = args.get(1).context("missing plugin subcommand (pack|verify|install|list|uninstall)")?;
            match sub.as_str() {
                "pack" => {
                    if args.len() < 8 {
                        bail!("usage: nexa-cli plugin pack <id> <name> <version> <wasm-path> --output <dir>");
                    }
                    let manifest = pack_plugin(
                        &args[2],
                        &args[3],
                        &args[4],
                        &args[5],
                        vec![Capability::DockPanelMount],
                        &args[7],
                    )?;
                    println!("{}", serde_json::to_string_pretty(&manifest)?);
                    Ok(())
                }
                "verify" => {
                    let pkg = args.get(2).context("missing <pkg-dir>")?;
                    let manifest = verify_plugin_package(pkg)?;
                    println!("{}", serde_json::to_string_pretty(&manifest)?);
                    Ok(())
                }
                "install" => {
                    let pkg = args.get(2).context("missing <pkg-dir>")?;
                    let reg = args.get(4).context("usage: nexa-cli plugin install <pkg-dir> --registry <dir>")?;
                    let dest = install_plugin_package(pkg, reg)?;
                    println!("Installed plugin to {}", dest.display());
                    Ok(())
                }
                "list" => {
                    let reg = args.get(3).context("usage: nexa-cli plugin list --registry <dir>")?;
                    let plugins = list_installed_plugins(reg)?;
                    println!("{}", serde_json::to_string_pretty(&plugins)?);
                    Ok(())
                }
                "uninstall" => {
                    let id = args.get(2).context("missing <plugin-id>")?;
                    let reg = args.get(4).context("usage: nexa-cli plugin uninstall <plugin-id> --registry <dir>")?;
                    let removed = uninstall_plugin_package(id, reg)?;
                    println!("{}", serde_json::to_string_pretty(&removed)?);
                    Ok(())
                }
                other => bail!("unknown plugin subcommand `{other}`"),
            }
        }
        "release-manifest" => {
            let ver = args.get(1).context("usage: nexa-cli release-manifest <version> <dist-dir>")?;
            let dir = PathBuf::from(args.get(2).context("usage: nexa-cli release-manifest <version> <dist-dir>")?);
            let manifest = generate_release_manifest(ver, &dir)?;
            println!("{}", serde_json::to_string_pretty(&manifest)?);
            Ok(())
        }
        "mcp-manifest" => {
            println!("{}", serde_json::to_string_pretty(&build_mcp_2026_manifest())?);
            Ok(())
        }
        "check-update" => {
            let mut manifest_path: Option<String> = None;
            let mut current_ver = "0.1.3".to_string();
            let mut target_triple = if cfg!(target_os = "windows") {
                "x86_64-pc-windows-msvc".to_string()
            } else if cfg!(target_os = "macos") {
                "aarch64-apple-darwin".to_string()
            } else {
                "x86_64-unknown-linux-gnu".to_string()
            };
            let mut app_slug = "NexaMeterStudio".to_string();
            let mut k = 1usize;
            while k < args.len() {
                match args[k].as_str() {
                    "--manifest" => {
                        manifest_path = args.get(k + 1).cloned();
                        k += 2;
                    }
                    "--current" => {
                        if let Some(v) = args.get(k + 1) { current_ver = v.clone(); }
                        k += 2;
                    }
                    "--target" => {
                        if let Some(v) = args.get(k + 1) { target_triple = v.clone(); }
                        k += 2;
                    }
                    "--app" => {
                        if let Some(v) = args.get(k + 1) { app_slug = v.clone(); }
                        k += 2;
                    }
                    _ => k += 1,
                }
            }
            let path = manifest_path.ok_or_else(|| anyhow::anyhow!("check-update requires --manifest <release-manifest.json>"))?;
            let raw = std::fs::read_to_string(&path)?;
            let client = nexa_os::ReleaseManifestClient::from_json(&raw)?;
            let plan = client.plan_upgrade(&current_ver, &target_triple, &app_slug);
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                "current_version": current_ver,
                "target": target_triple,
                "app": app_slug,
                "update_available": plan.is_some(),
                "plan": plan,
            }))?);
            Ok(())
        }
        "ux-audit" => {
            let spec = if let Some(pos) = args.iter().position(|a| a == "--spec") {
                let path = args.get(pos + 1).context("usage: nexa-cli ux-audit [--spec <spec.json>]")?;
                let raw = fs::read_to_string(path)?;
                serde_json::from_str::<NativeFeelSpec>(&raw)?
            } else {
                NativeFeelSpec {
                    app_name: "nexa-desktop-shell".into(),
                    pointer_cursor_on_rows: false,
                    page_fade_transition_ms: 0,
                    blocking_modal_for_status: false,
                    respects_system_accent: true,
                    tabular_nums_in_data_grids: true,
                    cold_start_ms: 68,
                    idle_rss_mb: 88,
                    input_to_paint_p75_ms: 16,
                }
            };
            let report = run_ux_audit_gate(&spec)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        "doctor" => {
            println!("{}", serde_json::to_string_pretty(&collect_doctor_report())?);
            Ok(())
        }
        "catalogue" => {
            let sub = args.get(1).context("missing catalogue subcommand (validate)")?;
            match sub.as_str() {
                "validate" => {
                    let path = PathBuf::from(args.get(2).context("usage: nexa-cli catalogue validate <path.json>")?);
                    let report = validate_catalogue_file(&path)?;
                    println!("{}", serde_json::to_string_pretty(&report)?);
                    Ok(())
                }
                other => bail!("unknown catalogue subcommand `{other}`"),
            }
        }
        "keygen-ed25519" => {
            let out_dir = PathBuf::from(args.get(1).context("usage: nexa-cli keygen-ed25519 <out_dir>")?);
            fs::create_dir_all(&out_dir)?;
            let km = nexa_os::Ed25519KeyMaterial::generate()?;
            let priv_path = out_dir.join("nexa-release.pkcs8");
            let pub_path = out_dir.join("nexa-release.pub.hex");
            #[cfg(unix)]
            {
                use std::io::Write;
                use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
                let mut f = fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&priv_path)?;
                f.write_all(&km.pkcs8_der)?;
                fs::set_permissions(&priv_path, fs::Permissions::from_mode(0o600))?;
            }
            #[cfg(not(unix))]
            {
                fs::write(&priv_path, &km.pkcs8_der)?;
            }
            fs::write(&pub_path, km.public_key_hex())?;
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                "key_id": km.key_id,
                "public_key_hex": km.public_key_hex(),
                "private_key_path": priv_path.display().to_string(),
                "public_key_path": pub_path.display().to_string(),
            }))?);
            Ok(())
        }
        "sign-file" => {
            let priv_path = PathBuf::from(args.get(1).context("usage: nexa-cli sign-file <priv.pkcs8> <file> <out.sig.json>")?);
            let file_path = PathBuf::from(args.get(2).context("usage: nexa-cli sign-file <priv.pkcs8> <file> <out.sig.json>")?);
            let out_path = PathBuf::from(args.get(3).context("usage: nexa-cli sign-file <priv.pkcs8> <file> <out.sig.json>")?);
            let km = nexa_os::Ed25519KeyMaterial::from_pkcs8(&fs::read(&priv_path)?)?;
            let payload = fs::read(&file_path)?;
            let env = km.sign_artifact(&payload)?;
            fs::write(&out_path, serde_json::to_string_pretty(&env)?)?;
            println!("{}", serde_json::to_string_pretty(&env)?);
            Ok(())
        }
        "verify-sig" => {
            let pub_arg = args.get(1).context("usage: nexa-cli verify-sig <pub_hex_or_file> <file> <sig.json>")?;
            let file_path = PathBuf::from(args.get(2).context("usage: nexa-cli verify-sig <pub_hex_or_file> <file> <sig.json>")?);
            let sig_path = PathBuf::from(args.get(3).context("usage: nexa-cli verify-sig <pub_hex_or_file> <file> <sig.json>")?);
            let pub_hex = if Path::new(pub_arg).exists() {
                fs::read_to_string(pub_arg)?.trim().to_string()
            } else {
                pub_arg.clone()
            };
            let payload = fs::read(&file_path)?;
            let env: nexa_os::SignedArtifactEnvelope = serde_json::from_str(&fs::read_to_string(&sig_path)?)?;
            nexa_os::verify_artifact_envelope(&pub_hex, &payload, &env)?;
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                "verified": true,
                "algorithm": env.algorithm,
                "key_id": env.key_id,
                "payload_sha256": env.payload_sha256,
            }))?);
            Ok(())
        }
        "vault-backup" => {
            let db_path = PathBuf::from(args.get(1).context("usage: nexa-cli vault-backup <db.sqlite> <out.nxvt> <passphrase> [manifest.json]")?);
            let out_path = PathBuf::from(args.get(2).context("usage: nexa-cli vault-backup <db.sqlite> <out.nxvt> <passphrase> [manifest.json]")?);
            let passphrase = args.get(3).context("usage: nexa-cli vault-backup <db.sqlite> <out.nxvt> <passphrase> [manifest.json]")?;
            let manifest = args.get(4).map(PathBuf::from);
            let rep = nexa_storage::create_encrypted_sqlite_snapshot(&db_path, &out_path, passphrase, manifest.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
            Ok(())
        }
        "vault-restore" => {
            let vault_path = PathBuf::from(args.get(1).context("usage: nexa-cli vault-restore <in.nxvt> <out.sqlite> <passphrase>")?);
            let out_db = PathBuf::from(args.get(2).context("usage: nexa-cli vault-restore <in.nxvt> <out.sqlite> <passphrase>")?);
            let passphrase = args.get(3).context("usage: nexa-cli vault-restore <in.nxvt> <out.sqlite> <passphrase>")?;
            let rep = nexa_storage::restore_encrypted_sqlite_snapshot(&vault_path, &out_db, passphrase)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
            Ok(())
        }
        "delta-gen" => {
            let old_path = PathBuf::from(args.get(1).context("usage: nexa-cli delta-gen <old_bin> <new_bin> <out.nexadelta>")?);
            let new_path = PathBuf::from(args.get(2).context("usage: nexa-cli delta-gen <old_bin> <new_bin> <out.nexadelta>")?);
            let out_path = PathBuf::from(args.get(3).context("usage: nexa-cli delta-gen <old_bin> <new_bin> <out.nexadelta>")?);
            let old_bytes = fs::read(&old_path)?;
            let new_bytes = fs::read(&new_path)?;
            match nexa_os::plan_release_artifact(&old_bytes, &new_bytes) {
                nexa_os::ReleaseArtifactPlan::Delta { patch, wire_bytes, ratio } => {
                    let json = serde_json::to_vec(&patch)?;
                    fs::write(&out_path, &json)?;
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                        "mode": "Delta",
                        "ratio": ratio,
                        "wire_bytes": wire_bytes,
                        "patch_json_bytes": json.len(),
                        "target_bytes": new_bytes.len(),
                        "out_path": out_path.display().to_string(),
                        "target_sha256": patch.target_sha256,
                    }))?);
                }
                nexa_os::ReleaseArtifactPlan::FullFallback { target_bytes, target_sha256, rejected_delta_ratio } => {
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                        "mode": "FullFallback",
                        "rejected_delta_ratio": rejected_delta_ratio,
                        "target_bytes": target_bytes,
                        "target_sha256": target_sha256,
                    }))?);
                }
            }
            Ok(())
        }
        "delta-apply" => {
            let old_path = PathBuf::from(args.get(1).context("usage: nexa-cli delta-apply <old_bin> <patch.nexadelta> <out_bin>")?);
            let patch_path = PathBuf::from(args.get(2).context("usage: nexa-cli delta-apply <old_bin> <patch.nexadelta> <out_bin>")?);
            let out_path = PathBuf::from(args.get(3).context("usage: nexa-cli delta-apply <old_bin> <patch.nexadelta> <out_bin>")?);
            let old_bytes = fs::read(&old_path)?;
            let patch: nexa_os::NexaDeltaPatch = serde_json::from_slice(&fs::read(&patch_path)?)?;
            let rebuilt = nexa_os::apply_delta_verified(&old_bytes, &patch)?;
            fs::write(&out_path, &rebuilt)?;
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                "applied": true,
                "out_path": out_path.display().to_string(),
                "bytes": rebuilt.len(),
                "verified_sha256": patch.target_sha256,
            }))?);
            Ok(())
        }
        other => bail!("unknown subcommand `{other}`. Run `nexa-cli --help`."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffolds_all_five_archetypes_with_valid_perspectives() {
        let base = std::env::temp_dir().join("nexa-cli-e2e-test");
        let _ = fs::remove_dir_all(&base);
        for archetype in [
            AppArchetype::Workbench,
            AppArchetype::Dashboard,
            AppArchetype::AiWorkspace,
            AppArchetype::HardwareConsole,
            AppArchetype::EnterpriseApp,
        ] {
            let name = format!("demo-{}", archetype.as_str());
            let dir = base.join(&name);
            scaffold_project(&name, archetype, dir.clone()).unwrap();
            assert!(dir.join("Cargo.toml").exists());
            assert!(dir.join("src/main.rs").exists());
            let raw = fs::read_to_string(dir.join("workspace.perspective.json")).unwrap();
            let perspective: WorkspacePerspective = serde_json::from_str(&raw).unwrap();
            assert_eq!(perspective.archetype, archetype);
            perspective.validate().unwrap();
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn doctor_and_catalogue_validator_verify_real_manifest_and_reject_bad_archetype() {
        let report = collect_doctor_report();
        assert_eq!(report["os"], env::consts::OS);
        assert!(report["nexa_cli_version"].as_str().is_some());

        let base = std::env::temp_dir().join("nexa-cli-catalogue-test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let good_path = base.join("good.json");
        fs::write(
            &good_path,
            r#"{"schema_version":"4.0.0","entries":[{"id":"demo-app","kind":"app","title":"Demo","version":"4.0.0","archetype":"workbench","protocols":["elf64"],"requires_mcp_consent":false}]}"#,
        )
        .unwrap();
        let ok_res = validate_catalogue_file(&good_path).unwrap();
        assert_eq!(ok_res["valid"], true);
        assert_eq!(ok_res["entries_count"], 1);

        let bad_path = base.join("bad.json");
        fs::write(
            &bad_path,
            r#"{"schema_version":"4.0.0","entries":[{"id":"bad-app","kind":"app","title":"Bad","version":"4.0.0","archetype":"nonexistent","protocols":[],"requires_mcp_consent":false}]}"#,
        )
        .unwrap();
        assert!(validate_catalogue_file(&bad_path).is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn emits_valid_mcp_2026_07_28_flagship_tool_manifest() {
        let m = build_mcp_2026_manifest();
        assert_eq!(m["protocol_version"], "2026-07-28");
        let tools = m["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 5);
        assert!(tools.iter().all(|t| t["scope"].as_str().is_some()));
    }

    #[test]
    fn generates_sha256sums_and_release_manifest_for_cross_platform_archives() {
        let dir = std::env::temp_dir().join("nexa-cli-release-manifest-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("nexa-v7.0.0-x86_64-unknown-linux-gnu.tar.gz"), b"linux-tarball").unwrap();
        fs::write(dir.join("nexa-v7.0.0-x86_64-pc-windows-msvc.zip"), b"windows-zip").unwrap();
        fs::write(dir.join("nexa-v7.0.0-aarch64-apple-darwin.tar.gz"), b"macos-tarball").unwrap();
        fs::write(dir.join("NexaMeterStudio-7.0.0-x86_64.msi"), b"windows-msi").unwrap();
        fs::write(dir.join("NexaMeterStudio-7.0.0-aarch64.dmg"), b"macos-dmg").unwrap();
        fs::write(dir.join("NexaMeterStudio-7.0.0-x86_64-AppDir.tar.gz"), b"linux-appdir").unwrap();
        fs::write(dir.join("NexaMeterStudio-7.0.0-x86_64.wixpdb"), b"wix-debug-symbols").unwrap();

        let m = generate_release_manifest("7.0.0", &dir).unwrap();
        assert_eq!(m["version"], "7.0.0");
        assert_eq!(m["assets_count"], 6);
        let assets = m["assets"].as_array().unwrap();
        assert!(assets.iter().all(|a| a["target"] != "unknown"));
        let sums = fs::read_to_string(dir.join("SHA256SUMS.txt")).unwrap();
        assert!(sums.contains("x86_64-unknown-linux-gnu.tar.gz"));
        assert!(sums.contains("NexaMeterStudio-7.0.0-x86_64.msi"));
        assert!(sums.contains("NexaMeterStudio-7.0.0-aarch64.dmg"));
        assert!(!sums.contains(".wixpdb"));
        assert!(dir.join("release-manifest.json").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ux_audit_gate_passes_native_gpui_spec_and_blocks_sluggish_spec() {
        let good = NativeFeelSpec {
            app_name: "nexa-flagship".into(),
            pointer_cursor_on_rows: false,
            page_fade_transition_ms: 0,
            blocking_modal_for_status: false,
            respects_system_accent: true,
            tabular_nums_in_data_grids: true,
            cold_start_ms: 60,
            idle_rss_mb: 88,
            input_to_paint_p75_ms: 16,
        };
        let report = run_ux_audit_gate(&good).unwrap();
        assert_eq!(report["overall_passed"], true);
        assert_eq!(report["native_feel"]["score"], 100);
        assert_eq!(report["dark_theme_wcag_aa"], true);
        assert_eq!(report["focus_not_obscured"]["wcag_2_4_12_passed"], true);

        let mut bad = good.clone();
        bad.cold_start_ms = 850;
        bad.blocking_modal_for_status = true;
        assert!(run_ux_audit_gate(&bad).is_err());
    }
}