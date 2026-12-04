//! Ventana de Novedades: muestra con formato de lectura las notas del CHANGELOG que viaja
//! dentro del ejecutable. Se abre sola una vez despues de cada actualizacion (con todas las
//! versiones nuevas desde la anterior) y siempre desde Acerca de.

use egui::{Align2, FontId, Rounding, Stroke};
use winopti_core::i18n::{tr, Lang};
use winopti_core::markdown::{
    entries_since, format_date_es, parse, parse_changelog, Block, ChangelogEntry, Span,
};
use winopti_core::updater::{APP_VERSION, REPO_WEB_URL};
use winopti_win32::open_uri_or_tool;

use crate::help::WithHelp;
use crate::markdown_view::show_blocks;
use crate::theme::TrodaiPalette;
use crate::widgets::RaiseRequest;

/// CHANGELOG del repositorio, incluido al compilar.
pub const CHANGELOG_MD: &str = include_str!("../../../../CHANGELOG.md");

pub struct WhatsNewState {
    pub open: bool,
    entries: Vec<ChangelogEntry>,
    /// `None` = "desde tu version anterior" (varias versiones juntas).
    selected: Option<usize>,
    since_versions: Vec<String>,
    since_from: String,
    blocks: Vec<Block>,
    /// La persona la pidio: subirla al frente aunque ya estuviera abierta y tapada.
    raise: RaiseRequest,
}

impl Default for WhatsNewState {
    fn default() -> Self {
        Self {
            open: false,
            entries: parse_changelog(CHANGELOG_MD),
            selected: None,
            since_versions: Vec::new(),
            since_from: String::new(),
            blocks: Vec::new(),
            raise: RaiseRequest::default(),
        }
    }
}

fn entry_blocks(entry: &ChangelogEntry, with_heading: bool) -> Vec<Block> {
    let mut blocks = Vec::new();
    if with_heading {
        blocks.push(Block::Heading {
            level: 2,
            spans: vec![Span {
                text: format!("[{}] - {}", entry.version, entry.date),
                ..Span::default()
            }],
        });
    }
    blocks.extend(parse(&entry.body));
    blocks
}

impl WhatsNewState {
    /// Abre las notas de una version concreta (por defecto la instalada).
    pub fn open_version(&mut self, version: &str) {
        let idx =
            self.entries
                .iter()
                .position(|e| e.version == version)
                .or(if self.entries.is_empty() {
                    None
                } else {
                    Some(0)
                });
        if let Some(idx) = idx {
            self.select(idx);
            self.open = true;
            self.raise.request();
        }
    }

    /// Abre las versiones nuevas para quien venia de `last_seen`. `false` si no hay notas.
    pub fn open_since(&mut self, last_seen: &str) -> bool {
        let fresh: Vec<ChangelogEntry> = entries_since(&self.entries, last_seen, APP_VERSION)
            .into_iter()
            .cloned()
            .collect();
        if fresh.is_empty() {
            return false;
        }
        self.since_versions = fresh.iter().map(|e| e.version.clone()).collect();
        self.since_from = last_seen.trim().to_string();
        if fresh.len() == 1 {
            if let Some(idx) = self
                .entries
                .iter()
                .position(|e| e.version == fresh[0].version)
            {
                self.select(idx);
            }
        } else {
            self.selected = None;
            self.blocks = fresh.iter().flat_map(|e| entry_blocks(e, true)).collect();
        }
        self.open = true;
        self.raise.request();
        true
    }

    fn select(&mut self, idx: usize) {
        self.selected = Some(idx);
        self.blocks = self
            .entries
            .get(idx)
            .map(|e| entry_blocks(e, false))
            .unwrap_or_default();
    }

    fn select_since(&mut self) {
        let fresh: Vec<Block> = self
            .entries
            .iter()
            .filter(|e| self.since_versions.contains(&e.version))
            .flat_map(|e| entry_blocks(e, true))
            .collect();
        self.selected = None;
        self.blocks = fresh;
    }

    fn version_label(entry: &ChangelogEntry, lang: Lang) -> String {
        let date = if entry.date.is_empty() {
            String::new()
        } else if lang == Lang::Es {
            format!("  ·  {}", format_date_es(&entry.date))
        } else {
            format!("  ·  {}", entry.date)
        };
        format!(
            "{} {}{}",
            tr(lang, "whats_new_version"),
            entry.version,
            date
        )
    }

