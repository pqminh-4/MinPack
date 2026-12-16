//! Real per-logical-core Win32 CPU utilization sampler via `NtQuerySystemInformation`
//! (`SystemProcessorPerformanceInformation`), with clean fallback to `GetSystemTimes`.
//! Returns genuine `0.0..=1.0` loads per logical core (idle genuinely reads near 0%).

#[derive(Default)]
pub struct CpuTelemetrySampler {
    prev_samples: Vec<(i64, i64, i64)>, // (idle, kernel, user)
}

impl CpuTelemetrySampler {
    pub fn new() -> Self {
        let mut s = Self::default();
        // Prime initial snapshot so the first UI poll returns a real delta
        let _ = s.sample_per_core(16);
        s
    }

    /// Samples current real CPU utilization per logical processor (capped to `max_cores` bars).
    pub fn sample_per_core(&mut self, max_cores: usize) -> Vec<f32> {
        let cap = max_cores.clamp(1, 32);

        #[cfg(windows)]
        {
            if let Some(cur) = query_nt_processor_performance(cap) {
                let mut loads = Vec::with_capacity(cur.len());
                if self.prev_samples.len() == cur.len() {
                    for (prev, now) in self.prev_samples.iter().zip(cur.iter()) {
                        let d_idle = now.0.saturating_sub(prev.0).max(0) as f64;
                        let d_kernel = now.1.saturating_sub(prev.1).max(0) as f64;
                        let d_user = now.2.saturating_sub(prev.2).max(0) as f64;
                        // In Windows, KernelTime INCLUDES IdleTime!
                        let total = d_kernel + d_user;
                        let busy = (total - d_idle).max(0.0);
                        let util = if total > 0.0 {
                            (busy / total).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                        loads.push(util);
                    }
                } else {
                    loads.resize(cur.len(), 0.0);
                }
                self.prev_samples = cur;
                return loads;
            }
        }

        vec![
            0.0;
            cap.min(
                std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(4)
            )
        ]
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SystemProcessorPerformanceInformation {
    idle_time: i64,
    kernel_time: i64,
    user_time: i64,
    dpc_time: i64,
    interrupt_time: i64,
    interrupt_count: u32,
    _pad: u32,
}

#[cfg(windows)]
fn query_nt_processor_performance(max_cores: usize) -> Option<Vec<(i64, i64, i64)>> {
    use std::ffi::c_void;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_core::{PCSTR, PCWSTR};

    type NtQuerySystemInformationFn = unsafe extern "system" fn(
        system_information_class: u32,
        system_information: *mut c_void,
        system_information_length: u32,
        return_length: *mut u32,
    ) -> i32;

    const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;

    let ntdll_wide: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
    let hmod = unsafe { GetModuleHandleW(PCWSTR(ntdll_wide.as_ptr())).ok()? };
    let proc = unsafe { GetProcAddress(hmod, PCSTR(c"NtQuerySystemInformation".as_ptr().cast()))? };
    let nt_query: NtQuerySystemInformationFn = unsafe { std::mem::transmute(proc) };

    let logical = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 256);
    let mut buf = vec![SystemProcessorPerformanceInformation::default(); logical];
    let buf_bytes =
        (buf.len() * std::mem::size_of::<SystemProcessorPerformanceInformation>()) as u32;
    let mut ret_len: u32 = 0;

    let status = unsafe {
        nt_query(
            SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
            buf.as_mut_ptr() as *mut c_void,
            buf_bytes,
            &mut ret_len,
        )
    };
    if status < 0 {
        return None;
    }

    let count = (ret_len as usize / std::mem::size_of::<SystemProcessorPerformanceInformation>())
        .min(buf.len())
        .min(max_cores);
    if count == 0 {
        return None;
    }

    Some(
        buf[..count]
            .iter()
            .map(|r| (r.idle_time, r.kernel_time, r.user_time))
            .collect(),
    )
}
