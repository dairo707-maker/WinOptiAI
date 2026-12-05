use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::DateTime;
use rusqlite::{params, Connection, OpenFlags};
use serde::Deserialize;
use thiserror::Error;

pub const RETENTION_SECONDS: i64 = 7 * 24 * 3600;
pub const SAMPLE_INTERVAL_SECONDS: i64 = 60;
pub const MAX_CHART_POINTS: usize = 720;
pub const RANGE_24H: i64 = 24 * 3600;
pub const RANGE_7D: i64 = RETENTION_SECONDS;

#[derive(Debug, Error)]
pub enum MetricsError {
    #[error("Error SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Error de E/S: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct MetricSample {
    pub ts: i64,
    pub ram_free_gb: f64,
    pub ram_total_gb: f64,
    pub cpu_pct: f64,
    pub cpu_temp_c: Option<f64>,
    pub disk_free_gb: Option<f64>,
    pub app_ram_mb: Option<f64>,
    pub disk_active_pct: Option<f64>,
    pub commit_pct: Option<f64>,
    pub gpu_vram_mb: Option<f64>,
    pub net_kbps: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventCategory {
    Boost,
    Clean,
    Purge,
    Error,
}

#[derive(Debug, Clone)]
pub struct AuditEvent {
    pub ts: f64,
    pub actor: String,
    pub action: String,
    pub detail: String,
    pub freed_mb: f64,
    pub category: Option<EventCategory>,
}

pub fn classify_event(actor: &str, action: &str) -> Option<EventCategory> {
    let a = action.trim().to_lowercase();
    if a == "ai boost" {
        return Some(EventCategory::Boost);
    }
    if actor == "crash_guard" || a.contains("informe de error") || a.contains("cierre inesperado") {
        return Some(EventCategory::Error);
    }
    if a.starts_with("depuracion cuarentena") || a.starts_with("auto-expiracion cuarentena") {
        return Some(EventCategory::Purge);
    }
    let clean_actions = [
        "limpieza temporales",
        "reanudacion sesion",
        "duplicados blake3",
        "autolimpieza duplicados",
        "hardlink ntfs",
        "cuarentena por formato",
        "cuarentena huerfanos",
        "onedrive solo nube",
        "onedrive nube papelera",
    ];
    if clean_actions.contains(&a.as_str()) {
        return Some(EventCategory::Clean);
    }
    None
}

#[derive(Deserialize)]
struct RawAuditLine {
    #[serde(default)]
    timestamp: String,
    #[serde(default)]
    actor: String,
    #[serde(default)]
    action: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    freed_mb: f64,
}

pub fn load_audit_events(audit_path: &Path, since_ts: f64) -> Vec<AuditEvent> {
    let Ok(mut f) = File::open(audit_path) else {
        return Vec::new();
    };
    let max_tail = 4 * 1024 * 1024u64;
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let truncated = size >= max_tail;
    if truncated && f.seek(SeekFrom::Start(size - max_tail)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if f.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text_full = String::from_utf8_lossy(&bytes);
    let text = if truncated {
        text_full.split_once('\n').map(|(_, r)| r).unwrap_or("")
    } else {
        text_full.as_ref()
    };

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(rec) = serde_json::from_str::<RawAuditLine>(trimmed) else {
            continue;
        };
        let key = (
            rec.timestamp.clone(),
            rec.actor.clone(),
            rec.action.clone(),
            rec.detail.clone(),
        );
        if !seen.insert(key) {
            continue;
        }
        let Ok(dt) = DateTime::parse_from_rfc3339(&rec.timestamp) else {
            continue;
        };
        let ts = dt.timestamp() as f64 + (dt.timestamp_subsec_millis() as f64 / 1000.0);
        if ts < since_ts {
            continue;
        }
        let category = classify_event(&rec.actor, &rec.action);
        out.push(AuditEvent {
            ts,
            actor: rec.actor,
            action: rec.action,
            detail: rec.detail,
            freed_mb: rec.freed_mb,
            category,
        });
    }
    out.sort_by(|a, b| a.ts.total_cmp(&b.ts));
    out
}

pub struct MetricsStore {
    pub db_path: PathBuf,
    lock: Mutex<()>,
    readonly: bool,
}

impl MetricsStore {
    pub fn open(db_path: PathBuf) -> Result<Self, MetricsError> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let con = Self::connect_rw(&db_path)?;
        con.execute_batch(
            "CREATE TABLE IF NOT EXISTS samples (
                ts INTEGER PRIMARY KEY,
                ram_free_gb REAL NOT NULL,
                ram_total_gb REAL NOT NULL,
                cpu_pct REAL NOT NULL,
                cpu_temp_c REAL,
                disk_free_gb REAL,
                app_ram_mb REAL,
                disk_active_pct REAL,
                commit_pct REAL,
                gpu_vram_mb REAL,
                net_kbps REAL
            );",
        )?;
        let existing: HashSet<String> = {
            let mut stmt = con.prepare("PRAGMA table_info(samples)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        for col in ["disk_active_pct", "commit_pct", "gpu_vram_mb", "net_kbps"] {
            if !existing.contains(col) {
                con.execute(&format!("ALTER TABLE samples ADD COLUMN {col} REAL"), [])?;
            }
        }
        Ok(Self {
            db_path,
            lock: Mutex::new(()),
            readonly: false,
        })
    }

