use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use winopti_win32::get_memory_snapshot;

use crate::safety_guard::{atomic_write_text, default_app_data_dir, SafetyError};

pub const DUPLICATE_WINDOW_SECONDS: f64 = 2.0;

/// MB libres que debe reportar un alivio automatico para considerarlo efectivo. Por debajo,
/// la pausa antes del siguiente intento se alarga para no repetir el ciclo cada 5 minutos.
pub const RELIEF_EFFECTIVE_MIN_MB: f64 = 64.0;

/// GB por encima del umbral que deben quedar libres para reiniciar la pausa adaptativa: si solo
/// se roza el umbral, el siguiente episodio seguira midiendo contra la misma presion.
pub const RELIEF_RECOVERY_MARGIN_GB: f64 = 0.25;

/// Multiplicadores de la pausa normal (hysteresis_seconds) segun alivios seguidos sin efecto:
/// el primero y el segundo mantienen 5 min; desde el segundo consecutivo crece a 15, 30 y 60 min.
const RELIEF_BACKOFF_FACTORS: [u64; 5] = [1, 1, 3, 6, 12];

pub fn recommended_ram_threshold_gb() -> f64 {
    let mem = get_memory_snapshot();
    if mem.total_gb > 0.5 {
        ((mem.total_gb * 0.115) * 10.0).round() / 10.0
    } else {
        1.8
    }
    .clamp(1.2, 4.0)
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SREPolicyConfig {
    pub auto_ram_relief_enabled: bool,
    pub ram_threshold_gb: f64,
    pub hysteresis_seconds: u64,
    pub consecutive_breaches_required: u32,
    pub auto_ecoqos_background_browsers: bool,
    pub storage_alert_threshold_gb: f64,
    pub start_minimized_to_tray: bool,
    #[serde(default = "default_true")]
    pub floating_hud_enabled: bool,
    pub active_thermal_profile: String,
    pub theme_mode: String,
    pub language: String,
    pub completed_audit_actions: Vec<String>,
    pub onboarding_completed: bool,
    pub last_quick_check_at: String,
    pub auto_check_updates: bool,
    pub last_notified_version: String,
    /// Ultima version cuyas Novedades vio la persona (se abren solas una vez tras actualizar).
    pub last_seen_version: String,
    pub last_update_check_ts: f64,
    pub table_column_widths: HashMap<String, Vec<i32>>,
    pub daily_watch_enabled: bool,
    pub daily_watch_hours: Vec<u32>,
    pub daily_watch_last_slot: String,
    pub daily_watch_last_signature: String,
    pub daily_watch_last_sent_ts: f64,
    /// Animaciones propias de la app (transiciones y barras que se mueven). Tambien se apagan
    /// solas si Windows las tiene apagadas o esta el ahorro de bateria (ventana Configuracion).
    pub animations_enabled: bool,
    /// Ultima alerta de disco C: casi lleno (segundos desde 1970): como mucho una al dia.
    pub last_disk_alert_ts: f64,
}

impl Default for SREPolicyConfig {
    fn default() -> Self {
        Self {
            auto_ram_relief_enabled: true,
            ram_threshold_gb: 1.8,
            hysteresis_seconds: 300,
            consecutive_breaches_required: 3,
            auto_ecoqos_background_browsers: true,
            storage_alert_threshold_gb: 2.0,
            start_minimized_to_tray: false,
            floating_hud_enabled: true,
            active_thermal_profile: "balanced".to_string(),
            theme_mode: "dark".to_string(),
            language: "es".to_string(),
            completed_audit_actions: Vec::new(),
            onboarding_completed: false,
            last_quick_check_at: String::new(),
            auto_check_updates: true,
            last_notified_version: String::new(),
            last_seen_version: String::new(),
            last_update_check_ts: 0.0,
            table_column_widths: HashMap::new(),
            daily_watch_enabled: true,
            daily_watch_hours: vec![9, 14, 19],
            daily_watch_last_slot: String::new(),
            daily_watch_last_signature: String::new(),
            daily_watch_last_sent_ts: 0.0,
            animations_enabled: true,
            last_disk_alert_ts: 0.0,
        }
    }
}

/// Pausa entre dos alertas de disco casi lleno.
pub const DISK_ALERT_EVERY_SECS: f64 = 24.0 * 3600.0;

/// Toca avisar que C: esta casi lleno: la alerta esta encendida (umbral mayor que 0), hay un dato
/// real del disco, queda menos libre que el umbral y paso un dia desde la ultima alerta (o el
/// reloj del equipo retrocedio).
pub fn disk_alert_due(
    threshold_gb: f64,
    free_gb: f64,
    total_gb: f64,
    last_alert_ts: f64,
    now_ts: f64,
) -> bool {
    threshold_gb > 0.0
        && total_gb > 0.0
        && free_gb < threshold_gb
        && (now_ts - last_alert_ts >= DISK_ALERT_EVERY_SECS || now_ts < last_alert_ts)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub timestamp: String,
    pub actor: String,
    pub action: String,
    pub detail: String,
    #[serde(default)]
    pub freed_mb: f64,
}

pub struct SREPolicyEngine {
    pub app_dir: PathBuf,
    pub config_path: PathBuf,
    pub audit_path: PathBuf,
    pub config: SREPolicyConfig,
    breach_streak: u32,
    relief_misses: u32,
    last_auto_relief_ts: f64,
    epoch_ref: Instant,
}

impl SREPolicyEngine {
    pub fn new(app_dir: Option<&Path>) -> Result<Self, SafetyError> {
        let dir = app_dir
            .map(PathBuf::from)
            .unwrap_or_else(default_app_data_dir);
        fs::create_dir_all(&dir)?;
        let config_path = dir.join("config.json");
        let audit_path = dir.join("audit.jsonl");
        let config = Self::load_config_from(&config_path);
        Ok(Self {
            app_dir: dir,
            config_path,
            audit_path,
            config,
            breach_streak: 0,
            relief_misses: 0,
            last_auto_relief_ts: 0.0,
            epoch_ref: Instant::now(),
        })
    }

    /// Abre configuracion y rutas en modo solo lectura sin crear ni modificar archivos en disco.
    pub fn open_readonly(app_dir: Option<&Path>) -> Self {
        let dir = app_dir
            .map(PathBuf::from)
            .unwrap_or_else(default_app_data_dir);
        let config_path = dir.join("config.json");
        let audit_path = dir.join("audit.jsonl");
        let config = Self::load_config_from(&config_path);
        Self {
            app_dir: dir,
            config_path,
            audit_path,
            config,
            breach_streak: 0,
            relief_misses: 0,
            last_auto_relief_ts: 0.0,
            epoch_ref: Instant::now(),
        }
    }

    pub fn load_config_from(path: &Path) -> SREPolicyConfig {
        if !path.exists() {
            return SREPolicyConfig {
                ram_threshold_gb: recommended_ram_threshold_gb(),
                ..SREPolicyConfig::default()
            };
        }
        let Ok(raw) = fs::read_to_string(path) else {
            return SREPolicyConfig::default();
        };
        serde_json::from_str::<SREPolicyConfig>(&raw).unwrap_or_default()
    }

    pub fn save_config(&self) -> Result<(), SafetyError> {
        let json = serde_json::to_string_pretty(&self.config)?;
        atomic_write_text(&self.config_path, &json)
    }

    pub fn evaluate_ram_pressure(&mut self, free_ram_gb: f64, now_secs: Option<f64>) -> bool {
        if !self.config.auto_ram_relief_enabled {
            self.breach_streak = 0;
            return false;
        }
        let ts = now_secs.unwrap_or_else(|| self.epoch_ref.elapsed().as_secs_f64());
        if free_ram_gb < self.config.ram_threshold_gb {
            self.breach_streak += 1;
        } else {
            self.breach_streak = 0;
            // La presion de RAM se despejo con holgura: el proximo episodio vuelve a probar con la
            // pausa normal. Si solo se supera el umbral por poco, se conserva la pausa ampliada.
            if free_ram_gb >= self.config.ram_threshold_gb + RELIEF_RECOVERY_MARGIN_GB {
                self.relief_misses = 0;
            }
            return false;
        }
        if self.breach_streak < self.config.consecutive_breaches_required {
            return false;
        }
        if self.last_auto_relief_ts > 0.0
            && (ts - self.last_auto_relief_ts) < (self.current_relief_cooldown_secs() as f64)
        {
            self.breach_streak = 0;
            return false;
        }
        self.last_auto_relief_ts = ts;
        self.breach_streak = 0;
        true
    }

    /// Pausa actual antes del proximo alivio automatico: crece con cada intento seguido que no
    /// libero memoria util y vuelve a la normal cuando uno funciona o la presion desaparece.
    pub fn current_relief_cooldown_secs(&self) -> u64 {
        let idx = (self.relief_misses as usize).min(RELIEF_BACKOFF_FACTORS.len() - 1);
        self.config
            .hysteresis_seconds
            .saturating_mul(RELIEF_BACKOFF_FACTORS[idx])
    }

    /// Retroalimentacion tras terminar un alivio automatico: si libero menos de
    /// RELIEF_EFFECTIVE_MIN_MB se cuenta como intento sin efecto; si libero mas, reinicia la pausa.
    pub fn record_auto_relief_outcome(&mut self, freed_mb: f64) {
        if freed_mb >= RELIEF_EFFECTIVE_MIN_MB {
            self.relief_misses = 0;
        } else {
            self.relief_misses = self.relief_misses.saturating_add(1);
        }
    }

    pub fn record_audit_event(
        &self,
        actor: &str,
        action: &str,
        detail: &str,
        freed_mb: f64,
    ) -> Result<(), SafetyError> {
        let now = Local::now();
        if self.is_recent_duplicate(actor, action, detail, &now) {
            return Ok(());
        }
        let entry = AuditRecord {
            timestamp: now.to_rfc3339(),
            actor: actor.to_string(),
            action: action.to_string(),
            detail: detail.to_string(),
            freed_mb: (freed_mb * 100.0).round() / 100.0,
        };
        let line = serde_json::to_string(&entry)?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.audit_path)?;
        writeln!(f, "{line}")?;
        Ok(())
    }

    fn is_recent_duplicate(
        &self,
        actor: &str,
        action: &str,
        detail: &str,
        now: &DateTime<Local>,
    ) -> bool {
        let Ok(mut f) = OpenOptions::new().read(true).open(&self.audit_path) else {
            return false;
        };
        let Ok(len) = f.metadata().map(|m| m.len()) else {
            return false;
        };
        let start = len.saturating_sub(8192);
        if f.seek(SeekFrom::Start(start)).is_err() {
            return false;
        }
        let mut buf = String::new();
        if f.read_to_string(&mut buf).is_err() {
            return false;
        }
        let Some(last_line) = buf.lines().rev().find(|l| !l.trim().is_empty()) else {
            return false;
        };
        let Ok(last) = serde_json::from_str::<AuditRecord>(last_line) else {
            return false;
        };
        if last.actor != actor || last.action != action || last.detail != detail {
            return false;
        }
        let Ok(prev) = DateTime::parse_from_rfc3339(&last.timestamp) else {
            return false;
        };
        (now.timestamp_millis() - prev.timestamp_millis()).abs() as f64 / 1000.0
            < DUPLICATE_WINDOW_SECONDS
    }

    pub fn read_recent_audit(&self, limit: usize) -> Vec<AuditRecord> {
        let Ok(raw) = fs::read_to_string(&self.audit_path) else {
            return Vec::new();
        };
        let mut items: Vec<AuditRecord> = raw
            .lines()
            .rev()
            .filter(|l| !l.trim().is_empty())
            .take(limit)
            .filter_map(|l| serde_json::from_str::<AuditRecord>(l).ok())
            .collect();
        items.shrink_to_fit();
        items
    }
}
