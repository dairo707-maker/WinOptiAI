//! Buscador de duplicados exactos en 4 etapas con BLAKE3 paralelo (Rayon),
//! cache SQLite persistente y reemplazo seguro via hardlinks NTFS.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rayon::prelude::*;
use rusqlite::{params, Connection, OptionalExtension};
use winopti_core::safety_guard::{
    default_app_data_dir, is_protected_path, is_safe_to_touch_file, BatchQuarantineResult,
    QuarantineVault,
};
use winopti_win32::{attrs_skip_entry, create_ntfs_hardlink, file_volume_and_index};

use crate::junk_scanner::metadata_mtime_secs;
use crate::program_guard::{find_mirrored_parents, is_program_dir_name, program_dir_reason};
use crate::{hash_file_blake3, ProgressCallback};

pub const PARTIAL_CHUNK_BYTES: usize = 4096;

type InodeFileEntry = (PathBuf, u32, u64);
type PartialCandGroup = (u64, Vec<InodeFileEntry>);
type SizeDigestBuckets = HashMap<(u64, String), Vec<InodeFileEntry>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoCleanRule {
    KeepOldest,
    KeepNewest,
    KeepShortestPath,
    KeepOutsideDownloads,
}

impl AutoCleanRule {
    pub fn label(self) -> &'static str {
        match self {
            AutoCleanRule::KeepOldest => "Conservar mas antiguo",
            AutoCleanRule::KeepNewest => "Conservar mas reciente",
            AutoCleanRule::KeepShortestPath => "Conservar ruta mas corta",
            AutoCleanRule::KeepOutsideDownloads => "Conservar fuera de Descargas",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub digest: String,
    pub size_bytes: u64,
    pub paths: Vec<PathBuf>,
    pub wasted_bytes: u64,
    pub protected_reason: String,
    pub last_used_ts: f64,
}

#[derive(Debug, Clone, Default)]
pub struct DuplicateResults {
    pub groups: Vec<DuplicateGroup>,
    pub protected_dirs: usize,
    pub structural_groups: usize,
}

#[derive(Debug, Clone, Default)]
pub struct HardlinkReport {
    pub linked: usize,
    pub skipped: usize,
    pub freed_bytes: u64,
}

pub struct HashCache {
    db: Connection,
    pending: usize,
    commit_every: usize,
    pub hits: usize,
    pub misses: usize,
}

impl HashCache {
    pub fn open(path: Option<&Path>, commit_every: usize) -> Result<Self, rusqlite::Error> {
        let p = path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| default_app_data_dir().join("hash_cache.sqlite"));
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let db = Connection::open(p)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS h (
                path TEXT PRIMARY KEY,
                size INTEGER,
                mtime INTEGER,
                partial TEXT,
                full TEXT,
                seen INTEGER
            );",
        )?;
        db.execute_batch("BEGIN;")?;
        Ok(Self {
            db,
            pending: 0,
            commit_every: commit_every.max(1),
            hits: 0,
            misses: 0,
        })
    }

    fn key(path: &Path) -> String {
        path.to_string_lossy().to_ascii_lowercase()
    }

    pub fn get(&mut self, path: &Path, size: u64, mtime_ns: i64, kind: &str) -> Option<String> {
        let key = Self::key(path);
        let row: Option<(i64, i64, Option<String>, Option<String>)> = self
            .db
            .query_row(
                "SELECT size, mtime, partial, full FROM h WHERE path = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .ok()
            .flatten();

        let val = match row {
            Some((sz, mt, partial, full)) if sz as u64 == size && mt == mtime_ns => {
                if kind == "partial" {
                    partial
                } else {
                    full
                }
            }
            _ => None,
        };
        let hit = val.filter(|s| !s.is_empty());
        if hit.is_some() {
            self.hits += 1;
        } else {
            self.misses += 1;
        }
        hit
    }

    pub fn put(&mut self, path: &Path, size: u64, mtime_ns: i64, kind: &str, value: &str) {
        let key = Self::key(path);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let existing: Option<(i64, i64, Option<String>, Option<String>)> = self
            .db
            .query_row(
                "SELECT size, mtime, partial, full FROM h WHERE path = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .ok()
            .flatten();
        let (prev_p, prev_f) = match existing {
            Some((sz, mt, p, f)) if sz as u64 == size && mt == mtime_ns => (p, f),
            _ => (None, None),
        };
        let (partial, full) = if kind == "partial" {
            (Some(value.to_string()), prev_f)
        } else {
            (prev_p, Some(value.to_string()))
        };
        let _ = self.db.execute(
            "INSERT OR REPLACE INTO h (path, size, mtime, partial, full, seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![key, size as i64, mtime_ns, partial, full, now],
        );
        self.pending += 1;
        if self.pending >= self.commit_every {
            self.commit();
        }
    }

    pub fn commit(&mut self) {
        if self.pending > 0 {
            let _ = self.db.execute_batch("COMMIT; BEGIN;");
            self.pending = 0;
        }
    }
}

impl Drop for HashCache {
    fn drop(&mut self) {
        let _ = self.db.execute_batch("COMMIT;");
    }
}

fn mtime_ns(path: &Path) -> i64 {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

fn partial_hash(path: &Path, size_bytes: u64) -> Option<String> {
    let mut fh = File::open(path).ok()?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; PARTIAL_CHUNK_BYTES];
    let n = fh.read(&mut buf).ok()?;
    hasher.update(&buf[..n]);
    if size_bytes > (PARTIAL_CHUNK_BYTES as u64) * 2 {
        fh.seek(SeekFrom::End(-(PARTIAL_CHUNK_BYTES as i64))).ok()?;
        let n2 = fh.read(&mut buf).ok()?;
        hasher.update(&buf[..n2]);
    } else if size_bytes > PARTIAL_CHUNK_BYTES as u64 {
        let mut tail = Vec::new();
        fh.read_to_end(&mut tail).ok()?;
        hasher.update(&tail);
    }
    Some(hasher.finalize().to_hex().to_string())
}

pub fn find_duplicates(
    roots: &[PathBuf],
    min_size_bytes: u64,
    protect_programs: bool,
    mut cache: Option<&mut HashCache>,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> DuplicateResults {
    let mut size_buckets: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut protected_dirs = 0usize;

    if let Some(cb) = progress {
        cb(8, "Indexando archivos y tamanos...");
    }

    for root in roots {
        if !root.exists() || is_protected_path(root, false) {
            continue;
        }
        let mut stack = vec![root.clone()];
        while let Some(current) = stack.pop() {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return DuplicateResults::default();
            }
            if is_protected_path(&current, false) {
                continue;
            }
            let Ok(rd) = fs::read_dir(&current) else {
                continue;
            };
            let entries: Vec<fs::DirEntry> = rd.flatten().collect();
            let entry_names: Vec<String> = entries
                .iter()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            if protect_programs
                && program_dir_reason(&current, Some(&entry_names), Some(root)).is_some()
            {
                protected_dirs += 1;
                continue;
            }
            for entry in entries {
                let ep = entry.path();
                // Datos del propio listado (FindNextFileW): sin abrir cada archivo, que el
                // antivirus revisaba uno por uno, y sin seguir enlaces.
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                let is_dir = meta.file_type().is_dir();
                if attrs_skip_entry(Some(meta.file_attributes()), is_dir) {
                    continue;
                }
                if is_dir {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if protect_programs && is_program_dir_name(&name) {
                        protected_dirs += 1;
                        continue;
                    }
                    if !name.starts_with(".git") && name != "__pycache__" {
                        stack.push(ep);
                    }
                } else if meta.file_type().is_file() && meta.len() >= min_size_bytes {
                    size_buckets.entry(meta.len()).or_default().push(ep);
                }
            }
        }
    }

    if let Some(cb) = progress {
        cb(40, "Calculando pre-hash 4KB de candidatos...");
    }

    let candidate_sizes: Vec<(u64, Vec<PathBuf>)> = size_buckets
        .into_iter()
        .filter(|(_, items)| items.len() >= 2)
        .collect();

    let mut partial_buckets: SizeDigestBuckets = HashMap::new();
    let total_cand = candidate_sizes.len().max(1);

    for (idx, (size, paths)) in candidate_sizes.into_iter().enumerate() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            if let Some(c) = cache.as_deref_mut() {
                c.commit();
            }
            return DuplicateResults::default();
        }
        let mut with_inodes = Vec::with_capacity(paths.len());
        let mut unique_inodes = HashSet::new();
        let mut all_nonzero = true;
        for p in paths {
            if let Some((vol, ino)) = file_volume_and_index(&p) {
                if ino == 0 {
                    all_nonzero = false;
                } else {
                    unique_inodes.insert((vol, ino));
                }
                with_inodes.push((p, vol, ino));
            }
        }
        if all_nonzero && unique_inodes.len() < 2 {
            continue;
        }
        for (p, vol, ino) in with_inodes {
            let mt = mtime_ns(&p);
            let ph = if let Some(c) = cache.as_deref_mut() {
                if let Some(hit) = c.get(&p, size, mt, "partial") {
                    Some(hit)
                } else if let Some(calc) = partial_hash(&p, size) {
                    c.put(&p, size, mt, "partial", &calc);
                    Some(calc)
                } else {
                    None
                }
            } else {
                partial_hash(&p, size)
            };
            if let Some(h) = ph {
                partial_buckets
                    .entry((size, h))
                    .or_default()
                    .push((p, vol, ino));
            }
        }
        if let Some(cb) = progress {
            if idx % 20 == 0 {
                let pct = (40 + ((idx + 1) * 30) / total_cand).min(70) as u8;
                cb(pct, "Pre-hash 4KB en curso...");
            }
        }
    }

    if let Some(cb) = progress {
        cb(72, "Verificando firmas BLAKE3 completas...");
    }

    let partial_cand: Vec<PartialCandGroup> = partial_buckets
        .into_iter()
        .filter(|(_, items)| items.len() >= 2)
        .map(|((sz, _), items)| (sz, items))
        .collect();

    // Resolver hits de cache primero y calcular los faltantes en paralelo con Rayon.
    let mut cached_full: SizeDigestBuckets = HashMap::new();
    let mut to_hash: Vec<(u64, PathBuf, u32, u64, i64)> = Vec::new();
    for (sz, items) in partial_cand {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            if let Some(c) = cache.as_deref_mut() {
                c.commit();
            }
            return DuplicateResults::default();
        }
        for (p, vol, ino) in items {
            let mt = mtime_ns(&p);
            if let Some(c) = cache.as_deref_mut() {
                if let Some(hit) = c.get(&p, sz, mt, "full") {
                    cached_full
                        .entry((sz, hit))
                        .or_default()
                        .push((p, vol, ino));
                    continue;
                }
            }
            to_hash.push((sz, p, vol, ino, mt));
        }
    }

    let computed: Vec<(u64, PathBuf, u32, u64, i64, Option<String>)> = to_hash
        .into_par_iter()
        .map(|(sz, p, vol, ino, mt)| {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return (sz, p, vol, ino, mt, None);
            }
            let digest = hash_file_blake3(&p).ok();
            (sz, p, vol, ino, mt, digest)
        })
        .collect();

    for (sz, p, vol, ino, mt, digest) in computed {
        if let Some(fh) = digest {
            if let Some(c) = cache.as_deref_mut() {
                c.put(&p, sz, mt, "full", &fh);
            }
            cached_full.entry((sz, fh)).or_default().push((p, vol, ino));
        }
    }
    if let Some(c) = cache {
        c.commit();
    }

    let mut groups = Vec::new();
    for ((size, digest), mut items) in cached_full {
        items.sort_by(|a, b| {
            a.0.to_string_lossy()
                .to_ascii_lowercase()
                .cmp(&b.0.to_string_lossy().to_ascii_lowercase())
        });
        let mut seen_inodes = HashSet::new();
        let mut distinct_paths = Vec::new();
        for (p, vol, ino) in items {
            if ino != 0 && !seen_inodes.insert((vol, ino)) {
                continue;
            }
            distinct_paths.push(p);
        }
        if distinct_paths.len() >= 2 {
            let wasted = size * ((distinct_paths.len() - 1) as u64);
            let mut last_used = 0.0_f64;
            for dp in &distinct_paths {
                if let Ok(meta) = fs::metadata(dp) {
                    last_used = last_used.max(metadata_mtime_secs(&meta));
                }
            }
            groups.push(DuplicateGroup {
                digest,
                size_bytes: size,
                paths: distinct_paths,
                wasted_bytes: wasted,
                protected_reason: String::new(),
                last_used_ts: last_used,
            });
        }
    }

    groups.sort_by_key(|a| std::cmp::Reverse(a.wasted_bytes));
    let mut structural = 0usize;
    if protect_programs && !groups.is_empty() {
        let all_paths: Vec<Vec<PathBuf>> = groups.iter().map(|g| g.paths.clone()).collect();
        let mirrored = find_mirrored_parents(&all_paths, 3, 0.5);
        if !mirrored.is_empty() {
            for g in &mut groups {
                let mut parents: Vec<String> = g
                    .paths
                    .iter()
                    .filter_map(|p| p.parent())
                    .map(|p| p.to_string_lossy().to_ascii_lowercase())
                    .collect();
                parents.sort();
                parents.dedup();
                let is_mirrored = parents.iter().enumerate().any(|(i, a)| {
                    parents[i + 1..]
                        .iter()
                        .any(|b| mirrored.contains(&(a.clone(), b.clone())))
                });
                if is_mirrored {
                    g.protected_reason =
                        "Carpeta copiada (misma estructura): no se separan sus archivos"
                            .to_string();
                    structural += 1;
                }
            }
        }
    }
    if let Some(cb) = progress {
        cb(100, "Analisis de duplicados completado");
    }

    DuplicateResults {
        groups,
        protected_dirs,
        structural_groups: structural,
    }
}

