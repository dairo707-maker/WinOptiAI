//! Sistema de diseno corporativo TRODAI 0px (Obsidian Navy & Crisp White) para egui.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{
    Color32, ColorImage, Context, FontData, FontDefinitions, FontFamily, FontId, Rounding, Sense,
    Stroke, Vec2, Visuals,
};

pub const LOGO_SVG: &[u8] = include_bytes!("../../../../assets/icons/winoptiai_logo.svg");
pub const BRAND_SVG: &[u8] = include_bytes!("../../../../assets/icons/brand.svg");
pub const SPACE_GROTESK_TTF: &[u8] =
    include_bytes!("../../../../assets/fonts/SpaceGrotesk[wght].ttf");
pub const JETBRAINS_MONO_TTF: &[u8] =
    include_bytes!("../../../../assets/fonts/JetBrainsMono-Regular.ttf");

#[derive(Debug, Clone, Copy)]
pub struct TrodaiPalette {
    pub is_dark: bool,
    pub bg_window: Color32,
    pub bg_sidebar: Color32,
    pub bg_glass: Color32,
    pub bg_glass_elevated: Color32,
    pub bg_table: Color32,
    pub bg_table_alt: Color32,
    pub bg_header: Color32,
    pub grid_line: Color32,
    pub bg_track: Color32,
    pub bg_hover: Color32,
    pub bg_active: Color32,
    pub border_hairline: Color32,
    pub border_strong: Color32,
    pub border_selected: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub primary_bg: Color32,
    pub primary_fg: Color32,
    pub primary_hover: Color32,
    pub accent: Color32,
    pub chart_ram: Color32,
    pub chart_cpu: Color32,
    pub motion_cyan: Color32,
    pub motion_blue: Color32,
    pub tag_ok: Color32,
    pub tag_ok_bg: Color32,
    pub tag_ok_bd: Color32,
    pub restore_hover: Color32,
    pub tag_warn: Color32,
    pub tag_warn_bg: Color32,
    pub tag_warn_bd: Color32,
    pub move_hover: Color32,
    pub tag_risk: Color32,
    pub tag_risk_bg: Color32,
    pub tag_risk_bd: Color32,
    pub risk_hover: Color32,
    /// Analizar, escanear o buscar (azul Governance apagado).
    pub analyze: Color32,
    pub analyze_bg: Color32,
    pub analyze_hover: Color32,
    /// Abrir, ver o mostrar en el Explorador (cian apagado).
    pub open: Color32,
    pub open_bg: Color32,
    pub open_hover: Color32,
    pub tag_neutral_bg: Color32,
    pub tag_neutral_bd: Color32,
}

