use std::fs;
use std::path::Path;

/// Verifies canonical `DialogSize` presets and compile-time `size_of` locks remain intact
/// in `crates/nexa-view-model/src/layout_guards.rs`.
pub fn check(root: &Path) -> Result<(), String> {
    let path = root.join("crates/nexa-view-model/src/layout_guards.rs");
    let content = fs::read_to_string(&path)
        .map_err(|e| format!("missing {}: {e}", path.display()))?;

    let required = [
        "pub enum DialogSize",
        "Self::Normal => (480, 368)",
        "Self::Large => (680, 600)",
        "Self::XLarge => (880, 680)",
        "assert!(size_of::<MailMessageView>()",
        "pub trait RetainedBytes",
    ];
    let mut missing = Vec::new();
    for needle in required {
        if !content.contains(needle) {
            missing.push(format!("missing required layout/memory guard `{needle}`"));
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing.join("\n"))
    }
}
