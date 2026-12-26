//! 进程内存读数（Windows `GetProcessMemoryInfo`，无第三方依赖）。

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
    }

    #[link(name = "psapi")]
    extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    /// 当前进程的工作集（字节）。
    pub fn working_set_bytes() -> Option<usize> {
        let mut counters = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            ..ProcessMemoryCounters::default()
        };
        // SAFETY：计数器结构体按 Win32 约定布局，`cb` 已填结构体大小，进程句柄来自
        // `GetCurrentProcess()`（伪句柄，无需关闭）。
        let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        if ok != 0 {
            Some(counters.working_set_size)
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
mod imp {
    /// 非 Windows 平台不提供读数。
    pub fn working_set_bytes() -> Option<usize> {
        None
    }
}

pub use imp::working_set_bytes;
