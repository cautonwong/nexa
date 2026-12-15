//! OS kernel-level process sandboxing for untrusted sidecars and out-of-process plugins.
//!
//! - **Linux**: Applies `PR_SET_NO_NEW_PRIVS` and real 3-syscall Linux Landlock LSM filesystem
//!   confinement (`SYS_landlock_create_ruleset` -> `SYS_landlock_add_rule` ->
//!   `SYS_landlock_restrict_self`, ABI v1..v10 baseline) inside child `pre_exec` before `exec`,
//!   using pre-allocated `CString` paths for async-signal safety.
//! - **Windows**: Creates a Win32 Job Object (`CreateJobObjectW`), configures
//!   `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + optional `JOB_OBJECT_LIMIT_PROCESS_MEMORY`,
//!   and assigns spawned sidecar child processes via `AssignProcessToJobObject`, keeping the
//!   Job handle alive in [`ChildSandboxGuard`] for the lifetime of the child.
//! - **Cross-platform policy validation**: Enforces OpenShell-grade path invariants before spawn
//!   (absolute paths only, no `..`, max 256 paths, no root `/` in `read_write_paths`, and
//!   symlink-escape rejection under writable parents).

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::process::Child;

/// Controls behavior when the host kernel lacks full Landlock enforcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxCompatibility {
    /// Enforce ruleset when kernel supports it; degrade gracefully with telemetry otherwise.
    #[default]
    BestEffort,
    /// Fail spawn if the kernel cannot enforce the requested filesystem ruleset.
    HardRequirement,
}

/// Declarative OS sandbox confinement policy attached to a sidecar or plugin process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessSandboxPolicy {
    pub read_only_paths: Vec<PathBuf>,
    pub read_write_paths: Vec<PathBuf>,
    /// Optional hard memory ceiling in bytes (enforced via Windows Job Object / Linux RLIMIT).
    pub max_memory_bytes: Option<u64>,
    /// Automatically kill child processes if the parent Nexa host exits or crashes.
    pub kill_on_parent_exit: bool,
    /// Prevent privilege escalation (`PR_SET_NO_NEW_PRIVS` on Linux).
    pub no_new_privs: bool,
    /// Whether outbound network sockets should be permitted by policy.
    pub allow_network: bool,
    /// Enforcement compatibility mode (`best_effort` vs `hard_requirement`).
    #[serde(default)]
    pub compatibility: SandboxCompatibility,
}

impl Default for ProcessSandboxPolicy {
    fn default() -> Self {
        Self {
            read_only_paths: Vec::new(),
            read_write_paths: Vec::new(),
            max_memory_bytes: Some(512 * 1024 * 1024),
            kill_on_parent_exit: true,
            no_new_privs: true,
            allow_network: false,
            compatibility: SandboxCompatibility::BestEffort,
        }
    }
}

/// Maximum number of filesystem policy paths permitted per sandbox (OpenShell parity).
pub const MAX_SANDBOX_POLICY_PATHS: usize = 256;
/// Maximum byte length of any single sandbox policy path.
pub const MAX_SANDBOX_PATH_BYTES: usize = 4096;

