use std::env;
use std::fs;
use std::path::PathBuf;

use anyhow::{bail, Context};
use nexa_core::AppArchetype;
use nexa_workspace::WorkspacePerspective;

fn print_usage() {
    println!(
        "nexa-cli — Scaffold PC desktop apps built on Nexa (GPUI + GPUI Kit)\n\n\
         USAGE:\n\
         \tnexa-cli new <app-name> --archetype <workbench|dashboard|ai|hardware|enterprise> [--output <dir>]\n\
         \tnexa-cli archetypes\n\
         \tnexa-cli --help"
    );
}

fn list_archetypes() {
    for a in [
        AppArchetype::Workbench,
        AppArchetype::Dashboard,
        AppArchetype::AiWorkspace,
        AppArchetype::HardwareConsole,
        AppArchetype::EnterpriseApp,
    ] {
        let p = WorkspacePerspective::preset_for(a);
        println!("- {:<18} (default perspective: {})", a.as_str(), p.name);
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