    /// Dibuja la ventana. Devuelve `true` el cuadro en que la persona la cierra.
    pub fn ui(&mut self, ctx: &egui::Context, pal: &TrodaiPalette, lang: Lang) -> bool {
        if !self.open {
            return false;
        }
        let mut keep_open = true;
        let mut close_clicked = false;
        let mut pick: Option<Option<usize>> = None;
        let screen = ctx.screen_rect();
        let window_id = egui::Id::new("whats_new_window");
        self.raise.apply(ctx, window_id);
        egui::Window::new(tr(lang, "whats_new_title"))
            .id(window_id)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(true)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .default_size([640.0, 520.0])
            .min_size([460.0, 320.0])
            .max_size([screen.width() - 40.0, screen.height() - 40.0])
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.bg_glass_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .rounding(Rounding::ZERO),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let current = match self.selected {
                        Some(idx) => self
                            .entries
                            .get(idx)
                            .map(|e| Self::version_label(e, lang))
                            .unwrap_or_default(),
                        None => format!(
                            "{} ({})",
                            tr(lang, "whats_new_since"),
                            self.since_versions.join(", ")
                        ),
                    };
                    egui::ComboBox::from_id_salt("whats_new_version_combo")
                        .selected_text(current)
                        .width(300.0)
                        .show_ui(ui, |ui| {
                            if self.since_versions.len() > 1
                                && ui
                                    .selectable_label(
                                        self.selected.is_none(),
                                        tr(lang, "whats_new_since"),
                                    )
                                    .help("Desde tu versión anterior")
                                    .clicked()
                            {
                                pick = Some(None);
                            }
                            for (idx, entry) in self.entries.iter().enumerate() {
                                if ui
                                    .selectable_label(
                                        self.selected == Some(idx),
                                        Self::version_label(entry, lang),
                                    )
                                    .help("Notas de esta versión")
                                    .clicked()
                                {
                                    pick = Some(Some(idx));
                                }
                            }
                        })
                        .response
                        .help("Versión de las notas");
                    if !self.since_from.is_empty() && self.selected.is_none() {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} v{}",
                                tr(lang, "whats_new_from"),
                                self.since_from
                            ))
                            .font(FontId::monospace(11.0))
                            .color(pal.text_muted),
                        );
                    }
                });
                if lang != Lang::Es {
                    ui.label(
                        egui::RichText::new(tr(lang, "whats_new_spanish_only"))
                            .size(11.5)
                            .italics()
                            .color(pal.text_muted),
                    );
                }
                ui.add_space(6.0);
                let footer_h = 48.0;
                egui::ScrollArea::vertical()
                    .id_salt("whats_new_scroll")
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - footer_h).max(120.0))
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        show_blocks(ui, &self.blocks, pal);
                        ui.add_space(8.0);
                    });
                // Linea fina entre el texto y los botones: la ultima linea visible no se les pega.
                ui.add_space(2.0);
                ui.separator();
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "close")).color(pal.text_primary),
                            )
                            .fill(pal.bg_active)
                            .rounding(Rounding::ZERO),
                        )
                        .help("Cerrar")
                        .clicked()
                    {
                        close_clicked = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(tr(lang, "whats_new_github"))
                                .rounding(Rounding::ZERO),
                        )
                        .help("Ver todas en GitHub")
                        .clicked()
                    {
                        let _ = open_uri_or_tool(&format!("{REPO_WEB_URL}/releases"));
                    }
                });
            });

        match pick {
            Some(Some(idx)) => self.select(idx),
            Some(None) => self.select_since(),
            None => {}
        }
        if close_clicked || !keep_open {
            self.open = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_changelog_has_the_installed_version_with_notes() {
        let entries = parse_changelog(CHANGELOG_MD);
        let current = entries
            .iter()
            .find(|e| e.version == APP_VERSION)
            .expect("el CHANGELOG debe tener la version instalada");
        assert!(!current.date.is_empty());
        assert!(parse(&current.body).len() >= 3);
        assert_eq!(
            entries[0].version, APP_VERSION,
            "la version instalada va primero"
        );
    }

    #[test]
    fn opens_since_previous_version_and_single_versions() {
        let mut st = WhatsNewState::default();
        assert!(st.open_since("0.6.9"));
        assert!(st.open && st.raise.pending());
        assert!(st.since_versions.len() >= 2);
        assert!(st.selected.is_none());

        let mut st = WhatsNewState::default();
        assert!(st.open_since(""));
        assert_eq!(st.selected, Some(0));
        assert!(!st.blocks.is_empty());

        let mut st = WhatsNewState::default();
        assert!(!st.open_since(APP_VERSION));
        assert!(!st.open);
        st.open_version(APP_VERSION);
        assert!(st.open && st.selected == Some(0));
    }
}
