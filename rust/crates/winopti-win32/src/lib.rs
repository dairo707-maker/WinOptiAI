//! Puente Win32 puro para WinOptiAI usando el crate oficial `windows`.
//! Mantiene las mismas reglas de seguridad de `win32_bridge.py` (v0.6.10).

pub mod crash;
pub mod fs;
pub mod http;
pub mod pdh;
pub mod power;
pub mod preview_render;
pub mod process;
pub mod registry;
pub mod shell;
pub mod single_instance;
pub mod system;
pub mod tray;

pub use crash::{module_at, set_native_crash_handler, NativeCrash};
pub use fs::{
    attrs_is_cloud_only, attrs_is_reparse_or_system, attrs_skip_entry, create_ntfs_hardlink,
    dehydrate_onedrive_file, file_volume_and_index, get_file_attributes, get_locking_processes,
    is_cloud_only_file, is_fixed_drive_path, is_local_disk_path, is_reparse_or_system_file,
    LockingProcess, CLOUD_ONLY_DIR_MASK, CLOUD_ONLY_MASK,
};
pub use http::{https_get, https_get_text, split_https_url, HttpGetOptions};
pub use pdh::{read_performance_info, PdhReader, PdhSnapshot, PerformanceInfoSnapshot};
pub use power::{active_power_scheme, format_guid, parse_guid, read_power_setting};
pub use preview_render::{
    decode_image_scaled, preview_block_reason, render_pdf_page, PdfPageImage, RenderedImage,
    WinRtThread,
};
pub use process::{
    get_foreground_pid, hung_window_pids, is_process_ecoqos, purge_standby_memory_list,
    set_focus_keep_awake, set_process_ecoqos, terminate_process_pid, trim_process_working_set,
    visible_window_pids,
};
pub use registry::{
    delete_reg_value, list_reg_subkeys, multi_sz_has_text, pending_windows_reboot,
    read_onedrive_accounts, read_reg_raw_values, read_reg_values, read_uninstall_program_tokens,
    reg_entry_exists, set_reg_binary_value, set_reg_string_value, OneDriveRegistryAccount,
    PendingReboot, RegHive, RegRawVal, RegVal,
};
pub use shell::{
    cmd_shell_line, extract_file_icon_rgba, launch_installer_visible, open_uri_or_tool,
    open_with_default_app, pick_folder_dialog, reveal_in_explorer, run_elevated_command,
    run_elevated_command_wait, set_app_user_model_id, split_icon_spec, ElevatedRun,
};
pub use single_instance::{
    legacy_python_mutex_name, named_mutex_exists, show_info_message, SingleInstanceGuard,
};
pub use system::{
    apply_window_theme, apply_window_theme_for_current_thread, center_window_in_primary_work_area,
    centered_origin, disk_usage_gb, get_memory_snapshot, is_battery_saver_active, is_user_admin,
    park_window, play_recycle_sound, primary_work_area, recycle_sound_path,
    windows_animations_enabled, MemorySnapshot,
};
pub use tray::{notify_existing_instance, SystemTrayHandle, TrayCommand, TrayMenuState};
