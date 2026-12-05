//! Ventana Configuracion (decision del propietario, v1.0.0): Actualizaciones, Inicio y bandeja,
//! Guardia y alertas, y Apariencia. Cada cambio se aplica y se guarda al momento. La ventana solo
//! propone los cambios ([`SettingChange`]); la ventana principal los aplica y los guarda.

use chrono::{Local, TimeZone};
use egui::{Align, Align2, Layout, Rounding, Stroke};
use winopti_apps::own_autostart::{read_own_autostart, OwnAutostart};
use winopti_core::i18n::Lang;
use winopti_core::sre_policy::{recommended_ram_threshold_gb, SREPolicyConfig};
use winopti_core::updater::APP_VERSION;

use crate::help::WithHelp;
use crate::icons::IconAtlas;
use crate::theme::TrodaiPalette;
use crate::widgets::{trodai_button, ActionRole, RaiseRequest};

/// Horas que se pueden elegir para el Vigia diario.
pub const WATCH_HOURS: std::ops::RangeInclusive<u32> = 6..=22;
/// Limites del umbral de RAM libre del alivio automatico (GB).
pub const RAM_THRESHOLD_RANGE: std::ops::RangeInclusive<f64> = 0.5..=8.0;
/// Limites de la alerta de disco casi lleno (GB; 0 = sin alerta).
pub const DISK_ALERT_RANGE: std::ops::RangeInclusive<f64> = 0.0..=50.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    Updates,
    Startup,
    Guard,
    Appearance,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 4] = [
        SettingsSection::Updates,
        SettingsSection::Startup,
        SettingsSection::Guard,
        SettingsSection::Appearance,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsSection::Updates => "Actualizaciones",
            SettingsSection::Startup => "Inicio y bandeja",
            SettingsSection::Guard => "Guardia y alertas",
            SettingsSection::Appearance => "Apariencia",
        }
    }
}

/// Un cambio pedido en la ventana; lo aplica y lo guarda la ventana principal.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingChange {
    AutoCheckUpdates(bool),
    CheckNow,
    StartWithWindows(bool),
    StartMinimized(bool),
    FloatingHud(bool),
    AutoRelief(bool),
    RamThreshold(f64),
    EcoQos(bool),
    DiskAlertGb(f64),
    DailyWatch(bool),
    DailyWatchHours(Vec<u32>),
    DarkMode(bool),
    Language(Lang),
    Animations(bool),
}

/// Lo que la ventana necesita saber de la app para dibujarse.
pub struct SettingsContext<'a> {
    pub config: &'a SREPolicyConfig,
    pub dark_mode: bool,
    pub lang: Lang,
    /// Version nueva ya encontrada ("v1.0.1"); vacio si no hay.
    pub available_update: &'a str,
    /// Acerca de esta buscando o descargando.
    pub update_busy: bool,
    pub disk_free_gb: f64,
}

#[derive(Default)]
pub struct SettingsState {
    pub open: bool,
    section: SettingsSection,
    raise: RaiseRequest,
    autostart: OwnAutostart,
    /// Ruta de este programa (para saber si Windows abre esta copia u otra).
    current_exe: String,
    /// Error del ultimo cambio de «Abrir con Windows», en palabras sencillas.
    autostart_error: String,
    recommended_gb: f64,
    /// Valores que se estan arrastrando: se guardan al soltar el control, no en cada cuadro.
    ram_edit: Option<f64>,
    disk_edit: Option<f64>,
}

impl SettingsState {
    /// Abre la ventana (y la trae al frente) con el estado real de «Abrir con Windows».
    pub fn show(&mut self) {
        self.open = true;
        self.raise.request();
        self.autostart = read_own_autostart();
        self.current_exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        self.autostart_error.clear();
        self.recommended_gb = recommended_ram_threshold_gb();
        self.ram_edit = None;
        self.disk_edit = None;
    }

    /// Despues de cambiar «Abrir con Windows»: vuelve a leer el Registro y guarda el error, si hubo.
    pub fn set_autostart_result(&mut self, result: Result<(), String>) {
        self.autostart = read_own_autostart();
        self.autostart_error = match result {
            Ok(()) => String::new(),
            Err(e) => {
                let msg = format!(
                    "No se pudo cambiar el inicio con Windows ({}).",
                    autostart_error_words(&e)
                );
                crate::error_report::note_shown("Configuración: Abrir con Windows", &msg);
                msg
            }
        };
    }

