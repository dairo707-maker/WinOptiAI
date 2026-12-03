//! Internacionalizacion ES / EN / PT sincronizada con el instalador de Windows (`HKCU\Software\WinOptiAI\Language`).

use winopti_win32::{read_reg_values, RegHive};

pub const SUPPORTED_LANGS: &[&str] = &["es", "en", "pt"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
    Pt,
}

impl Lang {
    pub fn from_code(code: &str) -> Self {
        let low = code.trim().to_ascii_lowercase();
        if low.starts_with("en") {
            Self::En
        } else if low.starts_with("pt") {
            Self::Pt
        } else {
            Self::Es
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Es => "es",
            Self::En => "en",
            Self::Pt => "pt",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Es => "ES",
            Self::En => "EN",
            Self::Pt => "PT",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Es => Self::En,
            Self::En => Self::Pt,
            Self::Pt => Self::Es,
        }
    }
}

/// Detecta el idioma guardado por el instalador Inno Setup o usa Español por defecto.
pub fn detect_default_language() -> Lang {
    for v in read_reg_values(RegHive::HKCU, r"Software\WinOptiAI") {
        if v.name.eq_ignore_ascii_case("Language") && !v.value_str.trim().is_empty() {
            return Lang::from_code(&v.value_str);
        }
    }
    Lang::Es
}

pub fn tr(lang: Lang, key: &str) -> &'static str {
    match (lang, key) {
        // Navegacion lateral
        (Lang::Es, "nav_overview") => "Resumen",
        (Lang::En, "nav_overview") => "Overview",
        (Lang::Pt, "nav_overview") => "Resumo",

        (Lang::Es, "nav_storage") => "Almacenamiento",
        (Lang::En, "nav_storage") => "Storage",
        (Lang::Pt, "nav_storage") => "Armazenamento",

        (Lang::Es, "nav_processes") => "Procesos e IA",
        (Lang::En, "nav_processes") => "Processes & AI",
        (Lang::Pt, "nav_processes") => "Processos e IA",

        (Lang::Es, "nav_thermal") => "Termica / BIOS",
        (Lang::En, "nav_thermal") => "Thermal / BIOS",
        (Lang::Pt, "nav_thermal") => "Termica / BIOS",

        (Lang::Es, "nav_apps") => "Aplicaciones",
        (Lang::En, "nav_apps") => "Applications",
        (Lang::Pt, "nav_apps") => "Aplicativos",

        (Lang::Es, "nav_startup") => "Inicio",
        (Lang::En, "nav_startup") => "Startup",
        (Lang::Pt, "nav_startup") => "Inicio",

        (Lang::Es, "nav_maintenance") => "Mantenimiento",
        (Lang::En, "nav_maintenance") => "Maintenance",
        (Lang::Pt, "nav_maintenance") => "Manutencao",

        // Barra superior y utilidades
        (Lang::Es, "btn_notifications") => "Avisos",
        (Lang::En, "btn_notifications") => "Alerts",
        (Lang::Pt, "btn_notifications") => "Avisos",

        (Lang::Es, "btn_tour") => "Tour",
        (Lang::En, "btn_tour") => "Tour",
        (Lang::Pt, "btn_tour") => "Tour",

        (Lang::Es, "btn_about") => "Acerca de",
        (Lang::En, "btn_about") => "About",
        (Lang::Pt, "btn_about") => "Sobre",

        (Lang::Es, "btn_reload") => "Recargar datos",
        (Lang::En, "btn_reload") => "Reload data",
        (Lang::Pt, "btn_reload") => "Recarregar dados",

        (Lang::Es, "btn_theme_light") => "Tema Claro",
        (Lang::En, "btn_theme_light") => "Light Theme",
        (Lang::Pt, "btn_theme_light") => "Tema Claro",

        (Lang::Es, "btn_theme_dark") => "Tema Oscuro",
        (Lang::En, "btn_theme_dark") => "Dark Theme",
        (Lang::Pt, "btn_theme_dark") => "Tema Escuro",

        // Acerca de / Actualizador
        (Lang::Es, "about_title") => "Acerca de WinOptiAI · TRODAI",
        (Lang::En, "about_title") => "About WinOptiAI · TRODAI",
        (Lang::Pt, "about_title") => "Sobre o WinOptiAI · TRODAI",

        (Lang::Es, "about_check_updates") => "Buscar Actualizaciones",
        (Lang::En, "about_check_updates") => "Check for Updates",
        (Lang::Pt, "about_check_updates") => "Verificar Atualizacoes",

        (Lang::Es, "about_install_update") => "Descargar e Instalar",
        (Lang::En, "about_install_update") => "Download & Install",
        (Lang::Pt, "about_install_update") => "Baixar e Instalar",

        // Notificaciones
        (Lang::Es, "notif_title") => "Centro de Avisos",
        (Lang::En, "notif_title") => "Notification Center",
        (Lang::Pt, "notif_title") => "Central de Avisos",

        (Lang::Es, "notif_empty") => "No hay avisos pendientes.",
        (Lang::En, "notif_empty") => "No pending notifications.",
        (Lang::Pt, "notif_empty") => "Nenhum aviso pendente.",

        // Tour 7 pasos
        (Lang::Es, "tour_title") => "Recorrido guiado WinOptiAI v1.0.0",
        (Lang::En, "tour_title") => "WinOptiAI v1.0.0 Guided Tour",
        (Lang::Pt, "tour_title") => "Tour guiado WinOptiAI v1.0.0",

        (Lang::Es, "tour_next") => "Siguiente",
        (Lang::En, "tour_next") => "Next",
        (Lang::Pt, "tour_next") => "Proximo",

        (Lang::Es, "tour_prev") => "Anterior",
        (Lang::En, "tour_prev") => "Previous",
        (Lang::Pt, "tour_prev") => "Anterior",

        (Lang::Es, "tour_finish") => "Finalizar recorrido",
        (Lang::En, "tour_finish") => "Finish tour",
        (Lang::Pt, "tour_finish") => "Concluir tour",

        (Lang::Es, "close") => "Cerrar",
        (Lang::En, "close") => "Close",
        (Lang::Pt, "close") => "Fechar",

        _ => "",
    }
}