    pub fn open_readonly(db_path: PathBuf) -> Result<Self, MetricsError> {
        let _con = Self::connect_ro(&db_path)?;
        Ok(Self {
            db_path,
            lock: Mutex::new(()),
            readonly: true,
        })
    }

    fn connect_rw(path: &Path) -> Result<Connection, MetricsError> {
        let con = Connection::open(path)?;
        con.busy_timeout(std::time::Duration::from_secs(5))?;
        con.pragma_update(None, "journal_mode", "WAL")?;
        con.pragma_update(None, "synchronous", "NORMAL")?;
        Ok(con)
    }

    fn connect_ro(path: &Path) -> Result<Connection, MetricsError> {
        let con = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        con.busy_timeout(std::time::Duration::from_secs(2))?;
        Ok(con)
    }

    pub fn add(&self, sample: &MetricSample, now: Option<i64>) -> Result<(), MetricsError> {
        if self.readonly {
            return Ok(());
        }
        let now_s = now.unwrap_or_else(epoch_now);
        let cutoff = now_s - RETENTION_SECONDS;
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let con = Self::connect_rw(&self.db_path)?;
        con.execute(
            "INSERT OR REPLACE INTO samples
             (ts, ram_free_gb, ram_total_gb, cpu_pct, cpu_temp_c, disk_free_gb, app_ram_mb,
              disk_active_pct, commit_pct, gpu_vram_mb, net_kbps)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                sample.ts,
                sample.ram_free_gb,
                sample.ram_total_gb,
                sample.cpu_pct,
                sample.cpu_temp_c,
                sample.disk_free_gb,
                sample.app_ram_mb,
                sample.disk_active_pct,
                sample.commit_pct,
                sample.gpu_vram_mb,
                sample.net_kbps,
            ],
        )?;
        con.execute("DELETE FROM samples WHERE ts < ?1", params![cutoff])?;
        Ok(())
    }

    pub fn count(&self) -> Result<usize, MetricsError> {
        let con = if self.readonly {
            Self::connect_ro(&self.db_path)?
        } else {
            Self::connect_rw(&self.db_path)?
        };
        let c: i64 = con.query_row("SELECT COUNT(*) FROM samples", [], |r| r.get(0))?;
        Ok(c.max(0) as usize)
    }

    pub fn query(
        &self,
        range_seconds: i64,
        now: Option<i64>,
        max_points: usize,
    ) -> Result<Vec<MetricSample>, MetricsError> {
        let end = now.unwrap_or_else(epoch_now);
        let start = end - range_seconds;
        let bucket = SAMPLE_INTERVAL_SECONDS.max(range_seconds / (max_points.max(1) as i64));
        let con = if self.readonly {
            Self::connect_ro(&self.db_path)?
        } else {
            Self::connect_rw(&self.db_path)?
        };
        let mut stmt = con.prepare(
            "SELECT MIN(ts), AVG(ram_free_gb), MAX(ram_total_gb), AVG(cpu_pct), AVG(cpu_temp_c),
                    AVG(disk_free_gb), AVG(app_ram_mb), AVG(disk_active_pct), AVG(commit_pct),
                    AVG(gpu_vram_mb), AVG(net_kbps)
             FROM samples WHERE ts >= ?1 GROUP BY ts / ?2 ORDER BY 1",
        )?;
        let rows = stmt.query_map(params![start, bucket], |r| {
            Ok(MetricSample {
                ts: r.get(0)?,
                ram_free_gb: r.get(1)?,
                ram_total_gb: r.get(2)?,
                cpu_pct: r.get(3)?,
                cpu_temp_c: r.get(4)?,
                disk_free_gb: r.get(5)?,
                app_ram_mb: r.get(6)?,
                disk_active_pct: r.get(7)?,
                commit_pct: r.get(8)?,
                gpu_vram_mb: r.get(9)?,
                net_kbps: r.get(10)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }
}

pub struct MinuteAggregator {
    pub interval: f64,
    first_pending: bool,
    initial_interval: f64,
    started: Option<f64>,
    ram: Vec<f64>,
    cpu: Vec<f64>,
    temp: Vec<f64>,
    disk_act: Vec<f64>,
    commit: Vec<f64>,
    vram: Vec<f64>,
    net: Vec<f64>,
    total_ram: f64,
}

impl MinuteAggregator {
    pub fn new(interval: f64, initial_interval: Option<f64>) -> Self {
        let init = initial_interval.unwrap_or(interval);
        Self {
            interval,
            first_pending: initial_interval.is_some_and(|v| v > 0.0),
            initial_interval: init,
            started: None,
            ram: Vec::new(),
            cpu: Vec::new(),
            temp: Vec::new(),
            disk_act: Vec::new(),
            commit: Vec::new(),
            vram: Vec::new(),
            net: Vec::new(),
            total_ram: 0.0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        ram_free_gb: f64,
        ram_total_gb: f64,
        cpu_pct: f64,
        cpu_temp_c: Option<f64>,
        disk_active_pct: Option<f64>,
        commit_pct: Option<f64>,
        gpu_vram_mb: Option<f64>,
        net_kbps: Option<f64>,
        now: Option<f64>,
    ) -> Option<MetricSample> {
        let ts = now.unwrap_or_else(|| epoch_now() as f64);
        let started = *self.started.get_or_insert(ts);
        self.ram.push(ram_free_gb);
        self.cpu.push(cpu_pct);
        if let Some(t) = cpu_temp_c {
            self.temp.push(t);
        }
        if let Some(d) = disk_active_pct {
            self.disk_act.push(d);
        }
        if let Some(c) = commit_pct {
            self.commit.push(c);
        }
        if let Some(v) = gpu_vram_mb {
            self.vram.push(v);
        }
        if let Some(n) = net_kbps {
            self.net.push(n);
        }
        self.total_ram = ram_total_gb;

        let threshold = if self.first_pending {
            self.initial_interval
        } else {
            self.interval
        };
        if ts - started < threshold {
            return None;
        }
        self.first_pending = false;
        self.started = Some(ts);

        let sample = MetricSample {
            ts: ts as i64,
            ram_free_gb: round_to(avg(&self.ram).unwrap_or(0.0), 3),
            ram_total_gb: self.total_ram,
            cpu_pct: round_to(avg(&self.cpu).unwrap_or(0.0), 2),
            cpu_temp_c: avg(&self.temp).map(|v| round_to(v, 1)),
            disk_free_gb: None,
            app_ram_mb: None,
            disk_active_pct: avg(&self.disk_act).map(|v| round_to(v, 1)),
            commit_pct: avg(&self.commit).map(|v| round_to(v, 1)),
            gpu_vram_mb: avg(&self.vram).map(|v| round_to(v, 1)),
            net_kbps: avg(&self.net).map(|v| round_to(v, 1)),
        };

        self.ram.clear();
        self.cpu.clear();
        self.temp.clear();
        self.disk_act.clear();
        self.commit.clear();
        self.vram.clear();
        self.net.clear();
        Some(sample)
    }
}

fn avg(vals: &[f64]) -> Option<f64> {
    if vals.is_empty() {
        None
    } else {
        Some(vals.iter().sum::<f64>() / (vals.len() as f64))
    }
}

fn round_to(val: f64, decimals: i32) -> f64 {
    let f = 10_f64.powi(decimals);
    (val * f).round() / f
}

pub fn epoch_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
