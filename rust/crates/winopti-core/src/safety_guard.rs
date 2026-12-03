use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

use winopti_win32::{get_locking_processes, is_cloud_only_file, is_reparse_or_system_file};

pub const PROTECTED_PATH_PREFIXES: &[&str] = &[
    r"c:\windows",
    r"c:\program files",
    r"c:\program files (x86)",
    r"c:\programdata\microsoft",
    r"c:\programdata\bitdefender",
    r"c:\recovery",
    r"c:\$recycle.bin",
    r"c:\system volume information",
    r"c:\users\all users",
    r"c:\users\default",
];

pub const EXPLICIT_TEMP_ALLOWLIST: &[&str] = &[
    r"c:\windows\temp",
    r"c:\windows\prefetch",
    r"c:\windows\minidump",
    r"c:\windows\softwaredistribution\download",
    r"c:\windows\softwaredistribution\deliveryoptimization",
    r"c:\programdata\microsoft\windows\wer\reportarchive",
    r"c:\programdata\microsoft\windows\wer\reportqueue",
];

pub const PROTECTED_PROCESS_NAMES: &[&str] = &[
    "system",
    "system idle process",
    "registry",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "sihost.exe",
    "taskhostw.exe",
    "explorer.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "ctfmon.exe",
    "audiodg.exe",
    "spoolsv.exe",
    "wlanext.exe",
    "securityhealthservice.exe",
    "msmpeng.exe",
    "nissrv.exe",
    "bdservicehost.exe",
    "bdagent.exe",
    "bdredline.exe",
    "seccenter.exe",
    "onedrive.exe",
    "filecoauth.exe",
    "winoptiai.exe",
    "winopti-app.exe",
];

static INTERNAL_ROOTS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

pub const QUICK_HASH_MAX_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum SafetyError {
    #[error("Error de E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("Error de JSON: {0}")]
    Json(#[from] serde_json::Error),
}

pub fn default_app_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("WinOptiAI");
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return PathBuf::from(profile)
            .join("AppData")
            .join("Local")
            .join("WinOptiAI");
    }
    PathBuf::from("WinOptiAI")
}

pub fn normalize_local_path(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|c| c.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    });
    let raw = resolved.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped.trim_end_matches(['\\', '/']).to_lowercase()
}

pub fn register_internal_root(path: &Path) {
    let set = INTERNAL_ROOTS.get_or_init(|| Mutex::new(HashSet::new()));
    if let Ok(mut guard) = set.lock() {
        guard.insert(normalize_local_path(path));
    }
}

pub fn is_internal_app_path(path: &Path) -> bool {
    let norm = normalize_local_path(path);
    let def = normalize_local_path(&default_app_data_dir());
    if norm == def || norm.starts_with(&(def + "\\")) {
        return true;
    }
    if let Some(set) = INTERNAL_ROOTS.get() {
        if let Ok(guard) = set.lock() {
            for r in guard.iter() {
                if norm == *r || norm.starts_with(&(r.clone() + "\\")) {
                    return true;
                }
            }
        }
    }
    false
}

pub fn is_protected_process_name(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    PROTECTED_PROCESS_NAMES.contains(&low.as_str())
}

pub fn is_protected_path(path: &Path, allow_system_temp: bool) -> bool {
    if is_internal_app_path(path) {
        return true;
    }
    let norm = normalize_local_path(path);
    if allow_system_temp {
        for allowed in EXPLICIT_TEMP_ALLOWLIST {
            if norm == *allowed || norm.starts_with(&format!("{allowed}\\")) {
                return false;
            }
        }
    }
    for prefix in PROTECTED_PATH_PREFIXES {
        if norm == *prefix || norm.starts_with(&format!("{prefix}\\")) {
            return true;
        }
    }
    false
}

