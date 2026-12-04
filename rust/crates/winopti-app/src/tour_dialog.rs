//! Dialogo modal M6: Recorrido guiado interactivo de 7 pasos (ES / EN / PT).

use egui::{Align2, FontId, Rounding, Stroke, Vec2};
use winopti_core::i18n::{tr, Lang};

use crate::theme::TrodaiPalette;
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

const TOUR_STEPS: [TourStep; 7] = [
    TourStep {
        title_es: "1/7 · Resumen del Sistema y Motor SRE",
        title_en: "1/7 · System Overview & SRE Engine",
        title_pt: "1/7 · Resumo do Sistema e Motor SRE",
        body_es: "Supervisa RAM libre, Disco C:, CPU, Commit % y graficas historicas de metrics.sqlite en tiempo real con diagnostico de cuellos de botella.",
        body_en: "Monitors free RAM, C: drive, CPU, Commit % and historical charts from metrics.sqlite in real time with bottleneck diagnosis.",
        body_pt: "Monitora RAM livre, Disco C:, CPU, Commit % e graficos historicos do metrics.sqlite em tempo real com diagnostico de gargalos.",
        tab_idx: 0,
    },
    TourStep {
        title_es: "2/7 · Almacenamiento, BLAKE3 y Cuarentena",
        title_en: "2/7 · Storage, BLAKE3 & Quarantine",
        title_pt: "2/7 · Armazenamento, BLAKE3 e Quarentena",
        body_es: "Limpia temporales seguros, detecta duplicados exactos con BLAKE3 + hardlinks NTFS, explora el Treemap y protege archivos en Boveda Cuarentena reversible.",
        body_en: "Cleans safe temp files, finds exact duplicates via BLAKE3 + NTFS hardlinks, explores the Treemap and keeps files safe in reversible Quarantine Vault.",
        body_pt: "Limpa temporarios seguros, detecta duplicados exatos com BLAKE3 + hardlinks NTFS, explora o Treemap e protege arquivos no Cofre de Quarentena reversivel.",
        tab_idx: 1,
    },
    TourStep {
        title_es: "3/7 · Procesos, AI Boost y Modo Enfoque",
        title_en: "3/7 · Processes, AI Boost & Focus Mode",
        title_pt: "3/7 · Processos, AI Boost e Modo Foco",
        body_es: "Aplica EcoQoS, compactacion acotada Working Set (max. 12 apps), Modo Enfoque reversible y cazador de workers MCP zombis.",
        body_en: "Applies EcoQoS, bounded Working Set trimming (max 12 apps), reversible Focus Mode and orphan MCP worker cleanup.",
        body_pt: "Aplica EcoQoS, compactacao limitada de Working Set (max. 12 apps), Modo Foco reversivel e encerramento de workers MCP orfaos.",
        tab_idx: 2,
    },
    TourStep {
        title_es: "4/7 · Termica, Perfiles powercfg y BIOS",
        title_en: "4/7 · Thermal, powercfg Profiles & BIOS",
        title_pt: "4/7 · Termica, Perfis powercfg e BIOS",
        body_es: "Cambia entre Frio/Silencioso, Equilibrado Pro e IA Local; audita SMBIOS/BIOS, S.M.A.R.T., TPM/BitLocker/HVCI y drivers opcionales WUA.",
        body_en: "Switch between Cool/Quiet, Balanced Pro and Local AI; audit SMBIOS/BIOS, S.M.A.R.T., TPM/BitLocker/HVCI and optional WUA drivers.",
        body_pt: "Alterne entre Frio/Silencioso, Equilibrado Pro e IA Local; audite SMBIOS/BIOS, S.M.A.R.T., TPM/BitLocker/HVCI e drivers opcionais WUA.",
        tab_idx: 3,
    },
    TourStep {
        title_es: "5/7 · Aplicaciones, Ultimo Uso real y winget",
        title_en: "5/7 · Applications, Real Last Use & winget",
        title_pt: "5/7 · Aplicativos, Ultimo Uso real e winget",
        body_es: "Muestra el uso real (UserAssist, JumplistData, BAM y ventanas visibles), actualiza individualmente o en lote seguro via WinINet y limpia restos.",
        body_en: "Tracks real usage (UserAssist, JumplistData, BAM & visible windows), updates individually or in safe batches via WinINet and cleans leftovers.",
        body_pt: "Mostra o uso real (UserAssist, JumplistData, BAM e janelas visiveis), atualiza individualmente ou em lote seguro via WinINet e limpa residuos.",
        tab_idx: 4,
    },
    TourStep {
        title_es: "6/7 · Inicio Inteligente y Tiempo de Arranque",
        title_en: "6/7 · Smart Startup & Boot Time",
        title_pt: "6/7 · Inicio Inteligente e Tempo de Boot",
        body_es: "Analiza claves Run, carpetas Startup, tareas programadas y servicios de terceros con semaforo DESACTIVAR/PAUSAR/MANTENER 100 % reversible.",
        body_en: "Analyzes Run keys, Startup folders, scheduled tasks and third-party services with reversible DISABLE/PAUSE/KEEP guidance.",
        body_pt: "Analisa chaves Run, pastas Startup, tarefas agendadas e servicos de terceiros com semaforo DESATIVAR/PAUSAR/MANTER 100 % reversivel.",
        tab_idx: 5,
    },
    TourStep {
        title_es: "7/7 · Mantenimiento, TRIM y Registro Seguro",
        title_en: "7/7 · Maintenance, TRIM & Safe Registry",
        title_pt: "7/7 · Manutencao, TRIM e Registro Seguro",
        body_es: "Supervisa salud SSD/NVMe, lanza TRIM/Defrag y limpia claves huerfanas del Registro exportando primero un respaldo .reg verificado.",
        body_en: "Monitors SSD/NVMe health, runs TRIM/Defrag and cleans broken Registry pointers after mandatory verified .reg backups.",
        body_pt: "Monitora saude SSD/NVMe, executa TRIM/Defrag e limpa chaves orfas do Registro apos backup .reg obrigatorio verificado.",
        tab_idx: 6,
    },
];

