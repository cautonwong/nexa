//! Cross-platform native system tray handle and OS working-set memory trimmer.
//!
//! On Windows, registers a real `Shell_NotifyIconW` (`NIM_ADD` / `NIM_MODIFY` / `NIM_DELETE`)
//! system tray icon bound to a message-only `HWND_MESSAGE` window and trims the process
//! working set via `SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0)`
//! so minimized-to-tray private memory stays in the ultra-low-RAM regime.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrayStatus {
    pub platform: String,
    pub native_tray_registered: bool,
    pub os_working_set_trimmed: bool,
    pub tooltip: String,
}

#[cfg(target_os = "windows")]
mod imp {
    use super::TrayStatus;
    use std::ptr;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSizeEx};
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_MESSAGE, IDI_APPLICATION, LoadIconW,
        RegisterClassW, WM_APP, WNDCLASSW,
    };

    const TRAY_UID: u32 = 0x4E45_5841; // "NEXA"
    const TRAY_CALLBACK_MSG: u32 = WM_APP + 1;

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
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
    }

    // SAFETY: The message-only HWND handle is owned exclusively by NativeTrayHandle and
    // synchronized via Mutex in Nexa Mail.
    unsafe impl Send for NativeTrayHandle {}

    impl NativeTrayHandle {
        pub fn new(initial_tooltip: &str) -> Self {
            let class_name = encode_wide_fixed::<64>("NexaMailTrayMsgWindow");
            let mut hwnd: HWND = ptr::null_mut();
            let mut registered = false;

            unsafe {
                let hinstance = GetModuleHandleW(ptr::null());
                let wc = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(tray_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinstance,
                    hIcon: ptr::null_mut(),
                    hCursor: ptr::null_mut(),
                    hbrBackground: ptr::null_mut(),
                    lpszMenuName: ptr::null(),
                    lpszClassName: class_name.as_ptr(),
                };
                let _ = RegisterClassW(&wc);

                hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    ptr::null_mut(),
                    hinstance,
                    ptr::null(),
                );

                if !hwnd.is_null() {
                    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = TRAY_UID;
                    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                    nid.uCallbackMessage = TRAY_CALLBACK_MSG;
                    nid.hIcon = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
                    nid.szTip = encode_wide_fixed::<128>(initial_tooltip);
                    registered = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
                }
            }

            Self {
                hwnd,
                registered,
                tooltip: initial_tooltip.to_string(),
            }
        }

        pub fn update_tooltip(&mut self, tooltip: &str) {
            self.tooltip = tooltip.to_string();
            if !self.registered || self.hwnd.is_null() {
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
            let trimmed = unsafe {
                SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0) != 0
            };
            TrayStatus {
                platform: "windows-win32-shell_notifyiconw".into(),
                native_tray_registered: self.registered,
                os_working_set_trimmed: trimmed,
                tooltip: self.tooltip.clone(),
            }
        }

        pub fn status(&self) -> TrayStatus {
            TrayStatus {
                platform: "windows-win32-shell_notifyiconw".into(),
                native_tray_registered: self.registered,
                os_working_set_trimmed: false,
                tooltip: self.tooltip.clone(),
            }
        }
    }

    impl Drop for NativeTrayHandle {
        fn drop(&mut self) {
            unsafe {
                if self.registered && !self.hwnd.is_null() {
                    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = self.hwnd;
                    nid.uID = TRAY_UID;
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                }
                if !self.hwnd.is_null() {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::TrayStatus;

    pub struct NativeTrayHandle {
        tooltip: String,
    }

    impl NativeTrayHandle {
        pub fn new(initial_tooltip: &str) -> Self {
            Self {
                tooltip: initial_tooltip.to_string(),
            }
        }

        pub fn update_tooltip(&mut self, tooltip: &str) {
            self.tooltip = tooltip.to_string();
        }

        pub fn trim_process_working_set(&mut self, tooltip: &str) -> TrayStatus {
            self.update_tooltip(tooltip);
            TrayStatus {
                platform: format!("{}-tray-shim", std::env::consts::OS),
                native_tray_registered: false,
                os_working_set_trimmed: false,
                tooltip: self.tooltip.clone(),
            }
        }

        pub fn status(&self) -> TrayStatus {
            TrayStatus {
                platform: format!("{}-tray-shim", std::env::consts::OS),
                native_tray_registered: false,
                os_working_set_trimmed: false,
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