pub fn is_safe_to_touch_file(
    path: &Path,
    allow_system_temp: bool,
    skip_lock_check: bool,
) -> (bool, String) {
    if !path.exists() {
        return (false, "NO_EXISTE".to_string());
    }
    if is_protected_path(path, allow_system_temp) {
        return (false, "RUTA_SISTEMA".to_string());
    }
    if is_cloud_only_file(path) {
        return (false, "NUBE_ONEDRIVE".to_string());
    }
    if is_reparse_or_system_file(path) {
        return (false, "SISTEMA_O_ENLACE".to_string());
    }
    if !skip_lock_check {
        let lockers = get_locking_processes(&[path]);
        if !lockers.is_empty() {
            let names: Vec<String> = lockers
                .iter()
                .take(2)
                .map(|l| {
                    if !l.app_name.is_empty() {
                        l.app_name.clone()
                    } else {
                        l.pid.to_string()
                    }
                })
                .collect();
            return (false, format!("EN_USO ({})", names.join(", ")));
        }
    }
    (true, "SEGURO".to_string())
}

/// Reemplazo atomico de JSON/configuracion con temporal unico por PID+UUID y reintentos frente a bloqueos AV.
pub fn atomic_write_text(path: &Path, text: &str) -> Result<(), SafetyError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("winopti");
    let uid = Uuid::new_v4().simple().to_string();
    let tmp = path.with_file_name(format!("{}.{}.{}.tmp", stem, std::process::id(), &uid[..8]));
    {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }

    let mut last_err = None;
    for attempt in 0..5 {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                thread::sleep(Duration::from_millis(60 * (attempt + 1)));
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(SafetyError::Io(last_err.unwrap_or_else(|| {
        std::io::Error::other("Error reemplazando archivo")
    })))
}

