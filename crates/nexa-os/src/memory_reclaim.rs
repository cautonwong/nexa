//! Real OS-level memory reclamation, handle/thread leak guard, and live process footprint telemetry.
//!
//! Design grounded in 2026 GPUI / Rune memory research:
//! - **Windows**: Uses `HeapSetInformation(0, HeapOptimizeResources, ...)` (off-UI-thread with
//!   an 85-second cooldown during active usage; synchronous `HeapOptimizeResources` + `HeapCompact`
//!   at rest), measures real `PrivateUsage` + `WorkingSetSize` via `K32GetProcessMemoryInfo`,
//!   and tracks OS handles via `GetProcessHandleCount` to guard against `zed#68164`-class
//!   per-lifecycle handle/thread leaks.
//! - **Linux**: Reads real `RssAnon`, `VmRSS`, `VmHWM`, and `Threads` from `/proc/self/status`,
//!   counts open file descriptors in `/proc/self/fd`, and trims the glibc heap via `malloc_trim(0)`.
//! - **macOS / other**: Provides clean, non-panicking telemetry fallback.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Live process memory, handle, and thread snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessMemorySnapshot {
    /// True private anonymous bytes (`PrivateUsage` on Windows, `RssAnon` on Linux).
    pub private_bytes: u64,
    /// Resident working set bytes (`WorkingSetSize` on Windows, `VmRSS` on Linux).
    pub working_set_bytes: u64,
    /// Peak resident set bytes if available (`VmHWM` on Linux, `PeakWorkingSetSize` on Windows).
    pub peak_working_set_bytes: u64,
    /// Active OS kernel handles (`GetProcessHandleCount` on Windows, `/proc/self/fd` count on Linux).
    #[serde(default)]
    pub handle_count: u32,
    /// Active OS threads (`/proc/self/status` `Threads:` on Linux; 0 if unavailable).
    #[serde(default)]
    pub thread_count: u32,
}

/// Tray-resident window lifecycle contract.
///
/// Per `zed-industries/zed#68164`, dropping and recreating GPUI's `Application` on Windows leaks
/// +32-59 MB Private Bytes, +14-24 threads, and +100-137 handles per cycle. Nexa enforces a
/// single long-lived `Application` and only hides or drops individual `Window` surfaces at rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowLifecyclePolicy {
    /// Keep single `Application` alive; hide native window (fastest resume, zero App leak).
    SingleAppHideWindow,
    /// Keep single `Application` alive; drop `Window` SwapChain/IOSurface at rest, recreate `Window` on restore.
    SingleAppDropWindow,
}

/// Delta report produced by [`ProcessLeakGuard::evaluate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakCheckReport {
    pub cycles_recorded: u32,
    pub private_delta_bytes: i64,
    pub handle_delta: i32,
    pub thread_delta: i32,
    pub within_budget: bool,
    pub violations: Vec<String>,
}

/// Tracks private bytes, handles, and threads across hide/restore cycles to catch leaks early.
#[derive(Debug, Clone)]
pub struct ProcessLeakGuard {
    baseline: ProcessMemorySnapshot,
    max_private_growth_bytes: u64,
    max_handle_growth: u32,
    max_thread_growth: u32,
    cycles_recorded: u32,
}

impl ProcessLeakGuard {
    pub fn new(
        baseline: ProcessMemorySnapshot,
        max_private_growth_bytes: u64,
        max_handle_growth: u32,
        max_thread_growth: u32,
    ) -> Self {
        Self {
            baseline,
            max_private_growth_bytes,
            max_handle_growth,
            max_thread_growth,
            cycles_recorded: 0,
        }
    }

    /// Standard tray hide/restore guard: <= 16 MiB private growth, <= 32 handles, <= 4 threads.
    pub fn for_tray_lifecycle() -> Self {
        Self::new(sample_process_memory(), 16 * 1024 * 1024, 32, 4)
    }

    pub fn baseline(&self) -> ProcessMemorySnapshot {
        self.baseline
    }

