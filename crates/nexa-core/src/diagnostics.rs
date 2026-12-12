//! Desktop diagnostics: size-based rotating file logger and panic crash report hook.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Thread-safe rotating file logger writing structured lines into `logs_dir`.
pub struct RotatingFileLogger {
    base_path: PathBuf,
    max_bytes: u64,
    max_backups: usize,
    lock: Mutex<()>,
}

impl RotatingFileLogger {
    pub fn new(
        logs_dir: &Path,
        file_name: &str,
        max_bytes: u64,
        max_backups: usize,
    ) -> anyhow::Result<Self> {
        fs::create_dir_all(logs_dir)?;
        Ok(Self {
            base_path: logs_dir.join(file_name),
            max_bytes: max_bytes.max(1024),
            max_backups: max_backups.max(1),
            lock: Mutex::new(()),
        })
    }

    pub fn log(&self, level: &str, target: &str, message: &str) -> anyhow::Result<()> {
        let _guard = self.lock.lock().expect("logger lock poisoned");
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let line = format!("[{ts}] [{level}] [{target}] {message}\n");

        if let Ok(meta) = fs::metadata(&self.base_path) {
            if meta.len() + line.len() as u64 > self.max_bytes {
                self.rotate()?;
            }
        }

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.base_path)?;
        file.write_all(line.as_bytes())?;
        file.flush()?;
        Ok(())
    }

    fn rotate(&self) -> anyhow::Result<()> {
        for idx in (1..self.max_backups).rev() {
            let src = self.backup_path(idx);
            let dst = self.backup_path(idx + 1);
            if src.exists() {
                let _ = fs::rename(&src, &dst);
            }
        }
        if self.base_path.exists() {
            let _ = fs::rename(&self.base_path, self.backup_path(1));
        }
        Ok(())
    }

    fn backup_path(&self, index: usize) -> PathBuf {
        let mut os = self.base_path.as_os_str().to_os_string();
        os.push(format!(".{index}"));
        PathBuf::from(os)
    }

    pub fn log_path(&self) -> &Path {
        &self.base_path
    }
}

/// Writes a structured crash report file to `logs_dir` and installs a global panic hook.
pub fn write_crash_report(
    logs_dir: &Path,
    app_id: &str,
    message: &str,
    location: &str,
) -> anyhow::Result<PathBuf> {
    fs::create_dir_all(logs_dir)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let report_path = logs_dir.join(format!("crash-{app_id}-{ts}.log"));
    let backtrace = std::backtrace::Backtrace::force_capture();
    let content = format!(
        "=== NEXA CRASH REPORT ===\napp_id: {app_id}\ntimestamp: {ts}\nlocation: {location}\nmessage: {message}\n\nbacktrace:\n{backtrace}\n"
    );
    fs::write(&report_path, content)?;
    Ok(report_path)
}

pub fn install_crash_hook(logs_dir: PathBuf, app_id: String) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".into());
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "non-string panic payload".into());
        let _ = write_crash_report(&logs_dir, &app_id, &msg, &location);
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotating_logger_rotates_and_crash_report_writes_file() {
        let dir = std::env::temp_dir().join(format!(
            "nexa-diag-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let logger = RotatingFileLogger::new(&dir, "nexa.log", 1024, 2).unwrap();
        let big_msg = "x".repeat(600);
        logger.log("INFO", "boot", &big_msg).unwrap();
        logger.log("INFO", "boot", &big_msg).unwrap();
        logger.log("INFO", "boot", "after-rotate").unwrap();

        assert!(dir.join("nexa.log").exists());
        assert!(dir.join("nexa.log.1").exists());

        let crash_path =
            write_crash_report(&dir, "com.nexa.test", "simulated panic", "main.rs:42:1").unwrap();
        let report = fs::read_to_string(&crash_path).unwrap();
        assert!(report.contains("simulated panic"));
        assert!(report.contains("main.rs:42:1"));
        let _ = fs::remove_dir_all(&dir);
    }
}
