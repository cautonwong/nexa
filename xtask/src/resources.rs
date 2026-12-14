use crate::walk::{prod_lines, rust_files};
use std::fs;
use std::path::Path;

const PURE_INNER_CRATES: &[&str] = &[
    "nexa-core",
    "nexa-command",
    "nexa-theme",
    "nexa-workspace",
    "nexa-settings",
    "nexa-view-model",
];

const FORBIDDEN_PATTERNS: &[&str] = &[
    "std::thread",
    "std::net",
    "std::process",
    "static mut",
    "OnceLock",
    "LazyLock",
    "lazy_static",
    "#[global_allocator]",
    "println!(",
    "eprintln!(",
    "print!(",
    "eprint!(",
    "unsafe ",
];

pub fn check(root: &Path) -> Result<(), String> {
    let mut problems = Vec::new();
    for crate_name in PURE_INNER_CRATES {
        let src_dir = root.join("crates").join(crate_name).join("src");
        for file in rust_files(&src_dir)? {
            let source = fs::read_to_string(&file)
                .map_err(|e| format!("{}: {e}", file.display()))?;
            for (line_no, line) in prod_lines(&source) {
                let trimmed = line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }
                for pat in FORBIDDEN_PATTERNS {
                    if line.contains(pat) {
                        problems.push(format!(
                            "{}:{}: forbidden `{pat}` in pure inner crate `{crate_name}` (user-alloc boundary)",
                            file.display(),
                            line_no
                        ));
                    }
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}