    pub fn evaluate(&mut self, current: ProcessMemorySnapshot) -> LeakCheckReport {
        self.cycles_recorded = self.cycles_recorded.saturating_add(1);
        let private_delta = current.private_bytes as i64 - self.baseline.private_bytes as i64;
        let handle_delta = current.handle_count as i32 - self.baseline.handle_count as i32;
        let thread_delta = current.thread_count as i32 - self.baseline.thread_count as i32;

        let mut violations = Vec::new();
        if private_delta > self.max_private_growth_bytes as i64 {
            violations.push(format!(
                "private_bytes grew by {} bytes (budget <= {})",
                private_delta, self.max_private_growth_bytes
            ));
        }
        if handle_delta > self.max_handle_growth as i32 {
            violations.push(format!(
                "handle_count grew by {} (budget <= {})",
                handle_delta, self.max_handle_growth
            ));
        }
        if thread_delta > self.max_thread_growth as i32 {
            violations.push(format!(
                "thread_count grew by {} (budget <= {})",
                thread_delta, self.max_thread_growth
            ));
        }

        LeakCheckReport {
            cycles_recorded: self.cycles_recorded,
            private_delta_bytes: private_delta,
            handle_delta,
            thread_delta,
            within_budget: violations.is_empty(),
            violations,
        }
    }
}

/// Result of a real OS heap reclamation pass.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReclaimReport {
    pub platform: String,
    pub lifecycle_policy: WindowLifecyclePolicy,
    pub heap_optimized: bool,
    pub heap_compacted: bool,
    pub before: ProcessMemorySnapshot,
    pub after: ProcessMemorySnapshot,
}

static BG_SWEEP_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static LAST_BG_SWEEP: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
const BG_SWEEP_COOLDOWN: Duration = Duration::from_secs(85);

/// Samples the current process's real OS memory, handle, and thread counters.
pub fn sample_process_memory() -> ProcessMemorySnapshot {
    imp::sample_process_memory()
}

/// Runs a full synchronous OS heap reclamation pass meant for idle / minimized-to-tray rest.
pub fn reclaim_on_rest() -> ReclaimReport {
    let before = sample_process_memory();
    let (platform, heap_optimized, heap_compacted) = imp::reclaim_on_rest();
    let after = sample_process_memory();
    ReclaimReport {
        platform: platform.into(),
        lifecycle_policy: WindowLifecyclePolicy::SingleAppDropWindow,
        heap_optimized,
        heap_compacted,
        before,
        after,
    }
}

