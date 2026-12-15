use std::collections::HashSet;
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
    ("nexa-plugin", &["nexa-core", "nexa-workspace"]),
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
    // Tier-2 embeddable feature crates: may depend ONLY on Tier-3 `crates/*`, NEVER on sibling features or `apps/*`.
    ("nexa-feature-mail-view", &["nexa-view-model"]),
    (
        "nexa-cli",
        &[
            "nexa-core",
            "nexa-gpui",
            "nexa-os",
            "nexa-plugin",
            "nexa-storage",
            "nexa-theme",
            "nexa-workspace",
        ],
    ),
    ("nexa-meter-studio", &["nexa-sdk"]),
    ("nexa-binary-inspector", &["nexa-sdk"]),
    ("nexa-data-studio", &["nexa-sdk"]),
    ("nexa-how-why", &["nexa-sdk"]),
    ("nexa-desk", &["nexa-sdk"]),
    ("nexa-agent-mission-control", &["nexa-sdk"]),
    ("nexa-mail", &["nexa-sdk", "nexa-feature-mail-view"]),
];

fn is_dependency_section(header: &str) -> bool {
    let inner = header.trim_start_matches('[').trim_end_matches(']').trim();
    matches!(inner, "dependencies" | "dev-dependencies" | "build-dependencies")
        || (inner.starts_with("target.")
            && (inner.ends_with(".dependencies")
                || inner.ends_with(".dev-dependencies")
                || inner.ends_with(".build-dependencies")))
}

fn parse_dependencies(toml_text: &str) -> Vec<String> {
    let mut deps = Vec::new();
    let mut in_deps = false;
    for raw in toml_text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_deps = is_dependency_section(line);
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

fn dir_crate_names(dir: &Path) -> HashSet<String> {
    let mut names = HashSet::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("Cargo.toml").is_file() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    names.insert(name.to_string());
                }
            }
        }
    }
    names
}

pub fn check(root: &Path) -> Result<(), String> {
    let mut problems = Vec::new();
    let feature_crates = dir_crate_names(&root.join("features"));
    let app_crates = dir_crate_names(&root.join("apps"));

    for (pkg, allowed) in ALLOWED_INTERNAL {
        let candidates = [
            root.join("crates").join(pkg).join("Cargo.toml"),
            root.join("features").join(pkg).join("Cargo.toml"),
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

    // Enforce Tier-2 `features/*` zero cross-feature dependency rule dynamically across all features/.
    for feat in &feature_crates {
        let manifest = root.join("features").join(feat).join("Cargo.toml");
        let text = fs::read_to_string(&manifest)
            .map_err(|e| format!("{}: {e}", manifest.display()))?;
        for dep in parse_dependencies(&text) {
            if feature_crates.contains(&dep) {
                problems.push(format!(
                    "{}: forbidden cross-feature dependency `{dep}` (Tier-2 `features/*` must have zero cross-feature dependencies)",
                    manifest.display()
                ));
            }
            if app_crates.contains(&dep) {
                problems.push(format!(
                    "{}: forbidden upward dependency on app crate `{dep}`",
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
