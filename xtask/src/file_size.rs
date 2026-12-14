use crate::walk::rust_files;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

const HARD_LINE_LIMIT: usize = 1500;

/// Enforces a 1,500-line ceiling on every `.rs` file under `crates/` and `apps/`
/// (ratcheted allowlist in `xtask/file-size-ratchet.txt` prevents legacy files from growing).
pub fn check(root: &Path) -> Result<(), String> {
    let mut ratchet: HashMap<String, usize> = HashMap::new();
    let ratchet_path = root.join("xtask/file-size-ratchet.txt");
    if let Ok(raw) = fs::read_to_string(&ratchet_path) {
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((path, cap)) = trimmed.split_once('=') {
                if let Ok(n) = cap.trim().parse::<usize>() {
                    ratchet.insert(path.trim().replace('\\', "/"), n);
                }
            }
        }
    }

    let mut violations = Vec::new();
    for dir in ["crates", "apps"] {
        for file in rust_files(&root.join(dir))? {
            let rel = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            let lines = fs::read_to_string(&file)
                .map(|c| c.lines().count())
                .unwrap_or(0);
            let limit = ratchet.get(&rel).copied().unwrap_or(HARD_LINE_LIMIT);
            if lines > limit {
                violations.push(format!(
                    "{rel}: {lines} lines exceeds limit {limit} (split file or refactor)"
                ));
            }
        }
    }

    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations.join("\n"))
    }
}
