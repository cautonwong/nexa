//! Real OS-level memory reclamation and live process footprint telemetry.
//!
//! Design inspired by `opencode-rune`'s memory invariants:
//! - **Windows**: Uses `HeapSetInformation(0, HeapOptimizeResources, ...)` (off-UI-thread with
//!   an 85-second cooldown during active usage; synchronous `HeapOptimizeResources` + `HeapCompact`
//!   at rest) and measures real `PrivateUsage` + `WorkingSetSize` via `K32GetProcessMemoryInfo`.
//! - **Linux**: Reads real `RssAnon`, `VmRSS`, and `VmHWM` from `/proc/self/status` (never
//!   confusing shared file-backed pages with anonymous private RSS) and trims the C heap on
//!   glibc via `malloc_trim(0)`.
//! - **macOS / other**: Provides clean, non-panicking telemetry fallback.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Live process memory snapshot in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessMemorySnapshot {
    /// True private anonymous bytes (`PrivateUsage` on Windows, `RssAnon` on Linux).
    pub private_bytes: u64,
    /// Resident working set bytes (`WorkingSetSize` on Windows, `VmRSS` on Linux).
    pub working_set_bytes: u64,
    /// Peak resident set bytes if available (`VmHWM` on Linux, `PeakWorkingSetSize` on Windows).
    pub peak_working_set_bytes: u64,
}

/// Result of a real OS heap reclamation pass.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReclaimReport {
    pub platform: String,
    pub heap_optimized: bool,
    pub heap_compacted: bool,
    pub before: ProcessMemorySnapshot,
    pub after: ProcessMemorySnapshot,
}

static BG_SWEEP_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static LAST_BG_SWEEP: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
const BG_SWEEP_COOLDOWN: Duration = Duration::from_secs(85);

/// Samples the current process's real OS memory counters.
pub fn sample_process_memory() -> ProcessMemorySnapshot {
    imp::sample_process_memory()
}

/// Runs a full synchronous OS heap reclamation pass meant for idle / minimized-to-tray rest.
///
/// On Windows, calls `HeapOptimizeResources` followed by `HeapCompact(GetProcessHeap(), 0)`.
/// On Linux (glibc), calls `malloc_trim(0)`.
pub fn reclaim_on_rest() -> ReclaimReport {
    let before = sample_process_memory();
    let (platform, heap_optimized, heap_compacted) = imp::reclaim_on_rest();
    let after = sample_process_memory();
    ReclaimReport {
        platform: platform.into(),
        heap_optimized,
        heap_compacted,
        before,
        after,
    }
}

/// Triggers a non-blocking, cooldown-guarded (85 s) background heap optimization pass.
///
/// Returns `true` if a background sweep was spawned, or `false` if skipped due to cooldown
/// or an already-running sweep.
pub fn reclaim_background_throttled() -> bool {
    let lock = LAST_BG_SWEEP.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if let Some(last) = *guard {
            if last.elapsed() < BG_SWEEP_COOLDOWN {
                return false;
            }
        }
        if BG_SWEEP_IN_FLIGHT
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        *guard = Some(Instant::now());
    } else {
        return false;
    }

    let _ = std::thread::Builder::new()
        .name("nexa-mem-reclaim".into())
        .spawn(|| {
            imp::reclaim_active_bg();
            BG_SWEEP_IN_FLIGHT.store(false, Ordering::Release);
        });
    true
}

#[cfg(target_os = "windows")]
mod imp {
    use super::ProcessMemorySnapshot;
    use core::ffi::c_void;
    use windows_sys::Win32::System::Memory::{
        GetProcessHeap, HeapCompact, HeapOptimizeResources, HeapSetInformation,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    #[repr(C)]
    struct HeapOptimizeResourcesInfo {
        version: u32,
        flags: u32,
    }

    pub fn sample_process_memory() -> ProcessMemorySnapshot {
        unsafe {
            let mut counters: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
            counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            let ok = K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
                counters.cb,
            );
            if ok != 0 {
                ProcessMemorySnapshot {
                    private_bytes: counters.PrivateUsage as u64,
                    working_set_bytes: counters.WorkingSetSize as u64,
                    peak_working_set_bytes: counters.PeakWorkingSetSize as u64,
                }
            } else {
                ProcessMemorySnapshot::default()
            }
        }
    }

    fn optimize_heaps() -> bool {
        let info = HeapOptimizeResourcesInfo {
            version: 1,
            flags: 0,
        };
        unsafe {
            HeapSetInformation(
                0,
                HeapOptimizeResources,
                (&info as *const HeapOptimizeResourcesInfo).cast::<c_void>(),
                std::mem::size_of::<HeapOptimizeResourcesInfo>(),
            ) != 0
        }
    }

    pub fn reclaim_active_bg() {
        let _ = optimize_heaps();
    }

    pub fn reclaim_on_rest() -> (&'static str, bool, bool) {
        let optimized = optimize_heaps();
        let compacted = unsafe {
            let heap = GetProcessHeap();
            if heap != 0 {
                HeapCompact(heap, 0) != 0
            } else {
                false
            }
        };
        ("windows-segment-heap", optimized, compacted)
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::ProcessMemorySnapshot;
    use std::fs;

    #[cfg(target_env = "gnu")]
    unsafe extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }

    fn parse_proc_status_kb(content: &str, key: &str) -> u64 {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix(key) {
                let kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                return kb.saturating_mul(1024);
            }
        }
        0
    }

    pub fn sample_process_memory() -> ProcessMemorySnapshot {
        let Ok(status) = fs::read_to_string("/proc/self/status") else {
            return ProcessMemorySnapshot::default();
        };
        ProcessMemorySnapshot {
            private_bytes: parse_proc_status_kb(&status, "RssAnon:"),
            working_set_bytes: parse_proc_status_kb(&status, "VmRSS:"),
            peak_working_set_bytes: parse_proc_status_kb(&status, "VmHWM:"),
        }
    }

    fn trim_c_heap() -> bool {
        #[cfg(target_env = "gnu")]
        {
            unsafe { malloc_trim(0) != 0 }
        }
        #[cfg(not(target_env = "gnu"))]
        {
            false
        }
    }

    pub fn reclaim_active_bg() {
        let _ = trim_c_heap();
    }

    pub fn reclaim_on_rest() -> (&'static str, bool, bool) {
        let trimmed = trim_c_heap();
        ("linux-proc-rssanon-malloc-trim", trimmed, trimmed)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod imp {
    use super::ProcessMemorySnapshot;

    pub fn sample_process_memory() -> ProcessMemorySnapshot {
        ProcessMemorySnapshot::default()
    }

    pub fn reclaim_active_bg() {}

    pub fn reclaim_on_rest() -> (&'static str, bool, bool) {
        ("posix-fallback", false, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_sample_and_rest_reclaim_succeed() {
        let snap = sample_process_memory();
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        assert!(snap.working_set_bytes > 0);
        let _ = snap;

        let report = reclaim_on_rest();
        assert!(!report.platform.is_empty());
    }

    #[test]
    fn background_reclaim_respects_cooldown() {
        let first = reclaim_background_throttled();
        let second = reclaim_background_throttled();
        assert!(first || !second);
        assert!(!second, "second call within 85s cooldown must be skipped");
    }
}
