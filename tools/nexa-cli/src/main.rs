mod craft;

use std::env;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, bail};
use craft::{CraftSpec, run_craft_pipeline};
use nexa_core::{AppArchetype, ArchetypeRegistry};
use nexa_gpui::verify_png_artifact;
use nexa_plugin::{Capability, install_plugin_package, list_installed_plugins, pack_plugin, uninstall_plugin_package, verify_plugin_package};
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
}
