//! Telemetria en tiempo real con Windows PDH + GetPerformanceInfo + sysinfo y diagnostico SRE de cuellos.

use std::collections::HashMap;
use std::time::Instant;

use sysinfo::{Networks, System};
use winopti_win32::{read_performance_info, PdhReader};

#[derive(Debug, Clone, Default)]
pub struct LiveSystemTelemetry {
    pub cpu_utility_pct: f64,
    pub cpu_freq_mhz: f64,
    pub cpu_turbo_pct: f64,
    pub per_core_pct: Vec<f64>,
    pub cpu_temp_c: Option<f64>,
    pub nvme_temp_c: Option<f64>,
    pub disk_active_pct: f64,
    pub disk_queue_len: f64,
    pub disk_read_mb_s: f64,
    pub disk_write_mb_s: f64,
    pub commit_pct: f64,
    pub commit_used_gb: f64,
    pub commit_limit_gb: f64,
    pub page_reads_per_sec: f64,
    pub handles_count: u32,
    pub threads_count: u32,
    pub gpu_vram_shared_mb: f64,
    pub gpu_util_pct: f64,
    pub net_rx_mb_s: f64,
    pub net_tx_mb_s: f64,
    pub pdh_ok: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BottleneckCode {
    Balanced,
    Elevated,
    DiskIo,
    MemoryCommit,
    Thermal,
    Compute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottleneckTone {
    Ok,
    Warn,
    Risk,
}

#[derive(Debug, Clone)]
pub struct BottleneckDiagnosis {
    pub code: BottleneckCode,
    pub tone: BottleneckTone,
    pub label: &'static str,
    pub detail: String,
    pub action_tab: usize,
}

pub fn diagnose_bottleneck(
    live: &LiveSystemTelemetry,
    ram_used_pct: f64,
    free_ram_gb: f64,
    ram_threshold_gb: f64,
) -> BottleneckDiagnosis {
    if let Some(temp) = live.cpu_temp_c {
        if temp >= 88.0 {
            return BottleneckDiagnosis {
                code: BottleneckCode::Thermal,
                tone: BottleneckTone::Risk,
                label: "Térmica Crítica",
                detail: format!(
                    "CPU a {temp:.0} C (riesgo de estrangulamiento). Activa perfil Frío en Térmica."
                ),
                action_tab: 3,
            };
        }
    }
    if live.disk_active_pct >= 90.0 || live.disk_queue_len >= 4.0 {
        return BottleneckDiagnosis {
            code: BottleneckCode::DiskIo,
            tone: BottleneckTone::Risk,
            label: "Disco Saturado",
            detail: format!(
                "Disco al {:.0}% (cola {:.1}). Revisa procesos en E/S.",
                live.disk_active_pct, live.disk_queue_len
            ),
            action_tab: 2,
        };
    }
    if free_ram_gb < ram_threshold_gb || live.commit_pct >= 88.0 || live.page_reads_per_sec >= 250.0
    {
        let tone = if free_ram_gb < ram_threshold_gb || live.commit_pct >= 92.0 {
            BottleneckTone::Risk
        } else {
            BottleneckTone::Warn
        };
        return BottleneckDiagnosis {
            code: BottleneckCode::MemoryCommit,
            tone,
            label: "Presión Memoria",
            detail: format!(
                "RAM libre {free_ram_gb:.2} GB | Commit {:.0}% | Pag. disco {:.0}/s. Sugerencia: AI Boost.",
                live.commit_pct, live.page_reads_per_sec
            ),
            action_tab: 2,
        };
    }
    if live.cpu_utility_pct >= 90.0 || live.gpu_util_pct >= 90.0 {
        return BottleneckDiagnosis {
            code: BottleneckCode::Compute,
            tone: BottleneckTone::Warn,
            label: "CPU/GPU Alta",
            detail: format!(
                "CPU {:.0}% | GPU {:.0}%. Carga de computo sostenida.",
                live.cpu_utility_pct, live.gpu_util_pct
            ),
            action_tab: 2,
        };
    }
    if live.cpu_temp_c.is_some_and(|t| t >= 75.0)
        || ram_used_pct >= 82.0
        || live.disk_active_pct >= 65.0
    {
        return BottleneckDiagnosis {
            code: BottleneckCode::Elevated,
            tone: BottleneckTone::Warn,
            label: "Carga Media",
            detail: format!(
                "RAM {ram_used_pct:.0}% | Disco {:.0}% | GPU {:.0}%.",
                live.disk_active_pct, live.gpu_util_pct
            ),
            action_tab: 0,
        };
    }
    BottleneckDiagnosis {
        code: BottleneckCode::Balanced,
        tone: BottleneckTone::Ok,
        label: "Fluido",
        detail: format!(
            "Commit {:.0}% | Disco {:.0}% | GPU {:.0}%.",
            live.commit_pct, live.disk_active_pct, live.gpu_util_pct
        ),
        action_tab: 0,
    }
}

pub struct SustainedBottleneckMonitor {
    pub sustain_seconds: f64,
    pub cooldown_seconds: f64,
    active_code: Option<BottleneckCode>,
    started_ts: f64,
    last_alert_ts: HashMap<BottleneckCode, f64>,
}

impl SustainedBottleneckMonitor {
    pub fn new(sustain_seconds: f64, cooldown_seconds: f64) -> Self {
        Self {
            sustain_seconds,
            cooldown_seconds,
            active_code: None,
            started_ts: 0.0,
            last_alert_ts: HashMap::new(),
        }
    }

    pub fn feed(
        &mut self,
        diag: &BottleneckDiagnosis,
        now_secs: f64,
    ) -> Option<BottleneckDiagnosis> {
        let alertable = matches!(
            diag.code,
            BottleneckCode::Thermal | BottleneckCode::DiskIo | BottleneckCode::MemoryCommit
        );
        if !alertable || diag.tone != BottleneckTone::Risk {
            self.active_code = None;
            self.started_ts = 0.0;
            return None;
        }
        if self.active_code != Some(diag.code) {
            self.active_code = Some(diag.code);
            self.started_ts = now_secs;
            return None;
        }
        if (now_secs - self.started_ts) < self.sustain_seconds {
            return None;
        }
        let last = self.last_alert_ts.get(&diag.code).copied().unwrap_or(-1e9);
        if (now_secs - last) < self.cooldown_seconds {
            return None;
        }
        self.last_alert_ts.insert(diag.code, now_secs);
        Some(diag.clone())
    }
}

pub struct TelemetrySampler {
    pdh: Option<PdhReader>,
    sys: System,
    networks: Networks,
    last_sample_at: Option<Instant>,
    elevated_cpu_temp: Option<f64>,
    elevated_nvme_temp: Option<f64>,
}

impl Default for TelemetrySampler {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetrySampler {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_all();
        let networks = Networks::new_with_refreshed_list();
        Self {
            pdh: PdhReader::new(),
            sys,
            networks,
            last_sample_at: None,
            elevated_cpu_temp: None,
            elevated_nvme_temp: None,
        }
    }

    pub fn set_elevated_temps(&mut self, cpu_c: Option<f64>, nvme_c: Option<f64>) {
        self.elevated_cpu_temp = cpu_c;
        self.elevated_nvme_temp = nvme_c;
    }

    pub fn sample(&mut self) -> LiveSystemTelemetry {
        self.sys.refresh_cpu_all();
        let per_core_pct: Vec<f64> = self
            .sys
            .cpus()
            .iter()
            .map(|c| ((c.cpu_usage() as f64) * 10.0).round() / 10.0)
            .collect();
        let fallback_cpu = ((self.sys.global_cpu_usage() as f64) * 10.0).round() / 10.0;
        let fallback_freq = self
            .sys
            .cpus()
            .first()
            .map(|c| c.frequency() as f64)
            .unwrap_or(0.0);

        let now = Instant::now();
        let dt = self
            .last_sample_at
            .map(|prev| now.duration_since(prev).as_secs_f64())
            .unwrap_or(0.0);
        self.last_sample_at = Some(now);

        self.networks.refresh(true);
        let mut net_rx_mb_s = 0.0;
        let mut net_tx_mb_s = 0.0;
        if dt > 0.15 {
            let mut rx_sum = 0u64;
            let mut tx_sum = 0u64;
            for (_, data) in &self.networks {
                rx_sum = rx_sum.saturating_add(data.received());
                tx_sum = tx_sum.saturating_add(data.transmitted());
            }
            let denom = dt * 1024.0 * 1024.0;
            net_rx_mb_s = ((rx_sum as f64 / denom) * 100.0).round() / 100.0;
            net_tx_mb_s = ((tx_sum as f64 / denom) * 100.0).round() / 100.0;
        }

        let pdh_snap = self.pdh.as_ref().map(PdhReader::collect);
        let pdh_ok = pdh_snap
            .as_ref()
            .is_some_and(|s| s.utility_pct.is_some() || s.commit_pct.is_some());
        let pinfo = read_performance_info().unwrap_or_default();

        let (
            utility,
            freq,
            turbo,
            disk_active,
            disk_queue,
            disk_read,
            disk_write,
            mut commit_pct,
            page_reads,
            gpu_vram,
            gpu_util,
        ) = if let Some(s) = pdh_snap {
            (
                s.utility_pct.unwrap_or(fallback_cpu),
                s.freq_mhz.unwrap_or(fallback_freq),
                s.turbo_pct.unwrap_or(100.0),
                s.disk_active_pct.unwrap_or(0.0),
                s.disk_queue_len.unwrap_or(0.0),
                s.disk_read_mb_s.unwrap_or(0.0),
                s.disk_write_mb_s.unwrap_or(0.0),
                s.commit_pct.unwrap_or(0.0),
                s.page_reads_per_sec.unwrap_or(0.0),
                s.gpu_vram_shared_mb.unwrap_or(0.0),
                s.gpu_util_pct.unwrap_or(0.0),
            )
        } else {
            (
                fallback_cpu,
                fallback_freq,
                100.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            )
        };

        if commit_pct <= 0.0 {
            commit_pct = pinfo.commit_pct;
        }

        LiveSystemTelemetry {
            cpu_utility_pct: utility,
            cpu_freq_mhz: freq,
            cpu_turbo_pct: turbo,
            per_core_pct,
            cpu_temp_c: self.elevated_cpu_temp,
            nvme_temp_c: self.elevated_nvme_temp,
            disk_active_pct: disk_active,
            disk_queue_len: disk_queue,
            disk_read_mb_s: disk_read,
            disk_write_mb_s: disk_write,
            commit_pct,
            commit_used_gb: pinfo.commit_used_gb,
            commit_limit_gb: pinfo.commit_limit_gb,
            page_reads_per_sec: page_reads,
            handles_count: pinfo.handles,
            threads_count: pinfo.threads,
            gpu_vram_shared_mb: gpu_vram,
            gpu_util_pct: gpu_util,
            net_rx_mb_s,
            net_tx_mb_s,
            pdh_ok,
        }
    }
}
