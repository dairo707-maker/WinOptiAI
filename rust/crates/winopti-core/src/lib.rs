//! Nucleo de seguridad, politicas SRE e historial de WinOptiAI.
//! Mantiene compatibilidad 100 % con los archivos en `%LOCALAPPDATA%\WinOptiAI\`.

pub mod crash_guard;
pub mod daily_watch;
pub mod i18n;
pub mod markdown;
pub mod metrics_history;
pub mod notifications;
pub mod ps_runner;
pub mod safety_guard;
pub mod sre_policy;
pub mod task_control;
pub mod updater;
