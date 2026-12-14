use crate::walk::{prod_lines, rust_files};
use std::fs;
use std::path::Path;

const GUARDED_CRATES: &[&str] = &[
    "nexa-core",
    "nexa-command",
    "nexa-theme",
    "nexa-workspace",
    "nexa-settings",
    "nexa-mcp",
    "nexa-plugin",
    "nexa-storage",
    "nexa-view-model",
    "nexa-gpui",
    "nexa-os",
    "nexa-runtime",
];

const FORBIDDEN: &[&str] = &[".unwrap()", "todo!(", "unimplemented!("];

pub fn check(root: &Path) -> Result<(), String> {
    let mut problems = Vec::new();
    for crate_name in GUARDED_CRATES {
        let src_dir = root.join("crates").join(crate_name).join("src");
        for file in rust_files(&src_dir)? {
            let source = fs::read_to_string(&file)
                .map_err(|e| format!("{}: {e}", file.display()))?;
            for (line_no, line) in prod_lines(&source) {
                let trimmed = line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }
                for pat in FORBIDDEN {
                    if line.contains(pat) {
                        problems.push(format!(
                            "{}:{}: forbidden `{pat}` in production code of `{crate_name}`",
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
