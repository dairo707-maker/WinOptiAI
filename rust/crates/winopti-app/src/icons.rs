//! Atlas de iconos SVG monocromos TRODAI rasterizados con `resvg` y cacheados en GPU.

use std::collections::HashMap;

use egui::{Color32, Context, TextureHandle, TextureId, TextureOptions};

use crate::theme::{rasterize_svg, TrodaiPalette, BRAND_SVG, LOGO_SVG};

const SVG_OVERVIEW: &[u8] = include_bytes!("../../../../assets/icons/overview.svg");
const SVG_STORAGE: &[u8] = include_bytes!("../../../../assets/icons/storage.svg");
const SVG_PROCESS: &[u8] = include_bytes!("../../../../assets/icons/process.svg");
const SVG_THERMAL: &[u8] = include_bytes!("../../../../assets/icons/thermal.svg");
const SVG_APPS: &[u8] = include_bytes!("../../../../assets/icons/apps.svg");
const SVG_STARTUP: &[u8] = include_bytes!("../../../../assets/icons/startup.svg");
const SVG_MAINTENANCE: &[u8] = include_bytes!("../../../../assets/icons/maintenance.svg");
const SVG_SHIELD: &[u8] = include_bytes!("../../../../assets/icons/shield.svg");
const SVG_SUN: &[u8] = include_bytes!("../../../../assets/icons/sun.svg");
const SVG_MOON: &[u8] = include_bytes!("../../../../assets/icons/moon.svg");
const SVG_BELL: &[u8] = include_bytes!("../../../../assets/icons/bell.svg");
const SVG_REFRESH: &[u8] = include_bytes!("../../../../assets/icons/refresh.svg");
const SVG_FOLDER: &[u8] = include_bytes!("../../../../assets/icons/folder.svg");
const SVG_QUARANTINE: &[u8] = include_bytes!("../../../../assets/icons/quarantine.svg");
const SVG_ALERT: &[u8] = include_bytes!("../../../../assets/icons/alert.svg");
const SVG_CHECK: &[u8] = include_bytes!("../../../../assets/icons/check.svg");
const SVG_CLOSE: &[u8] = include_bytes!("../../../../assets/icons/close.svg");
const SVG_POWER: &[u8] = include_bytes!("../../../../assets/icons/power.svg");
const SVG_SETTINGS: &[u8] = include_bytes!("../../../../assets/icons/settings.svg");
const SVG_EYE: &[u8] = include_bytes!("../../../../assets/icons/eye.svg");
const SVG_SEARCH: &[u8] = include_bytes!("../../../../assets/icons/search.svg");
const SVG_COPY: &[u8] = include_bytes!("../../../../assets/icons/copy.svg");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconId {
    Overview,
    Storage,
    Process,
    Thermal,
    Apps,
    Startup,
    Maintenance,
    Shield,
    Sun,
    Moon,
    Bell,
    Refresh,
    Folder,
    Quarantine,
    Alert,
    Check,
    Close,
    Power,
    Settings,
    /// Ver o vista previa.
    Eye,
    /// Analizar o buscar.
    Search,
    /// Copiar al portapapeles.
    Copy,
}

impl IconId {
    #[cfg(test)]
    pub const ALL: [IconId; 22] = [
        IconId::Overview,
        IconId::Storage,
        IconId::Process,
        IconId::Thermal,
        IconId::Apps,
        IconId::Startup,
        IconId::Maintenance,
        IconId::Shield,
        IconId::Sun,
        IconId::Moon,
        IconId::Bell,
        IconId::Refresh,
        IconId::Folder,
        IconId::Quarantine,
        IconId::Alert,
        IconId::Check,
        IconId::Close,
        IconId::Power,
        IconId::Settings,
        IconId::Eye,
        IconId::Search,
        IconId::Copy,
    ];