#[derive(Default)]
pub struct TourDialogState {
    pub open: bool,
    step: usize,
    /// La persona la pidio: subirla al frente aunque ya estuviera abierta y tapada.
    raise: RaiseRequest,
}

impl TourDialogState {
    pub fn show_from_start(&mut self) {
        self.step = 0;
        self.open = true;
        self.raise.request();
    }

    /// Dibuja el modal; devuelve `(tab_destino_si_cambia, onboarding_finalizado)`.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        pal: &TrodaiPalette,
        lang: Lang,
    ) -> (Option<usize>, bool) {
        if !self.open {
            return (None, false);
        }
        let mut jump_tab = None;
        let mut completed = false;
        let cur = &TOUR_STEPS[self.step.min(TOUR_STEPS.len() - 1)];
        let (title, body) = match lang {
            Lang::Es => (cur.title_es, cur.body_es),
            Lang::En => (cur.title_en, cur.body_en),
            Lang::Pt => (cur.title_pt, cur.body_pt),
        };

        let window_id = egui::Id::new("tour_window");
        self.raise.apply(ctx, window_id);
        egui::Window::new(tr(lang, "tour_title"))
            .id(window_id)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size([520.0, 210.0])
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
                ui.label(
                    egui::RichText::new(body)
                        .size(12.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(format!("Paso {} / {}", self.step + 1, TOUR_STEPS.len()))
                        .font(FontId::monospace(11.0))
                        .color(pal.text_muted),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.step > 0,
                            egui::Button::new(tr(lang, "tour_prev")).rounding(Rounding::ZERO),
                        )
                        .clicked()
                    {
                        self.step -= 1;
                        jump_tab = Some(TOUR_STEPS[self.step].tab_idx);
                    }
                    if self.step + 1 < TOUR_STEPS.len() {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(lang, "tour_next"))
                                        .color(pal.text_primary),
                                )
                                .fill(pal.bg_active)
                                .stroke(Stroke::new(1.0_f32, pal.border_selected))
                                .rounding(Rounding::ZERO),
                            )
                            .clicked()
                        {
                            self.step += 1;
                            jump_tab = Some(TOUR_STEPS[self.step].tab_idx);
                        }
                    } else if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "tour_finish"))
                                    .color(pal.text_primary),
                            )
                            .fill(pal.bg_active)
                            .stroke(Stroke::new(1.0_f32, pal.border_selected))
                            .rounding(Rounding::ZERO),
                        )
                        .clicked()
                    {
                        self.open = false;
                        completed = true;
                    }
                    if ui
                        .add(egui::Button::new(tr(lang, "close")).rounding(Rounding::ZERO))
                        .clicked()
                    {
                        // Cerrarlo tambien cuenta como visto: no vuelve a abrirse en cada inicio
                        // (se puede repetir desde el boton Tour).
                        self.open = false;
                        completed = true;
                    }
                });
            });

        (jump_tab, completed)
    }
}