    /// Windows abre esta app al iniciar sesion (para la ventana principal).
    pub fn autostart_active(&self) -> bool {
        self.autostart.active()
    }

    /// Si el comando que ya hay en el Registro (activo o en pausa) abre en la bandeja. `None` si
    /// no hay ninguno. Manda sobre config.json: el instalador lo crea con `--minimized`.
    pub fn autostart_minimized(&self) -> Option<bool> {
        self.autostart
            .command
            .as_ref()
            .map(|_| self.autostart.minimized())
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        pal: &TrodaiPalette,
        icons: &mut IconAtlas,
        sc: &SettingsContext,
    ) -> Vec<SettingChange> {
        let mut out = Vec::new();
        if !self.open {
            return out;
        }
        let mut keep_open = true;
        let mut close_clicked = false;
        let screen = ctx.screen_rect();
        let window_id = egui::Id::new("settings_window");
        self.raise.apply(ctx, window_id);
        egui::Window::new("Configuración")
            .id(window_id)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(true)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .default_width(620.0)
            .min_width(540.0)
            .max_size([screen.width() - 40.0, screen.height() - 40.0])
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.bg_glass_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .rounding(Rounding::ZERO),
            )
            .show(ctx, |ui| {
                ui.set_min_width(ui.available_width());
                // Pestanas de seccion (pasan a otra linea si la ventana es angosta).
                ui.horizontal_wrapped(|ui| {
                    for s in SettingsSection::ALL {
                        let role = ActionRole::ModeTab {
                            selected: self.section == s,
                        };
                        if trodai_button(ui, icons, pal, s.label(), None, role, true).clicked() {
                            self.section = s;
                        }
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("settings_body")
                    .auto_shrink([false, true])
                    .max_height((screen.height() - 220.0).clamp(220.0, 520.0))
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        match self.section {
                            SettingsSection::Updates => self.ui_updates(ui, pal, sc, &mut out),
                            SettingsSection::Startup => self.ui_startup(ui, pal, sc, &mut out),
                            SettingsSection::Guard => self.ui_guard(ui, pal, sc, &mut out),
                            SettingsSection::Appearance => {
                                self.ui_appearance(ui, pal, sc, &mut out)
                            }
                        }
                        ui.add_space(4.0);
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Los cambios se guardan al momento.")
                            .size(11.0)
                            .color(pal.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new("Cerrar").rounding(Rounding::ZERO))
                            .help("Cerrar")
                            .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });
            });
        if close_clicked || !keep_open {
            self.open = false;
        }
        out
    }

    fn ui_updates(
        &mut self,
        ui: &mut egui::Ui,
        pal: &TrodaiPalette,
        sc: &SettingsContext,
        out: &mut Vec<SettingChange>,
    ) {
        let cfg = sc.config;
        value_line(ui, pal, "Versión instalada", &format!("v{APP_VERSION}"));
        value_line(
            ui,
            pal,
            "Última consulta",
            &last_check_text(cfg.last_update_check_ts),
        );
        ui.add_space(6.0);
        let mut auto = cfg.auto_check_updates;
        if ui
            .checkbox(
                &mut auto,
                option_text(pal, "Buscar actualizaciones solas cada 12 horas"),
            )
            .help("Buscar actualizaciones solas")
            .changed()
        {
            out.push(SettingChange::AutoCheckUpdates(auto));
        }
        explain(
            ui,
            pal,
            "Solo consulta GitHub y te avisa en la campana y junto al reloj. Nunca descarga ni instala nada sin tu confirmación.",
        );
        ui.add_space(6.0);
        if ui
            .add_enabled(
                !sc.update_busy,
                egui::Button::new(egui::RichText::new("Buscar ahora").color(pal.text_primary))
                    .fill(pal.bg_active)
                    .rounding(Rounding::ZERO),
            )
            .help("Buscar ahora")
            .clicked()
        {
            out.push(SettingChange::CheckNow);
        }
        if !sc.available_update.is_empty() {
            ui.add_space(4.0);
            explain_flat(
                ui,
                pal,
                &format!(
                    "Hay una versión nueva: {}. Pulsa «Buscar ahora» para ver sus novedades e instalarla.",
                    sc.available_update
                ),
            );
        }
    }

