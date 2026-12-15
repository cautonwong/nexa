use std::fs;
use std::path::{Path, PathBuf};

pub fn rust_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    collect_rs(dir, &mut out)?;
    out.sort();
    Ok(out)
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dir.is_dir() {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target" || n == "tests") {
                continue;
            }
            collect_rs(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn count_braces_outside_literals(line: &str) -> (usize, usize) {
    let bytes = line.as_bytes();
    let mut opens = 0usize;
    let mut closes = 0usize;
    let mut i = 0usize;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            break;
        }
        if b == b'"' {
            in_str = true;
            i += 1;
            continue;
        }
        if b == b'\'' && i + 2 < bytes.len() {
            if bytes[i + 1] == b'\\' && i + 3 < bytes.len() && bytes[i + 3] == b'\'' {
                i += 4;
                continue;
            }
            if bytes[i + 2] == b'\'' {
                i += 3;
                continue;
            }
        }
        if b == b'{' {
            opens += 1;
        } else if b == b'}' {
            closes += 1;
        }
        i += 1;
    }
    (opens, closes)
}

pub fn prod_lines(source: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut awaiting_test_item = false;
    let mut test_brace_depth: usize = 0;

    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if test_brace_depth > 0 {
            let (opens, closes) = count_braces_outside_literals(trimmed);
            test_brace_depth = test_brace_depth.saturating_add(opens).saturating_sub(closes);
            continue;
        }
        if awaiting_test_item {
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
                continue;
            }
            let (opens, closes) = count_braces_outside_literals(trimmed);
            if opens > 0 {
                test_brace_depth = opens.saturating_sub(closes);
                awaiting_test_item = false;
                continue;
            }
            if trimmed.ends_with(';') {
                awaiting_test_item = false;
                continue;
            }
            continue;
        }
        if trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("#[cfg(all(test,") {
            let (opens, closes) = count_braces_outside_literals(trimmed);
            if opens > 0 {
                test_brace_depth = opens.saturating_sub(closes);
            } else if !trimmed.ends_with(';') {
                awaiting_test_item = true;
            }
            continue;
        }
        out.push((idx + 1, line));
    }
    out
}
