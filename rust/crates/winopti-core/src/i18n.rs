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

        (Lang::Es, "nav_thermal") => "Térmica / BIOS",
        (Lang::En, "nav_thermal") => "Thermal / BIOS",
        (Lang::Pt, "nav_thermal") => "Térmica / BIOS",

        (Lang::Es, "nav_apps") => "Aplicaciones",
        (Lang::En, "nav_apps") => "Applications",
        (Lang::Pt, "nav_apps") => "Aplicativos",

        (Lang::Es, "nav_startup") => "Inicio",
        (Lang::En, "nav_startup") => "Startup",
        (Lang::Pt, "nav_startup") => "Início",

        (Lang::Es, "nav_maintenance") => "Mantenimiento",
        (Lang::En, "nav_maintenance") => "Maintenance",
        (Lang::Pt, "nav_maintenance") => "Manutenção",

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

        // Linea de estado al pie de la barra lateral cuando no hay tareas (como la v0.6)
        (Lang::Es, "status_ready") => "Sistema listo",
        (Lang::En, "status_ready") => "System ready",
        (Lang::Pt, "status_ready") => "Sistema pronto",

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
        (Lang::Pt, "about_check_updates") => "Verificar Atualizações",

        (Lang::Es, "about_install_update") => "Descargar e Instalar",
        (Lang::En, "about_install_update") => "Download & Install",
        (Lang::Pt, "about_install_update") => "Baixar e Instalar",

        // Novedades (notas del CHANGELOG con formato de lectura)
        (Lang::Es, "whats_new_title") => "Novedades de WinOptiAI",
        (Lang::En, "whats_new_title") => "What's new in WinOptiAI",
        (Lang::Pt, "whats_new_title") => "Novidades do WinOptiAI",

        (Lang::Es, "whats_new_btn") => "Novedades",
        (Lang::En, "whats_new_btn") => "What's new",
        (Lang::Pt, "whats_new_btn") => "Novidades",

        (Lang::Es, "about_crash_report") => "Informe de fallos",
        (Lang::En, "about_crash_report") => "Crash report",
        (Lang::Pt, "about_crash_report") => "Relatório de falhas",

        (Lang::Es, "whats_new_since") => "Desde tu versión anterior",
        (Lang::En, "whats_new_since") => "Since your previous version",
        (Lang::Pt, "whats_new_since") => "Desde a sua versão anterior",

        (Lang::Es, "whats_new_from") => "Venías de",
        (Lang::En, "whats_new_from") => "Updated from",
        (Lang::Pt, "whats_new_from") => "Atualizado de",

        (Lang::Es, "whats_new_version") => "Versión",
        (Lang::En, "whats_new_version") => "Version",
        (Lang::Pt, "whats_new_version") => "Versão",

        (Lang::Es, "whats_new_github") => "Ver todas en GitHub",
        (Lang::En, "whats_new_github") => "See all on GitHub",
        (Lang::Pt, "whats_new_github") => "Ver todas no GitHub",

        (Lang::Es, "whats_new_spanish_only") => "",
        (Lang::En, "whats_new_spanish_only") => "Release notes are written in Spanish.",
        (Lang::Pt, "whats_new_spanish_only") => "As notas de versão estão em espanhol.",

        // Aviso de arranque: la version Python (0.6) sigue abierta
        (Lang::Es, "legacy_running_body") => "La versión anterior de WinOptiAI (0.6) sigue abierta.\n\nCiérrala desde su icono en la bandeja de Windows (clic derecho, «Salir de WinOptiAI») y vuelve a abrir WinOptiAI 1.0. Así no quedan las dos abiertas a la vez repitiendo acciones automáticas.",
        (Lang::En, "legacy_running_body") => "The previous version of WinOptiAI (0.6) is still open.\n\nClose it from its icon in the Windows notification area (right-click, \"Salir de WinOptiAI\") and open WinOptiAI 1.0 again. This way both versions are never open at the same time repeating automatic actions.",
        (Lang::Pt, "legacy_running_body") => "A versão anterior do WinOptiAI (0.6) ainda está aberta.\n\nFeche-a pelo ícone na área de notificação do Windows (clique com o botão direito, «Salir de WinOptiAI») e abra o WinOptiAI 1.0 novamente. Assim as duas não ficam abertas ao mesmo tempo repetindo ações automáticas.",

        // Notificaciones
        (Lang::Es, "notif_title") => "Centro de Avisos",
        (Lang::En, "notif_title") => "Notification Center",
        (Lang::Pt, "notif_title") => "Central de Avisos",

        (Lang::Es, "notif_empty") => "No hay avisos pendientes.",
        (Lang::En, "notif_empty") => "No pending notifications.",
        (Lang::Pt, "notif_empty") => "Nenhum aviso pendente.",

        // Tour 8 pasos (el ultimo es la Prueba rapida)
        (Lang::Es, "tour_title") => "Recorrido guiado de WinOptiAI",
        (Lang::En, "tour_title") => "WinOptiAI Guided Tour",
        (Lang::Pt, "tour_title") => "Tour guiado do WinOptiAI",

        (Lang::Es, "tour_next") => "Siguiente",
        (Lang::En, "tour_next") => "Next",
        (Lang::Pt, "tour_next") => "Próximo",

        (Lang::Es, "tour_prev") => "Anterior",
        (Lang::En, "tour_prev") => "Previous",
        (Lang::Pt, "tour_prev") => "Anterior",

        (Lang::Es, "tour_finish") => "Finalizar recorrido",
        (Lang::En, "tour_finish") => "Finish tour",
        (Lang::Pt, "tour_finish") => "Concluir tour",

        (Lang::Es, "tour_quick_check") => "Prueba rápida",
        (Lang::En, "tour_quick_check") => "Quick check",
        (Lang::Pt, "tour_quick_check") => "Teste rápido",

        (Lang::Es, "tour_quick_check_again") => "Repetir prueba",
        (Lang::En, "tour_quick_check_again") => "Run again",
        (Lang::Pt, "tour_quick_check_again") => "Repetir teste",

        (Lang::Es, "tour_step") => "Paso",
        (Lang::En, "tour_step") => "Step",
        (Lang::Pt, "tour_step") => "Passo",

        (Lang::Es, "close") => "Cerrar",
        (Lang::En, "close") => "Close",
        (Lang::Pt, "close") => "Fechar",

        _ => "",
    }
}