pub fn dark_palette() -> TrodaiPalette {
    TrodaiPalette {
        is_dark: true,
        bg_window: Color32::from_rgb(11, 15, 25),
        bg_sidebar: Color32::from_rgb(16, 22, 36),
        bg_glass: Color32::from_rgb(19, 27, 44),
        bg_glass_elevated: Color32::from_rgb(24, 34, 52),
        bg_table: Color32::from_rgb(13, 19, 34),
        bg_table_alt: Color32::from_rgb(19, 27, 44),
        bg_header: Color32::from_rgb(16, 22, 36),
        grid_line: Color32::from_rgb(20, 28, 46),
        bg_track: Color32::from_rgb(13, 18, 30),
        bg_hover: Color32::from_rgb(24, 34, 52),
        bg_active: Color32::from_rgb(33, 45, 68),
        border_hairline: Color32::from_rgb(31, 42, 62),
        border_strong: Color32::from_rgb(51, 65, 85),
        border_selected: Color32::from_rgb(100, 116, 139),
        text_primary: Color32::from_rgb(248, 250, 252),
        text_secondary: Color32::from_rgb(203, 213, 225),
        text_muted: Color32::from_rgb(148, 163, 184),
        primary_bg: Color32::from_rgb(248, 250, 252),
        primary_fg: Color32::from_rgb(11, 15, 25),
        primary_hover: Color32::from_rgb(226, 232, 240),
        accent: Color32::from_rgb(14, 165, 233),
        chart_ram: Color32::from_rgb(14, 165, 233),
        chart_cpu: Color32::from_rgb(59, 130, 246),
        motion_cyan: Color32::from_rgb(14, 165, 233),
        motion_blue: Color32::from_rgb(59, 130, 246),
        tag_ok: Color32::from_rgb(110, 231, 183),
        tag_ok_bg: Color32::from_rgb(21, 46, 40),
        tag_ok_bd: Color32::from_rgb(43, 106, 90),
        restore_hover: Color32::from_rgb(28, 61, 53),
        tag_warn: Color32::from_rgb(252, 211, 77),
        tag_warn_bg: Color32::from_rgb(53, 40, 20),
        tag_warn_bd: Color32::from_rgb(120, 86, 31),
        move_hover: Color32::from_rgb(70, 53, 26),
        tag_risk: Color32::from_rgb(252, 165, 165),
        tag_risk_bg: Color32::from_rgb(58, 25, 30),
        tag_risk_bd: Color32::from_rgb(127, 41, 51),
        risk_hover: Color32::from_rgb(75, 32, 39),
        analyze: Color32::from_rgb(147, 197, 253),
        analyze_bg: Color32::from_rgb(23, 37, 66),
        analyze_hover: Color32::from_rgb(31, 51, 90),
        open: Color32::from_rgb(125, 211, 252),
        open_bg: Color32::from_rgb(16, 41, 58),
        open_hover: Color32::from_rgb(22, 57, 80),
        tag_neutral_bg: Color32::from_rgb(22, 30, 46),
        tag_neutral_bd: Color32::from_rgb(42, 54, 75),
    }
}

pub fn light_palette() -> TrodaiPalette {
    TrodaiPalette {
        is_dark: false,
        bg_window: Color32::from_rgb(248, 250, 252),
        bg_sidebar: Color32::from_rgb(238, 242, 246),
        bg_glass: Color32::WHITE,
        bg_glass_elevated: Color32::from_rgb(241, 245, 249),
        bg_table: Color32::WHITE,
        bg_table_alt: Color32::from_rgb(241, 245, 249),
        bg_header: Color32::from_rgb(238, 242, 246),
        grid_line: Color32::from_rgb(232, 238, 246),
        bg_track: Color32::from_rgb(226, 232, 240),
        bg_hover: Color32::from_rgb(230, 236, 245),
        bg_active: Color32::from_rgb(221, 229, 240),
        border_hairline: Color32::from_rgb(213, 220, 230),
        border_strong: Color32::from_rgb(174, 184, 199),
        border_selected: Color32::from_rgb(100, 116, 139),
        text_primary: Color32::from_rgb(10, 15, 29),
        text_secondary: Color32::from_rgb(51, 65, 85),
        text_muted: Color32::from_rgb(74, 85, 104),
        primary_bg: Color32::from_rgb(15, 23, 42),
        primary_fg: Color32::from_rgb(248, 250, 252),
        primary_hover: Color32::from_rgb(30, 41, 59),
        accent: Color32::from_rgb(37, 99, 235),
        chart_ram: Color32::from_rgb(37, 99, 235),
        chart_cpu: Color32::from_rgb(59, 130, 246),
        motion_cyan: Color32::from_rgb(37, 99, 235),
        motion_blue: Color32::from_rgb(59, 130, 246),
        tag_ok: Color32::from_rgb(22, 101, 52),
        tag_ok_bg: Color32::from_rgb(220, 252, 231),
        tag_ok_bd: Color32::from_rgb(134, 239, 172),
        restore_hover: Color32::from_rgb(187, 247, 208),
        tag_warn: Color32::from_rgb(146, 64, 14),
        tag_warn_bg: Color32::from_rgb(254, 243, 199),
        tag_warn_bd: Color32::from_rgb(252, 211, 77),
        move_hover: Color32::from_rgb(253, 230, 138),
        tag_risk: Color32::from_rgb(153, 27, 27),
        tag_risk_bg: Color32::from_rgb(254, 226, 226),
        tag_risk_bd: Color32::from_rgb(252, 165, 165),
        risk_hover: Color32::from_rgb(254, 202, 202),
        analyze: Color32::from_rgb(29, 78, 216),
        analyze_bg: Color32::from_rgb(219, 234, 254),
        analyze_hover: Color32::from_rgb(191, 219, 254),
        open: Color32::from_rgb(3, 105, 161),
        open_bg: Color32::from_rgb(224, 242, 254),
        open_hover: Color32::from_rgb(186, 230, 253),
        tag_neutral_bg: Color32::from_rgb(238, 242, 246),
        tag_neutral_bd: Color32::from_rgb(203, 213, 225),
    }
}

