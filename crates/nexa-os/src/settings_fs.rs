//! Real OS atomic settings filesystem adapter with `.tmp` -> `.bak` rotation
//! and `NEXA_CONFIG_DIR` absolute-path override for isolated multi-process tests.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Resolves config directory with `NEXA_CONFIG_DIR` override (must be an absolute path).
pub fn resolve_config_dir(app_slug: &str, fallback_root: &Path) -> Result<PathBuf, String> {
    if let Ok(override_dir) = std::env::var("NEXA_CONFIG_DIR") {
        let p = PathBuf::from(&override_dir);
        if !p.is_absolute() {
            return Err(format!(
                "NEXA_CONFIG_DIR must be an absolute path, got `{override_dir}`"
            ));
        }
        return Ok(p);
    }
    Ok(fallback_root.join(app_slug))
}

/// Atomic file writer rotating previous valid `primary` into `backup` before rename.
pub fn write_atomic_with_backup(
    dir: &Path,
    primary_name: &str,
    backup_name: &str,
    content: &str,
) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("create_dir_all {}: {e}", dir.display()))?;
    let primary = dir.join(primary_name);
    let backup = dir.join(backup_name);
    let tmp = dir.join(format!("{primary_name}.tmp"));

    {
        let mut f = fs::File::create(&tmp)
            .map_err(|e| format!("create {}: {e}", tmp.display()))?;
        f.write_all(content.as_bytes())
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        f.sync_all()
            .map_err(|e| format!("sync {}: {e}", tmp.display()))?;
    }
    if primary.is_file() {
        let _ = fs::copy(&primary, &backup);
    }
    if let Err(err) = fs::rename(&tmp, &primary) {
        #[cfg(target_os = "windows")]
        if err.kind() == std::io::ErrorKind::AlreadyExists && backup.is_file() {
            fs::remove_file(&primary)
                .map_err(|e| format!("remove {}: {e}", primary.display()))?;
            fs::rename(&tmp, &primary)
                .map_err(|e| format!("rename {} -> {}: {e}", tmp.display(), primary.display()))?;
            return Ok(());
        }
        return Err(format!(
            "rename {} -> {}: {err}",
            tmp.display(),
            primary.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_rotates_backup_and_preserves_previous_valid_snapshot() {
        let dir = std::env::temp_dir().join("nexa-os-settings-fs-test");
        let _ = fs::remove_dir_all(&dir);

        write_atomic_with_backup(&dir, "settings.json", "settings.json.bak", r#"{"v":1}"#).unwrap();
        write_atomic_with_backup(&dir, "settings.json", "settings.json.bak", r#"{"v":2}"#).unwrap();

        assert_eq!(fs::read_to_string(dir.join("settings.json")).unwrap(), r#"{"v":2}"#);
        assert_eq!(fs::read_to_string(dir.join("settings.json.bak")).unwrap(), r#"{"v":1}"#);
        assert!(!dir.join("settings.json.tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
