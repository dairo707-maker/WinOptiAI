//! Telemetria real de ultimo uso de aplicaciones e Inicio en Windows (sin falsos "Hoy" por fondo ni st_atime).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, TimeZone};
use sysinfo::{ProcessesToUpdate, System};
use winopti_win32::{list_reg_subkeys, read_reg_raw_values, visible_window_pids, RegHive};

const EPOCH_DIFF_1601_1970: u64 = 116_444_736_000_000_000;
const NORM_PREFIX: &str = "__norm:";

const GENERIC_APP_TOKENS: &[&str] = &[
    "microsoft",
    "windows",
    "seiko",
    "epson",
    "hp",
    "lenovo",
    "intel",
    "amd",
    "nvidia",
    "realtek",
    "adobe",
    "google",
    "python",
    "java",
    "oracle",
    "apple",
    "arcgis",
    "office",
    "autodesk",
    "jetbrains",
    "system",
    "update",
    "updater",
    "setup",
    "driver",
    "drivers",
    "runtime",
    "service",
    "helper",
    "plugin",
    "launcher",
    "installer",
    "tools",
    "common",
    "program",
    "software",
    "client",
    "desktop",
    "viewer",
    "reader",
    "player",
    "browser",
    "editor",
    "ide",
    "app",
];

const AUMID_NOISE_SEGMENTS: &[&str] = &[
    "com",
    "org",
    "net",
    "io",
    "app",
    "desktop",
    "exe",
    "bin",
    "electron",
    "win",
    "win32",
    "win64",
    "x64",
    "user",
    "userdata",
    "default",
    "systemprofile",
];

const BROWSER_AUMID_HEADS: &[&str] = &["chrome", "msedge", "brave", "firefox", "opera", "vivaldi"];
const IGNORED_AUMID_HEADS: &[&str] = &[
    "msedgewebview",
    "microsoft.windows.explorer_recommendationsfiles",
];

const COMPONENT_MARKERS: &[&str] = &[
    "add-in",
    "addin",
    "plugin",
    "plug-in",
    "installer",
    "runtime",
    "language pack",
    "paquete de idioma",
    "redistributable",
];

const SUITE_ALIASES: &[(&str, &[&str])] = &[
    (
        "microsoft 365",
        &[
            "excel", "winword", "powerpnt", "outlook", "onenote", "msaccess", "mspub",
        ],
    ),
    (
        "office",
        &[
            "excel", "winword", "powerpnt", "outlook", "onenote", "msaccess", "mspub",
        ],
    ),
    (
        "stata",
        &[
            "statamp",
            "statase",
            "statabe",
            "statamp64",
            "statase64",
            "statamp1764bit",
        ],
    ),
    ("power bi", &["pbidesktop"]),
    ("powerbi", &["pbidesktop"]),
    ("zoom", &["zoom", "zoomuszoomvideomeetings"]),
    ("teams", &["msteams", "teams"]),
    ("whatsapp", &["whatsappdesktop", "whatsapp"]),
];

const BROAD_INSTALL_DIRS: &[&str] = &[
    r"c:\windows",
    r"c:\windows\system32",
    r"c:\windows\syswow64",
    r"c:\program files",
    r"c:\program files (x86)",
    r"c:\program files\common files",
    r"c:\program files (x86)\common files",
    r"c:\programdata",
    r"c:\users",
];

pub fn now_epoch_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn epoch_to_local_dt(ts: f64) -> Option<DateTime<Local>> {
    if ts <= 0.0 || !ts.is_finite() {
        return None;
    }
    let secs = ts.floor() as i64;
    let nanos = ((ts - ts.floor()) * 1_000_000_000.0).clamp(0.0, 999_999_999.0) as u32;
    Local.timestamp_opt(secs, nanos).single()
}

/// Formatea un timestamp epoch como `'Hoy'`, `'Ayer'`, `'Hace N d'`, `'YYYY-MM-DD'` o `'Sin registro'`.
pub fn format_last_used(ts: f64, now: Option<f64>) -> String {
    if ts <= 0.0 {
        return "Sin registro".to_string();
    }
    let cur = now.unwrap_or_else(now_epoch_f64);
    let (Some(dt_val), Some(dt_now)) = (epoch_to_local_dt(ts), epoch_to_local_dt(cur)) else {
        return "Sin registro".to_string();
    };
    let day_diff = (dt_now.date_naive() - dt_val.date_naive()).num_days();
    if day_diff <= 0 {
        "Hoy".to_string()
    } else if day_diff == 1 {
        "Ayer".to_string()
    } else if day_diff < 30 {
        format!("Hace {day_diff} d")
    } else {
        dt_val.format("%Y-%m-%d").to_string()
    }
}

