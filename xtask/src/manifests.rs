use std::fs;
use std::path::Path;

pub fn check(root: &Path) -> Result<(), String> {
    let mut problems = Vec::new();

    let deny_path = root.join("deny.toml");
    match fs::read_to_string(&deny_path) {
        Ok(text) => {
            if !text.contains("GPL-3.0") || !text.contains(r#"wildcards = "deny""#) {
                problems.push("deny.toml must deny GPL-3.0 and wildcard dependencies".into());
            }
        }
        Err(e) => problems.push(format!("missing deny.toml: {e}")),
    }

    let root_toml = fs::read_to_string(root.join("Cargo.toml"))
        .map_err(|e| format!("Cargo.toml: {e}"))?;
    if !root_toml.contains(r#"edition = "2024""#) {
        problems.push(r#"root Cargo.toml must declare edition = "2024""#.into());
    }
    if !root_toml.contains(r#""xtask""#) {
        problems.push(r#"root Cargo.toml must include "xtask" in workspace members"#.into());
    }

    let catalogue_path = root.join("catalogue").join("nexa-apps.json");
    if !catalogue_path.is_file() {
        problems.push("missing catalogue/nexa-apps.json".into());
    }

    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}