pub fn get_palette(dark: bool) -> TrodaiPalette {
    if dark {
        dark_palette()
    } else {
        light_palette()
    }
}

pub fn install_embedded_fonts(ctx: &Context) {
    let mut font_data = BTreeMap::new();
    font_data.insert(
        "SpaceGrotesk".to_string(),
        Arc::new(FontData::from_static(SPACE_GROTESK_TTF)),
    );
    font_data.insert(
        "JetBrainsMono".to_string(),
        Arc::new(FontData::from_static(JETBRAINS_MONO_TTF)),
    );
    let mut families = BTreeMap::new();
    families.insert(
        FontFamily::Proportional,
        vec!["SpaceGrotesk".to_string(), "JetBrainsMono".to_string()],
    );
    families.insert(
        FontFamily::Monospace,
        vec!["JetBrainsMono".to_string(), "SpaceGrotesk".to_string()],
    );
    ctx.set_fonts(FontDefinitions {
        font_data,
        families,
    });
}

pub fn apply_trodai_style(ctx: &Context, p: &TrodaiPalette) {
    let mut style = (*ctx.style()).clone();
    style.visuals = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let v = &mut style.visuals;
    v.window_fill = p.bg_window;
    v.panel_fill = p.bg_window;
    v.faint_bg_color = p.bg_table_alt;
    v.extreme_bg_color = p.bg_table;
    v.window_rounding = Rounding::ZERO;
    v.menu_rounding = Rounding::ZERO;
    v.window_stroke = Stroke::new(1.0_f32, p.border_hairline);
    v.override_text_color = Some(p.text_primary);

    v.widgets.noninteractive.bg_fill = p.bg_glass;
    v.widgets.noninteractive.weak_bg_fill = p.bg_glass;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_hairline);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_secondary);
    v.widgets.noninteractive.rounding = Rounding::ZERO;

    // egui pinta con `bg_fill` el recuadro de las casillas, el circulo de las opciones y el riel y
    // la perilla de los deslizadores; los botones usan `weak_bg_fill`. Como todo va sin borde, ese
    // relleno debe distinguirse de cualquier fondo: con el color del dialogo, una casilla
    // desmarcada no se veia en la ventana Configuracion (05/12/2026). Al pasar el mouse o pulsar
    // se oscurece (claro) o se aclara (oscuro). Lo cuida
    // `tests::checkboxes_radios_and_sliders_stand_out_from_every_background`.
    v.widgets.inactive.bg_fill = p.border_strong;
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::TRANSPARENT);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.inactive.rounding = Rounding::ZERO;

    // Botones flotantes sin borde (decision del propietario, v1.0.0): en reposo transparentes y al
    // pasar el mouse o pulsar solo se ilumina el fondo.
    v.widgets.hovered.bg_fill = p.border_selected;
    v.widgets.hovered.weak_bg_fill = p.bg_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::TRANSPARENT);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.hovered.rounding = Rounding::ZERO;

    v.widgets.active.bg_fill = p.border_selected;
    v.widgets.active.weak_bg_fill = p.bg_active;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::TRANSPARENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.active.rounding = Rounding::ZERO;

    // Lista desplegable o menu abierto: igual que pulsado (sin el borde gris ni las esquinas
    // redondeadas que egui trae por defecto).
    v.widgets.open.bg_fill = p.bg_active;
    v.widgets.open.weak_bg_fill = p.bg_active;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, Color32::TRANSPARENT);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.open.rounding = Rounding::ZERO;

    v.selection.bg_fill = p.bg_active;
    v.selection.stroke = Stroke::new(1.0_f32, p.border_selected);

    // Ayudas al pasar el mouse: una o dos frases, en un recuadro angosto que se lee de un vistazo.
    style.spacing.tooltip_width = 320.0;

    ctx.set_style(style);
}

