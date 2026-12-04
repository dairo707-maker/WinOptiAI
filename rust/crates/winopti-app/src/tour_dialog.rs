//! Recorrido guiado de 8 pasos (ES / EN / PT). El ultimo corre la Prueba rapida del equipo
//! (`quick_check`, solo lectura) por la cola global; su resultado se entrega aunque la ventana se
//! cierre antes de que termine.

use std::time::Duration;

use egui::{Align2, FontId, Rounding, Stroke, Vec2};
use winopti_core::i18n::{tr, Lang};

use crate::help::WithHelp;
use crate::quick_check::{run_new_pc_quick_check, CheckStatus, QuickCheckItem, QuickCheckReport};
use crate::task_queue::{Progress, TaskMessage, ViewTasks};
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::thermal_bios_view::HARDWARE_AUDIT_LANE;
use crate::widgets::RaiseRequest;

struct TourStep {
    title_es: &'static str,
    title_en: &'static str,
    title_pt: &'static str,
    body_es: &'static str,
    body_en: &'static str,
    body_pt: &'static str,
    tab_idx: usize,
}

impl TourStep {
    fn text(&self, lang: Lang) -> (&'static str, &'static str) {
        match lang {
            Lang::Es => (self.title_es, self.body_es),
            Lang::En => (self.title_en, self.body_en),
            Lang::Pt => (self.title_pt, self.body_pt),
        }
    }
}

