//! Cross-platform native system tray handle and OS working-set + heap memory trimmer.
//!
//! On Windows, registers a real `Shell_NotifyIconW` (`NIM_ADD` / `NIM_MODIFY` / `NIM_DELETE`)
//! system tray icon bound to a message-only `HWND_MESSAGE` window, runs genuine OS heap
//! reclamation (`HeapOptimizeResources` + `HeapCompact` via `nexa_sdk::os::memory_reclaim`),
//! and trims the process working set via `SetProcessWorkingSetSize`.

use nexa_sdk::os::memory_reclaim;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrayStatus {
    pub platform: String,
    pub native_tray_registered: bool,
    pub os_working_set_trimmed: bool,
    pub heap_optimized: bool,
    pub heap_compacted: bool,
    pub private_bytes_before: u64,
    pub private_bytes_after: u64,
    pub handle_count: u32,
    pub thread_count: u32,
    pub lifecycle_policy: memory_reclaim::WindowLifecyclePolicy,
    pub leak_within_budget: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leak_violations: Vec<String>,
    pub tooltip: String,
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{TrayStatus, memory_reclaim};
    use std::ptr;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, SetProcessWorkingSetSize,
    };
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, GetWindowTextLengthW,
        GetWindowThreadProcessId, HWND_MESSAGE, IDI_APPLICATION, LoadIconW, RegisterClassW,
        SW_RESTORE, SetForegroundWindow, ShowWindow, WM_APP, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
        WNDCLASSW,
    };

    const TRAY_UID: u32 = 0x4E45_5841; // "NEXA"
    const TRAY_CALLBACK_MSG: u32 = WM_APP + 1;

    struct RestoreCtx {
        target_pid: u32,
        tray_hwnd: HWND,
    }

    unsafe extern "system" fn enum_restore_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &*(lparam as *const RestoreCtx) };
        if hwnd == ctx.tray_hwnd {
            return 1;
        }
        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == ctx.target_pid && unsafe { GetWindowTextLengthW(hwnd) } > 0 {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        1
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == TRAY_CALLBACK_MSG {
            let evt = (lparam as usize & 0xFFFF) as u32;
            if evt == WM_LBUTTONUP || evt == WM_LBUTTONDBLCLK {
                let ctx = RestoreCtx {
                    target_pid: unsafe { GetCurrentProcessId() },
                    tray_hwnd: hwnd,
                };
                unsafe {
                    let _ = EnumWindows(
                        Some(enum_restore_proc),
                        (&ctx as *const RestoreCtx) as LPARAM,
                    );
                }
                return 0;
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn encode_wide_fixed<const N: usize>(s: &str) -> [u16; N] {
        let mut buf = [0u16; N];
        for (i, u) in s.encode_utf16().take(N.saturating_sub(1)).enumerate() {
            buf[i] = u;
        }
        buf
    }

    pub struct NativeTrayHandle {
        hwnd: HWND,
        registered: bool,
        tooltip: String,
        leak_guard: memory_reclaim::ProcessLeakGuard,
    }

    // SAFETY: The message-only HWND handle is owned exclusively by NativeTrayHandle and
    // synchronized via Mutex in Nexa Mail.
    unsafe impl Send for NativeTrayHandle {}

    impl NativeTrayHandle {
        pub fn new(initial_tooltip: &str) -> Self {
            let class_name = encode_wide_fixed::<64>("NexaMailTrayMsgWindow");
            let mut registered = false;

            let hwnd: HWND = unsafe {
                let hinstance = GetModuleHandleW(ptr::null());
                let wc = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(tray_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinstance,
                    hIcon: 0,
                    hCursor: 0,
                    hbrBackground: 0,
                    lpszMenuName: ptr::null(),
                    lpszClassName: class_name.as_ptr(),
                };
                let _ = RegisterClassW(&wc);

                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    0,
                    hinstance,
                    ptr::null(),
                );

                if hwnd != 0 {
                    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = TRAY_UID;
                    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                    nid.uCallbackMessage = TRAY_CALLBACK_MSG;
                    nid.hIcon = LoadIconW(0, IDI_APPLICATION);
                    nid.szTip = encode_wide_fixed::<128>(initial_tooltip);
                    registered = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
                }
                hwnd
            };

            Self {
                hwnd,
                registered,
                tooltip: initial_tooltip.to_string(),
                leak_guard: memory_reclaim::ProcessLeakGuard::for_tray_lifecycle(),
            }
        }

        pub fn update_tooltip(&mut self, tooltip: &str) {
            self.tooltip = tooltip.to_string();
            if !self.registered || self.hwnd == 0 {
                return;
            }
            unsafe {
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.hwnd;
                nid.uID = TRAY_UID;
                nid.uFlags = NIF_TIP;
                nid.szTip = encode_wide_fixed::<128>(tooltip);
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }

        pub fn trim_process_working_set(&mut self, tooltip: &str) -> TrayStatus {
            self.update_tooltip(tooltip);
            let reclaim = memory_reclaim::reclaim_on_rest();
            let trimmed = unsafe {
                SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) != 0
            };
            let after = memory_reclaim::sample_process_memory();
            let leak = self.leak_guard.evaluate(after);
            TrayStatus {
                platform: "windows-win32-shell_notifyiconw+segment-heap".into(),
                native_tray_registered: self.registered,
                os_working_set_trimmed: trimmed,
                heap_optimized: reclaim.heap_optimized,
                heap_compacted: reclaim.heap_compacted,
                private_bytes_before: reclaim.before.private_bytes,
                private_bytes_after: after.private_bytes,
                handle_count: after.handle_count,
                thread_count: after.thread_count,
                lifecycle_policy: memory_reclaim::WindowLifecyclePolicy::SingleAppHideWindow,
                leak_within_budget: leak.within_budget,
                leak_violations: leak.violations,
                tooltip: self.tooltip.clone(),
            }
        }

        pub fn status(&self) -> TrayStatus {
            let snap = memory_reclaim::sample_process_memory();
            TrayStatus {
                platform: "windows-win32-shell_notifyiconw+segment-heap".into(),
                native_tray_registered: self.registered,
                os_working_set_trimmed: false,
                heap_optimized: false,
                heap_compacted: false,
                private_bytes_before: snap.private_bytes,
                private_bytes_after: snap.private_bytes,
                handle_count: snap.handle_count,
                thread_count: snap.thread_count,
                lifecycle_policy: memory_reclaim::WindowLifecyclePolicy::SingleAppHideWindow,
                leak_within_budget: true,
                leak_violations: Vec::new(),
                tooltip: self.tooltip.clone(),
            }
        }
    }

    impl Drop for NativeTrayHandle {
        fn drop(&mut self) {
            unsafe {
                if self.registered && self.hwnd != 0 {
                    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = self.hwnd;
                    nid.uID = TRAY_UID;
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                }
                if self.hwnd != 0 {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::{TrayStatus, memory_reclaim};

    pub struct NativeTrayHandle {
        tooltip: String,
        leak_guard: memory_reclaim::ProcessLeakGuard,
    }

    impl NativeTrayHandle {
        pub fn new(initial_tooltip: &str) -> Self {
            Self {
                tooltip: initial_tooltip.to_string(),
                leak_guard: memory_reclaim::ProcessLeakGuard::for_tray_lifecycle(),
            }
        }

        pub fn update_tooltip(&mut self, tooltip: &str) {
            self.tooltip = tooltip.to_string();
        }

        pub fn trim_process_working_set(&mut self, tooltip: &str) -> TrayStatus {
            self.update_tooltip(tooltip);
            let reclaim = memory_reclaim::reclaim_on_rest();
            let leak = self.leak_guard.evaluate(reclaim.after);
            TrayStatus {
                platform: format!("{}-tray+{}", std::env::consts::OS, reclaim.platform),
                native_tray_registered: false,
                os_working_set_trimmed: reclaim.heap_optimized,
                heap_optimized: reclaim.heap_optimized,
                heap_compacted: reclaim.heap_compacted,
                private_bytes_before: reclaim.before.private_bytes,
                private_bytes_after: reclaim.after.private_bytes,
                handle_count: reclaim.after.handle_count,
                thread_count: reclaim.after.thread_count,
                lifecycle_policy: memory_reclaim::WindowLifecyclePolicy::SingleAppHideWindow,
                leak_within_budget: leak.within_budget,
                leak_violations: leak.violations,
                tooltip: self.tooltip.clone(),
            }
        }

        pub fn status(&self) -> TrayStatus {
            let snap = memory_reclaim::sample_process_memory();
            TrayStatus {
                platform: format!("{}-tray-shim", std::env::consts::OS),
                native_tray_registered: false,
                os_working_set_trimmed: false,
                heap_optimized: false,
                heap_compacted: false,
                private_bytes_before: snap.private_bytes,
                private_bytes_after: snap.private_bytes,
                handle_count: snap.handle_count,
                thread_count: snap.thread_count,
                lifecycle_policy: memory_reclaim::WindowLifecyclePolicy::SingleAppHideWindow,
                leak_within_budget: true,
                leak_violations: Vec::new(),
                tooltip: self.tooltip.clone(),
            }
        }
    }
}

pub use imp::NativeTrayHandle;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_handle_initializes_updates_and_trims_without_panicking() {
        let mut tray = NativeTrayHandle::new("Nexa Mail · Ready");
        let st = tray.trim_process_working_set("Nexa Mail · Low-RAM Tray");
        assert_eq!(st.tooltip, "Nexa Mail · Low-RAM Tray");
        assert!(!st.platform.is_empty());
    }
}
