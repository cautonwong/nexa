use crate::walk::rust_files;
use std::fs;
use std::path::Path;

/// Pure domain/core/view-model crates that must remain 100% free of `unsafe` code
/// and declare `#![forbid(unsafe_code)]` at the crate root.
const PURE_CRATES: &[&str] = &[
    "crates/nexa-core",
    "crates/nexa-command",
    "crates/nexa-settings",
    "crates/nexa-workspace",
    "crates/nexa-theme",
    "crates/nexa-plugin",
    "crates/nexa-runtime",
    "crates/nexa-storage",
    "crates/nexa-mcp",
    "crates/nexa-view-model",
];

fn contains_unsafe_token(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or("");
    if code.contains("forbid(unsafe_code)") || code.contains("deny(unsafe_code)") {
        return false;
    }
    for word in code.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if word == "unsafe" {
            return true;
        }
    }
    false
}

fn check_crate_dir(root: &Path, crate_dir: &Path, violations: &mut Vec<String>) -> Result<(), String> {
    let lib_rs = crate_dir.join("src").join("lib.rs");
    if lib_rs.is_file() {
        let lib_content = fs::read_to_string(&lib_rs)
            .map_err(|e| format!("{}: {e}", lib_rs.display()))?;
        let has_forbid = lib_content
            .lines()
            .take(12)
            .any(|l| l.trim() == "#![forbid(unsafe_code)]");
        if !has_forbid {
            let rel = lib_rs
                .strip_prefix(root)
                .unwrap_or(&lib_rs)
                .to_string_lossy()
                .replace('\\', "/");
            violations.push(format!(
                "{rel}: missing compiler-enforced `#![forbid(unsafe_code)]` at crate root"
            ));
        }
    }

    for file in rust_files(&crate_dir.join("src"))? {
        let Ok(content) = fs::read_to_string(&file) else {
            continue;
        };
        let rel = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        for (idx, line) in content.lines().enumerate() {
            if contains_unsafe_token(line) {
                violations.push(format!(
                    "{rel}:{}: forbidden `unsafe` in pure crate (isolate OS FFI in `crates/nexa-os`)",
                    idx + 1
                ));
            }
        }
    }
    Ok(())
}

/// Verifies that all pure `crates/*` and Tier-2 `features/*` crates declare
/// `#![forbid(unsafe_code)]` AND contain zero `unsafe` blocks, fns, or trait impls.
pub fn check(root: &Path) -> Result<(), String> {
    let mut violations = Vec::new();
    for crate_dir in PURE_CRATES {
        check_crate_dir(root, &root.join(crate_dir), &mut violations)?;
    }

    // All Tier-2 `features/*` crates must also enforce `#![forbid(unsafe_code)]`.
    let features_root = root.join("features");
    if features_root.is_dir() {
        if let Ok(entries) = fs::read_dir(&features_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() && path.join("Cargo.toml").is_file() {
                    check_crate_dir(root, &path, &mut violations)?;
                }
            }
        }
    }

    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations.join("\n"))
    }
}
