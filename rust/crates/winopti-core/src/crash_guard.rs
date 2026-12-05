//! Registro de fallos y aviso al abrir (lo que hacian `crash_guard.py` y `crash_reporter.py` en
//! la v0.6.x; decision del propietario para la 1.0.0).
//!
//! - Un fallo interno (panic) de cualquier hilo se anota en `crash.log` con la hora, la version,
//!   el hilo, el mensaje y el lugar del codigo. Un error grave de Windows (por ejemplo 0xC0000005)
//!   tambien, con el programa o biblioteca donde ocurrio.
//! - `crash_session.lock` marca la sesion abierta. Si al abrir la app sigue ahi (la anterior no se
//!   cerro bien) y hay un cierre anotado despues de su inicio, se arma un informe sin el nombre de
//!   usuario ni el del equipo para que la persona lo copie o lo envie por correo o GitHub. Nada se
//!   envia solo.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::{Local, NaiveDateTime, TimeZone};
use serde::{Deserialize, Serialize};
use winopti_win32::{read_reg_values, set_native_crash_handler, NativeCrash, RegHive};

use crate::safety_guard::atomic_write_text;
use crate::updater::{APP_VERSION, REPO_WEB_URL};

pub const CRASH_LOG_NAME: &str = "crash.log";
/// Distinto del `session_lock.json` de la v0.6.x, que significa otra cosa.
pub const SESSION_LOCK_NAME: &str = "crash_session.lock";
pub const REPORTS_DIR_NAME: &str = "reports";
/// Correo para los informes (decision del propietario en la v0.6.9; ya es publico en el repo).
pub const REPORT_EMAIL: &str = "datg.2007@hotmail.com";
/// Largo maximo del enlace de correo: algunos programas de correo cortan los mas largos.
pub const MAX_MAILTO_CHARS: usize = 1900;
/// Largo maximo del enlace a GitHub: sin sesion iniciada GitHub duplica la direccion y desde
/// unos 5.900 caracteres responde con un error (leccion de la v0.6.x).
pub const MAX_ISSUE_URL_CHARS: usize = 3000;
/// Al pasar este tamano, crash.log pasa a crash.old.log y se empieza uno nuevo.
const MAX_LOG_BYTES: u64 = 512 * 1024;
/// Anotaciones que entran como maximo en un informe (las mas recientes).
const MAX_REPORT_ENTRIES: usize = 4;

const HEADER_START: &str = "==== ";
const HEADER_END: &str = " ====";
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// Un fallo en el hilo de la ventana cierra la app.
pub const KIND_APP_CLOSED: &str = "la app se cerró por un fallo interno";
/// Un fallo en una tarea en segundo plano la detiene, pero la app sigue abierta.
pub const KIND_TASK_FAILED: &str = "fallo interno en una tarea (la app siguió abierta)";
pub const KIND_WINDOWS_ERROR: &str = "la app se cerró por un error de Windows";
/// Un error que la app mostró en pantalla (por ejemplo «No se pudo conectar con GitHub ... (código
/// 12029)»): la app siguió abierta (decisión del propietario, v1.0.0).
pub const KIND_ACTION_ERROR: &str = "error en una acción (la app siguió abierta)";

/// Comienzo del título de cada clase de informe.
const CRASH_REPORT_TITLE: &str = "Informe de fallo de WinOptiAI";
const ERROR_REPORT_TITLE: &str = "Informe de error de WinOptiAI";

const TRUNCATED_NOTE: &str = "\n\n(Informe recortado: el completo quedó copiado en el portapapeles y guardado en la carpeta reports de WinOptiAI. Pégalo aquí si puedes.)";

/// Hora local con el formato de las anotaciones ("2026-12-04 10:58:03").
fn now_text() -> String {
    Local::now().format(TIME_FORMAT).to_string()
}

/// La anotación es de un cierre de la app. Los fallos de tareas y los errores de acciones no lo
/// son: la app siguió abierta y no se avisa al volver a abrirla.
pub fn closes_app(kind: &str) -> bool {
    kind == KIND_APP_CLOSED || kind == KIND_WINDOWS_ERROR
}