/// Formatea fecha real de ejecucion con respaldo honesto `'Inst. YYYY-MM-DD'` o `'Sin registro'`.
pub fn format_app_last_used(last_used_ts: f64, install_date_ts: f64, now: Option<f64>) -> String {
    if last_used_ts > 0.0 {
        return format_last_used(last_used_ts, now);
    }
    if install_date_ts > 0.0 {
        if let Some(dt_inst) = epoch_to_local_dt(install_date_ts) {
            return format!("Inst. {}", dt_inst.format("%Y-%m-%d"));
        }
    }
    "Sin registro".to_string()
}

/// Convierte FILETIME Windows little-endian (8 bytes, intervalos de 100ns desde 1601) a Unix epoch.
pub fn filetime_bytes_to_epoch(raw: &[u8]) -> f64 {
    if raw.len() < 8 {
        return 0.0;
    }
    let ft = u64::from_le_bytes([
        raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
    ]);
    if ft <= EPOCH_DIFF_1601_1970 {
        return 0.0;
    }
    let ts = (ft - EPOCH_DIFF_1601_1970) as f64 / 10_000_000.0;
    if ts > now_epoch_f64() + 86_400.0 * 365.0 {
        return 0.0;
    }
    ts
}

pub fn norm_alnum(text: &str) -> String {
    let lowered = text.to_ascii_lowercase().replace("++", "plusplus");
    lowered
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn known_folder_map() -> Vec<(&'static str, String)> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let pf64 = std::env::var("ProgramW6432")
        .or_else(|_| std::env::var("ProgramFiles"))
        .unwrap_or_else(|_| r"C:\Program Files".to_string());
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| pf64.clone());
    let pf86 = std::env::var("ProgramFiles(x86)")
        .unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let local =
        std::env::var("LOCALAPPDATA").unwrap_or_else(|_| r"C:\Users\Default\AppData\Local".into());
    let roaming =
        std::env::var("APPDATA").unwrap_or_else(|_| r"C:\Users\Default\AppData\Roaming".into());
    let profile = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\Default".into());
    let progdata = std::env::var("PROGRAMDATA").unwrap_or_else(|_| r"C:\ProgramData".into());

    vec![
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", pf64),
        ("{905E63B6-C1BF-494E-B29C-65B732D3D21A}", pf),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", pf86),
        ("{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}", local),
        ("{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}", roaming.clone()),
        (
            "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}",
            format!("{windir}\\System32"),
        ),
        ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", windir),
        ("{5E6C858F-0E22-4760-9AFE-EA3317B67173}", profile),
        (
            "{0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8}",
            format!("{progdata}\\Microsoft\\Windows\\Start Menu\\Programs"),
        ),
        (
            "{A77F5D77-2E2B-44C3-A6A2-ABA601054A51}",
            format!("{roaming}\\Microsoft\\Windows\\Start Menu\\Programs"),
        ),
        (
            "{9E3995AB-1F9C-4F13-B827-48B24B6C7174}",
            format!("{roaming}\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned"),
        ),
    ]
}

fn rot13(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'a'..='m' | 'A'..='M' => ((c as u8) + 13) as char,
            'n'..='z' | 'N'..='Z' => ((c as u8) - 13) as char,
            _ => c,
        })
        .collect()
}

/// Expande un `{KNOWNFOLDERID}` inicial a su ruta real en disco.
pub fn expand_known_folder(name: &str) -> String {
    let dec = name.replace('/', "\\").trim().to_string();
    if dec.starts_with('{') && dec.len() >= 38 {
        if let (Some(prefix), Some(rest)) = (dec.get(..38), dec.get(38..)) {
            let up = prefix.to_ascii_uppercase();
            for (guid, base_dir) in known_folder_map() {
                if guid == up {
                    let clean_rest = rest.trim_start_matches('\\');
                    return if clean_rest.is_empty() {
                        base_dir
                    } else {
                        format!("{}\\{}", base_dir.trim_end_matches('\\'), clean_rest)
                    };
                }
            }
        }
    }
    dec
}

