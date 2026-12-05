//! Analizador jerarquico acotado de carpetas, categorias semanticas y top archivos pesados.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use winopti_core::safety_guard::is_protected_path;
use winopti_win32::attrs_skip_entry;

use crate::junk_scanner::metadata_mtime_secs;
use crate::ProgressCallback;

pub const TOP_FILES_PER_EXTENSION: usize = 30;
pub const TOP_FILES_GLOBAL: usize = 100;

pub fn categorize_extension(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        ".mp4" | ".mkv" | ".avi" | ".mov" | ".webm" => "Video",
        ".gguf" | ".safetensors" | ".onnx" | ".bin" | ".pt" | ".pth" => "Modelos IA / Binarios",
        ".zip" | ".rar" | ".7z" | ".tar" | ".gz" => "Archivos Comprimidos",
        ".exe" | ".msi" | ".iso" | ".msix" => "Instaladores y Ejecutables",
        ".pdf" | ".docx" | ".xlsx" | ".pptx" | ".doc" | ".xls" | ".xlsm" | ".ppt" | ".txt" => {
            "Documentos"
        }
        ".csv" | ".json" | ".parquet" | ".sqlite" | ".db" | ".dta" | ".sav" | ".rds" | ".shp"
        | ".gpkg" => "Datos y Código",
        ".png" | ".jpg" | ".jpeg" | ".webp" | ".psd" | ".gif" | ".heic" | ".tif" | ".tiff"
        | ".bmp" | ".ico" => "Imágenes",
        ".wav" | ".mp3" | ".flac" | ".m4a" => "Audio",
        ".pst" | ".ost" => "Correo (Outlook)",
        ".vhdx" | ".vmdk" => "Máquinas virtuales",
        ".log" | ".tmp" | ".dmp" => "Registros y temporales",
        _ => "Otros",
    }
}

#[derive(Debug, Clone)]
pub struct FolderNode {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub file_count: usize,
    pub children: Vec<FolderNode>,
    pub last_used_ts: f64,
    pub dominant_category: String,
}

#[derive(Debug, Clone)]
pub struct FormatGroup {
    pub extension: String,
    pub category: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub heaviest_file: Option<PathBuf>,
    pub heaviest_bytes: u64,
    pub top_files: Vec<(PathBuf, u64)>,
    pub last_used_ts: f64,
}

#[derive(Debug, Clone)]
pub struct HeavyFileItem {
    pub path: PathBuf,
    pub extension: String,
    pub size_bytes: u64,
    pub last_used_ts: f64,
}

#[derive(Debug, Clone)]
pub struct StorageHierarchyReport {
    pub root_node: FolderNode,
    pub formats: Vec<FormatGroup>,
    pub heaviest_files: Vec<HeavyFileItem>,
}

#[derive(Default)]
struct WalkAcc {
    ext_totals: HashMap<String, u64>,
    ext_counts: HashMap<String, usize>,
    ext_last_used: HashMap<String, f64>,
    ext_heaviest: HashMap<String, (PathBuf, u64)>,
    ext_tops: HashMap<String, BinaryHeap<Reverse<(u64, PathBuf)>>>,
    heavy_heap: BinaryHeap<Reverse<(u64, PathBuf, String, u64)>>,
    last_used_map: HashMap<String, f64>,
}

