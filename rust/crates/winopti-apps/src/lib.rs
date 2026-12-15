//! Modulo M5 de WinOptiAI: telemetria real de ultimo uso, inventario + winget y gestor de Inicio.

pub mod app_manager;
pub mod own_autostart;
pub mod startup_manager;
pub mod usage_telemetry;

pub use app_manager::{
    bulk_upgrade_skip_reason, can_upgrade, check_app_updates_winget, classify_winget_failure,
    elevated_upgrade_verdict, ensure_winget_direct_download, extract_safe_https_url,
    find_app_leftovers, installer_blocking_processes, is_protected_application,
    is_winget_available, list_installed_apps, msi_packed_guid, parse_display_icon,
    parse_display_icon_spec, parse_winget_show, parse_winget_upgrade_output, retired_reason,
    running_app_processes, uninstall_installed_app, upgrade_app_winget,
    upgrade_app_winget_elevated, upgrade_app_winget_interactive, upgrade_apps_winget,
    upgrade_block_reason, winget_exe, winget_package_info, winget_phase, InstalledApp,
    WingetPackageInfo, WingetUpgradeRow,
};
pub use startup_manager::{
    apply_enabled_state, classify_startup_item, classify_third_party_services,
    parse_schtasks_logon_csv, read_last_boot_summary, recommendation_rank,
    refresh_startup_recommendation, scan_startup_items, set_startup_item_enabled,
    startup_approved_payload, BootSummary, ServiceRow, StartupItem,
};
pub use usage_telemetry::{
    decode_userassist_name, expand_known_folder, filetime_bytes_to_epoch, format_app_last_used,
    format_last_used, get_running_ram_by_exe, lookup_usage_ts, parse_userassist_blob,
    read_windows_app_usage_map, resolve_lnk_target,
};