/// Triggers a non-blocking, cooldown-guarded (85 s) background heap optimization pass.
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
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    #[repr(C)]
    struct HeapOptimizeResourcesInfo {
        version: u32,
        flags: u32,
    }

    pub fn sample_process_memory() -> ProcessMemorySnapshot {
        unsafe {
            let proc_handle = GetCurrentProcess();
            let mut counters: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
            counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            let ok = K32GetProcessMemoryInfo(
                proc_handle,
                (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
                counters.cb,
            );
            let mut handle_count: u32 = 0;
            let _ = GetProcessHandleCount(proc_handle, &mut handle_count);
            if ok == 0 {
                return ProcessMemorySnapshot {
                    handle_count,
                    ..Default::default()
                };
            }
            ProcessMemorySnapshot {
                private_bytes: counters.PrivateUsage as u64,
                working_set_bytes: counters.WorkingSetSize as u64,
                peak_working_set_bytes: counters.PeakWorkingSetSize as u64,
                handle_count,
                thread_count: 0,
            }
        }
    }

    fn optimize_all_heaps() -> bool {
        unsafe {
            let mut info = HeapOptimizeResourcesInfo {
                version: 1,
                flags: 0,
            };
            HeapSetInformation(
                0,
                HeapOptimizeResources,
                (&mut info as *mut HeapOptimizeResourcesInfo).cast::<c_void>(),
                std::mem::size_of::<HeapOptimizeResourcesInfo>(),
            ) != 0
        }
    }

    pub fn reclaim_active_bg() {
        let _ = optimize_all_heaps();
    }

    pub fn reclaim_on_rest() -> (&'static str, bool, bool) {
        let optimized = optimize_all_heaps();
        let compacted = unsafe {
            let heap = GetProcessHeap();
            heap != 0 && HeapCompact(heap, 0) != 0
        };
        ("windows-segment-heap", optimized, compacted)
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::ProcessMemorySnapshot;

    #[cfg(target_env = "gnu")]
    unsafe extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }

    fn parse_kib_field(status: &str, prefix: &str) -> u64 {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix(prefix) {
                let num = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                return num.saturating_mul(1024);
            }
        }
        0
    }

    fn parse_u32_field(status: &str, prefix: &str) -> u32 {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix(prefix) {
                return rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0);
            }
        }
        0
    }

    pub fn sample_process_memory() -> ProcessMemorySnapshot {
        let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
            return ProcessMemorySnapshot::default();
        };
        let rss_anon = parse_kib_field(&status, "RssAnon:");
        let vm_rss = parse_kib_field(&status, "VmRSS:");
        let vm_hwm = parse_kib_field(&status, "VmHWM:");
        let thread_count = parse_u32_field(&status, "Threads:");
        let handle_count = std::fs::read_dir("/proc/self/fd")
            .map(|rd| rd.count() as u32)
            .unwrap_or(0);
        ProcessMemorySnapshot {
            private_bytes: if rss_anon > 0 { rss_anon } else { vm_rss },
            working_set_bytes: vm_rss,
            peak_working_set_bytes: vm_hwm,
            handle_count,
            thread_count,
        }
    }

    pub fn reclaim_active_bg() {
        #[cfg(target_env = "gnu")]
        unsafe {
            let _ = malloc_trim(0);
        }
    }

    pub fn reclaim_on_rest() -> (&'static str, bool, bool) {
        #[cfg(target_env = "gnu")]
        {
            let trimmed = unsafe { malloc_trim(0) != 0 };
            ("linux-proc-rssanon-malloc-trim", trimmed, trimmed)
        }
        #[cfg(not(target_env = "gnu"))]
        {
            ("linux-proc-rssanon", false, false)
        }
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
        ("portable-fallback", false, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_sample_and_rest_reclaim_succeed() {
        let snap = sample_process_memory();
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            assert!(snap.working_set_bytes > 0);
            assert!(snap.handle_count > 0);
        }
        let report = reclaim_on_rest();
        assert!(!report.platform.is_empty());
        assert_eq!(report.lifecycle_policy, WindowLifecyclePolicy::SingleAppDropWindow);
    }

    #[test]
    fn background_reclaim_respects_cooldown() {
        let first = reclaim_background_throttled();
        let second = reclaim_background_throttled();
        assert!(!second, "second immediate sweep must be throttled by 85s cooldown (first={first})");
    }

    #[test]
    fn process_leak_guard_detects_zed_68164_style_growth() {
        let base = ProcessMemorySnapshot {
            private_bytes: 50 * 1024 * 1024,
            working_set_bytes: 60 * 1024 * 1024,
            peak_working_set_bytes: 65 * 1024 * 1024,
            handle_count: 120,
            thread_count: 12,
        };
        let mut guard = ProcessLeakGuard::new(base, 16 * 1024 * 1024, 32, 4);

        let clean = ProcessMemorySnapshot {
            private_bytes: 52 * 1024 * 1024,
            handle_count: 125,
            thread_count: 12,
            ..base
        };
        let ok_rep = guard.evaluate(clean);
        assert!(ok_rep.within_budget);
        assert!(ok_rep.violations.is_empty());

        let leaked = ProcessMemorySnapshot {
            private_bytes: 95 * 1024 * 1024,
            handle_count: 260,
            thread_count: 30,
            ..base
        };
        let bad_rep = guard.evaluate(leaked);
        assert!(!bad_rep.within_budget);
        assert_eq!(bad_rep.violations.len(), 3);
    }
}