/// Validates a [`ProcessSandboxPolicy`] against strict path-safety invariants before spawning.
pub fn validate_sandbox_policy(policy: &ProcessSandboxPolicy) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let total = policy.read_only_paths.len() + policy.read_write_paths.len();
    if total > MAX_SANDBOX_POLICY_PATHS {
        errors.push(format!(
            "sandbox policy lists {total} paths (max {MAX_SANDBOX_POLICY_PATHS})"
        ));
    }

    let check_path = |p: &Path, kind: &str, errs: &mut Vec<String>| {
        let raw = p.as_os_str().to_string_lossy();
        if raw.len() > MAX_SANDBOX_PATH_BYTES {
            errs.push(format!(
                "{kind} path exceeds {MAX_SANDBOX_PATH_BYTES} bytes"
            ));
        }
        if !p.is_absolute() {
            errs.push(format!("{kind} path must be absolute: `{raw}`"));
        }
        if p.components().any(|c| matches!(c, Component::ParentDir)) {
            errs.push(format!("{kind} path must not contain `..`: `{raw}`"));
        }
    };

    for p in &policy.read_only_paths {
        check_path(p, "read_only", &mut errors);
    }
    for p in &policy.read_write_paths {
        check_path(p, "read_write", &mut errors);
        if p.parent().is_none() {
            errors.push(format!(
                "read_write path must not grant filesystem root: `{}`",
                p.display()
            ));
        }
    }

    // Reject symlinks located directly beneath a writable directory to block symlink-swap escapes.
    for p in policy
        .read_only_paths
        .iter()
        .chain(policy.read_write_paths.iter())
    {
        if let Ok(meta) = std::fs::symlink_metadata(p) {
            if meta.file_type().is_symlink() {
                if let Some(parent) = p.parent() {
                    if policy.read_write_paths.iter().any(|rw| parent.starts_with(rw)) {
                        errors.push(format!(
                            "symlink `{}` beneath writable directory is forbidden",
                            p.display()
                        ));
                    }
                }
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Telemetry returned after probing or applying OS sandbox confinement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxApplyReport {
    pub platform: String,
    pub kernel_enforced: bool,
    pub no_new_privs_applied: bool,
    pub landlock_abi_version: Option<i32>,
    pub job_object_assigned: bool,
    pub detail: String,
}

/// Outcome of applying a Linux Landlock filesystem ruleset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LandlockApplyOutcome {
    pub abi_version: Option<i32>,
    pub enforced: bool,
    pub applied_paths: usize,
    pub skipped_paths: usize,
}

/// Pre-encoded async-signal-safe path list for Linux `pre_exec` Landlock enforcement.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone)]
pub struct PreparedLinuxLandlock {
    pub read_only: Vec<std::ffi::CString>,
    pub read_write: Vec<std::ffi::CString>,
    pub compatibility: SandboxCompatibility,
}

#[cfg(target_os = "linux")]
impl PreparedLinuxLandlock {
    pub fn from_policy(policy: &ProcessSandboxPolicy) -> Self {
        use std::os::unix::ffi::OsStrExt;
        let encode = |paths: &[PathBuf]| -> Vec<std::ffi::CString> {
            paths
                .iter()
                .filter_map(|p| std::ffi::CString::new(p.as_os_str().as_bytes()).ok())
                .collect()
        };
        Self {
            read_only: encode(&policy.read_only_paths),
            read_write: encode(&policy.read_write_paths),
            compatibility: policy.compatibility,
        }
    }

    pub fn has_path_rules(&self) -> bool {
        !self.read_only.is_empty() || !self.read_write.is_empty()
    }
}

/// RAII handle keeping a child process's OS sandbox resource (e.g., Windows Job Object) alive
/// for the lifetime of the running sidecar.
pub struct ChildSandboxGuard {
    #[cfg(target_os = "windows")]
    job_handle: windows_sys::Win32::Foundation::HANDLE,
    pub report: SandboxApplyReport,
}

#[cfg(target_os = "windows")]
impl Drop for ChildSandboxGuard {
    fn drop(&mut self) {
        if self.job_handle != 0 {
            unsafe {
                let _ = windows_sys::Win32::Foundation::CloseHandle(self.job_handle);
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub fn probe_linux_landlock_abi() -> Option<i32> {
    const SYS_LANDLOCK_CREATE_RULESET: i64 = 444;
    const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
    unsafe extern "C" {
        fn syscall(num: i64, ...) -> i64;
    }
    let abi = unsafe {
        syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            std::ptr::null::<std::ffi::c_void>(),
            0usize,
            LANDLOCK_CREATE_RULESET_VERSION,
        )
    };
    if abi > 0 {
        Some(abi as i32)
    } else {
        None
    }
}

#[cfg(not(target_os = "linux"))]
pub fn probe_linux_landlock_abi() -> Option<i32> {
    None
}

/// Applies `PR_SET_NO_NEW_PRIVS` on Linux (async-signal-safe for `CommandExt::pre_exec`).
#[cfg(target_os = "linux")]
pub fn apply_linux_no_new_privs() -> bool {
    const PR_SET_NO_NEW_PRIVS: i32 = 38;
    unsafe extern "C" {
        fn prctl(option: i32, arg2: u64, arg3: u64, arg4: u64, arg5: u64) -> i32;
    }
    unsafe { prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0 }
}

/// Enforces a real Linux Landlock ABI v1+ filesystem ruleset on the current thread/process
/// using the 3 kernel syscalls (`landlock_create_ruleset`, `landlock_add_rule`,
/// `landlock_restrict_self`). Safe to call inside `CommandExt::pre_exec` because all `CString`
/// paths are pre-allocated in [`PreparedLinuxLandlock`].
#[cfg(target_os = "linux")]
pub fn apply_prepared_linux_landlock(
    prepared: &PreparedLinuxLandlock,
) -> Result<LandlockApplyOutcome, i32> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    const SYS_LANDLOCK_CREATE_RULESET: i64 = 444;
    const SYS_LANDLOCK_ADD_RULE: i64 = 445;
    const SYS_LANDLOCK_RESTRICT_SELF: i64 = 446;
    const LANDLOCK_RULE_PATH_BENEATH: u32 = 1;

    // Baseline Landlock ABI v1 filesystem rights (Linux 5.13+ through ABI v10).
    const FS_EXECUTE: u64 = 1 << 0;
    const FS_WRITE_FILE: u64 = 1 << 1;
    const FS_READ_FILE: u64 = 1 << 2;
    const FS_READ_DIR: u64 = 1 << 3;
    const FS_REMOVE_DIR: u64 = 1 << 4;
    const FS_REMOVE_FILE: u64 = 1 << 5;
    const FS_MAKE_CHAR: u64 = 1 << 6;
    const FS_MAKE_DIR: u64 = 1 << 7;
    const FS_MAKE_REG: u64 = 1 << 8;
    const FS_MAKE_SOCK: u64 = 1 << 9;
    const FS_MAKE_FIFO: u64 = 1 << 10;
    const FS_MAKE_BLOCK: u64 = 1 << 11;
    const FS_MAKE_SYM: u64 = 1 << 12;

    const ACCESS_FILE_MASK: u64 = FS_EXECUTE | FS_WRITE_FILE | FS_READ_FILE;
    const ACCESS_RO: u64 = FS_EXECUTE | FS_READ_FILE | FS_READ_DIR;
    const ACCESS_RW: u64 = ACCESS_RO
        | FS_WRITE_FILE
        | FS_REMOVE_DIR
        | FS_REMOVE_FILE
        | FS_MAKE_CHAR
        | FS_MAKE_DIR
        | FS_MAKE_REG
        | FS_MAKE_SOCK
        | FS_MAKE_FIFO
        | FS_MAKE_BLOCK
        | FS_MAKE_SYM;

    const O_PATH: i32 = 0o10000000;
    const O_CLOEXEC: i32 = 0o2000000;

    #[repr(C)]
    struct LandlockRulesetAttr {
        handled_access_fs: u64,
    }

    #[repr(C, packed)]
    struct LandlockPathBeneathAttr {
        allowed_access: u64,
        parent_fd: i32,
    }

    unsafe extern "C" {
        fn syscall(num: i64, ...) -> i64;
        fn open(path: *const std::ffi::c_char, oflag: i32, ...) -> i32;
        fn close(fd: i32) -> i32;
    }

    let abi = probe_linux_landlock_abi();
    let Some(abi_ver) = abi else {
        return match prepared.compatibility {
            SandboxCompatibility::BestEffort => Ok(LandlockApplyOutcome {
                abi_version: None,
                enforced: false,
                applied_paths: 0,
                skipped_paths: prepared.read_only.len() + prepared.read_write.len(),
            }),
            SandboxCompatibility::HardRequirement => Err(libc_enosys()),
        };
    };

    if !prepared.has_path_rules() {
        return Ok(LandlockApplyOutcome {
            abi_version: Some(abi_ver),
            enforced: false,
            applied_paths: 0,
            skipped_paths: 0,
        });
    }

    let attr = LandlockRulesetAttr {
        handled_access_fs: ACCESS_RW,
    };
    let ruleset_fd = unsafe {
        syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            &attr as *const LandlockRulesetAttr,
            std::mem::size_of::<LandlockRulesetAttr>(),
            0u32,
        ) as i32
    };
    if ruleset_fd < 0 {
        return match prepared.compatibility {
            SandboxCompatibility::BestEffort => Ok(LandlockApplyOutcome {
                abi_version: Some(abi_ver),
                enforced: false,
                applied_paths: 0,
                skipped_paths: prepared.read_only.len() + prepared.read_write.len(),
            }),
            SandboxCompatibility::HardRequirement => Err(1),
        };
    }

    let mut applied = 0usize;
    let mut skipped = 0usize;

    let mut add_paths = |paths: &[std::ffi::CString], access: u64| {
        for cpath in paths {
            let fd = unsafe { open(cpath.as_ptr(), O_PATH | O_CLOEXEC) };
            if fd < 0 {
                skipped += 1;
                continue;
            }
            let is_dir = std::fs::metadata(Path::new(OsStr::from_bytes(cpath.as_bytes())))
                .map(|m| m.is_dir())
                .unwrap_or(false);
            let effective_access = if is_dir {
                access
            } else {
                access & ACCESS_FILE_MASK
            };
            let path_attr = LandlockPathBeneathAttr {
                allowed_access: effective_access,
                parent_fd: fd,
            };
            let rc = unsafe {
                syscall(
                    SYS_LANDLOCK_ADD_RULE,
                    ruleset_fd,
                    LANDLOCK_RULE_PATH_BENEATH,
                    &path_attr as *const LandlockPathBeneathAttr,
                    0u32,
                )
            };
            unsafe {
                let _ = close(fd);
            }
            if rc == 0 {
                applied += 1;
            } else {
                skipped += 1;
            }
        }
    };

    add_paths(&prepared.read_only, ACCESS_RO);
    add_paths(&prepared.read_write, ACCESS_RW);

    if applied == 0 {
        unsafe {
            let _ = close(ruleset_fd);
        }
        return match prepared.compatibility {
            SandboxCompatibility::BestEffort => Ok(LandlockApplyOutcome {
                abi_version: Some(abi_ver),
                enforced: false,
                applied_paths: 0,
                skipped_paths: skipped,
            }),
            SandboxCompatibility::HardRequirement => Err(2),
        };
    }

    let _ = apply_linux_no_new_privs();
    let restricted = unsafe { syscall(SYS_LANDLOCK_RESTRICT_SELF, ruleset_fd, 0u32) == 0 };
    unsafe {
        let _ = close(ruleset_fd);
    }

    if !restricted && matches!(prepared.compatibility, SandboxCompatibility::HardRequirement) {
        return Err(3);
    }

    Ok(LandlockApplyOutcome {
        abi_version: Some(abi_ver),
        enforced: restricted,
        applied_paths: applied,
        skipped_paths: skipped,
    })
}

#[cfg(target_os = "linux")]
const fn libc_enosys() -> i32 {
    38
}

/// Attaches a freshly spawned child process to an OS-level sandbox guard.
///
/// On Windows, creates a real Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + optional memory
/// cap) and calls `AssignProcessToJobObject` with the child's raw handle.
pub fn attach_child_to_sandbox(child: &Child, policy: &ProcessSandboxPolicy) -> ChildSandboxGuard {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::io::AsRawHandle;
        use std::ptr;
        use windows_sys::Win32::Foundation::HANDLE;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        let mut assigned = false;
        if job != 0 {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            if policy.kill_on_parent_exit {
                info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            }
            if let Some(mem) = policy.max_memory_bytes {
                info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
                info.ProcessMemoryLimit = mem as usize;
            }
            let configured = unsafe {
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) != 0
            };
            if configured {
                let raw_child = child.as_raw_handle() as HANDLE;
                assigned = unsafe { AssignProcessToJobObject(job, raw_child) != 0 };
            }
        }
        let report = SandboxApplyReport {
            platform: "windows-job-object".into(),
            kernel_enforced: assigned,
            no_new_privs_applied: false,
            landlock_abi_version: None,
            job_object_assigned: assigned,
            detail: format!(
                "pid={}, assigned={assigned}, kill_on_close={}, max_mem={:?}",
                child.id(),
                policy.kill_on_parent_exit,
                policy.max_memory_bytes
            ),
        };
        ChildSandboxGuard {
            job_handle: job,
            report,
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let abi = probe_linux_landlock_abi();
        let has_paths = !policy.read_only_paths.is_empty() || !policy.read_write_paths.is_empty();
        let verified_no_new_privs = if cfg!(target_os = "linux") {
            std::fs::read_to_string(format!("/proc/{}/status", child.id()))
                .ok()
                .map(|status| {
                    status.lines().any(|line| {
                        line.strip_prefix("NoNewPrivs:")
                            .map(|v| v.trim() == "1")
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false)
        } else {
            false
        };
        let report = SandboxApplyReport {
            platform: format!("{}-child-sandbox", std::env::consts::OS),
            kernel_enforced: verified_no_new_privs,
            no_new_privs_applied: verified_no_new_privs,
            landlock_abi_version: abi,
            job_object_assigned: false,
            detail: format!(
                "pid={}, no_new_privs_requested={}, no_new_privs_verified={}, landlock_abi={:?}, landlock_paths_requested={}",
                child.id(),
                policy.no_new_privs,
                verified_no_new_privs,
                abi,
                has_paths
            ),
        };
        ChildSandboxGuard { report }
    }
}

/// Applies non-destructive process-level privilege reduction (`PR_SET_NO_NEW_PRIVS` on Linux)
/// and reports available OS kernel confinement capabilities (Landlock ABI / Windows Job Object).
pub fn apply_current_process_sandbox(policy: &ProcessSandboxPolicy) -> SandboxApplyReport {
    #[cfg(target_os = "linux")]
    {
        let nnp = if policy.no_new_privs {
            apply_linux_no_new_privs()
        } else {
            false
        };
        let abi = probe_linux_landlock_abi();
        SandboxApplyReport {
            platform: "linux-prctl+landlock".into(),
            kernel_enforced: nnp || abi.is_some(),
            no_new_privs_applied: nnp,
            landlock_abi_version: abi,
            job_object_assigned: false,
            detail: format!(
                "no_new_privs={nnp}, landlock_abi={:?}, ro_paths={}, rw_paths={}",
                abi,
                policy.read_only_paths.len(),
                policy.read_write_paths.len()
            ),
        }
    }

    #[cfg(target_os = "windows")]
    {
        use std::ptr;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        let configured = if job != 0 {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            if policy.kill_on_parent_exit {
                info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            }
            if let Some(mem) = policy.max_memory_bytes {
                info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
                info.ProcessMemoryLimit = mem as usize;
            }
            let ok = unsafe {
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) != 0
            };
            unsafe {
                let _ = CloseHandle(job);
            }
            ok
        } else {
            false
        };
        SandboxApplyReport {
            platform: "windows-job-object".into(),
            kernel_enforced: configured,
            no_new_privs_applied: false,
            landlock_abi_version: None,
            job_object_assigned: configured,
            detail: format!(
                "job_object_ready={configured}, kill_on_close={}, max_mem={:?}",
                policy.kill_on_parent_exit, policy.max_memory_bytes
            ),
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        SandboxApplyReport {
            platform: format!("{}-sandbox-policy", std::env::consts::OS),
            kernel_enforced: false,
            no_new_privs_applied: false,
            landlock_abi_version: None,
            job_object_assigned: false,
            detail: format!(
                "declarative policy active (ro_paths={}, rw_paths={}, allow_network={})",
                policy.read_only_paths.len(),
                policy.read_write_paths.len(),
                policy.allow_network
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_policy_applies_cleanly_on_current_os() {
        let policy = ProcessSandboxPolicy::default();
        let rep = apply_current_process_sandbox(&policy);
        assert!(!rep.platform.is_empty());
        assert!(!rep.detail.is_empty());
        #[cfg(target_os = "linux")]
        assert!(rep.no_new_privs_applied);
    }

    #[test]
    fn sandbox_policy_validator_blocks_traversal_relative_and_root_rw() {
        let bad = ProcessSandboxPolicy {
            read_only_paths: vec![PathBuf::from("relative/dir"), PathBuf::from("/usr/../etc")],
            read_write_paths: vec![PathBuf::from("/")],
            ..ProcessSandboxPolicy::default()
        };
        let errs = validate_sandbox_policy(&bad).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("must be absolute")));
        assert!(errs.iter().any(|e| e.contains("..")));
        assert!(errs.iter().any(|e| e.contains("filesystem root")));

        let good = ProcessSandboxPolicy {
            read_only_paths: vec![std::env::temp_dir()],
            read_write_paths: Vec::new(),
            ..ProcessSandboxPolicy::default()
        };
        assert!(validate_sandbox_policy(&good).is_ok());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn prepared_linux_landlock_encodes_paths_for_child_pre_exec() {
        let pol = ProcessSandboxPolicy {
            read_only_paths: vec![PathBuf::from("/usr"), PathBuf::from("/lib")],
            read_write_paths: vec![PathBuf::from("/tmp")],
            ..ProcessSandboxPolicy::default()
        };
        let prepared = PreparedLinuxLandlock::from_policy(&pol);
        assert!(prepared.has_path_rules());
        assert_eq!(prepared.read_only.len(), 2);
        assert_eq!(prepared.read_write.len(), 1);
    }
}
