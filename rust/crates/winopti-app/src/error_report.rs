//! Errores que se ven en pantalla (decision del propietario, v1.0.0).
//!
//! Cada error que la app muestra (por ejemplo «No se pudo conectar con GitHub ... (código 12029)»)
//! se anota en crash.log una sola vez por sesion, con donde paso, aunque la app siga abierta. A su
//! lado aparece «Reportar», que abre el informe listo para copiar o enviar por correo o GitHub.
//! Nada se envia solo.

use std::sync::Mutex;

use egui::{Response, Rounding, Ui};
use winopti_core::crash_guard::record_error;
use winopti_core::safety_guard::default_app_data_dir;

use crate::help::WithHelp;
use crate::theme::TrodaiPalette;

/// Titulo del aviso de la campana cuando una tarea se detiene por un fallo interno; su «Reportar»
/// abre los fallos anotados (alli esta el detalle del fallo).
pub const TASK_FAILED_TITLE: &str = "Una tarea se detuvo por un fallo";

/// Errores distintos que se anotan como maximo por sesion: un mensaje que cambia cada segundo no
/// debe llenar crash.log.
const MAX_NOTED: usize = 50;

/// Lo que la persona pidio reportar; lo atiende la ventana principal en el siguiente cuadro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportRequest {
    /// Un error que se vio en pantalla: donde y el mensaje tal cual.
    Error { place: String, message: String },
    /// Los ultimos fallos anotados en crash.log.
    Latest,
}

/// Errores ya anotados en esta sesion (donde y mensaje), para no repetirlos en cada cuadro.
static NOTED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static REQUEST: Mutex<Option<ReportRequest>> = Mutex::new(None);

/// Textos que dicen que la app no pudo hacer algo.
const ERROR_MARKS: &[&str] = &[
    "no se pudo",
    "no fue posible",
    "falló",
    "fallaron",
    "fallida",
    "fallido",
    "denegado",
    "(código ",
];
/// Textos con esas palabras que no son un error de la app: un resultado sin errores, algo que la
/// persona cancelo o un hallazgo del equipo ("errores de disco" no es un fallo de WinOptiAI).
const NOT_ERROR: &[&str] = &[
    "sin errores",
    "sin error",
    "ningún error",
    "ningun error",
    "0 errores",
    "errores: 0",
    "0 fallaron",
    "0 fallos",
    "sin fallos",
    "cancelad",
];

/// El texto de estado cuenta un error de la app (no un hallazgo del equipo ni algo cancelado).
pub fn looks_like_error(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    if t.is_empty() || NOT_ERROR.iter().any(|n| t.contains(n)) {
        return false;
    }
    if ERROR_MARKS.iter().any(|m| t.contains(m)) {
        return true;
    }
    // La palabra "error" o "fallo" sola ("Error: ...", "Fallo de integridad"); "errores" y
    // "fallos" no cuentan porque suelen ser hallazgos ("errores de disco en 14 días").
    t.split(|c: char| !c.is_alphanumeric())
        .any(|word| word == "error" || word == "fallo")
        || has_nonzero_count(&t, "errores: ")
}

/// "errores: 3" (con una cifra distinta de cero despues de la etiqueta).
fn has_nonzero_count(text: &str, label: &str) -> bool {
    text.match_indices(label).any(|(i, _)| {
        text[i + label.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() && c != '0')
    })
}

/// El tramo de un resumen compuesto ("Mostrando 40 de 52 apps | No se pudo consultar winget")
/// que cuenta un error, si hay alguno.
pub fn error_segment(summary: &str) -> Option<&str> {
    summary
        .split(" | ")
        .map(str::trim)
        .find(|s| looks_like_error(s))
}

