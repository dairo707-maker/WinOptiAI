//! Centro de notificaciones persistente (`notifications.json`) y consejero SRE de bajo ruido.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::safety_guard::{atomic_write_text, default_app_data_dir, SafetyError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationItem {
    pub notif_id: String,
    pub timestamp: String,
    pub kind: String, // "COMPLETADO" | "SUGERENCIA" | "AVISO" | "ERROR"
    pub title: String,
    pub detail: String,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub action_tab: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvisorSuggestion {
    pub title: String,
    pub detail: String,
    pub action_tab: usize,
}

pub struct NotificationCenter {
    pub app_dir: PathBuf,
    pub file_path: PathBuf,
    pub max_items: usize,
    items: Vec<NotificationItem>,
}

impl NotificationCenter {
    pub fn new(app_dir: Option<&Path>, max_items: usize) -> Result<Self, SafetyError> {
        let dir = app_dir
            .map(PathBuf::from)
            .unwrap_or_else(default_app_data_dir);
        fs::create_dir_all(&dir)?;
        let file_path = dir.join("notifications.json");
        let items = Self::load_from(&file_path);
        Ok(Self {
            app_dir: dir,
            file_path,
            max_items,
            items,
        })
    }

    pub fn open_readonly(app_dir: Option<&Path>) -> Self {
        let dir = app_dir
            .map(PathBuf::from)
            .unwrap_or_else(default_app_data_dir);
        let file_path = dir.join("notifications.json");
        let items = Self::load_from(&file_path);
        Self {
            app_dir: dir,
            file_path,
            max_items: 80,
            items,
        }
    }

    fn load_from(path: &Path) -> Vec<NotificationItem> {
        let Ok(raw) = fs::read_to_string(path) else {
            return Vec::new();
        };
        serde_json::from_str::<Vec<NotificationItem>>(&raw).unwrap_or_default()
    }

    fn save(&self) -> Result<(), SafetyError> {
        if let Some(parent) = self.file_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.items)?;
        atomic_write_text(&self.file_path, &json)
    }

    pub fn list_items(&self) -> &[NotificationItem] {
        &self.items
    }

    pub fn unread_count(&self) -> usize {
        self.items.iter().filter(|x| !x.read).count()
    }

    pub fn add(
        &mut self,
        kind: &str,
        title: &str,
        detail: &str,
        action_tab: Option<usize>,
    ) -> Result<NotificationItem, SafetyError> {
        let uid = Uuid::new_v4().simple().to_string();
        let item = NotificationItem {
            notif_id: uid[..10].to_string(),
            timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            kind: kind.to_string(),
            title: title.to_string(),
            detail: detail.to_string(),
            read: false,
            action_tab,
        };
        self.items.insert(0, item.clone());
        self.items.truncate(self.max_items);
        self.save()?;
        Ok(item)
    }

    pub fn mark_all_read(&mut self) -> Result<bool, SafetyError> {
        let mut changed = false;
        for item in &mut self.items {
            if !item.read {
                item.read = true;
                changed = true;
            }
        }
        if changed {
            self.save()?;
        }
        Ok(changed)
    }

    pub fn remove(&mut self, notif_id: &str) -> Result<bool, SafetyError> {
        let before = self.items.len();
        self.items.retain(|x| x.notif_id != notif_id);
        if self.items.len() != before {
            self.save()?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn clear_all(&mut self) -> Result<(), SafetyError> {
        self.items.clear();
        self.save()
    }
}

pub struct PeriodicAdvisor {
    pub cooldown_seconds: f64,
    last_sent: HashMap<&'static str, f64>,
}

impl PeriodicAdvisor {
    pub fn new(cooldown_seconds: f64) -> Self {
        Self {
            cooldown_seconds,
            last_sent: HashMap::new(),
        }
    }

    fn can_emit(&mut self, category: &'static str, now: f64) -> bool {
        let prev = self.last_sent.get(category).copied().unwrap_or(-1e9);
        if (now - prev) >= self.cooldown_seconds {
            self.last_sent.insert(category, now);
            true
        } else {
            false
        }
    }

    pub fn evaluate(
        &mut self,
        free_ram_gb: f64,
        ram_threshold_gb: f64,
        temp_junk_gb: f64,
        zombie_count: usize,
        zombie_ram_mb: f64,
        now_secs: f64,
    ) -> Vec<AdvisorSuggestion> {
        let mut out = Vec::new();
        if temp_junk_gb >= 1.5 && self.can_emit("junk", now_secs) {
            out.push(AdvisorSuggestion {
                title: "Temporales acumulando espacio".to_string(),
                detail: format!(
                    "Se detectaron {temp_junk_gb:.2} GB en archivos temporales seguros. Puedes revisarlos y depurarlos en Almacenamiento."
                ),
                action_tab: 1,
            });
        }
        if zombie_count >= 2 && zombie_ram_mb >= 200.0 && self.can_emit("zombies", now_secs) {
            out.push(AdvisorSuggestion {
                title: "Workers MCP / Node huérfanos".to_string(),
                detail: format!(
                    "Hay {zombie_count} procesos huérfanos reteniendo {zombie_ram_mb:.0} MB de RAM. Revisa el Cazador MCP en Procesos e IA."
                ),
                action_tab: 2,
            });
        }
        if free_ram_gb < ram_threshold_gb && self.can_emit("ram", now_secs) {
            out.push(AdvisorSuggestion {
                title: "Memoria libre ajustada para IA".to_string(),
                detail: format!(
                    "Quedan {free_ram_gb:.2} GB libres (umbral {ram_threshold_gb:.1} GB). Ejecuta AI Boost para compactar Working Set sin cerrar aplicaciones."
                ),
                action_tab: 0,
            });
        }
        out
    }
}