pub fn compute_sha256(path: &Path) -> Result<String, SafetyError> {
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuarantineRecord {
    pub item_id: String,
    pub original_path: String,
    pub vault_path: String,
    pub category: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub quarantined_at: String,
    #[serde(default)]
    pub is_dir: bool,
}

#[derive(Debug, Clone, Default)]
pub struct BatchQuarantineResult {
    pub moved: usize,
    pub skipped: usize,
    pub permission_denied: usize,
    pub freed_bytes: u64,
    pub interrupted: bool,
    pub remaining: Vec<(PathBuf, u64)>,
}

pub struct QuarantineVault {
    lock: Mutex<()>,
    pub root_dir: PathBuf,
    pub items_dir: PathBuf,
    pub manifest_path: PathBuf,
}

impl QuarantineVault {
    pub fn new(base_dir: Option<&Path>) -> Result<Self, SafetyError> {
        let root_dir = base_dir
            .map(|p| p.join("Quarantine"))
            .unwrap_or_else(|| default_app_data_dir().join("Quarantine"));
        let items_dir = root_dir.join("items");
        let manifest_path = root_dir.join("manifest.json");
        fs::create_dir_all(&items_dir)?;
        register_internal_root(&root_dir);
        Ok(Self {
            lock: Mutex::new(()),
            root_dir,
            items_dir,
            manifest_path,
        })
    }

    pub fn open_readonly(base_dir: Option<&Path>) -> Self {
        let root_dir = base_dir
            .map(|p| p.join("Quarantine"))
            .unwrap_or_else(|| default_app_data_dir().join("Quarantine"));
        let items_dir = root_dir.join("items");
        let manifest_path = root_dir.join("manifest.json");
        Self {
            lock: Mutex::new(()),
            root_dir,
            items_dir,
            manifest_path,
        }
    }

    fn load_manifest_unlocked(&self) -> Vec<QuarantineRecord> {
        if !self.manifest_path.exists() {
            return Vec::new();
        }
        let Ok(raw) = fs::read_to_string(&self.manifest_path) else {
            return Vec::new();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    fn save_manifest_unlocked(&self, records: &[QuarantineRecord]) -> Result<(), SafetyError> {
        let json = serde_json::to_string_pretty(records)?;
        atomic_write_text(&self.manifest_path, &json)
    }

    pub fn list_items(&self) -> Vec<QuarantineRecord> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.load_manifest_unlocked()
    }

    pub fn quarantine_path(
        &self,
        source: &Path,
        category: &str,
        allow_system_temp: bool,
        skip_lock_check: bool,
    ) -> (bool, String, Option<QuarantineRecord>) {
        let (safe, reason) = is_safe_to_touch_file(source, allow_system_temp, skip_lock_check);
        if !safe {
            return (false, format!("Bloqueado por seguridad: {reason}"), None);
        }

        let uid = Uuid::new_v4().simple().to_string();
        let item_id = uid[..12].to_string();
        let is_dir = source.is_dir();
        let (size_bytes, sha256) = if is_dir {
            (dir_size_bytes(source), "DIRECTORY".to_string())
        } else {
            let sz = fs::metadata(source).map(|m| m.len()).unwrap_or(0);
            let h = if sz > QUICK_HASH_MAX_BYTES {
                "FAST_SKIP".to_string()
            } else {
                match compute_sha256(source) {
                    Ok(h) => h,
                    Err(e) => return (false, format!("No se pudo calcular SHA-256: {e}"), None),
                }
            };
            (sz, h)
        };

        let orig_resolved = canonical_clean_display(source);
        let name = source
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("item");
        let vault_target = self.items_dir.join(format!("{item_id}__{name}"));
        if let Err(e) = move_fast(source, &vault_target) {
            return (false, format!("No se pudo mover a cuarentena: {e}"), None);
        }

        let record = QuarantineRecord {
            item_id,
            original_path: orig_resolved,
            vault_path: vault_target.to_string_lossy().to_string(),
            category: category.to_string(),
            size_bytes,
            sha256,
            quarantined_at: Local::now().to_rfc3339(),
            is_dir,
        };

        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut records = self.load_manifest_unlocked();
        records.push(record.clone());
        if let Err(e) = self.save_manifest_unlocked(&records) {
            return (false, format!("Error guardando manifiesto: {e}"), None);
        }
        (
            true,
            "Movido a cuarentena con respaldo de restauracion".to_string(),
            Some(record),
        )
    }

    pub fn restore_item(&self, item_id: &str) -> (bool, String) {
        let match_rec = {
            let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            let records = self.load_manifest_unlocked();
            records.into_iter().find(|r| r.item_id == item_id)
        };
        let Some(rec) = match_rec else {
            return (
                false,
                "Registro no encontrado en el manifiesto de cuarentena".to_string(),
            );
        };

        let vault_path = PathBuf::from(&rec.vault_path);
        if !vault_path.exists() {
            return (
                false,
                "El archivo fisico ya no existe en la boveda".to_string(),
            );
        }

        let bundle_meta = vault_path.join("_bundle_manifest.json");
        if rec.sha256.starts_with("BATCH:") && bundle_meta.exists() {
            let Ok(raw) = fs::read_to_string(&bundle_meta) else {
                return (false, "Error leyendo manifiesto del lote".to_string());
            };
            let Ok(entries) = serde_json::from_str::<Vec<(String, String)>>(&raw) else {
                return (false, "Manifiesto de lote invalido".to_string());
            };
            let files_dir = vault_path.join("files");
            let mut restored = 0usize;
            for (rel_str, orig_str) in entries {
                let src_f = files_dir.join(&rel_str);
                let dst_f = PathBuf::from(&orig_str);
                if src_f.exists() && !dst_f.exists() && move_fast(&src_f, &dst_f).is_ok() {
                    restored += 1;
                }
            }
            let _ = fs::remove_dir_all(&vault_path);
            let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            let kept: Vec<QuarantineRecord> = self
                .load_manifest_unlocked()
                .into_iter()
                .filter(|r| r.item_id != item_id)
                .collect();
            if let Err(e) = self.save_manifest_unlocked(&kept) {
                return (
                    false,
                    format!("Lote restaurado pero error en manifiesto: {e}"),
                );
            }
            return (
                true,
                format!("Lote restaurado: {restored} archivos devueltos a su ubicacion original"),
            );
        }

        let original_path = PathBuf::from(&rec.original_path);
        if original_path.exists() {
            return (
                false,
                "Ya existe un archivo en la ruta original de destino".to_string(),
            );
        }

        if !rec.is_dir
            && !rec.sha256.is_empty()
            && rec.sha256 != "DIRECTORY"
            && rec.sha256 != "FAST_SKIP"
        {
            match compute_sha256(&vault_path) {
                Ok(actual) if actual == rec.sha256 => {}
                _ => {
                    return (false, "Fallo de integridad SHA-256 en boveda".to_string());
                }
            }
        }

        if let Err(e) = move_fast(&vault_path, &original_path) {
            return (false, format!("No se pudo restaurar: {e}"));
        }

        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let kept: Vec<QuarantineRecord> = self
            .load_manifest_unlocked()
            .into_iter()
            .filter(|r| r.item_id != item_id)
            .collect();
        if let Err(e) = self.save_manifest_unlocked(&kept) {
            return (false, format!("Restaurado pero error en manifiesto: {e}"));
        }
        (true, format!("Restaurado en {}", original_path.display()))
    }

    pub fn purge_expired_items(
        &self,
        max_age_days: i64,
        only_junk_categories: bool,
    ) -> (usize, u64) {
        let now_ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let cutoff = now_ts - max_age_days.max(1) * 86_400;

        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let records = self.load_manifest_unlocked();
        let mut kept = Vec::with_capacity(records.len());
        let mut purged = 0usize;
        let mut freed_bytes = 0u64;

        for rec in records {
            let is_junk = !only_junk_categories || rec.category.starts_with("Basura:");
            let expired = DateTime::parse_from_rfc3339(&rec.quarantined_at)
                .map(|dt| dt.timestamp() <= cutoff)
                .unwrap_or(false);
            if is_junk && expired {
                let vp = Path::new(&rec.vault_path);
                let removed = if !vp.exists() {
                    true
                } else if vp.is_dir() {
                    fs::remove_dir_all(vp).is_ok()
                } else {
                    fs::remove_file(vp).is_ok()
                };
                if removed {
                    purged += 1;
                    freed_bytes += rec.size_bytes;
                    continue;
                }
            }
            kept.push(rec);
        }
        if purged > 0 {
            let _ = self.save_manifest_unlocked(&kept);
        }
        (purged, freed_bytes)
    }

    pub fn quarantine_many(
        &self,
        entries: &[(PathBuf, String)],
        allow_system_temp: bool,
        cancel: Option<&AtomicBool>,
        progress: Option<&dyn Fn(usize, usize)>,
    ) -> BatchQuarantineResult {
        let mut res = BatchQuarantineResult::default();
        let total = entries.len();
        let mut new_records = Vec::new();

        for (idx, (source, category)) in entries.iter().enumerate() {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                res.interrupted = true;
                res.remaining = entries[idx..]
                    .iter()
                    .map(|(p, _)| {
                        let sz = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                        (p.clone(), sz)
                    })
                    .collect();
                break;
            }
            if let Some(cb) = progress {
                if idx == 0 || idx % 20 == 0 || idx + 1 == total {
                    cb(idx + 1, total);
                }
            }
            let (safe, _) = is_safe_to_touch_file(source, allow_system_temp, false);
            if !safe {
                res.skipped += 1;
                continue;
            }
            let is_dir = source.is_dir();
            let (size_bytes, sha256) = if is_dir {
                (dir_size_bytes(source), "DIRECTORY".to_string())
            } else {
                let sz = fs::metadata(source).map(|m| m.len()).unwrap_or(0);
                let h = if sz > QUICK_HASH_MAX_BYTES {
                    "FAST_SKIP".to_string()
                } else {
                    match compute_sha256(source) {
                        Ok(h) => h,
                        Err(_) => {
                            res.skipped += 1;
                            continue;
                        }
                    }
                };
                (sz, h)
            };

            let orig_resolved = canonical_clean_display(source);
            let item_id = Uuid::new_v4().simple().to_string()[..12].to_string();
            let name = source
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("item");
            let vault_target = self.items_dir.join(format!("{item_id}__{name}"));
            match move_fast(source, &vault_target) {
                Ok(()) => {
                    res.moved += 1;
                    res.freed_bytes += size_bytes;
                    new_records.push(QuarantineRecord {
                        item_id,
                        original_path: orig_resolved,
                        vault_path: vault_target.to_string_lossy().to_string(),
                        category: category.clone(),
                        size_bytes,
                        sha256,
                        quarantined_at: Local::now().to_rfc3339(),
                        is_dir,
                    });
                }
                Err(e) => {
                    if e.kind() == ErrorKind::PermissionDenied {
                        res.permission_denied += 1;
                    }
                    res.skipped += 1;
                }
            }
        }

        if !new_records.is_empty() {
            let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut records = self.load_manifest_unlocked();
            records.extend(new_records);
            let _ = self.save_manifest_unlocked(&records);
        }
        res
    }

    #[allow(clippy::too_many_arguments)]
    pub fn quarantine_batch_bundle(
        &self,
        files: &[(PathBuf, u64)],
        base_dir: &Path,
        bundle_name: &str,
        category: &str,
        allow_system_temp: bool,
        cancel: Option<&AtomicBool>,
        progress: Option<&dyn Fn(usize, usize)>,
    ) -> BatchQuarantineResult {
        let mut res = BatchQuarantineResult::default();
        if files.is_empty() {
            return res;
        }
        let item_id = Uuid::new_v4().simple().to_string()[..12].to_string();
        let safe_name: String = bundle_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let bundle_dir = self.items_dir.join(format!("{item_id}__{safe_name}"));
        let files_dir = bundle_dir.join("files");
        if fs::create_dir_all(&files_dir).is_err() {
            res.skipped = files.len();
            return res;
        }

        let mut manifest_entries: Vec<(String, String)> = Vec::new();
        let total = files.len();
        for (idx, (fpath, sz)) in files.iter().enumerate() {
            if (idx == 0 || idx % 50 == 0) && cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                res.interrupted = true;
                res.remaining = files[idx..].to_vec();
                break;
            }
            if let Some(cb) = progress {
                if idx == 0 || idx % 200 == 0 || idx + 1 == total {
                    cb(idx + 1, total);
                }
            }
            let (safe, _) = is_safe_to_touch_file(fpath, allow_system_temp, true);
            if !safe {
                res.skipped += 1;
                continue;
            }
            let rel = fpath
                .strip_prefix(base_dir)
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|_| {
                    PathBuf::from(
                        fpath
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("file.tmp"),
                    )
                });
            let rel_unique = if files_dir.join(&rel).exists() {
                let stem = rel.file_name().and_then(|n| n.to_str()).unwrap_or("file");
                rel.with_file_name(format!("{idx}_{stem}"))
            } else {
                rel
            };
            let dst = files_dir.join(&rel_unique);
            let orig_str = canonical_clean_display(fpath);
            match move_fast(fpath, &dst) {
                Ok(()) => {
                    res.moved += 1;
                    res.freed_bytes += *sz;
                    manifest_entries.push((rel_unique.to_string_lossy().to_string(), orig_str));
                }
                Err(e) => {
                    if e.kind() == ErrorKind::PermissionDenied {
                        res.permission_denied += 1;
                    }
                    res.skipped += 1;
                }
            }
        }

        if res.moved > 0 {
            if let Ok(meta_json) = serde_json::to_string(&manifest_entries) {
                let _ = atomic_write_text(&bundle_dir.join("_bundle_manifest.json"), &meta_json);
            }
            let record = QuarantineRecord {
                item_id,
                original_path: canonical_clean_display(base_dir),
                vault_path: bundle_dir.to_string_lossy().to_string(),
                category: category.to_string(),
                size_bytes: res.freed_bytes,
                sha256: format!("BATCH:{}", res.moved),
                quarantined_at: Local::now().to_rfc3339(),
                is_dir: true,
            };
            let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut records = self.load_manifest_unlocked();
            records.push(record);
            let _ = self.save_manifest_unlocked(&records);
        } else {
            let _ = fs::remove_dir_all(&bundle_dir);
        }
        res
    }

    pub fn delete_item(&self, item_id: &str) -> (bool, String) {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let records = self.load_manifest_unlocked();
        let Some(rec) = records.iter().find(|r| r.item_id == item_id).cloned() else {
            return (false, "Registro no encontrado en la boveda".to_string());
        };
        let vp = Path::new(&rec.vault_path);
        let removed = if !vp.exists() {
            true
        } else if vp.is_dir() {
            fs::remove_dir_all(vp).is_ok()
        } else {
            fs::remove_file(vp).is_ok()
        };
        if !removed {
            return (
                false,
                "No se pudo eliminar el elemento fisico (puede estar bloqueado)".to_string(),
            );
        }
        let kept: Vec<QuarantineRecord> = records
            .into_iter()
            .filter(|r| r.item_id != item_id)
            .collect();
        if let Err(e) = self.save_manifest_unlocked(&kept) {
            return (
                false,
                format!("Eliminado pero error actualizando manifiesto: {e}"),
            );
        }
        (
            true,
            "Elemento eliminado definitivamente de Cuarentena".to_string(),
        )
    }

    pub fn empty_vault(&self) -> (usize, u64) {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let records = self.load_manifest_unlocked();
        let mut kept = Vec::new();
        let mut removed_count = 0usize;
        let mut freed = 0u64;
        for rec in records {
            let vp = Path::new(&rec.vault_path);
            let ok = if !vp.exists() {
                true
            } else if vp.is_dir() {
                fs::remove_dir_all(vp).is_ok()
            } else {
                fs::remove_file(vp).is_ok()
            };
            if ok {
                removed_count += 1;
                freed += rec.size_bytes;
            } else {
                kept.push(rec);
            }
        }
        let _ = self.save_manifest_unlocked(&kept);
        (removed_count, freed)
    }
}

