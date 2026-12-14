use crate::walk::rust_files;
use std::fs;
use std::path::Path;

/// Pure domain/core/view-model crates that must remain 100% free of `unsafe` code.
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

/// Verifies that pure workspace crates contain zero `unsafe` blocks, fns, or trait impls.
pub fn check(root: &Path) -> Result<(), String> {
    let mut violations = Vec::new();
    for crate_dir in PURE_CRATES {
        for file in rust_files(&root.join(crate_dir).join("src"))? {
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
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations.join("\n"))
    }
}