#[derive(Debug, Clone, Copy)]
pub enum TagTone {
    Neutral,
    Ok,
    Warn,
    Risk,
}

impl TagTone {
    pub fn colors(self, p: &TrodaiPalette) -> (Color32, Color32, Color32) {
        match self {
            TagTone::Neutral => (p.tag_neutral_bg, p.tag_neutral_bd, p.text_secondary),
            TagTone::Ok => (p.tag_ok_bg, p.tag_ok_bd, p.tag_ok),
            TagTone::Warn => (p.tag_warn_bg, p.tag_warn_bd, p.tag_warn),
            TagTone::Risk => (p.tag_risk_bg, p.tag_risk_bd, p.tag_risk),
        }
    }
}

const STATUS_TAG_MARGIN: Vec2 = Vec2::new(6.0, 2.0);

/// Ancho de una etiqueta de estado en una sola linea (para saber si cabe antes de dibujarla).
pub fn status_tag_width(ui: &egui::Ui, text: &str) -> f32 {
    let w = ui.fonts(|f| {
        f.layout_no_wrap(text.to_uppercase(), FontId::monospace(10.0), Color32::WHITE)
            .size()
            .x
    });
    w + STATUS_TAG_MARGIN.x * 2.0
}

/// Etiqueta de estado de tamano medido (como StatusTag con QSizePolicy.Fixed): nunca se aplasta
/// contra el borde de la fila; en una fila que se ajusta pasa entera a la linea siguiente. Solo si
/// no cabe ni en el ancho completo del contenedor se parte en varias lineas (nunca se recorta).
pub fn draw_status_tag(ui: &mut egui::Ui, text: &str, tone: TagTone, p: &TrodaiPalette) {
    let (bg, bd, fg) = tone.colors(p);
    let upper = text.to_uppercase();
    let font = FontId::monospace(10.0);
    let max_text_w = (ui.max_rect().width() - STATUS_TAG_MARGIN.x * 2.0).max(24.0);
    let galley = ui.fonts(|f| {
        let one_line = f.layout_no_wrap(upper.clone(), font.clone(), fg);
        if one_line.size().x <= max_text_w {
            one_line
        } else {
            f.layout(upper, font, fg, max_text_w)
        }
    });
    let (rect, _) = ui.allocate_exact_size(galley.size() + STATUS_TAG_MARGIN * 2.0, Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, Rounding::ZERO, bg);
        painter.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, bd));
        painter.galley(rect.min + STATUS_TAG_MARGIN, galley, fg);
    }
}