const TOUR_STEPS: [TourStep; 8] = [
    TourStep {
        title_es: "1/8 · Resumen del Sistema y Motor SRE",
        title_en: "1/8 · System Overview & SRE Engine",
        title_pt: "1/8 · Resumo do Sistema e Motor SRE",
        body_es: "Supervisa RAM libre, disco C:, CPU, Commit % y gráficas históricas de metrics.sqlite en tiempo real, con diagnóstico de cuellos de botella.",
        body_en: "Monitors free RAM, C: drive, CPU, Commit % and historical charts from metrics.sqlite in real time with bottleneck diagnosis.",
        body_pt: "Monitora RAM livre, disco C:, CPU, Commit % e gráficos históricos do metrics.sqlite em tempo real, com diagnóstico de gargalos.",
        tab_idx: 0,
    },
    TourStep {
        title_es: "2/8 · Almacenamiento, BLAKE3 y Cuarentena",
        title_en: "2/8 · Storage, BLAKE3 & Quarantine",
        title_pt: "2/8 · Armazenamento, BLAKE3 e Quarentena",
        body_es: "Limpia temporales seguros, detecta duplicados exactos con BLAKE3 + hardlinks NTFS, explora el Treemap y protege archivos en la Bóveda de Cuarentena reversible.",
        body_en: "Cleans safe temp files, finds exact duplicates via BLAKE3 + NTFS hardlinks, explores the Treemap and keeps files safe in reversible Quarantine Vault.",
        body_pt: "Limpa temporários seguros, detecta duplicados exatos com BLAKE3 + hardlinks NTFS, explora o Treemap e protege arquivos no Cofre de Quarentena reversível.",
        tab_idx: 1,
    },
    TourStep {
        title_es: "3/8 · Procesos, AI Boost y Modo Enfoque",
        title_en: "3/8 · Processes, AI Boost & Focus Mode",
        title_pt: "3/8 · Processos, AI Boost e Modo Foco",
        body_es: "Aplica EcoQoS, compactación acotada del Working Set (máx. 12 apps), Modo Enfoque reversible y cazador de workers MCP zombis.",
        body_en: "Applies EcoQoS, bounded Working Set trimming (max 12 apps), reversible Focus Mode and orphan MCP worker cleanup.",
        body_pt: "Aplica EcoQoS, compactação limitada de Working Set (máx. 12 apps), Modo Foco reversível e encerramento de workers MCP órfãos.",
        tab_idx: 2,
    },
    TourStep {
        title_es: "4/8 · Térmica, Perfiles powercfg y BIOS",
        title_en: "4/8 · Thermal, powercfg Profiles & BIOS",
        title_pt: "4/8 · Térmica, Perfis powercfg e BIOS",
        body_es: "Cambia entre Frío/Silencioso, Equilibrado Pro e IA Local; audita SMBIOS/BIOS, S.M.A.R.T., TPM/BitLocker/HVCI y drivers opcionales WUA.",
        body_en: "Switch between Cool/Quiet, Balanced Pro and Local AI; audit SMBIOS/BIOS, S.M.A.R.T., TPM/BitLocker/HVCI and optional WUA drivers.",
        body_pt: "Alterne entre Frio/Silencioso, Equilibrado Pro e IA Local; audite SMBIOS/BIOS, S.M.A.R.T., TPM/BitLocker/HVCI e drivers opcionais WUA.",
        tab_idx: 3,
    },
    TourStep {
        title_es: "5/8 · Aplicaciones, Último Uso real y winget",
        title_en: "5/8 · Applications, Real Last Use & winget",
        title_pt: "5/8 · Aplicativos, Último Uso real e winget",
        body_es: "Muestra el uso real (UserAssist, JumplistData, BAM y ventanas visibles), actualiza una por una o en lote seguro vía WinINet y limpia restos.",
        body_en: "Tracks real usage (UserAssist, JumplistData, BAM & visible windows), updates individually or in safe batches via WinINet and cleans leftovers.",
        body_pt: "Mostra o uso real (UserAssist, JumplistData, BAM e janelas visíveis), atualiza individualmente ou em lote seguro via WinINet e limpa resíduos.",
        tab_idx: 4,
    },
    TourStep {
        title_es: "6/8 · Inicio Inteligente y Tiempo de Arranque",
        title_en: "6/8 · Smart Startup & Boot Time",
        title_pt: "6/8 · Início Inteligente e Tempo de Boot",
        body_es: "Analiza claves Run, carpetas Startup, tareas programadas y servicios de terceros con semáforo DESACTIVAR/PAUSAR/MANTENER 100 % reversible.",
        body_en: "Analyzes Run keys, Startup folders, scheduled tasks and third-party services with reversible DISABLE/PAUSE/KEEP guidance.",
        body_pt: "Analisa chaves Run, pastas Startup, tarefas agendadas e serviços de terceiros com semáforo DESATIVAR/PAUSAR/MANTER 100 % reversível.",
        tab_idx: 5,
    },
    TourStep {
        title_es: "7/8 · Mantenimiento, TRIM y Registro Seguro",
        title_en: "7/8 · Maintenance, TRIM & Safe Registry",
        title_pt: "7/8 · Manutenção, TRIM e Registro Seguro",
        body_es: "Supervisa la salud SSD/NVMe, lanza TRIM/Defrag y limpia claves huérfanas del Registro exportando primero un respaldo .reg verificado.",
        body_en: "Monitors SSD/NVMe health, runs TRIM/Defrag and cleans broken Registry pointers after mandatory verified .reg backups.",
        body_pt: "Monitora saúde SSD/NVMe, executa TRIM/Defrag e limpa chaves órfãs do Registro após backup .reg obrigatório verificado.",
        tab_idx: 6,
    },
    TourStep {
        title_es: "8/8 · Prueba rápida del equipo",
        title_en: "8/8 · Quick PC Check",
        title_pt: "8/8 · Teste rápido do computador",
        body_es: "Revisa en segundos memoria, sensores, disco, BIOS y seguridad, OneDrive, Bóveda, winget e Inicio. Solo lee: no cambia nada del equipo.",
        body_en: "Checks memory, sensors, disk, BIOS and security, OneDrive, Vault, winget and Startup in seconds. Read-only: it changes nothing on the PC.",
        body_pt: "Verifica em segundos memória, sensores, disco, BIOS e segurança, OneDrive, Cofre, winget e Início. Só lê: não altera nada no computador.",
        tab_idx: 0,
    },
];