/// Una anotacion de crash.log: cabecera y una linea "Campo: valor" por dato.
pub fn format_entry(when: &str, version: &str, kind: &str, fields: &[(&str, &str)]) -> String {
    let mut out = format!("{HEADER_START}{when} | WinOptiAI {version} | {kind}{HEADER_END}\n");
    for (name, value) in fields {
        // Una sola linea por dato: un mensaje con saltos de linea no debe parecer otra anotacion.
        let value = value.replace(['\r', '\n'], " ");
        out.push_str(&format!("{name}: {}\n", value.trim()));
    }
    out.push('\n');
    out
}

/// Agrega una anotacion a crash.log (si crecio demasiado, lo deja como crash.old.log).
pub fn append_entry(dir: &Path, entry: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let log = dir.join(CRASH_LOG_NAME);
    if fs::metadata(&log).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = fs::rename(&log, dir.join("crash.old.log"));
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)?
        .write_all(entry.as_bytes())
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "fallo sin mensaje".to_string()
    }
}

static GUARD: OnceLock<(PathBuf, &'static str)> = OnceLock::new();

/// Empieza a anotar los fallos de este proceso en `dir\crash.log`. Solo cuenta la primera llamada.
pub fn install(dir: PathBuf, version: &'static str) {
    if GUARD.set((dir, version)).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some((dir, version)) = GUARD.get() {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("sin nombre");
            let kind = if name == "main" {
                KIND_APP_CLOSED
            } else {
                KIND_TASK_FAILED
            };
            let place = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_default();
            let message = panic_text(info.payload());
            let entry = format_entry(
                &now_text(),
                version,
                kind,
                &[("Hilo", name), ("Lugar", &place), ("Mensaje", &message)],
            );
            let _ = append_entry(dir, &entry);
        }
        previous(info);
    }));
    set_native_crash_handler(on_native_crash);
}

/// Anota en crash.log un error que la app mostró en pantalla, con dónde pasó y el mensaje tal cual.
pub fn record_error(dir: &Path, place: &str, message: &str) -> std::io::Result<()> {
    let entry = format_entry(
        &now_text(),
        APP_VERSION,
        KIND_ACTION_ERROR,
        &[("Dónde", place), ("Mensaje", message)],
    );
    append_entry(dir, &entry)
}

fn on_native_crash(crash: &NativeCrash) {
    if let Some((dir, version)) = GUARD.get() {
        let entry = format_entry(
            &now_text(),
            version,
            KIND_WINDOWS_ERROR,
            &[
                ("Código", &native_code_text(crash.code)),
                ("Lugar", &native_place_text(crash)),
            ],
        );
        let _ = append_entry(dir, &entry);
    }
}

/// "0xC0000005 (acceso a memoria no válida)".
pub fn native_code_text(code: u32) -> String {
    let what = match code {
        0xC000_0005 => "acceso a memoria no válida",
        0xC000_00FD => "desbordamiento de pila",
        0xC000_0409 => "comprobación de seguridad del búfer",
        0xC000_001D => "instrucción no válida",
        0xC000_0374 => "memoria del programa dañada",
        0xC000_0094 => "división entre cero",
        0x8000_0003 => "punto de interrupción",
        _ => "error de Windows",
    };
    format!("0x{code:08X} ({what})")
}

/// "nvoglv64.dll+0x1A2B3" o la direccion sola si no se sabe el modulo.
pub fn native_place_text(crash: &NativeCrash) -> String {
    if crash.module.is_empty() {
        format!("0x{:X}", crash.offset)
    } else {
        format!("{}+0x{:X}", crash.module, crash.offset)
    }
}

/// Marca de la sesion abierta (`crash_session.lock`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub pid: u32,
    pub started_ts: f64,
    pub version: String,
}

fn read_session(path: &Path) -> Option<SessionInfo> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// Marca el inicio de esta sesion. Devuelve la anterior si no se cerro bien (su marca seguia
/// ahi); una marca ilegible cuenta como sesion sin fecha.
pub fn begin_session(dir: &Path, now_ts: f64) -> Option<SessionInfo> {
    let path = dir.join(SESSION_LOCK_NAME);
    let previous = path.exists().then(|| {
        read_session(&path).unwrap_or(SessionInfo {
            pid: 0,
            started_ts: 0.0,
            version: String::new(),
        })
    });
    let current = SessionInfo {
        pid: std::process::id(),
        started_ts: now_ts,
        version: APP_VERSION.to_string(),
    };
    if let Ok(json) = serde_json::to_string(&current) {
        let _ = atomic_write_text(&path, &json);
    }
    previous
}