/// Rasteriza un SVG embebido en RGBA usando `resvg` (con tinte opcional para SVG monocromo).
pub fn rasterize_svg(svg_bytes: &[u8], size_px: u32, tint_hex: Option<&str>) -> Option<ColorImage> {
    let owned: Vec<u8>;
    let data = if let Some(hex) = tint_hex {
        let s = String::from_utf8_lossy(svg_bytes).replace("currentColor", hex);
        owned = s.into_bytes();
        &owned
    } else {
        svg_bytes
    };
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &opt).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size_px, size_px)?;
    let sx = (size_px as f32) / tree.size().width().max(1.0);
    let sy = (size_px as f32) / tree.size().height().max(1.0);
    let tf = resvg::tiny_skia::Transform::from_scale(sx, sy);
    resvg::render(&tree, tf, &mut pixmap.as_mut());
    Some(ColorImage::from_rgba_unmultiplied(
        [size_px as usize, size_px as usize],
        pixmap.data(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Las fuentes por defecto de egui (default_fonts) quedan fuera del exe: la app dibuja solo
    /// con Space Grotesk y JetBrains Mono, se ahorran cerca de 1,4 MB y una de ellas (Ubuntu
    /// Light) tiene una licencia que la OSI no aprobo, requisito de SignPath para firmar gratis.
    /// Si falla, alguna dependencia volvio a pedir egui o eframe con sus opciones por defecto
    /// (ver rust/Cargo.toml).
    #[test]
    fn egui_default_fonts_stay_out_of_the_exe() {
        let defaults = FontDefinitions::default();
        assert!(
            defaults.font_data.is_empty(),
            "fuentes por defecto de egui dentro del exe: {:?}",
            defaults.font_data.keys().collect::<Vec<_>>()
        );
    }

    /// Con solo las fuentes propias se dibujan los textos de la interfaz, tildes y enes
    /// incluidas, en las dos familias.
    #[test]
    fn embedded_fonts_draw_spanish_text() {
        let ctx = Context::default();
        install_embedded_fonts(&ctx);
        let mut widths = (0.0, 0.0);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            widths = ctx.fonts(|f| {
                let text = |s: &str, font: FontId| {
                    f.layout_no_wrap(s.to_string(), font, Color32::WHITE)
                        .size()
                        .x
                };
                (
                    text("Optimización del año", FontId::proportional(14.0)),
                    text("12,5 GB", FontId::monospace(12.0)),
                )
            });
        });
        assert!(widths.0 > 0.0 && widths.1 > 0.0, "{widths:?}");
    }

    /// Contraste WCAG entre dos colores (1 = iguales, 21 = negro sobre blanco).
    fn contrast(a: Color32, b: Color32) -> f32 {
        fn luminance(c: Color32) -> f32 {
            let ch = |v: u8| {
                let s = v as f32 / 255.0;
                if s <= 0.039_28 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
        }
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// Todo va sin borde, asi que el recuadro de una casilla, el circulo de una opcion y el riel
    /// de un deslizador se ven solo por su relleno (`bg_fill`). Con el color del dialogo, una
    /// casilla desmarcada no se veia en la ventana Configuracion. Los botones siguen sin borde y
    /// transparentes en reposo (`weak_bg_fill`).
    #[test]
    fn checkboxes_radios_and_sliders_stand_out_from_every_background() {
        for p in [dark_palette(), light_palette()] {
            let theme = if p.is_dark { "oscuro" } else { "claro" };
            let ctx = Context::default();
            apply_trodai_style(&ctx, &p);
            let w = ctx.style().visuals.widgets.clone();
            let backgrounds = [
                ("ventana", p.bg_window),
                ("barra lateral", p.bg_sidebar),
                ("panel", p.bg_glass),
                ("dialogo", p.bg_glass_elevated),
                ("tabla", p.bg_table),
            ];
            for (where_, bg) in backgrounds {
                for (state, fill) in [
                    ("en reposo", w.inactive.bg_fill),
                    ("con el mouse encima", w.hovered.bg_fill),
                ] {
                    let c = contrast(fill, bg);
                    assert!(
                        c >= 1.4,
                        "tema {theme}: casilla {state} sobre {where_} con contraste {c:.2}"
                    );
                }
            }
            // La marca y el punto (fg_stroke) se leen sobre el recuadro.
            assert!(contrast(w.inactive.fg_stroke.color, w.inactive.bg_fill) >= 3.0);
            assert!(contrast(w.hovered.fg_stroke.color, w.hovered.bg_fill) >= 3.0);
            // Los botones siguen flotando: sin fondo ni borde en reposo.
            assert_eq!(w.inactive.weak_bg_fill, Color32::TRANSPARENT, "{theme}");
            assert_eq!(w.inactive.bg_stroke.color, Color32::TRANSPARENT, "{theme}");
            assert_eq!(w.hovered.bg_stroke.color, Color32::TRANSPARENT, "{theme}");
        }
    }
}