pub fn choose_primary_copy(paths: &[PathBuf], rule: AutoCleanRule) -> Option<PathBuf> {
    if paths.is_empty() {
        return None;
    }
    if paths.len() == 1 {
        return Some(paths[0].clone());
    }
    let mtime = |p: &Path| -> f64 {
        fs::metadata(p)
            .ok()
            .map(|m| metadata_mtime_secs(&m))
            .unwrap_or(f64::INFINITY)
    };
    let best = match rule {
        AutoCleanRule::KeepNewest => paths
            .iter()
            .max_by(|a, b| mtime(a).total_cmp(&mtime(b)))
            .cloned(),
        AutoCleanRule::KeepShortestPath => paths
            .iter()
            .min_by_key(|p| {
                let s = p.to_string_lossy();
                (s.len(), s.to_ascii_lowercase())
            })
            .cloned(),
        AutoCleanRule::KeepOutsideDownloads => paths
            .iter()
            .min_by(|a, b| {
                let sa = a.to_string_lossy().to_ascii_lowercase();
                let sb = b.to_string_lossy().to_ascii_lowercase();
                let ka = (if sa.contains("downloads") { 1u8 } else { 0u8 }, sa.len());
                let kb = (if sb.contains("downloads") { 1u8 } else { 0u8 }, sb.len());
                ka.cmp(&kb).then_with(|| mtime(a).total_cmp(&mtime(b)))
            })
            .cloned(),
        AutoCleanRule::KeepOldest => paths
            .iter()
            .min_by(|a, b| {
                mtime(a)
                    .total_cmp(&mtime(b))
                    .then_with(|| a.to_string_lossy().len().cmp(&b.to_string_lossy().len()))
            })
            .cloned(),
    };
    best
}