/// Cierre normal: quita la marca de esta sesion (nunca la de otro proceso).
pub fn end_session(dir: &Path) {
    let path = dir.join(SESSION_LOCK_NAME);
    if read_session(&path).is_none_or(|s| s.pid == std::process::id()) {
        let _ = fs::remove_file(&path);
    }
}

/// Una anotacion leida de crash.log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashEntry {
    pub when: String,
    pub kind: String,
    /// Cabecera y datos, tal como estan en el archivo.
    pub text: String,
}

/// Anotaciones de esta version en crash.log (las de la v0.6.x tienen otro formato y se ignoran).
pub fn parse_entries(log: &str) -> Vec<CrashEntry> {
    let mut out: Vec<CrashEntry> = Vec::new();
    let mut open = false;
    for line in log.lines() {
        let header = line
            .strip_prefix(HEADER_START)
            .and_then(|l| l.strip_suffix(HEADER_END))
            .map(|inner| inner.split(" | ").collect::<Vec<_>>());
        if let Some(parts) = header {
            if parts.len() == 3
                && parts[1].starts_with("WinOptiAI ")
                && NaiveDateTime::parse_from_str(parts[0], TIME_FORMAT).is_ok()
            {
                out.push(CrashEntry {
                    when: parts[0].to_string(),
                    kind: parts[2].to_string(),
                    text: format!("{line}\n"),
                });
                open = true;
                continue;
            }
        }
        if line.trim().is_empty() {
            // Cada anotacion termina en una linea en blanco: lo que sigue no es suyo.
            open = false;
        } else if open {
            if let Some(last) = out.last_mut() {
                last.text.push_str(line);
                last.text.push('\n');
            }
        }
    }
    out
}

fn read_log(dir: &Path) -> Option<String> {
    let raw = fs::read(dir.join(CRASH_LOG_NAME)).ok()?;
    Some(String::from_utf8_lossy(&raw).into_owned())
}

/// Informe para mostrar al abrir: los fallos anotados desde que empezo la sesion anterior, solo
/// si alguno cerro la app. `None` si no hubo cierre anotado (por ejemplo un apagon).
pub fn pending_report(dir: &Path, previous: &SessionInfo) -> Option<String> {
    let entries = pending_entries(&read_log(dir)?, previous.started_ts)?;
    Some(build_report(&entries))
}

/// Las anotaciones desde `since_ts` (hora local), si alguna cerro la app.
pub fn pending_entries(log: &str, since_ts: f64) -> Option<Vec<CrashEntry>> {
    if since_ts <= 0.0 {
        return None;
    }
    let since = Local
        .timestamp_opt(since_ts as i64, 0)
        .single()?
        .format(TIME_FORMAT)
        .to_string();
    let recent: Vec<CrashEntry> = parse_entries(log)
        .into_iter()
        .filter(|e| e.when >= since)
        .collect();
    recent.iter().any(|e| closes_app(&e.kind)).then_some(recent)
}

/// Informe con los ultimos fallos anotados (para enviarlo desde Acerca de). `None` si no hay.
pub fn latest_report(dir: &Path) -> Option<String> {
    let entries = parse_entries(&read_log(dir)?);
    (!entries.is_empty()).then(|| build_report(&entries))
}

/// Informe listo para leer o enviar, con los datos de este equipo quitados.
pub fn build_report(entries: &[CrashEntry]) -> String {
    build_report_with(entries, &windows_build(), &personal_names())
}

