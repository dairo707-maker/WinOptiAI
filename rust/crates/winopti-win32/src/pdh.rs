use std::collections::HashMap;
use std::mem::size_of;

use windows::core::PCWSTR;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT, PDH_FMT_COUNTERVALUE,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA,
};

const PDH_FMT_NOCAP100_BIT: u32 = 0x0000_8000;
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};

use crate::fs::to_wide_null;

#[derive(Debug, Clone, Copy, Default)]
pub struct PerformanceInfoSnapshot {
    pub commit_used_gb: f64,
    pub commit_limit_gb: f64,
    pub commit_pct: f64,
    pub handles: u32,
    pub threads: u32,
}

/// Lee Commit Charge del kernel, identificadores e hilos via `psapi.GetPerformanceInfo` (cero UAC).
pub fn read_performance_info() -> Option<PerformanceInfoSnapshot> {
    let mut info = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    unsafe { GetPerformanceInfo(&mut info, info.cb) }.ok()?;
    let page = (info.PageSize).max(4096) as f64;
    let gb = (1024.0_f64).powi(3);
    let used_gb = (info.CommitTotal as f64 * page) / gb;
    let limit_gb = (info.CommitLimit as f64 * page) / gb;
    let pct = if limit_gb > 0.0 {
        (used_gb * 100.0 / limit_gb).clamp(0.0, 100.0)
    } else {
        0.0
    };
    Some(PerformanceInfoSnapshot {
        commit_used_gb: (used_gb * 100.0).round() / 100.0,
        commit_limit_gb: (limit_gb * 100.0).round() / 100.0,
        commit_pct: (pct * 10.0).round() / 10.0,
        handles: info.HandleCount,
        threads: info.ThreadCount,
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PdhSnapshot {
    pub utility_pct: Option<f64>,
    pub freq_mhz: Option<f64>,
    pub turbo_pct: Option<f64>,
    pub disk_active_pct: Option<f64>,
    pub disk_queue_len: Option<f64>,
    pub disk_read_mb_s: Option<f64>,
    pub disk_write_mb_s: Option<f64>,
    pub commit_pct: Option<f64>,
    pub page_reads_per_sec: Option<f64>,
    pub gpu_vram_shared_mb: Option<f64>,
    pub gpu_util_pct: Option<f64>,
}

/// Lector PDH en ingles independiente del idioma del sistema operativo (`pdh.dll`).
pub struct PdhReader {
    query: isize,
    counters: HashMap<&'static str, isize>,
}

// Los handles PDH no estan ligados a afinidad de hilo tras crearse y se acceden con propiedad unica o Mutex.
unsafe impl Send for PdhReader {}

const COUNTER_PATHS: &[(&str, &str)] = &[
    (
        "utility",
        r"\Processor Information(_Total)\% Processor Utility",
    ),
    (
        "freq",
        r"\Processor Information(_Total)\Processor Frequency",
    ),
    (
        "perf",
        r"\Processor Information(_Total)\% Processor Performance",
    ),
    ("disk_active", r"\PhysicalDisk(_Total)\% Disk Time"),
    (
        "disk_queue",
        r"\PhysicalDisk(_Total)\Current Disk Queue Length",
    ),
    ("disk_read", r"\PhysicalDisk(_Total)\Disk Read Bytes/sec"),
    ("disk_write", r"\PhysicalDisk(_Total)\Disk Write Bytes/sec"),
    ("commit_pct", r"\Memory\% Committed Bytes In Use"),
    ("page_reads", r"\Memory\Page Reads/sec"),
    ("gpu_vram", r"\GPU Adapter Memory(*)\Shared Usage"),
    ("gpu_util", r"\GPU Engine(*)\Utilization Percentage"),
];

impl PdhReader {
    pub fn new() -> Option<Self> {
        let mut query: isize = 0;
        let rc = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if rc != 0 || query == 0 {
            return None;
        }
        let mut counters = HashMap::new();
        for &(key, path) in COUNTER_PATHS {
            let wide = to_wide_null(path);
            let mut ch: isize = 0;
            if unsafe { PdhAddEnglishCounterW(query, PCWSTR(wide.as_ptr()), 0, &mut ch) } == 0
                && ch != 0
            {
                counters.insert(key, ch);
            }
        }
        unsafe {
            let _ = PdhCollectQueryData(query);
        }
        Some(Self { query, counters })
    }

    pub fn active_counter_count(&self) -> usize {
        self.counters.len()
    }

    fn read_double(&self, key: &str) -> Option<f64> {
        let &ch = self.counters.get(key)?;
        let mut val = PDH_FMT_COUNTERVALUE::default();
        let rc = unsafe { PdhGetFormattedCounterValue(ch, PDH_FMT_DOUBLE, None, &mut val) };
        if rc != 0 {
            return None;
        }
        Some(unsafe { val.Anonymous.doubleValue })
    }

    fn read_array_sum(&self, key: &str) -> Option<f64> {
        let &ch = self.counters.get(key)?;
        let mut buf_bytes: u32 = 0;
        let mut count: u32 = 0;
        let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100_BIT);
        let rc1 =
            unsafe { PdhGetFormattedCounterArrayW(ch, fmt, &mut buf_bytes, &mut count, None) };
        if rc1 == 0 {
            return Some(0.0);
        }
        if rc1 != PDH_MORE_DATA || buf_bytes == 0 {
            return None;
        }
        let words = (buf_bytes as usize).div_ceil(size_of::<u64>()).max(1);
        let mut aligned_buf = vec![0u64; words];
        let ptr = aligned_buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let rc2 =
            unsafe { PdhGetFormattedCounterArrayW(ch, fmt, &mut buf_bytes, &mut count, Some(ptr)) };
        if rc2 != 0 {
            return None;
        }
        let items = unsafe { std::slice::from_raw_parts(ptr, count as usize) };
        let mut total = 0.0_f64;
        for item in items {
            if item.FmtValue.CStatus == 0 || item.FmtValue.CStatus == 1 {
                total += unsafe { item.FmtValue.Anonymous.doubleValue }.max(0.0);
            }
        }
        Some(total)
    }

    pub fn collect(&self) -> PdhSnapshot {
        let _ = unsafe { PdhCollectQueryData(self.query) };
        let mib = 1024.0 * 1024.0;
        PdhSnapshot {
            utility_pct: self
                .read_double("utility")
                .filter(|&v| v >= 0.0)
                .map(|v| (v.min(100.0) * 10.0).round() / 10.0),
            freq_mhz: self
                .read_double("freq")
                .filter(|&v| v > 0.0)
                .map(|v| v.round()),
            turbo_pct: self
                .read_double("perf")
                .filter(|&v| v > 0.0)
                .map(|v| v.round()),
            disk_active_pct: self
                .read_double("disk_active")
                .filter(|&v| v >= 0.0)
                .map(|v| (v.min(100.0) * 10.0).round() / 10.0),
            disk_queue_len: self
                .read_double("disk_queue")
                .filter(|&v| v >= 0.0)
                .map(|v| (v * 100.0).round() / 100.0),
            disk_read_mb_s: self
                .read_double("disk_read")
                .map(|v| ((v.max(0.0) / mib) * 100.0).round() / 100.0),
            disk_write_mb_s: self
                .read_double("disk_write")
                .map(|v| ((v.max(0.0) / mib) * 100.0).round() / 100.0),
            commit_pct: self
                .read_double("commit_pct")
                .filter(|&v| v >= 0.0)
                .map(|v| (v.min(100.0) * 10.0).round() / 10.0),
            page_reads_per_sec: self
                .read_double("page_reads")
                .filter(|&v| v >= 0.0)
                .map(|v| (v * 10.0).round() / 10.0),
            gpu_vram_shared_mb: self
                .read_array_sum("gpu_vram")
                .map(|v| ((v / mib) * 10.0).round() / 10.0),
            gpu_util_pct: self
                .read_array_sum("gpu_util")
                .map(|v| (v.min(100.0) * 10.0).round() / 10.0),
        }
    }
}

impl Drop for PdhReader {
    fn drop(&mut self) {
        if self.query != 0 {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_performance_info_and_pdh_counters() {
        let perf = read_performance_info().expect("GetPerformanceInfo must succeed on Windows");
        assert!(perf.commit_limit_gb > 0.0);
        assert!(perf.handles > 0);
        assert!(perf.threads > 0);

        let pdh = PdhReader::new().expect("PdhReader must initialize");
        assert!(pdh.active_counter_count() >= 5);
        std::thread::sleep(std::time::Duration::from_millis(80));
        let snap = pdh.collect();
        assert!(snap.commit_pct.is_some() || snap.utility_pct.is_some());
    }
}
