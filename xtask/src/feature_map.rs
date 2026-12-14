use std::fs;
use std::path::Path;

pub fn check(root: &Path) -> Result<(), String> {
    let map_path = root.join("docs").join("feature-map.md");
    let content = fs::read_to_string(&map_path)
        .map_err(|e| format!("{}: {e}", map_path.display()))?;
    let mut problems = Vec::new();
    let mut checked_paths = 0usize;

    for (idx, line) in content.lines().enumerate() {
        if !line.trim_start().starts_with('|') {
            continue;
        }
        let mut rest = line;
        while let Some(start) = rest.find('`') {
            let after_start = &rest[start + 1..];
            let Some(end) = after_start.find('`') else {
                break;
            };
            let span = &after_start[..end];
            rest = &after_start[end + 1..];
            if is_repo_path(span) {
                checked_paths += 1;
                let full = root.join(span);
                if !full.exists() {
                    problems.push(format!(
                        "docs/feature-map.md:{}: referenced path `{span}` does not exist",
                        idx + 1
                    ));
                }
            }
        }
    }

    if checked_paths == 0 {
        problems.push("docs/feature-map.md: no verifiable repo paths found".into());
    }

    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

fn is_repo_path(span: &str) -> bool {
    if span.contains(' ') || span.contains("://") || span.starts_with("--") {
        return false;
    }
    let prefixes = [
        "crates/",
        "apps/",
        "tools/",
        "docs/",
        "formal/",
        "scripts/",
        "catalogue/",
        "xtask/",
        ".github/",
    ];
    prefixes.iter().any(|p| span.starts_with(p))
}