    fn ui_startup(
        &mut self,
        ui: &mut egui::Ui,
        pal: &TrodaiPalette,
        sc: &SettingsContext,
        out: &mut Vec<SettingChange>,
    ) {
        let cfg = sc.config;
        let mut start = self.autostart.active();
        if ui
            .checkbox(
                &mut start,
                option_text(pal, "Abrir WinOptiAI al iniciar Windows"),
            )
            .help("Abrir WinOptiAI al iniciar Windows")
            .changed()
        {
            out.push(SettingChange::StartWithWindows(start));
        }
        explain(
            ui,
            pal,
            "Se agrega a los programas de inicio de tu usuario. No necesita permisos de administrador y lo quitas cuando quieras.",
        );
        if self.autostart.paused() {
            explain(
                ui,
                pal,
                "Ahora está en pausa en el Administrador de tareas o en la pestaña Inicio. Al marcar la casilla se reanuda.",
            );
        } else if self.autostart.active()
            && !self.current_exe.is_empty()
            && self
                .autostart
                .exe_path()
                .is_some_and(|p| !p.eq_ignore_ascii_case(&self.current_exe))
        {
            explain(
                ui,
                pal,
                &format!(
                    "Windows abre otra copia: {}. Desmarca y vuelve a marcar la casilla para que abra esta.",
                    self.autostart.exe_path().unwrap_or_default()
                ),
            );
        }
        ui.add_space(6.0);
        // Con el inicio activo manda el comando real (puede venir del instalador).
        let mut minimized = if self.autostart.active() {
            self.autostart.minimized()
        } else {
            cfg.start_minimized_to_tray
        };
        if ui
            .add_enabled_ui(self.autostart.active(), |ui| {
                ui.checkbox(
                    &mut minimized,
                    option_text(
                        pal,
                        "Al iniciar Windows, abrir en la bandeja sin mostrar la ventana",
                    ),
                )
                .help("Abrir en la bandeja al iniciar Windows")
            })
            .inner
            .changed()
        {
            out.push(SettingChange::StartMinimized(minimized));
        }
        explain(
            ui,
            pal,
            "La app queda junto al reloj, lista para usar; ábrela con un clic en su icono. Se elige con el inicio con Windows activado.",
        );
        ui.add_space(6.0);
        let mut hud = cfg.floating_hud_enabled;
        if ui
            .checkbox(
                &mut hud,
                option_text(pal, "Al cerrar la ventana, mostrar el widget flotante"),
            )
            .help("Mostrar el widget flotante")
            .changed()
        {
            out.push(SettingChange::FloatingHud(hud));
        }
        explain(
            ui,
            pal,
            "Al cerrar con la X la app sigue junto al reloj, y un widget pequeño muestra la memoria, el procesador y el disco.",
        );
        if !self.autostart_error.is_empty() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let msg = self.autostart_error.clone();
                    crate::error_report::report_button(
                        ui,
                        pal,
                        "Configuración: Abrir con Windows",
                        &msg,
                    );
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(msg).size(11.5).color(pal.tag_risk),
                            )
                            .wrap(),
                        );
                    });
                });
            });
        }
    }

    fn ui_guard(
        &mut self,
        ui: &mut egui::Ui,
        pal: &TrodaiPalette,
        sc: &SettingsContext,
        out: &mut Vec<SettingChange>,
    ) {
        let cfg = sc.config;
        let mut relief = cfg.auto_ram_relief_enabled;
        if ui
            .checkbox(
                &mut relief,
                option_text(pal, "Alivio automático de memoria RAM"),
            )
            .help("Alivio automático de memoria RAM")
            .changed()
        {
            out.push(SettingChange::AutoRelief(relief));
        }
        explain(
            ui,
            pal,
            "Si la RAM libre se queda bajo el umbral unos minutos, pone en modo eficiencia los programas de segundo plano. No cierra nada.",
        );
        ui.add_enabled_ui(relief, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(INDENT);
                ui.label(
                    egui::RichText::new("Actuar cuando queden menos de")
                        .size(12.0)
                        .color(pal.text_secondary),
                );
                let mut v = self.ram_edit.unwrap_or(cfg.ram_threshold_gb);
                let resp = ui
                    .add(
                        egui::Slider::new(&mut v, RAM_THRESHOLD_RANGE)
                            .step_by(0.1)
                            .custom_formatter(|n, _| gb_text(n, 1))
                            .custom_parser(parse_gb),
                    )
                    .help("Umbral de RAM libre");
                if let Some(done) = slider_commit(&resp, v, &mut self.ram_edit) {
                    out.push(SettingChange::RamThreshold(round_to(done, 1)));
                }
                let rec = self.recommended_gb;
                if rec > 0.0
                    && (cfg.ram_threshold_gb - rec).abs() >= 0.05
                    && ui
                        .add(
                            egui::Button::new(format!("Usar recomendado ({})", gb_text(rec, 1)))
                                .rounding(Rounding::ZERO),
                        )
                        .help("Usar recomendado")
                        .clicked()
                {
                    out.push(SettingChange::RamThreshold(rec));
                }
            });
        });
        ui.add_space(8.0);
        let mut eco = cfg.auto_ecoqos_background_browsers;
        if ui
            .checkbox(
                &mut eco,
                option_text(
                    pal,
                    "Modo eficiencia (EcoQoS) para programas de segundo plano",
                ),
            )
            .help("Modo eficiencia para programas de segundo plano")
            .changed()
        {
            out.push(SettingChange::EcoQos(eco));
        }
        explain(
            ui,
            pal,
            "Lo usan AI Boost y el alivio automático: los programas que no estás usando gastan menos energía. Si lo apagas, AI Boost solo libera memoria y el alivio solo te avisa.",
        );
        ui.add_space(8.0);
        ui.label(option_text(pal, "Alerta de disco casi lleno"));
        ui.horizontal_wrapped(|ui| {
            ui.add_space(INDENT);
            ui.label(
                egui::RichText::new("Avisar cuando queden menos de")
                    .size(12.0)
                    .color(pal.text_secondary),
            );
            let mut v = self.disk_edit.unwrap_or(cfg.storage_alert_threshold_gb);
            let resp = ui
                .add(
                    egui::Slider::new(&mut v, DISK_ALERT_RANGE)
                        .step_by(1.0)
                        .custom_formatter(|n, _| {
                            if n <= 0.0 {
                                "sin alerta".to_string()
                            } else {
                                gb_text(n, 0)
                            }
                        })
                        .custom_parser(parse_gb),
                )
                .help("Alerta de disco casi lleno");
            if let Some(done) = slider_commit(&resp, v, &mut self.disk_edit) {
                out.push(SettingChange::DiskAlertGb(done.round()));
            }
            ui.label(
                egui::RichText::new("libres en C:")
                    .size(12.0)
                    .color(pal.text_secondary),
            );
        });
        explain(
            ui,
            pal,
            &format!(
                "Te avisa en la campana y junto al reloj, como mucho una vez al día. En 0 no avisa. Ahora quedan {} libres.",
                gb_text(sc.disk_free_gb, 1)
            ),
        );
        ui.add_space(8.0);
        let mut watch = cfg.daily_watch_enabled;
        if ui
            .checkbox(&mut watch, option_text(pal, "Vigía diario"))
            .help("Vigía diario")
            .changed()
        {
            out.push(SettingChange::DailyWatch(watch));
        }
        explain(
            ui,
            pal,
            "A las horas elegidas revisa si hay programas por actualizar y temporales para limpiar, y te avisa. Solo mira: no cambia nada.",
        );
        ui.add_enabled_ui(watch, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(INDENT);
                ui.label(
                    egui::RichText::new("Horas:")
                        .size(12.0)
                        .color(pal.text_secondary),
                );
                for h in WATCH_HOURS {
                    let on = cfg.daily_watch_hours.contains(&h);
                    if ui
                        .selectable_label(on, format!("{h}:00"))
                        .help("Horario del Vigía")
                        .clicked()
                    {
                        if let Some(hours) = toggle_hour(&cfg.daily_watch_hours, h) {
                            out.push(SettingChange::DailyWatchHours(hours));
                        }
                    }
                }
            });
        });
    }

    fn ui_appearance(
        &mut self,
        ui: &mut egui::Ui,
        pal: &TrodaiPalette,
        sc: &SettingsContext,
        out: &mut Vec<SettingChange>,
    ) {
        ui.label(option_text(pal, "Tema"));
        ui.horizontal(|ui| {
            ui.add_space(INDENT);
            if ui
                .radio(sc.dark_mode, "Oscuro")
                .help("Tema oscuro")
                .clicked()
                && !sc.dark_mode
            {
                out.push(SettingChange::DarkMode(true));
            }
            if ui
                .radio(!sc.dark_mode, "Claro")
                .help("Tema claro")
                .clicked()
                && sc.dark_mode
            {
                out.push(SettingChange::DarkMode(false));
            }
        });
        ui.add_space(8.0);
        ui.label(option_text(pal, "Idioma"));
        ui.horizontal(|ui| {
            ui.add_space(INDENT);
            for (lang, name) in [
                (Lang::Es, "Español"),
                (Lang::En, "English"),
                (Lang::Pt, "Português"),
            ] {
                if ui.radio(sc.lang == lang, name).help("Idioma").clicked() && sc.lang != lang {
                    out.push(SettingChange::Language(lang));
                }
            }
        });
        explain(
            ui,
            pal,
            "Cambia los menús principales; algunos textos de detalle siguen en español.",
        );
        ui.add_space(8.0);
        let mut anim = sc.config.animations_enabled;
        if ui
            .checkbox(&mut anim, option_text(pal, "Animaciones de la app"))
            .help("Animaciones de la app")
            .changed()
        {
            out.push(SettingChange::Animations(anim));
        }
        explain(
            ui,
            pal,
            "Transiciones suaves y barras de avance que se mueven. También se apagan solas si Windows tiene las animaciones apagadas o el ahorro de batería activo.",
        );
    }
}