fn canonical_clean_display(path: &Path) -> String {
    fs::canonicalize(path)
        .map(|p| {
            let s = p.to_string_lossy();
            s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
        })
        .unwrap_or_else(|_| path.to_string_lossy().to_string())
}

pub struct PreOpBackupManager {
    pub backups_dir: PathBuf,
}

impl PreOpBackupManager {
    pub fn new(root_dir: Option<&Path>) -> Result<Self, SafetyError> {
        let backups_dir = root_dir
            .map(|p| p.join("Backups"))
            .unwrap_or_else(|| default_app_data_dir().join("Backups"));
        fs::create_dir_all(&backups_dir)?;
        Ok(Self { backups_dir })
    }

    pub fn create_operation_snapshot(
        &self,
        operation: &str,
        items: &[serde_json::Value],
    ) -> Result<PathBuf, SafetyError> {
        let stamp = Local::now().format("%Y%m%d_%H%M%S");
        let safe_op: String = operation
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let target = self.backups_dir.join(format!("{stamp}_{safe_op}"));
        fs::create_dir_all(&target)?;
        let summary_items: Vec<&serde_json::Value> = items.iter().take(500).collect();
        let payload = serde_json::json!({
            "created_at": Local::now().to_rfc3339(),
            "operation": operation,
            "item_count": items.len(),
            "items": summary_items,
        });
        atomic_write_text(
            &target.join("snapshot.json"),
            &serde_json::to_string_pretty(&payload)?,
        )?;
        Ok(target)
    }

    /// Conserva solo las ultimas `keep` copias de una operacion repetitiva (regla v0.6.10).
    pub fn prune_operation_snapshots(&self, operation: &str, keep: usize) -> usize {
        let Ok(entries) = fs::read_dir(&self.backups_dir) else {
            return 0;
        };
        let suffix = format!("_{operation}");
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(&suffix))
            })
            .collect();
        dirs.sort();
        let to_remove = dirs.len().saturating_sub(keep);
        let mut removed = 0usize;
        for d in dirs.into_iter().take(to_remove) {
            if fs::remove_dir_all(d).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

fn move_fast(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    if src.is_dir() {
        copy_dir_all(src, dst)?;
        fs::remove_dir_all(src)?;
    } else {
        fs::copy(src, dst)?;
        fs::remove_file(src)?;
    }
    Ok(())
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dst.join(entry.file_name()))?;
        } else {
            fs::copy(entry.path(), dst.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total += dir_size_bytes(&p);
            } else if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    total
}