/// Paso de la Prueba rapida (el ultimo).
const QUICK_CHECK_STEP: usize = TOUR_STEPS.len() - 1;
const QUICK_CHECK_KEY: &str = "prueba_rapida";
/// Alto reservado al pie (paso y botones) en el paso de la Prueba rapida.
const FOOTER_H: f32 = 64.0;

enum TourMsg {
    Progress(u8, String),
    Done(Box<QuickCheckReport>),
}

impl TaskMessage for TourMsg {
    fn progress(&self) -> Option<Progress> {
        match self {
            TourMsg::Progress(pct, text) => Some(Progress {
                pct: Some(*pct),
                detail: text.clone(),
            }),
            TourMsg::Done(_) => None,
        }
    }
}

/// Lo que paso en el Tour en este cuadro.
#[derive(Default)]
pub struct TourOutcome {
    /// Pestana que conviene mostrar.
    pub jump_tab: Option<usize>,
    /// La persona termino o cerro el recorrido.
    pub completed: bool,
    /// Termino una Prueba rapida: guardarla.
    pub quick_check: Option<QuickCheckReport>,
    /// Termino con la ventana del Tour cerrada: avisar en la campana.
    pub finished_while_closed: bool,
}

pub struct TourDialogState {
    pub open: bool,
    step: usize,
    /// La persona la pidio: subirla al frente aunque ya estuviera abierta y tapada.
    raise: RaiseRequest,
    tasks: ViewTasks<TourMsg>,
    progress: Option<(u8, String)>,
    report: Option<QuickCheckReport>,
    /// La prueba termino sin resultado (cancelada en la cola o fallo inesperado).
    interrupted: bool,
    /// Ya arranco sola al llegar al paso 8 (una vez por sesion).
    auto_started: bool,
}

impl Default for TourDialogState {
    fn default() -> Self {
        Self {
            open: false,
            step: 0,
            raise: RaiseRequest::default(),
            tasks: ViewTasks::new("Tour"),
            progress: None,
            report: None,
            interrupted: false,
            auto_started: false,
        }
    }
}

fn status_tone(status: CheckStatus) -> TagTone {
    match status {
        CheckStatus::Ok => TagTone::Ok,
        CheckStatus::Aviso => TagTone::Warn,
        CheckStatus::Info => TagTone::Neutral,
    }
}

fn draw_check_card(ui: &mut egui::Ui, pal: &TrodaiPalette, item: &QuickCheckItem) {
    egui::Frame::none()
        .fill(pal.bg_glass)
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .rounding(Rounding::ZERO)
        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                draw_status_tag(ui, item.status.label(), status_tone(item.status), pal);
                ui.label(
                    egui::RichText::new(item.category)
                        .size(12.5)
                        .strong()
                        .color(pal.text_primary),
                );
            });
            ui.add_space(3.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&item.summary)
                        .size(11.5)
                        .color(pal.text_secondary),
                )
                .wrap(),
            );
            if !item.recommendation.is_empty() {
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("Sugerencia: {}", item.recommendation))
                            .size(11.5)
                            .color(pal.text_muted),
                    )
                    .wrap(),
                );
            }
        });
    ui.add_space(6.0);
}

impl TourDialogState {
    pub fn show_from_start(&mut self) {
        self.step = 0;
        self.open = true;
        self.raise.request();
    }

    fn quick_check_running(&self) -> bool {
        self.tasks.has(QUICK_CHECK_KEY)
    }

    fn start_quick_check(&mut self) {
        self.interrupted = false;
        let queued = self.tasks.spawn(
            QUICK_CHECK_KEY,
            "Prueba rápida del equipo",
            HARDWARE_AUDIT_LANE,
            false,
            |tx| {
                let progress_tx = tx.clone();
                let report = run_new_pc_quick_check(move |pct, msg| {
                    let _ = progress_tx.send(TourMsg::Progress(pct, msg.to_string()));
                });
                let _ = tx.send(TourMsg::Done(Box::new(report)));
            },
        );
        if queued {
            self.progress = Some((0, "Esperando turno en la cola de tareas...".to_string()));
        }
    }