fn common_parent_path(paths: &[&Path]) -> Option<PathBuf> {
    if paths.is_empty() {
        return None;
    }
    let first: Vec<_> = paths[0].components().collect();
    let mut prefix_len = first.len();
    for p in &paths[1..] {
        let comps: Vec<_> = p.components().collect();
        let mut same = 0usize;
        for (a, b) in first.iter().take(prefix_len).zip(comps.iter()) {
            let sa = a.as_os_str().to_string_lossy().to_ascii_lowercase();
            let sb = b.as_os_str().to_string_lossy().to_ascii_lowercase();
            if sa != sb {
                break;
            }
            same += 1;
        }
        prefix_len = same;
        if prefix_len == 0 {
            return None;
        }
    }
    let mut out = PathBuf::new();
    for comp in first.into_iter().take(prefix_len) {
        out.push(comp.as_os_str());
    }
    Some(out)
}

pub fn select_duplicates_by_rule(
    groups: &[DuplicateGroup],
    rule: AutoCleanRule,
) -> Vec<(usize, PathBuf, Vec<PathBuf>)> {
    let mut plan = Vec::new();
    for (idx, grp) in groups.iter().enumerate() {
        if !grp.protected_reason.is_empty() {
            continue;
        }
        let parents: Vec<&Path> = grp.paths.iter().filter_map(|p| p.parent()).collect();
        let common = common_parent_path(&parents);
        let movable: Vec<PathBuf> = grp
            .paths
            .iter()
            .filter(|p| {
                p.parent()
                    .is_some_and(|par| program_dir_reason(par, None, common.as_deref()).is_none())
            })
            .cloned()
            .collect();
        if movable.len() < 2 {
            continue;
        }
        if let Some(keep) = choose_primary_copy(&movable, rule) {
            let remove: Vec<PathBuf> = movable.into_iter().filter(|p| p != &keep).collect();
            if !remove.is_empty() {
                plan.push((idx, keep, remove));
            }
        }
    }
    plan
}

