//! Modulo M4 de WinOptiAI: perfiles termicos/energia, auditoria hardware/BIOS,
//! drivers Windows Update, salud de discos/espacio Windows y limpieza reversible del Registro.

pub mod bios_auditor;
pub mod driver_updates;
pub mod drives;
pub mod registry_cleaner;
pub mod thermal_controller;

pub use bios_auditor::{
    audit_hardware_and_bios, detect_cpu_vendor, detect_gpu_vendor, execute_audit_action,
    is_servicing_running, live_servicing_running, parse_hardware_audit_json, AuditRecommendation,
    DiskHealthEntry, GpuEntry, HardwareAuditReport, SERVICING_ACTIONS, SERVICING_PROCESS_NAMES,
};
pub use driver_updates::{
    check_pending_driver_updates, open_optional_updates_settings, parse_driver_search,
    summarize_driver_updates, DriverCheckResult, DriverUpdate, OPTIONAL_UPDATES_URI,
};
pub use drives::{
    admin_hint, list_volumes, optimize_volume_elevated, parse_volumes, run_space_action,
    ssd_health_summary, system_space_items, SpaceItem, VolumeInfo,
};
pub use registry_cleaner::{
    backup_entries, backups_root, clean_entries, clean_hklm_entries_elevated,
    elevated_delete_command, entry_still_present, extract_command_path, list_backups,
    path_is_missing, reg_file_targets_hklm, restore_backup, scan_registry, BackupMeta, BrokenEntry,
};
pub use thermal_controller::{
    all_profiles, apply_thermal_profile, get_active_power_status, get_profile_spec,
    parse_active_scheme_output, parse_powercfg_indices, restore_windows_power_defaults,
    verify_profile_applied, ActivePowerStatus, ThermalProfileSpec,
};