/// Sangria de las explicaciones: quedan debajo del texto de su casilla.
const INDENT: f32 = 26.0;

fn option_text(pal: &TrodaiPalette, text: &str) -> egui::RichText {
    egui::RichText::new(text).size(12.5).color(pal.text_primary)
}

/// Explicacion corta debajo de una opcion (para dummies), con sangria y en varias lineas.
fn explain(ui: &mut egui::Ui, pal: &TrodaiPalette, text: &str) {
    egui::Frame::none()
        .inner_margin(egui::Margin {
            left: INDENT,
            right: 0.0,
            top: 0.0,
            bottom: 0.0,
        })
        .show(ui, |ui| explain_flat(ui, pal, text));
}

fn explain_flat(ui: &mut egui::Ui, pal: &TrodaiPalette, text: &str) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .size(11.5)
                .color(pal.text_secondary),
        )
        .wrap(),
    );
}

fn value_line(ui: &mut egui::Ui, pal: &TrodaiPalette, name: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("{name}:"))
                .size(12.0)
                .color(pal.text_secondary),
        );
        ui.label(
            egui::RichText::new(value)
                .font(egui::FontId::monospace(11.5))
                .color(pal.text_primary),
        );
    });
}

/// Guarda el valor de un deslizador al soltarlo (o al momento si se cambio con el teclado):
/// mientras se arrastra solo se recuerda en `edit`.
fn slider_commit(resp: &egui::Response, v: f64, edit: &mut Option<f64>) -> Option<f64> {
    if resp.changed() {
        *edit = Some(v);
    }
    let dragging = resp.dragged() || resp.is_pointer_button_down_on();
    if dragging {
        None
    } else {
        edit.take()
    }
}