/// Decodifica ROT13 de UserAssist y expande KNOWNFOLDERIDs.
pub fn decode_userassist_name(encoded: &str) -> String {
    if encoded.is_empty() {
        return String::new();
    }
    expand_known_folder(&rot13(encoded))
}

/// Extrae el FILETIME de ultima ejecucion (bytes 60..68) de un blob UserAssist v5 (72+ bytes).
pub fn parse_userassist_blob(raw: &[u8]) -> f64 {
    if raw.len() < 72 {
        return 0.0;
    }
    filetime_bytes_to_epoch(&raw[60..68])
}

/// Lee el destino local de un `.lnk` Windows (MS-SHLLINK LinkInfo) sin COM ni Python.
pub fn resolve_lnk_target(lnk_path: &Path) -> String {
    let Ok(data) = fs::read(lnk_path) else {
        return String::new();
    };
    if data.len() < 76 || u32::from_le_bytes([data[0], data[1], data[2], data[3]]) != 0x4C {
        return String::new();
    }
    let flags = u32::from_le_bytes([data[20], data[21], data[22], data[23]]);
    let mut pos: usize = 76;
    if (flags & 0x1) != 0 {
        if pos + 2 > data.len() {
            return String::new();
        }
        let id_len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos = pos.saturating_add(2).saturating_add(id_len);
    }
    if (flags & 0x2) == 0 || pos + 12 > data.len() {
        return String::new();
    }
    let li = pos;
    let li_hdr = u32::from_le_bytes([data[li + 4], data[li + 5], data[li + 6], data[li + 7]]);
    let li_flags = u32::from_le_bytes([data[li + 8], data[li + 9], data[li + 10], data[li + 11]]);
    if (li_flags & 0x1) == 0 {
        return String::new();
    }
    if li_hdr >= 0x24 && li + 32 <= data.len() {
        let off_u = u32::from_le_bytes([data[li + 28], data[li + 29], data[li + 30], data[li + 31]])
            as usize;
        if let Some(slice) = data.get(li.saturating_add(off_u)..) {
            let u16s: Vec<u16> = slice
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .take_while(|&w| w != 0)
                .collect();
            return String::from_utf16_lossy(&u16s).trim().to_string();
        }
    } else if li + 20 <= data.len() {
        let off = u32::from_le_bytes([data[li + 16], data[li + 17], data[li + 18], data[li + 19]])
            as usize;
        if let Some(slice) = data.get(li.saturating_add(off)..) {
            let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            return String::from_utf8_lossy(&slice[..end]).trim().to_string();
        }
    }
    String::new()
}

fn store_ts(usage: &mut HashMap<String, f64>, key: String, ts: f64) {
    if key.is_empty() || ts <= 0.0 {
        return;
    }
    let cur = usage.get(&key).copied().unwrap_or(0.0);
    if ts > cur {
        usage.insert(key, ts);
    }
}

fn record_usage_key(usage: &mut HashMap<String, f64>, name_or_path: &str, ts: f64) {
    if ts <= 0.0 || name_or_path.is_empty() {
        return;
    }
    let clean = name_or_path.replace('/', "\\").trim().to_ascii_lowercase();
    if clean.is_empty() {
        return;
    }
    let base = clean.rsplit('\\').next().unwrap_or("").to_string();
    let stem = base.strip_suffix(".exe").unwrap_or(&base).to_string();
    store_ts(usage, clean, ts);
    store_ts(usage, base, ts);
    store_ts(usage, stem.clone(), ts);
    let norm = norm_alnum(&stem);
    if norm.len() >= 4 {
        store_ts(usage, format!("{NORM_PREFIX}{norm}"), ts);
    }
}

fn is_digits_or_profile(seg: &str) -> bool {
    if seg.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    if let Some(rest) = seg.strip_prefix("profile") {
        return rest.chars().all(|c| c.is_ascii_digit());
    }
    false
}

fn strip_13char_app_hash(s: &str) -> &str {
    if let Some(idx) = s.rfind('_') {
        let suffix = &s[idx + 1..];
        if suffix.len() == 13 && suffix.chars().all(|c| c.is_ascii_alphanumeric()) {
            return &s[..idx];
        }
    }
    s
}