pub fn quarantine_duplicates_plan(
    plan: &[(usize, PathBuf, Vec<PathBuf>)],
    vault: &QuarantineVault,
    cancel: Option<&AtomicBool>,
    progress: Option<&dyn Fn(usize, usize)>,
) -> BatchQuarantineResult {
    let mut entries = Vec::new();
    for (_, _, rem) in plan {
        for p in rem {
            entries.push((p.clone(), "Duplicado BLAKE3".to_string()));
        }
    }
    vault.quarantine_many(&entries, false, cancel, progress)
}

/// Reemplaza copias redundantes en el mismo volumen NTFS mediante hardlinks reales a `keep_path`.
pub fn deduplicate_group_via_hardlink(group: &DuplicateGroup, keep_path: &Path) -> HardlinkReport {
    let mut report = HardlinkReport::default();
    let Ok(keep_meta) = fs::metadata(keep_path) else {
        report.skipped = group.paths.len().saturating_sub(1);
        return report;
    };
    let Some((keep_vol, _)) = file_volume_and_index(keep_path) else {
        report.skipped = group.paths.len().saturating_sub(1);
        return report;
    };
    if keep_meta.len() != group.size_bytes
        || hash_file_blake3(keep_path).ok().as_deref() != Some(group.digest.as_str())
    {
        report.skipped = group.paths.len().saturating_sub(1);
        return report;
    }

    let keep_canon = fs::canonicalize(keep_path).unwrap_or_else(|_| keep_path.to_path_buf());
    for p in &group.paths {
        if fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == keep_canon {
            continue;
        }
        let (safe, _) = is_safe_to_touch_file(p, false, false);
        if !safe {
            report.skipped += 1;
            continue;
        }
        let Some((p_vol, _)) = file_volume_and_index(p) else {
            report.skipped += 1;
            continue;
        };
        if p_vol != keep_vol {
            report.skipped += 1;
            continue;
        }
        let Ok(pm) = fs::metadata(p) else {
            report.skipped += 1;
            continue;
        };
        if pm.len() != group.size_bytes
            || hash_file_blake3(p).ok().as_deref() != Some(group.digest.as_str())
        {
            report.skipped += 1;
            continue;
        }
        let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("dup");
        let backup = p.with_file_name(format!(".{fname}.winoptiai_hlbak"));
        if fs::rename(p, &backup).is_err() {
            report.skipped += 1;
            continue;
        }
        if create_ntfs_hardlink(p, &keep_canon) {
            let _ = fs::remove_file(&backup);
            report.linked += 1;
            report.freed_bytes += group.size_bytes;
        } else {
            let _ = fs::rename(&backup, p);
            report.skipped += 1;
        }
    }
    report
}