/// [`build_report`] con la version de Windows y los nombres a quitar dados.
pub fn build_report_with(
    entries: &[CrashEntry],
    windows: &str,
    names: &[(String, &'static str)],
) -> String {
    let start = entries.len().saturating_sub(MAX_REPORT_ENTRIES);
    let mut out = format!(
        "{CRASH_REPORT_TITLE} {APP_VERSION} (sin nombre de usuario ni de equipo)\nWindows: {windows}\n\n"
    );
    for e in &entries[start..] {
        out.push_str(&e.text);
        out.push('\n');
    }
    anonymize(out.trim_end(), names)
}

/// Informe de un solo error que se vio en pantalla (botón «Reportar»), sin datos de este equipo.
pub fn error_report(place: &str, message: &str) -> String {
    error_report_with(
        &now_text(),
        place,
        message,
        &windows_build(),
        &personal_names(),
    )
}

/// [`error_report`] con la hora, la versión de Windows y los nombres a quitar dados.
pub fn error_report_with(
    when: &str,
    place: &str,
    message: &str,
    windows: &str,
    names: &[(String, &'static str)],
) -> String {
    let message = message.replace(['\r', '\n'], " ");
    let text = format!(
        "{ERROR_REPORT_TITLE} {APP_VERSION} (sin nombre de usuario ni de equipo)\nWindows: {windows}\nHora: {when}\nDónde: {}\nMensaje: {}",
        place.trim(),
        message.trim()
    );
    anonymize(&text, names)
}

/// "error" para el informe de un error en pantalla y "fallo" para el de los fallos anotados.
fn report_word(report: &str) -> &'static str {
    if report.starts_with(ERROR_REPORT_TITLE) {
        "error"
    } else {
        "fallo"
    }
}

/// "compilación 26200.7171 (25H2)", leido del Registro (solo lectura).
fn windows_build() -> String {
    let values = read_reg_values(
        RegHive::HKLM,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
    );
    let get = |name: &str| {
        values
            .iter()
            .find(|v| v.name.eq_ignore_ascii_case(name))
            .map(|v| v.value_str.trim().to_string())
            .unwrap_or_default()
    };
    let (build, ubr, display) = (get("CurrentBuild"), get("UBR"), get("DisplayVersion"));
    if build.is_empty() {
        return "sin dato".to_string();
    }
    let mut text = format!("compilación {build}");
    if !ubr.is_empty() {
        text.push_str(&format!(".{ubr}"));
    }
    if !display.is_empty() {
        text.push_str(&format!(" ({display})"));
    }
    text
}

/// Nombre de usuario, carpeta del perfil y nombre del equipo, con su reemplazo.
fn personal_names() -> Vec<(String, &'static str)> {
    let mut names = Vec::new();
    for (var, placeholder) in [
        ("USERNAME", "<usuario>"),
        ("COMPUTERNAME", "<equipo>"),
        ("USERDOMAIN", "<equipo>"),
    ] {
        if let Ok(v) = std::env::var(var) {
            names.push((v, placeholder));
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        if let Some(folder) = Path::new(&profile).file_name() {
            names.push((folder.to_string_lossy().into_owned(), "<usuario>"));
        }
    }
    names
}

/// Quita del texto los nombres dados (sin importar mayusculas), solo como palabra completa: el
/// usuario "ana" no cambia "Analizar". Nombres de menos de 3 letras se dejan (romperian el texto).
pub fn anonymize(text: &str, names: &[(String, &'static str)]) -> String {
    let mut sorted: Vec<&(String, &'static str)> = names
        .iter()
        .filter(|(n, _)| n.trim().chars().count() >= 3)
        .collect();
    // Primero los mas largos: "DAIRO-PC" antes que "DAIRO".
    sorted.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    let mut out = text.to_string();
    for (name, placeholder) in sorted {
        out = replace_word_ignore_case(&out, name.trim(), placeholder);
    }
    out
}

fn replace_word_ignore_case(text: &str, needle: &str, replacement: &str) -> String {
    let (hay, pat) = (text.as_bytes(), needle.as_bytes());
    let mut out = String::with_capacity(text.len());
    let (mut i, mut last) = (0, 0);
    while i + pat.len() <= hay.len() {
        let bounded = (i == 0 || !hay[i - 1].is_ascii_alphanumeric())
            && (i + pat.len() == hay.len() || !hay[i + pat.len()].is_ascii_alphanumeric());
        if bounded
            && hay[i..i + pat.len()].eq_ignore_ascii_case(pat)
            && text.is_char_boundary(i)
            && text.is_char_boundary(i + pat.len())
        {
            out.push_str(&text[last..i]);
            out.push_str(replacement);
            i += pat.len();
            last = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[last..]);
    out
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `prefix` + el informe codificado; si no cabe en `max`, lo recorta y agrega una nota.
fn fit_url(prefix: &str, report: &str, max: usize, crlf: bool) -> String {
    let encode = |s: &str| {
        if crlf {
            // Los programas de correo esperan saltos de linea CRLF (RFC 6068).
            percent_encode(&s.replace('\n', "\r\n"))
        } else {
            percent_encode(s)
        }
    };
    let full = format!("{prefix}{}", encode(report));
    if full.len() <= max {
        return full;
    }
    let chars: Vec<char> = report.chars().collect();
    let body = |n: usize| chars[..n].iter().collect::<String>() + TRUNCATED_NOTE;
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if prefix.len() + encode(&body(mid)).len() <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    format!("{prefix}{}", encode(&body(lo)))
}

/// Borrador de correo con el informe, para [`REPORT_EMAIL`].
pub fn mailto_url(report: &str) -> String {
    let subject = format!(
        "WinOptiAI {APP_VERSION}: informe de {}",
        report_word(report)
    );
    let prefix = format!(
        "mailto:{REPORT_EMAIL}?subject={}&body=",
        percent_encode(&subject)
    );
    fit_url(&prefix, report, MAX_MAILTO_CHARS, true)
}

/// Reporte nuevo en GitHub con el informe ya escrito (la persona decide si lo publica).
pub fn github_issue_url(report: &str) -> String {
    let title = format!(
        "Informe de {} en WinOptiAI {APP_VERSION}",
        report_word(report)
    );
    let prefix = format!(
        "{REPO_WEB_URL}/issues/new?title={}&body=",
        percent_encode(&title)
    );
    fit_url(&prefix, report, MAX_ISSUE_URL_CHARS, false)
}

/// Guarda el informe completo en `reports\informe-fallo-AAAAMMDD-HHMMSS.txt` (o `informe-error-...`
/// si es el de un error en pantalla).
pub fn save_report(dir: &Path, report: &str) -> Option<PathBuf> {
    let name = format!(
        "informe-{}-{}.txt",
        report_word(report),
        Local::now().format("%Y%m%d-%H%M%S")
    );
    let path = dir.join(REPORTS_DIR_NAME).join(name);
    atomic_write_text(&path, report).ok().map(|_| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(when: &str, kind: &str, message: &str) -> String {
        format_entry(
            when,
            "1.0.0",
            kind,
            &[
                ("Hilo", "main"),
                ("Lugar", "src\\main.rs:10:5"),
                ("Mensaje", message),
            ],
        )
    }

    #[test]
    fn entries_round_trip_and_ignore_other_formats() {
        let log = format!(
            "[2026-11-27 08:02:11] Bloqueo de interfaz de 8.4 s (formato de la v0.6.x)\n\n{}{}Linea suelta que no es de nadie\n",
            entry("2026-12-04 10:58:03", KIND_TASK_FAILED, "indice fuera de rango\nsegunda linea"),
            entry("2026-12-04 11:02:40", KIND_APP_CLOSED, "sin memoria"),
        );
        let entries = parse_entries(&log);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].when, "2026-12-04 10:58:03");
        assert_eq!(entries[0].kind, KIND_TASK_FAILED);
        // El salto de linea del mensaje no crea otra anotacion ni otra linea.
        assert!(entries[0]
            .text
            .contains("Mensaje: indice fuera de rango segunda linea\n"));
        assert_eq!(entries[1].kind, KIND_APP_CLOSED);
        assert!(!entries[1].text.contains("Linea suelta"));
    }

    #[test]
    fn session_mark_tells_if_the_previous_one_ended_badly() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(begin_session(dir.path(), 1000.0), None);
        // Sin cierre normal: la siguiente apertura encuentra la marca anterior.
        let prev = begin_session(dir.path(), 2000.0).expect("marca anterior");
        assert_eq!(prev.started_ts, 1000.0);
        assert_eq!(prev.pid, std::process::id());
        end_session(dir.path());
        assert!(!dir.path().join(SESSION_LOCK_NAME).exists());
        assert_eq!(begin_session(dir.path(), 3000.0), None);
        // Nunca quita la marca de otro proceso.
        let other = SessionInfo {
            pid: std::process::id().wrapping_add(1),
            started_ts: 1.0,
            version: "1.0.0".into(),
        };
        let path = dir.path().join(SESSION_LOCK_NAME);
        fs::write(&path, serde_json::to_string(&other).unwrap()).unwrap();
        end_session(dir.path());
        assert!(path.exists());
        // Una marca ilegible cuenta como sesion sin fecha (no muestra informes viejos).
        fs::write(&path, "no es json").unwrap();
        let unknown = begin_session(dir.path(), 4000.0).unwrap();
        assert_eq!(unknown.started_ts, 0.0);
        assert_eq!(pending_entries("", unknown.started_ts), None);
    }

    #[test]
    fn report_only_after_a_crash_since_the_previous_start() {
        let start = Local
            .with_ymd_and_hms(2026, 12, 4, 10, 0, 0)
            .single()
            .unwrap()
            .timestamp() as f64;
        let log = format!(
            "{}{}{}",
            entry("2026-12-03 09:00:00", KIND_APP_CLOSED, "fallo de ayer"),
            entry("2026-12-04 10:30:00", KIND_TASK_FAILED, "tarea"),
            entry("2026-12-04 10:45:00", KIND_APP_CLOSED, "fallo de hoy"),
        );
        let recent = pending_entries(&log, start).expect("hubo un cierre");
        assert_eq!(recent.len(), 2, "lo de antes de la sesion queda fuera");
        // Solo fallos de tareas (la app siguio abierta): no se avisa al abrir.
        let only_tasks = entry("2026-12-04 10:30:00", KIND_TASK_FAILED, "tarea");
        assert_eq!(pending_entries(&only_tasks, start), None);

        let names = vec![
            ("Dairo".to_string(), "<usuario>"),
            ("DAIRO-PC".to_string(), "<equipo>"),
        ];
        let mut with_path = recent.clone();
        with_path[1]
            .text
            .push_str("Archivo: C:\\Users\\dairo\\Documentos\\notas.txt en DAIRO-PC\n");
        let report = build_report_with(&with_path, "compilación 26200.7171 (25H2)", &names);
        assert!(report.starts_with("Informe de fallo de WinOptiAI"));
        assert!(report.contains("Windows: compilación 26200.7171 (25H2)"));
        assert!(report.contains("fallo de hoy"));
        assert!(report.contains("C:\\Users\\<usuario>\\Documentos"));
        assert!(report.contains("en <equipo>"));
        assert!(!report.to_lowercase().contains("dairo"));
    }

    #[test]
    fn anonymize_replaces_whole_words_only() {
        let names = vec![
            ("ana".to_string(), "<usuario>"),
            ("PC".to_string(), "<equipo>"),
        ];
        let text = "Analizar C:\\Users\\Ana\\x y ANA, PC";
        assert_eq!(
            anonymize(text, &names),
            "Analizar C:\\Users\\<usuario>\\x y <usuario>, PC"
        );
        // Nombres con tilde: coinciden tal cual.
        let names = vec![("José".to_string(), "<usuario>")];
        assert_eq!(
            anonymize("C:\\Users\\José\\a", &names),
            "C:\\Users\\<usuario>\\a"
        );
    }

    #[test]
    fn links_fit_their_limits_and_keep_the_report_readable() {
        let short = "Informe\nLinea 2";
        let mail = mailto_url(short);
        assert!(mail.starts_with(&format!("mailto:{REPORT_EMAIL}?subject=WinOptiAI%20")));
        assert!(mail.ends_with("Informe%0D%0ALinea%202"));
        let issue = github_issue_url(short);
        assert!(issue.starts_with(&format!("{REPO_WEB_URL}/issues/new?title=")));
        assert!(issue.ends_with("Informe%0ALinea%202"));

        let long = "Mensaje: índice fuera de rango ".repeat(400);
        let mail = mailto_url(&long);
        assert!(mail.len() <= MAX_MAILTO_CHARS, "{}", mail.len());
        assert!(mail.ends_with(&percent_encode(&TRUNCATED_NOTE.replace('\n', "\r\n"))));
        let issue = github_issue_url(&long);
        assert!(issue.len() <= MAX_ISSUE_URL_CHARS, "{}", issue.len());
        assert!(
            issue.len() > MAX_ISSUE_URL_CHARS - 200,
            "aprovecha el espacio"
        );
    }

    #[test]
    fn errors_shown_on_screen_are_logged_but_never_count_as_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let msg = "No se pudo conectar con GitHub: envío: no se pudo conectar con el servidor; revise internet, el firewall o el antivirus (código 12029)";
        record_error(dir.path(), "Acerca de: buscar actualizaciones", msg).unwrap();
        let log = fs::read_to_string(dir.path().join(CRASH_LOG_NAME)).unwrap();
        let entries = parse_entries(&log);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, KIND_ACTION_ERROR);
        assert!(entries[0]
            .text
            .contains("Dónde: Acerca de: buscar actualizaciones\n"));
        assert!(entries[0].text.contains("(código 12029)\n"));
        // Entra en el informe de Acerca de, pero no hace aparecer el aviso de cierre al abrir.
        assert!(latest_report(dir.path())
            .unwrap()
            .contains("(código 12029)"));
        assert_eq!(pending_entries(&log, 1.0), None);
        assert!(!closes_app(KIND_ACTION_ERROR) && !closes_app(KIND_TASK_FAILED));
        assert!(closes_app(KIND_APP_CLOSED) && closes_app(KIND_WINDOWS_ERROR));
        // Con un cierre en la misma sesion, el error de antes acompana al informe.
        let both = format!(
            "{log}{}",
            entry("2099-01-01 00:00:00", KIND_APP_CLOSED, "cierre")
        );
        assert_eq!(pending_entries(&both, 1.0).map(|e| e.len()), Some(2));
    }

    #[test]
    fn a_single_error_report_reads_alone_and_hides_personal_names() {
        let names = vec![("Dairo".to_string(), "<usuario>")];
        let report = error_report_with(
            "2026-12-05 09:10:11",
            "Aplicaciones",
            "No se pudo abrir C:\\Users\\Dairo\\x.log\r\n(código 5)",
            "compilación 26200.7171 (25H2)",
            &names,
        );
        assert!(report.starts_with(ERROR_REPORT_TITLE), "{report}");
        assert!(report.contains("Hora: 2026-12-05 09:10:11\nDónde: Aplicaciones\n"));
        assert!(
            report.ends_with("Mensaje: No se pudo abrir C:\\Users\\<usuario>\\x.log  (código 5)")
        );
        assert!(!report.contains("Dairo"));
        // Correo, GitHub y archivo dicen "error"; el informe de fallos sigue diciendo "fallo".
        assert!(mailto_url(&report).contains("informe%20de%20error"));
        assert!(github_issue_url(&report).contains("title=Informe%20de%20error%20en"));
        assert!(mailto_url("Informe de fallo de WinOptiAI").contains("informe%20de%20fallo"));
        let dir = tempfile::tempdir().unwrap();
        let saved = save_report(dir.path(), &report).unwrap();
        let name = saved.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("informe-error-"), "{name}");
    }

    #[test]
    fn native_errors_read_in_words() {
        assert_eq!(
            native_code_text(0xC000_0005),
            "0xC0000005 (acceso a memoria no válida)"
        );
        assert_eq!(
            native_code_text(0xE000_0001),
            "0xE0000001 (error de Windows)"
        );
        let crash = NativeCrash {
            code: 0xC000_0005,
            module: "nvoglv64.dll".into(),
            offset: 0x1A2B3,
        };
        assert_eq!(native_place_text(&crash), "nvoglv64.dll+0x1A2B3");
    }

    #[test]
    fn log_rotates_when_it_grows_too_much() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join(CRASH_LOG_NAME);
        fs::write(&log, vec![b'x'; (MAX_LOG_BYTES + 10) as usize]).unwrap();
        let e = entry("2026-12-04 12:00:00", KIND_APP_CLOSED, "nuevo");
        append_entry(dir.path(), &e).unwrap();
        assert_eq!(fs::read_to_string(&log).unwrap(), e);
        assert!(dir.path().join("crash.old.log").exists());
        assert!(latest_report(dir.path()).unwrap().contains("nuevo"));
        let saved = save_report(dir.path(), "informe").unwrap();
        assert!(saved.starts_with(dir.path().join(REPORTS_DIR_NAME)));
        assert_eq!(fs::read_to_string(saved).unwrap(), "informe");
    }
}
