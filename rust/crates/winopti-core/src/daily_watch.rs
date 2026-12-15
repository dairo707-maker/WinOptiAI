//! Vigia diario de solo lectura (horarios 09:00 / 14:00 / 19:00 y deduplicacion 20 h).

use std::collections::BTreeSet;

use chrono::{DateTime, Local, Timelike};
use sha2::{Digest, Sha256};

pub const DEFAULT_WATCH_HOURS: &[u32] = &[9, 14, 19];
pub const JUNK_MIN_BYTES: u64 = 300 * 1024 * 1024;
pub const REPEAT_AFTER_SECS: f64 = 20.0 * 3600.0;

pub const TAB_STORAGE: usize = 1;
pub const TAB_PROCESSES: usize = 2;
pub const TAB_APPS: usize = 4;

#[derive(Debug, Clone, Default)]
pub struct WatchFindings {
    pub app_updates: Vec<String>,
    pub manual_updates: usize,
    pub junk_bytes: u64,
    pub junk_files: usize,
    /// "nombre (PID n)" de huerfanos, ventanas colgadas y restos de instaladores.
    pub stale_processes: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestItem {
    pub key: &'static str,
    pub title: String,
    pub detail: String,
    pub action_tab: usize,
}

pub fn sanitize_hours(raw: &[u32]) -> Vec<u32> {
    let mut set = BTreeSet::new();
    for &h in raw {
        if h <= 23 {
            set.insert(h);
        }
    }
    if set.is_empty() {
        DEFAULT_WATCH_HOURS.to_vec()
    } else {
        set.into_iter().collect()
    }
}

/// Devuelve `'YYYY-MM-DD@HH'` para el horario mas reciente vencido hoy si aun no se ha atendido.
pub fn due_slot(now: DateTime<Local>, hours: &[u32], last_slot: &str) -> Option<String> {
    let cur_h = now.hour();
    let max_passed = sanitize_hours(hours)
        .into_iter()
        .filter(|&h| h <= cur_h)
        .max()?;
    let slot = format!("{}@{max_passed:02}", now.format("%Y-%m-%d"));
    if slot == last_slot {
        None
    } else {
        Some(slot)
    }
}

fn fmt_size(bytes: u64) -> String {
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 {
        format!("{gb:.2} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn build_digest(findings: &WatchFindings, junk_min_bytes: u64) -> Vec<DigestItem> {
    let mut items = Vec::new();
    let n_upd = findings.app_updates.len();
    if n_upd > 0 {
        let mut sample = findings
            .app_updates
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if n_upd > 4 {
            sample.push_str("...");
        }
        let extra = if findings.manual_updates > 0 {
            format!(
                " Otras {} conviene actualizarlas a mano.",
                findings.manual_updates
            )
        } else {
            String::new()
        };
        items.push(DigestItem {
            key: "updates",
            title: format!("{n_upd} aplicación(es) con actualización"),
            detail: format!("{sample}. Abre Aplicaciones y usa 'Actualizar seguras'.{extra}"),
            action_tab: TAB_APPS,
        });
    } else if findings.manual_updates > 0 {
        items.push(DigestItem {
            key: "updates",
            title: format!("{} actualización(es) para revisar", findings.manual_updates),
            detail: "Son entornos de desarrollo o versiones mayores: revisalas en Aplicaciones."
                .to_string(),
            action_tab: TAB_APPS,
        });
    }

    if findings.junk_bytes >= junk_min_bytes {
        items.push(DigestItem {
            key: "junk",
            title: format!("{} en archivos temporales", fmt_size(findings.junk_bytes)),
            detail: format!(
                "{} archivos temporales seguros se pueden depurar. Abre Almacenamiento, pestaña Temporales, para revisarlos (van a Cuarentena).",
                findings.junk_files
            ),
            action_tab: TAB_STORAGE,
        });
    }

    let n_stale = findings.stale_processes.len();
    if n_stale > 0 {
        let mut sample = findings
            .stale_processes
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if n_stale > 4 {
            sample.push_str("...");
        }
        items.push(DigestItem {
            key: "stale",
            title: format!("{n_stale} proceso(s) huérfano(s) o colgado(s)"),
            detail: format!(
                "{sample}. Abre Procesos, pestaña Huérfanos y colgados, para revisarlos; se cierran con confirmación."
            ),
            action_tab: TAB_PROCESSES,
        });
    }
    items
}

pub fn digest_signature(items: &[DigestItem]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let text = items
        .iter()
        .map(|it| format!("{}:{}", it.key, it.title))
        .collect::<Vec<_>>()
        .join("|");
    let digest = Sha256::digest(text.as_bytes());
    let hex_full = format!("{digest:x}");
    hex_full.chars().take(16).collect()
}

pub fn should_send(signature: &str, last_signature: &str, last_sent_ts: f64, now_ts: f64) -> bool {
    if signature.is_empty() {
        return false;
    }
    if signature != last_signature {
        return true;
    }
    (now_ts - last_sent_ts) >= REPEAT_AFTER_SECS
}