/// Anota en crash.log un error que se esta viendo en pantalla (una sola vez por sesion).
pub fn note_shown(place: &str, message: &str) {
    let message = message.trim();
    if message.is_empty() {
        return;
    }
    {
        let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        if noted.len() >= MAX_NOTED || noted.iter().any(|(p, m)| p == place && m == message) {
            return;
        }
        noted.push((place.to_string(), message.to_string()));
    }
    // Las pruebas dibujan vistas con errores de ejemplo: nunca escriben en el crash.log real.
    if !cfg!(test) {
        let _ = record_error(&default_app_data_dir(), place, message);
    }
}

/// Pide abrir el informe (lo atiende la ventana principal en el siguiente cuadro).
pub fn request(req: ReportRequest) {
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(req);
}

/// El pedido pendiente, si lo hay (y lo quita).
pub fn take_request() -> Option<ReportRequest> {
    REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Boton «Reportar» de un error en pantalla (texto en el tono de riesgo, sin borde): al pulsarlo
/// pide el informe de ese error.
pub fn report_button(ui: &mut Ui, pal: &TrodaiPalette, place: &str, message: &str) -> Response {
    let resp = ui
        .add(
            egui::Button::new(
                egui::RichText::new("Reportar")
                    .size(11.5)
                    .strong()
                    .color(pal.tag_risk),
            )
            .rounding(Rounding::ZERO),
        )
        .help("Reportar");
    if resp.clicked() {
        request(ReportRequest::Error {
            place: place.to_string(),
            message: message.to_string(),
        });
        // La ventana principal atiende el pedido en el cuadro siguiente: que llegue enseguida.
        ui.ctx().request_repaint();
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_app_errors_from_findings_and_good_results() {
        for text in [
            "No se pudo conectar con GitHub: envío: no se pudo conectar con el servidor (código 12029)",
            "Error de integridad SHA-256: el instalador descargado no coincide",
            "Error: acceso al Registro",
            "El instalador falló 1603. Consulta el registro",
            "Algunos ajustes powercfg fallaron: hibernación",
            "Permiso denegado modificando servicio 'X' (requiere Admin UAC).",
            "Fallo respaldo de clave HKCU\\X: abortando limpieza.",
            "Respaldo verificado. HKCU eliminadas: 4, errores: 2, HKLM pendientes: 0.",
            "Actualización fallida de Zoom",
        ] {
            assert!(looks_like_error(text), "{text}");
        }
        for text in [
            "",
            "Mostrando 40 de 52 apps",
            "3 errores de disco registrados en 14 días",
            "Windows registró fallos de hardware o reinicios inesperados en los últimos 14 días.",
            "Sin errores críticos en 14 días ni anomalías S.M.A.R.T. detectadas.",
            "Errores críticos recientes (14d): 0 WHEA, 1 BSOD",
            "Respaldo verificado. HKCU eliminadas: 4, errores: 0, HKLM pendientes: 1.",
            "Restaurados 3 archivo(s) .reg; 0 fallaron.",
            "No se pudo elevar permisos para desinstalar 'X' (UAC cancelado).",
            "Informes residuales de errores (WER): 120 MB",
        ] {
            assert!(!looks_like_error(text), "{text}");
        }
    }

    #[test]
    fn finds_the_error_inside_a_composite_summary() {
        let summary =
            "Mostrando 40 de 52 apps | 3 con actualización | No se pudo consultar winget (código 5)";
        assert_eq!(
            error_segment(summary),
            Some("No se pudo consultar winget (código 5)")
        );
        assert_eq!(
            error_segment("Mostrando 40 de 52 apps | 3 con actualización"),
            None
        );
    }

    #[test]
    fn notes_each_error_once_and_hands_over_one_request() {
        let place = "prueba de errores";
        note_shown(place, "No se pudo leer X (código 2)");
        note_shown(place, "No se pudo leer X (código 2)");
        note_shown(place, "  ");
        let count = NOTED
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| p == place)
            .count();
        assert_eq!(count, 1);

        request(ReportRequest::Latest);
        request(ReportRequest::Error {
            place: place.into(),
            message: "No se pudo leer X".into(),
        });
        assert!(matches!(take_request(), Some(ReportRequest::Error { .. })));
        assert_eq!(take_request(), None);
    }
}