#[allow(clippy::too_many_arguments)]
fn walk_dir(
    current: &Path,
    depth: usize,
    max_depth: usize,
    max_children: usize,
    total_top: usize,
    done_top: &mut usize,
    acc: &mut WalkAcc,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> (FolderNode, HashMap<String, u64>) {
    let mut node = FolderNode {
        name: current
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| current.display().to_string()),
        path: current.to_path_buf(),
        size_bytes: 0,
        file_count: 0,
        children: Vec::new(),
        last_used_ts: 0.0,
        dominant_category: "Otros".to_string(),
    };
    let mut cat_bytes: HashMap<String, u64> = HashMap::new();
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed))
        || !current.exists()
        || is_protected_path(current, false)
    {
        return (node, cat_bytes);
    }

    let Ok(rd) = fs::read_dir(current) else {
        return (node, cat_bytes);
    };
    for entry in rd.flatten() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            break;
        }
        if depth == 0 {
            *done_top += 1;
            if let Some(cb) = progress {
                let pct = ((*done_top * 90) / total_top.max(1)).min(92) as u8;
                cb(
                    pct,
                    &format!("Analizando {}...", entry.file_name().to_string_lossy()),
                );
            }
        }
        let ep = entry.path();
        // Datos del propio listado (FindNextFileW): sin abrir cada archivo ni seguir enlaces.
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
            if is_protected_path(&ep, false) {
                continue;
            }
            let (child, child_cats) = walk_dir(
                &ep,
                depth + 1,
                max_depth,
                max_children,
                total_top,
                done_top,
                acc,
                cancel,
                progress,
            );
            node.size_bytes += child.size_bytes;
            node.file_count += child.file_count;
            node.last_used_ts = node.last_used_ts.max(child.last_used_ts);
            for (ck, cv) in child_cats {
                *cat_bytes.entry(ck).or_insert(0) += cv;
            }
            if depth < max_depth && child.size_bytes > 0 {
                node.children.push(child);
            }
        } else if meta.file_type().is_file() {
            let sz = meta.len();
            let ts = metadata_mtime_secs(&meta);
            node.size_bytes += sz;
            node.file_count += 1;
            node.last_used_ts = node.last_used_ts.max(ts);

            let ext = ep
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{}", e.to_ascii_lowercase()))
                .unwrap_or_else(|| "(sin ext)".to_string());
            let cat = categorize_extension(&ext);
            *cat_bytes.entry(cat.to_string()).or_insert(0) += sz;
            *acc.ext_totals.entry(ext.clone()).or_insert(0) += sz;
            *acc.ext_counts.entry(ext.clone()).or_insert(0) += 1;
            let e_last = acc.ext_last_used.entry(ext.clone()).or_insert(0.0);
            *e_last = e_last.max(ts);

            match acc.ext_heaviest.get_mut(&ext) {
                Some((hp, hsz)) if sz > *hsz => {
                    *hp = ep.clone();
                    *hsz = sz;
                }
                None => {
                    acc.ext_heaviest.insert(ext.clone(), (ep.clone(), sz));
                }
                _ => {}
            }

            let eheap = acc.ext_tops.entry(ext.clone()).or_default();
            if eheap.len() < TOP_FILES_PER_EXTENSION {
                eheap.push(Reverse((sz, ep.clone())));
            } else if let Some(min_top) = eheap.peek() {
                if sz > min_top.0 .0 {
                    eheap.pop();
                    eheap.push(Reverse((sz, ep.clone())));
                }
            }

            let ts_bits = ts.to_bits();
            if acc.heavy_heap.len() < TOP_FILES_GLOBAL {
                acc.heavy_heap.push(Reverse((sz, ep.clone(), ext, ts_bits)));
            } else if let Some(min_top) = acc.heavy_heap.peek() {
                if sz > min_top.0 .0 {
                    acc.heavy_heap.pop();
                    acc.heavy_heap.push(Reverse((sz, ep.clone(), ext, ts_bits)));
                }
            }
            acc.last_used_map
                .insert(ep.to_string_lossy().to_ascii_lowercase(), ts);
        }
    }

    if let Some((dom, _)) = cat_bytes.iter().max_by_key(|(_, v)| *v) {
        node.dominant_category = dom.clone();
    }
    node.children
        .sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
    if node.children.len() > max_children {
        node.children.truncate(max_children);
    }
    (node, cat_bytes)
}

pub fn analyze_storage_hierarchy(
    root: &Path,
    max_depth: usize,
    top_formats: usize,
    max_children: usize,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> StorageHierarchyReport {
    let resolved = fs::canonicalize(root)
        .map(|p| {
            let s = p.to_string_lossy();
            PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
        })
        .unwrap_or_else(|_| root.to_path_buf());
    let total_top = fs::read_dir(&resolved)
        .map(|rd| rd.count())
        .unwrap_or(1)
        .max(1);
    let mut done_top = 0usize;
    let mut acc = WalkAcc::default();

    let (root_node, _) = walk_dir(
        &resolved,
        0,
        max_depth,
        max_children,
        total_top,
        &mut done_top,
        &mut acc,
        cancel,
        progress,
    );

    let mut formats: Vec<FormatGroup> = acc
        .ext_totals
        .into_iter()
        .map(|(ext, total)| {
            let (heaviest_file, heaviest_bytes) = acc
                .ext_heaviest
                .remove(&ext)
                .map(|(p, sz)| (Some(p), sz))
                .unwrap_or((None, 0));
            let mut top_list: Vec<(PathBuf, u64)> = acc
                .ext_tops
                .remove(&ext)
                .map(|h| h.into_iter().map(|Reverse((sz, p))| (p, sz)).collect())
                .unwrap_or_default();
            top_list.sort_by_key(|a| std::cmp::Reverse(a.1));
            FormatGroup {
                category: categorize_extension(&ext).to_string(),
                file_count: acc.ext_counts.get(&ext).copied().unwrap_or(0),
                total_bytes: total,
                heaviest_file,
                heaviest_bytes,
                top_files: top_list,
                last_used_ts: acc.ext_last_used.get(&ext).copied().unwrap_or(0.0),
                extension: ext,
            }
        })
        .collect();
    formats.sort_by_key(|a| std::cmp::Reverse(a.total_bytes));
    if formats.len() > top_formats {
        formats.truncate(top_formats);
    }

    let mut heaviest_files: Vec<HeavyFileItem> = acc
        .heavy_heap
        .into_iter()
        .map(|Reverse((sz, path, extension, ts_bits))| HeavyFileItem {
            path,
            extension,
            size_bytes: sz,
            last_used_ts: f64::from_bits(ts_bits),
        })
        .collect();
    heaviest_files.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));

    if let Some(cb) = progress {
        cb(100, "Mapa de almacenamiento completado");
    }

    StorageHierarchyReport {
        root_node,
        formats,
        heaviest_files,
    }
}