fn record_userassist_entry(
    usage: &mut HashMap<String, f64>,
    decoded_name: &str,
    ts: f64,
    lnk_cache: &mut HashMap<String, String>,
) {
    if ts <= 0.0 || decoded_name.is_empty() {
        return;
    }
    let up = decoded_name.to_ascii_uppercase();
    if up.starts_with("UEME_") || up.starts_with("MICROSOFT.AUTOGENERATED.") {
        return;
    }
    let low = decoded_name.to_ascii_lowercase();
    if !low.contains('\\') && !low.contains('/') {
        let no_bang = low.split('!').next().unwrap_or("");
        let no_hash = strip_13char_app_hash(no_bang);
        let head = no_hash.split('.').next().unwrap_or("");
        if IGNORED_AUMID_HEADS.contains(&head) || IGNORED_AUMID_HEADS.contains(&no_hash) {
            return;
        }
        if BROWSER_AUMID_HEADS.contains(&head) {
            store_ts(usage, format!("{NORM_PREFIX}{head}"), ts);
            return;
        }
        let norm_full = norm_alnum(no_hash);
        if norm_full.len() >= 4 {
            store_ts(usage, format!("{NORM_PREFIX}{norm_full}"), ts);
        }
        if no_hash.contains('.') {
            let parts: Vec<&str> = no_hash
                .split('.')
                .filter(|p| {
                    !p.is_empty() && !AUMID_NOISE_SEGMENTS.contains(p) && !is_digits_or_profile(p)
                })
                .collect();
            if !parts.is_empty() {
                let joined = norm_alnum(&parts.join(""));
                if joined.len() >= 4 {
                    store_ts(usage, format!("{NORM_PREFIX}{joined}"), ts);
                }
                if let Some(last) = parts.last() {
                    let tail = norm_alnum(last);
                    if tail.len() >= 4 && !GENERIC_APP_TOKENS.contains(&tail.as_str()) {
                        store_ts(usage, format!("{NORM_PREFIX}{tail}"), ts);
                    }
                }
            }
        }
        return;
    }

    let clean = low.replace('/', "\\").trim().to_string();
    let base = clean.rsplit('\\').next().unwrap_or("");
    if let Some(lnk_stem) = base.strip_suffix(".lnk") {
        let lnk_stem = lnk_stem.trim();
        if !lnk_stem.is_empty() {
            store_ts(usage, lnk_stem.to_string(), ts);
            let norm_lnk = norm_alnum(lnk_stem);
            if norm_lnk.len() >= 4 {
                store_ts(usage, format!("{NORM_PREFIX}{norm_lnk}"), ts);
            }
        }
        let target = if let Some(cached) = lnk_cache.get(&clean) {
            cached.clone()
        } else {
            let t = resolve_lnk_target(Path::new(decoded_name));
            lnk_cache.insert(clean.clone(), t.clone());
            t
        };
        if target.to_ascii_lowercase().ends_with(".exe") {
            record_usage_key(usage, &target, ts);
        }
        return;
    }
    record_usage_key(usage, &clean, ts);
}