/// "1.8 GB", con punto decimal como el resto de la app (tarjetas, graficas y avisos): en la
/// misma pantalla la tarjeta decia «Umbral < 1.8 GB» y Configuracion «1,8 GB».
pub fn gb_text(gb: f64, decimals: usize) -> String {
    format!("{gb:.decimals$} GB")
}

/// Lee "1,8", "1.8 GB" o "2 gb" (lo que se escribe en el deslizador).
pub fn parse_gb(text: &str) -> Option<f64> {
    let t = text.trim().to_ascii_lowercase().replace(',', ".");
    let t = t.trim_end_matches("gb").trim();
    if t == "sin alerta" {
        return Some(0.0);
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn round_to(v: f64, decimals: i32) -> f64 {
    let f = 10f64.powi(decimals);
    (v * f).round() / f
}

/// Agrega o quita una hora del Vigia (ordenadas). `None` si quedaria sin ninguna: para apagarlo
/// esta la casilla "Vigía diario".
pub fn toggle_hour(hours: &[u32], h: u32) -> Option<Vec<u32>> {
    let mut out: Vec<u32> = hours.to_vec();
    if let Some(i) = out.iter().position(|&x| x == h) {
        out.remove(i);
    } else {
        out.push(h);
    }
    out.sort_unstable();
    out.dedup();
    (!out.is_empty()).then_some(out)
}

/// "05/12/2026 09:14" o "todavía no" si nunca se consulto.
pub fn last_check_text(ts: f64) -> String {
    if ts <= 0.0 {
        return "todavía no".to_string();
    }
    Local
        .timestamp_opt(ts as i64, 0)
        .single()
        .map(|d| d.format("%d/%m/%Y %H:%M").to_string())
        .unwrap_or_else(|| "todavía no".to_string())
}

/// Motivo en palabras sencillas de un error del Registro.
fn autostart_error_words(e: &str) -> String {
    if e.contains("ACCESS_DENIED") {
        "Windows negó el permiso; puede que el antivirus lo esté bloqueando".to_string()
    } else {
        format!("error del Registro: {e}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_like_the_rest_of_the_app_and_parse_back() {
        assert_eq!(gb_text(1.8, 1), "1.8 GB");
        assert_eq!(gb_text(45.25, 1), "45.2 GB");
        assert_eq!(gb_text(2.0, 0), "2 GB");
        // Lo que se escribe a mano vale con coma o con punto.
        assert_eq!(parse_gb("1,8 GB"), Some(1.8));
        assert_eq!(parse_gb(" 2.5 gb "), Some(2.5));
        assert_eq!(parse_gb("sin alerta"), Some(0.0));
        assert_eq!(parse_gb("mucho"), None);
        assert_eq!(round_to(1.849_999, 1), 1.8);
    }

    #[test]
    fn watch_hours_toggle_in_order_and_never_end_empty() {
        assert_eq!(toggle_hour(&[9, 14, 19], 7), Some(vec![7, 9, 14, 19]));
        assert_eq!(toggle_hour(&[9, 14, 19], 14), Some(vec![9, 19]));
        assert_eq!(toggle_hour(&[9], 9), None);
        assert_eq!(toggle_hour(&[19, 9, 9], 14), Some(vec![9, 14, 19]));
    }

    #[test]
    fn last_check_reads_as_a_date_or_not_yet() {
        assert_eq!(last_check_text(0.0), "todavía no");
        let ts = Local
            .with_ymd_and_hms(2026, 12, 5, 9, 14, 0)
            .single()
            .unwrap()
            .timestamp() as f64;
        assert_eq!(last_check_text(ts), "05/12/2026 09:14");
    }

    #[test]
    fn every_section_and_option_has_help() {
        for s in SettingsSection::ALL {
            assert!(crate::help::tip(s.label()).is_some(), "{}", s.label());
        }
        assert!(autostart_error_words("ACCESS_DENIED").contains("permiso"));
        assert!(autostart_error_words("RegSetValueExW error 2").contains("error 2"));
    }

    #[test]
    fn the_tray_choice_comes_from_the_real_command_active_or_paused() {
        let mut st = SettingsState::default();
        assert_eq!(
            st.autostart_minimized(),
            None,
            "sin comando manda config.json"
        );
        st.autostart = OwnAutostart {
            command: Some(
                r#""C:\Users\Ana\AppData\Local\Programs\WinOptiAI\WinOptiAI.exe" --minimized"#
                    .into(),
            ),
            approved: true,
        };
        assert_eq!(st.autostart_minimized(), Some(true), "el del instalador");
        st.autostart.approved = false;
        assert_eq!(
            st.autostart_minimized(),
            Some(true),
            "en pausa tambien cuenta"
        );
        st.autostart.command = Some(r#""C:\Apps\WinOptiAI.exe""#.into());
        assert_eq!(st.autostart_minimized(), Some(false));
    }
}