    /// Boton del pie: lleva al paso 8; corre la prueba si aun no hay resultado.
    fn go_to_quick_check(&mut self) -> usize {
        self.step = QUICK_CHECK_STEP;
        self.auto_started = true;
        if self.report.is_none() && !self.quick_check_running() {
            self.start_quick_check();
        }
        TOUR_STEPS[QUICK_CHECK_STEP].tab_idx
    }

    /// Recoge el avance de la prueba (tambien con la ventana cerrada).
    fn poll(&mut self, out: &mut TourOutcome) {
        for msg in self.tasks.drain() {
            match msg {
                TourMsg::Progress(pct, text) => self.progress = Some((pct, text)),
                TourMsg::Done(report) => {
                    self.progress = None;
                    out.finished_while_closed = !self.open;
                    out.quick_check = Some((*report).clone());
                    self.report = Some(*report);
                }
            }
        }
        if self.progress.is_some() && !self.quick_check_running() {
            self.progress = None;
            self.interrupted = true;
        }
    }

    fn quick_check_body(&self, ui: &mut egui::Ui, pal: &TrodaiPalette, lang: Lang) {
        let height = (ui.available_height() - FOOTER_H).max(90.0);
        if let Some((pct, text)) = &self.progress {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(egui::RichText::new(text).size(12.0).color(pal.text_primary));
            });
            ui.add_space(6.0);
            ui.add(
                egui::ProgressBar::new(f32::from(*pct) / 100.0)
                    .desired_height(6.0)
                    .fill(pal.accent)
                    .rounding(Rounding::ZERO),
            );
            ui.add_space((height - 40.0).max(0.0));
            return;
        }
        let Some(report) = &self.report else {
            let hint = if self.interrupted {
                "La prueba se canceló o se interrumpió antes de terminar. Pulsa «Prueba rápida» para intentarlo de nuevo."
            } else {
                "Pulsa «Prueba rápida» para empezar."
            };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(hint)
                        .size(12.0)
                        .color(pal.text_secondary),
                )
                .wrap(),
            );
            ui.add_space((height - 24.0).max(0.0));
            return;
        };

        let font = FontId::monospace(10.5);
        if !report.device_line.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&report.device_line)
                        .font(font.clone())
                        .color(pal.text_muted),
                )
                .wrap(),
            );
            ui.add_space(6.0);
        }
        let scroll_h = (ui.available_height() - FOOTER_H - 26.0).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("quick_check_scroll")
            .auto_shrink([false, false])
            .max_height(scroll_h)
            .show(ui, |ui| {
                for item in &report.items {
                    draw_check_card(ui, pal, item);
                }
            });
        ui.add_space(4.0);
        let warnings = report.warning_count();
        let verdict = match warnings {
            0 => "sin avisos".to_string(),
            1 => format!("1 aviso de {}", report.items.len()),
            n => format!("{n} avisos de {}", report.items.len()),
        };
        let threshold = match lang {
            Lang::Es => format!("umbral de RAM guardado: {:.1} GB", report.threshold_gb),
            Lang::En => format!("RAM threshold saved: {:.1} GB", report.threshold_gb),
            Lang::Pt => format!("limite de RAM salvo: {:.1} GB", report.threshold_gb),
        };
        ui.label(
            egui::RichText::new(format!("{} · {verdict} · {threshold}", report.checked_at))
                .font(font)
                .color(pal.text_muted),
        );
    }

    /// Dibuja el recorrido y recoge la Prueba rapida.
    pub fn ui(&mut self, ctx: &egui::Context, pal: &TrodaiPalette, lang: Lang) -> TourOutcome {
        let mut out = TourOutcome::default();
        self.poll(&mut out);
        if self.quick_check_running() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        if !self.open {
            return out;
        }
        if self.step >= QUICK_CHECK_STEP && !self.auto_started {
            self.auto_started = true;
            if self.report.is_none() && !self.quick_check_running() {
                self.start_quick_check();
            }
        }

        let step = self.step.min(QUICK_CHECK_STEP);
        let on_check = step == QUICK_CHECK_STEP;
        let (title, body) = TOUR_STEPS[step].text(lang);
        let size = if on_check {
            [600.0, 470.0]
        } else {
            [520.0, 210.0]
        };
        let running = self.quick_check_running();
        let mut jump_tab = None;
        let mut completed = false;

        let window_id = egui::Id::new("tour_window");
        self.raise.apply(ctx, window_id);
        egui::Window::new(tr(lang, "tour_title"))
            .id(window_id)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(size)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.bg_glass_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .rounding(Rounding::ZERO),
            )
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(title)
                        .size(14.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(body)
                            .size(12.0)
                            .color(pal.text_secondary),
                    )
                    .wrap(),
                );
                if on_check {
                    ui.add_space(10.0);
                    self.quick_check_body(ui, pal, lang);
                }
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{} {} / {}",
                        tr(lang, "tour_step"),
                        step + 1,
                        TOUR_STEPS.len()
                    ))
                    .font(FontId::monospace(11.0))
                    .color(pal.text_muted),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            step > 0,
                            egui::Button::new(tr(lang, "tour_prev")).rounding(Rounding::ZERO),
                        )
                        .help("Paso anterior")
                        .clicked()
                    {
                        self.step = step - 1;
                        jump_tab = Some(TOUR_STEPS[self.step].tab_idx);
                    }
                    let primary = |text: &str| {
                        egui::Button::new(egui::RichText::new(text).color(pal.text_primary))
                            .fill(pal.bg_active)
                            .rounding(Rounding::ZERO)
                    };
                    if !on_check {
                        if ui
                            .add(primary(tr(lang, "tour_next")))
                            .help("Paso siguiente")
                            .clicked()
                        {
                            self.step = step + 1;
                            jump_tab = Some(TOUR_STEPS[self.step].tab_idx);
                        }
                    } else if ui
                        .add(primary(tr(lang, "tour_finish")))
                        .help("Finalizar recorrido")
                        .clicked()
                    {
                        self.open = false;
                        completed = true;
                    }
                    let check_label = if on_check && self.report.is_some() {
                        tr(lang, "tour_quick_check_again")
                    } else {
                        tr(lang, "tour_quick_check")
                    };
                    if ui
                        .add_enabled(
                            !(on_check && running),
                            egui::Button::new(check_label).rounding(Rounding::ZERO),
                        )
                        .help("Prueba rápida")
                        .clicked()
                    {
                        if on_check {
                            self.start_quick_check();
                        } else {
                            jump_tab = Some(self.go_to_quick_check());
                        }
                    }
                    if ui
                        .add(egui::Button::new(tr(lang, "close")).rounding(Rounding::ZERO))
                        .help("Cerrar")
                        .clicked()
                    {
                        // Cerrarlo tambien cuenta como visto: no vuelve a abrirse en cada inicio
                        // (se puede repetir desde el boton Tour). Una prueba en marcha sigue.
                        self.open = false;
                        completed = true;
                    }
                });
            });

        out.jump_tab = jump_tab;
        out.completed = completed;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_steps_numbered_alike_in_every_language() {
        assert_eq!(TOUR_STEPS.len(), 8);
        for (idx, step) in TOUR_STEPS.iter().enumerate() {
            let prefix = format!("{}/8 · ", idx + 1);
            for lang in [Lang::Es, Lang::En, Lang::Pt] {
                let (title, body) = step.text(lang);
                assert!(title.starts_with(&prefix), "{title}");
                assert!(!body.is_empty());
            }
            assert!(
                step.tab_idx < 7,
                "pestana fuera de rango en {}",
                step.title_es
            );
        }
        assert_eq!(QUICK_CHECK_STEP, 7);
        assert!(TOUR_STEPS[QUICK_CHECK_STEP]
            .title_es
            .contains("Prueba rápida"));
        for key in ["tour_quick_check", "tour_quick_check_again", "tour_step"] {
            for lang in [Lang::Es, Lang::En, Lang::Pt] {
                assert!(!tr(lang, key).is_empty(), "{key} sin texto en {lang:?}");
            }
        }
    }
}