/// Construye el mapa de uso real combinando ventanas visibles, BAM, UserAssist, JumplistData y Prefetch.
pub fn read_windows_app_usage_map() -> HashMap<String, f64> {
    let mut usage: HashMap<String, f64> = HashMap::new();
    let now = now_epoch_f64();

    // 1. Solo procesos con ventana principal visible (evita falsos "Hoy" de servicios/agentes de fondo).
    let win_pids: HashSet<u32> = visible_window_pids();
    if !win_pids.is_empty() {
        let mut sys = System::new();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        for (pid, proc_) in sys.processes() {
            if !win_pids.contains(&pid.as_u32()) {
                continue;
            }
            let name = proc_.name().to_string_lossy().to_string();
            if !name.is_empty() {
                record_usage_key(&mut usage, &name, now);
            }
            if let Some(exe) = proc_.exe() {
                record_usage_key(&mut usage, &exe.to_string_lossy(), now);
            }
        }
    }

    // 2. BAM / DAM
    for subroot in [
        r"SYSTEM\CurrentControlSet\Services\bam\State\UserSettings",
        r"SYSTEM\CurrentControlSet\Services\dam\State\UserSettings",
    ] {
        for sid in list_reg_subkeys(RegHive::HKLM, subroot) {
            let full = format!("{subroot}\\{sid}");
            for val in read_reg_raw_values(RegHive::HKLM, &full) {
                if val.data.len() >= 8 {
                    let ts = filetime_bytes_to_epoch(&val.data[..8]);
                    if ts > 0.0 {
                        record_usage_key(&mut usage, &val.name, ts);
                    }
                }
            }
        }
    }

    // 3. UserAssist (HKCU, sin UAC)
    let mut lnk_cache: HashMap<String, String> = HashMap::new();
    let ua_root = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
    for guid in list_reg_subkeys(RegHive::HKCU, ua_root) {
        let count_key = format!("{ua_root}\\{guid}\\Count");
        for val in read_reg_raw_values(RegHive::HKCU, &count_key) {
            let ts = parse_userassist_blob(&val.data);
            if ts > 0.0 {
                let dec = decode_userassist_name(&val.name);
                if !dec.is_empty() {
                    record_userassist_entry(&mut usage, &dec, ts, &mut lnk_cache);
                }
            }
        }
    }

    // 4. JumplistData (HKCU, sin UAC)
    for val in read_reg_raw_values(
        RegHive::HKCU,
        r"Software\Microsoft\Windows\CurrentVersion\Search\JumplistData",
    ) {
        if val.data.len() >= 8 {
            let ts = filetime_bytes_to_epoch(&val.data[..8]);
            if ts > 0.0 && !val.name.is_empty() {
                let expanded = expand_known_folder(&val.name);
                record_userassist_entry(&mut usage, &expanded, ts, &mut lnk_cache);
            }
        }
    }

    // 5. Prefetch (*.pf mtime)
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let prefetch_dir = Path::new(&windir).join("Prefetch");
    if let Ok(rd) = fs::read_dir(&prefetch_dir) {
        for entry in rd.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.to_ascii_lowercase().ends_with(".pf") {
                if let Some((app_part, _)) = fname.rsplit_once('-') {
                    if let Ok(meta) = entry.metadata() {
                        if let Ok(mtime) = meta.modified() {
                            if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                                record_usage_key(
                                    &mut usage,
                                    &app_part.to_ascii_lowercase(),
                                    dur.as_secs_f64(),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    usage
}

fn extract_exe_candidates(command: &str) -> Vec<String> {
    let clean = command.trim().trim_matches(['"', '\'']);
    let low = clean.to_ascii_lowercase();
    let Some(idx) = low.find(".exe") else {
        return Vec::new();
    };
    let slice = &clean[..idx + 4];
    let token = slice
        .rsplit(['"', '\''])
        .next()
        .unwrap_or(slice)
        .replace('/', "\\")
        .trim()
        .to_string();
    let base = token.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
    if base.is_empty()
        || matches!(
            base.as_str(),
            "uninstall.exe" | "unins000.exe" | "uninst.exe" | "setup.exe" | "msiexec.exe"
        )
    {
        return Vec::new();
    }
    let stem = base.strip_suffix(".exe").unwrap_or(&base).to_string();
    let mut out = vec![base, stem.clone()];
    let norm = norm_alnum(&stem);
    if norm.len() >= 4 {
        out.push(format!("{NORM_PREFIX}{norm}"));
    }
    out
}

fn clean_app_display_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut depth = 0usize;
    for ch in name.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '®' | '™' | '©' => out.push(' '),
            _ if depth == 0 => out.push(ch.to_ascii_lowercase()),
            _ => {}
        }
    }
    // Quitar tokens de version sueltos v1.2.3
    let words: Vec<String> = out
        .split_whitespace()
        .filter(|w| {
            let trimmed = w.trim_start_matches('v');
            !(trimmed.contains('.') && trimmed.chars().all(|c| c.is_ascii_digit() || c == '.'))
        })
        .map(|w| w.trim_matches(['-', '_']).to_string())
        .filter(|w| !w.is_empty())
        .collect();
    words.join(" ")
}

/// Resuelve el ultimo timestamp de uso real sin falsos positivos de fabricante.
pub fn lookup_usage_ts(
    usage_map: &HashMap<String, f64>,
    name: &str,
    command: &str,
    install_dir: &str,
) -> f64 {
    let mut best = 0.0_f64;
    let mut candidates = extract_exe_candidates(command);

    if !name.trim().is_empty() {
        let nlow = name.trim().to_ascii_lowercase();
        let clean_name = clean_app_display_name(name);
        for nm in [&nlow, &clean_name] {
            if nm.is_empty() {
                continue;
            }
            candidates.push(nm.clone());
            candidates.push(format!("{nm}.exe"));
            let norm = norm_alnum(nm);
            if norm.len() >= 4 {
                candidates.push(format!("{NORM_PREFIX}{norm}"));
            }
        }

        let words: Vec<&str> = clean_name.split_whitespace().collect();
        if words.len() == 2
            && GENERIC_APP_TOKENS.contains(&words[1])
            && !GENERIC_APP_TOKENS.contains(&words[0])
        {
            let w0_norm = norm_alnum(words[0]);
            if w0_norm.len() >= 4 {
                candidates.push(format!("{NORM_PREFIX}{w0_norm}"));
                candidates.push(words[0].to_string());
                candidates.push(format!("{}.exe", words[0]));
            }
        }
        if words.len() >= 2 && matches!(words[0], "microsoft" | "google" | "adobe") {
            let tail_name = words[1..].join(" ");
            let tail_norm = norm_alnum(&tail_name);
            if tail_norm.len() >= 6 {
                candidates.push(tail_name);
                candidates.push(format!("{NORM_PREFIX}{tail_norm}"));
            }
        }

        let clean_low = if clean_name.is_empty() {
            &nlow
        } else {
            &clean_name
        };
        let is_component = COMPONENT_MARKERS.iter().any(|t| clean_low.contains(t));
        if !is_component {
            for &(needle, exes) in SUITE_ALIASES {
                if clean_low.contains(needle) {
                    for &exe in exes {
                        candidates.push(exe.to_string());
                        candidates.push(format!("{exe}.exe"));
                        candidates.push(format!("{NORM_PREFIX}{}", norm_alnum(exe)));
                    }
                }
            }
        }
    }

    for cand in &candidates {
        if let Some(&ts) = usage_map.get(cand) {
            if ts > best {
                best = ts;
            }
        }
    }

    let norm_dir = install_dir
        .trim()
        .trim_matches(['"', '\''])
        .replace('/', "\\")
        .to_ascii_lowercase()
        .trim_end_matches('\\')
        .to_string();
    if best == 0.0
        && !norm_dir.is_empty()
        && !BROAD_INSTALL_DIRS.contains(&norm_dir.as_str())
        && norm_dir.matches('\\').count() >= 2
    {
        let dir_prefix = format!("{norm_dir}\\");
        let tail_dir = if norm_dir.len() >= 3 && norm_dir.as_bytes()[1] == b':' {
            format!("{}\\", &norm_dir[2..])
        } else {
            String::new()
        };
        for (key, &ts) in usage_map {
            if key.starts_with(NORM_PREFIX) || !key.contains('\\') {
                continue;
            }
            if key.starts_with(&dir_prefix) || (!tail_dir.is_empty() && key.contains(&tail_dir)) {
                let base = key.rsplit('\\').next().unwrap_or("");
                if matches!(
                    base,
                    "uninstall.exe" | "unins000.exe" | "uninst.exe" | "setup.exe"
                ) {
                    continue;
                }
                if ts > best {
                    best = ts;
                }
            }
        }
    }

    best
}

/// Devuelve huella de RAM residente (MB) agregada por nombre de ejecutable en minusculas.
pub fn get_running_ram_by_exe() -> HashMap<String, f64> {
    let mut totals: HashMap<String, f64> = HashMap::new();
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    for proc_ in sys.processes().values() {
        let nm = proc_.name().to_string_lossy().to_ascii_lowercase();
        if nm.is_empty() {
            continue;
        }
        let rss_mb = proc_.memory() as f64 / (1024.0 * 1024.0);
        *totals.entry(nm.clone()).or_insert(0.0) += rss_mb;
        let stem = nm.strip_suffix(".exe").unwrap_or(&nm).to_string();
        *totals.entry(stem).or_insert(0.0) += rss_mb;
    }
    totals
}
