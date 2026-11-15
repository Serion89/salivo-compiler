// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Caps the memory of `sf` and every compiler it starts. A runaway compiler that exhausts system
//! commit can crash Windows (it has: CRITICAL_PROCESS_DIED / PAGE_FAULT_IN_NONPAGED_AREA). On
//! Windows the process joins a Job Object with a per-process memory limit that child processes
//! inherit; allocations past the limit fail in that process only. SALIVO_MEM_LIMIT_GB sets the
//! limit (default 8, 0 disables). Other platforms rely on the OS (ulimit) and this is a no-op.

#[cfg(windows)]
pub fn limit_process_tree_memory() {
    use std::ffi::c_void;
    #[repr(C)]
    struct BasicLimit {
        per_process_user_time: i64,
        per_job_user_time: i64,
        limit_flags: u32,
        min_ws: usize,
        max_ws: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }
    #[repr(C)]
    struct ExtendedLimit {
        basic: BasicLimit,
        io: [u64; 6],
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }
    extern "system" {
        fn CreateJobObjectW(attrs: *mut c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            class: i32,
            info: *const c_void,
            len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn GetLastError() -> u32;
    }
    const LIMIT_PROCESS_MEMORY: u32 = 0x100;
    const EXTENDED_LIMIT_INFORMATION: i32 = 9;
    let gb: f64 = std::env::var("SALIVO_MEM_LIMIT_GB")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8.0);
    if gb <= 0.0 {
        return;
    }
    // SAFETY: plain Win32 calls with a correctly laid out JOBOBJECT_EXTENDED_LIMIT_INFORMATION; the
    // job handle is intentionally kept open for the life of the process.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: ExtendedLimit = std::mem::zeroed();
        info.basic.limit_flags = LIMIT_PROCESS_MEMORY;
        info.process_memory_limit = (gb * (1u64 << 30) as f64) as usize;
        let ok = SetInformationJobObject(
            job,
            EXTENDED_LIMIT_INFORMATION,
            &info as *const ExtendedLimit as *const c_void,
            std::mem::size_of::<ExtendedLimit>() as u32,
        );
        let assigned = ok != 0 && AssignProcessToJobObject(job, GetCurrentProcess()) != 0;
        if std::env::var("SALIVO_MEM_LIMIT_TRACE").is_ok() {
            eprintln!(
                "[memlimit] {} GB set={} assigned={} err={}",
                gb,
                ok != 0,
                assigned,
                GetLastError()
            );
        }
    }
}

#[cfg(not(windows))]
pub fn limit_process_tree_memory() {}