    pub fn svg_bytes(self) -> &'static [u8] {
        match self {
            IconId::Overview => SVG_OVERVIEW,
            IconId::Storage => SVG_STORAGE,
            IconId::Process => SVG_PROCESS,
            IconId::Thermal => SVG_THERMAL,
            IconId::Apps => SVG_APPS,
            IconId::Startup => SVG_STARTUP,
            IconId::Maintenance => SVG_MAINTENANCE,
            IconId::Shield => SVG_SHIELD,
            IconId::Sun => SVG_SUN,
            IconId::Moon => SVG_MOON,
            IconId::Bell => SVG_BELL,
            IconId::Refresh => SVG_REFRESH,
            IconId::Folder => SVG_FOLDER,
            IconId::Quarantine => SVG_QUARANTINE,
            IconId::Alert => SVG_ALERT,
            IconId::Check => SVG_CHECK,
            IconId::Close => SVG_CLOSE,
            IconId::Power => SVG_POWER,
            IconId::Settings => SVG_SETTINGS,
            IconId::Eye => SVG_EYE,
            IconId::Search => SVG_SEARCH,
            IconId::Copy => SVG_COPY,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            IconId::Overview => "overview",
            IconId::Storage => "storage",
            IconId::Process => "process",
            IconId::Thermal => "thermal",
            IconId::Apps => "apps",
            IconId::Startup => "startup",
            IconId::Maintenance => "maintenance",
            IconId::Shield => "shield",
            IconId::Sun => "sun",
            IconId::Moon => "moon",
            IconId::Bell => "bell",
            IconId::Refresh => "refresh",
            IconId::Folder => "folder",
            IconId::Quarantine => "quarantine",
            IconId::Alert => "alert",
            IconId::Check => "check",
            IconId::Close => "close",
            IconId::Power => "power",
            IconId::Settings => "settings",
            IconId::Eye => "eye",
            IconId::Search => "search",
            IconId::Copy => "copy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconTint {
    Primary,
    Secondary,
    Muted,
    Inverted,
    Ok,
    Warn,
    Risk,
    Analyze,
    Open,
}

impl IconTint {
    fn color(self, pal: &TrodaiPalette) -> Color32 {
        match self {
            IconTint::Primary => pal.text_primary,
            IconTint::Secondary => pal.text_secondary,
            IconTint::Muted => pal.text_muted,
            IconTint::Inverted => pal.primary_fg,
            IconTint::Ok => pal.tag_ok,
            IconTint::Warn => pal.tag_warn,
            IconTint::Risk => pal.tag_risk,
            IconTint::Analyze => pal.analyze,
            IconTint::Open => pal.open,
        }
    }

    fn slug(self) -> &'static str {
        match self {
            IconTint::Primary => "pri",
            IconTint::Secondary => "sec",
            IconTint::Muted => "mut",
            IconTint::Inverted => "inv",
            IconTint::Ok => "ok",
            IconTint::Warn => "wrn",
            IconTint::Risk => "rsk",
            IconTint::Analyze => "anl",
            IconTint::Open => "opn",
        }
    }
}

fn color32_to_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

#[derive(Default)]
pub struct IconAtlas {
    cache: HashMap<(IconId, IconTint, bool), TextureHandle>,
    logo: Option<TextureHandle>,
    brand_dark: Option<TextureHandle>,
    brand_light: Option<TextureHandle>,
}

impl IconAtlas {
    pub fn get(
        &mut self,
        ctx: &Context,
        id: IconId,
        tint: IconTint,
        pal: &TrodaiPalette,
    ) -> Option<TextureId> {
        let key = (id, tint, pal.is_dark);
        if let Some(tex) = self.cache.get(&key) {
            return Some(tex.id());
        }
        let hex = color32_to_hex(tint.color(pal));
        let img = rasterize_svg(id.svg_bytes(), 32, Some(&hex))?;
        let name = format!(
            "ico_{}_{}_{}",
            id.slug(),
            tint.slug(),
            if pal.is_dark { "d" } else { "l" }
        );
        let tex = ctx.load_texture(name, img, TextureOptions::LINEAR);
        let tid = tex.id();
        self.cache.insert(key, tex);
        Some(tid)
    }

    pub fn logo(&mut self, ctx: &Context) -> Option<TextureId> {
        if self.logo.is_none() {
            if let Some(img) = rasterize_svg(LOGO_SVG, 64, None) {
                self.logo = Some(ctx.load_texture("winoptiai_logo", img, TextureOptions::LINEAR));
            }
        }
        self.logo.as_ref().map(|t| t.id())
    }

    pub fn brand(&mut self, ctx: &Context, is_dark: bool) -> Option<TextureId> {
        if is_dark {
            if self.brand_dark.is_none() {
                if let Some(img) = rasterize_svg(BRAND_SVG, 32, Some("#94A3B8")) {
                    self.brand_dark =
                        Some(ctx.load_texture("trodai_brand_d", img, TextureOptions::LINEAR));
                }
            }
            self.brand_dark.as_ref().map(|t| t.id())
        } else {
            if self.brand_light.is_none() {
                if let Some(img) = rasterize_svg(BRAND_SVG, 32, Some("#4A5568")) {
                    self.brand_light =
                        Some(ctx.load_texture("trodai_brand_l", img, TextureOptions::LINEAR));
                }
            }
            self.brand_light.as_ref().map(|t| t.id())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_embedded_svgs_rasterize_cleanly() {
        for id in IconId::ALL {
            let img = rasterize_svg(id.svg_bytes(), 32, Some("#F8FAFC"));
            assert!(img.is_some(), "fallo rasterizando SVG {}", id.slug());
        }
        assert!(rasterize_svg(LOGO_SVG, 64, None).is_some());
        assert!(rasterize_svg(BRAND_SVG, 32, Some("#94A3B8")).is_some());
    }
}