fn norm_key(p: &Path) -> String {
    p.to_string_lossy().to_ascii_lowercase()
}

/// Ruta con la carpeta en forma canonica (sin `\\?\`), igual que las del informe.
fn canonical_moved_path(p: &Path) -> PathBuf {
    let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else {
        return p.to_path_buf();
    };
    match fs::canonicalize(parent) {
        Ok(dir) => {
            let s = dir.to_string_lossy();
            PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)).join(name)
        }
        Err(_) => p.to_path_buf(),
    }
}

/// Descuenta en memoria archivos movidos a Cuarentena para actualizar Arbol y Treemap sin reanalizar.
pub fn subtract_moved_from_tree(report: &mut StorageHierarchyReport, moved: &[PathBuf]) {
    // El informe guarda rutas canonicas (nombres largos); lo movido puede llegar con nombres
    // cortos 8.3 (p. ej. RUNNER~1). El archivo ya no existe, pero su carpeta si: se resuelve esa.
    let moved_set: HashSet<String> = moved
        .iter()
        .flat_map(|p| [norm_key(p), norm_key(&canonical_moved_path(p))])
        .collect();
    if moved_set.is_empty() {
        return;
    }
    let mut sizes: HashMap<String, u64> = HashMap::new();
    for h in &report.heaviest_files {
        let k = norm_key(&h.path);
        if moved_set.contains(&k) {
            sizes.insert(k, h.size_bytes);
        }
    }
    for fg in &report.formats {
        for (p, sz) in &fg.top_files {
            let k = norm_key(p);
            if moved_set.contains(&k) {
                sizes.insert(k, *sz);
            }
        }
    }
    if sizes.is_empty() {
        return;
    }

    report
        .heaviest_files
        .retain(|h| !sizes.contains_key(&norm_key(&h.path)));

    for fg in &mut report.formats {
        let mut removed_sum = 0u64;
        let mut removed_cnt = 0usize;
        fg.top_files.retain(|(p, sz)| {
            if sizes.contains_key(&norm_key(p)) {
                removed_sum += *sz;
                removed_cnt += 1;
                false
            } else {
                true
            }
        });
        if removed_cnt > 0 {
            fg.total_bytes = fg.total_bytes.saturating_sub(removed_sum);
            fg.file_count = fg.file_count.saturating_sub(removed_cnt);
            if fg
                .heaviest_file
                .as_ref()
                .is_some_and(|hp| sizes.contains_key(&norm_key(hp)))
            {
                if let Some((np, nsz)) = fg.top_files.first() {
                    fg.heaviest_file = Some(np.clone());
                    fg.heaviest_bytes = *nsz;
                } else {
                    fg.heaviest_file = None;
                    fg.heaviest_bytes = 0;
                }
            }
        }
    }

    fn subtract_node(node: &mut FolderNode, key: &str, sz: u64) {
        let nkey = norm_key(&node.path);
        if key == nkey || key.starts_with(&(nkey.clone() + "\\")) {
            node.size_bytes = node.size_bytes.saturating_sub(sz);
            node.file_count = node.file_count.saturating_sub(1);
            for child in &mut node.children {
                subtract_node(child, key, sz);
            }
        }
    }

    for (k, sz) in sizes {
        subtract_node(&mut report.root_node, &k, sz);
    }
}
