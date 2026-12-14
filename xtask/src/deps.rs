use std::fs;
use std::path::Path;

const ALLOWED_INTERNAL: &[(&str, &[&str])] = &[
    ("nexa-core", &[]),
    ("nexa-command", &[]),
    ("nexa-theme", &[]),
    ("nexa-settings", &[]),
    ("nexa-mcp", &[]),
    ("nexa-os", &[]),
    ("nexa-runtime", &[]),
    ("nexa-storage", &[]),
    ("nexa-workspace", &["nexa-core"]),
    ("nexa-view-model", &["nexa-core"]),
    ("nexa-plugin", &["nexa-workspace"]),
    (
        "nexa-gpui",
        &["nexa-command", "nexa-core", "nexa-theme", "nexa-view-model", "nexa-workspace"],
    ),
    (
        "nexa-sdk",
        &[
            "nexa-command",
            "nexa-core",
            "nexa-gpui",
            "nexa-mcp",
            "nexa-os",
            "nexa-plugin",
            "nexa-runtime",
            "nexa-settings",
            "nexa-storage",
            "nexa-theme",
            "nexa-view-model",
            "nexa-workspace",
        ],
    ),
    (
        "nexa-cli",
        &[
            "nexa-core",
            "nexa-gpui",
            "nexa-os",
            "nexa-plugin",
            "nexa-theme",
            "nexa-workspace",
        ],
    ),
    ("nexa-meter-studio", &["nexa-sdk"]),
    ("nexa-binary-inspector", &["nexa-sdk"]),
    ("nexa-data-studio", &["nexa-sdk"]),
    ("nexa-agent-mission-control", &["nexa-sdk"]),
    ("nexa-mail", &["nexa-sdk"]),
];

fn parse_dependencies(toml_text: &str) -> Vec<String> {
    let mut deps = Vec::new();
    let mut in_deps = false;
    for raw in toml_text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_deps = line == "[dependencies]";
            continue;
        }
        if in_deps {
            if let Some((key, _)) = line.split_once('=') {
                let k = key.trim().split('.').next().unwrap_or("").trim();
                if !k.is_empty() {
                    deps.push(k.to_string());
                }
            }
        }
    }
    deps
}

pub fn check(root: &Path) -> Result<(), String> {
    let mut problems = Vec::new();
    for (pkg, allowed) in ALLOWED_INTERNAL {
        let candidates = [
            root.join("crates").join(pkg).join("Cargo.toml"),
            root.join("apps").join(pkg).join("Cargo.toml"),
            root.join("tools").join(pkg).join("Cargo.toml"),
        ];
        let Some(manifest) = candidates.into_iter().find(|p| p.is_file()) else {
            problems.push(format!("missing Cargo.toml for registered package `{pkg}`"));
            continue;
        };
        let text = fs::read_to_string(&manifest)
            .map_err(|e| format!("{}: {e}", manifest.display()))?;
        let deps = parse_dependencies(&text);
        for dep in deps {
            if dep.starts_with("nexa-") && !allowed.contains(&dep.as_str()) {
                problems.push(format!(
                    "{}: forbidden internal dependency `{dep}` (allowed: {:?})",
                    manifest.display(),
                    allowed
                ));
            }
            if (dep == "gpui-kit" || dep == "gpui") && *pkg != "nexa-gpui" {
                problems.push(format!(
                    "{}: `{dep}` may only be depended on by `nexa-gpui`",
                    manifest.display()
                ));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}
