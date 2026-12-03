use core::ffi::c_void;
use std::mem::size_of;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, IsWindowVisible, SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use crate::fs::to_wide_null;

#[derive(Debug, Clone, Copy)]
pub struct MemorySnapshot {
    pub total_gb: f64,
    pub free_gb: f64,
    pub used_gb: f64,
    pub used_pct: f64,
}

pub fn get_memory_snapshot() -> MemorySnapshot {
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok();
    if !ok || mem.ullTotalPhys == 0 {
        return MemorySnapshot {
            total_gb: 0.0,
            free_gb: 0.0,
            used_gb: 0.0,
            used_pct: 0.0,
        };
    }
    let gib = (1024.0_f64).powi(3);
    let total_gb = (mem.ullTotalPhys as f64) / gib;
    let free_gb = (mem.ullAvailPhys as f64) / gib;
    let used_gb = (total_gb - free_gb).max(0.0);
    let used_pct = (used_gb / total_gb) * 100.0;
    MemorySnapshot {
        total_gb: (total_gb * 100.0).round() / 100.0,
        free_gb: (free_gb * 100.0).round() / 100.0,
        used_gb: (used_gb * 100.0).round() / 100.0,
        used_pct: (used_pct * 10.0).round() / 10.0,
    }
}

/// Devuelve `(free_gb, total_gb)` para una unidad local como `"C:\\"`.
pub fn disk_usage_gb(drive: &str) -> Option<(f64, f64)> {
    let wide = to_wide_null(drive);
    let mut free_avail: u64 = 0;
    let mut total_bytes: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free_avail),
            Some(&mut total_bytes),
            None,
        )
    }
    .is_ok();
    if !ok || total_bytes == 0 {
        return None;
    }
    let gib = (1024.0_f64).powi(3);
    Some((
        ((free_avail as f64 / gib) * 100.0).round() / 100.0,
        ((total_bytes as f64 / gib) * 100.0).round() / 100.0,
    ))
}

pub fn is_user_admin() -> bool {
    let mut token = HANDLE::default();
    let ok_open = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_ok();
    if !ok_open {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned: u32 = 0;
    let ok_info = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(token);
    }
    ok_info && elevation.TokenIsElevated != 0
}

pub fn windows_animations_enabled() -> bool {
    let mut enabled = BOOL(1);
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut _ as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    if ok {
        enabled.as_bool()
    } else {
        true
    }
}

pub fn is_battery_saver_active() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
        (status.SystemStatusFlag & 0x01) != 0
    } else {
        false
    }
}

/// Aplica modo oscuro DWM y esquinas rectas `0px` (`DWMWCP_DONOTROUND`) al HWND.
pub fn apply_window_theme(hwnd_val: isize, dark: bool) {
    if hwnd_val == 0 {
        return;
    }
    let hwnd = HWND(hwnd_val as *mut c_void);
    let dark_val = BOOL::from(dark);
    let corner_pref: i32 = DWMWCP_DONOTROUND.0;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const c_void,
            size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
    }
}

unsafe extern "system" fn enum_theme_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if unsafe { IsWindowVisible(hwnd) }.as_bool() {
        apply_window_theme(hwnd.0 as isize, lparam.0 != 0);
    }
    BOOL(1)
}

/// Aplica modo oscuro/claro y esquinas rectas a las ventanas visibles del hilo actual.
pub fn apply_window_theme_for_current_thread(dark: bool) {
    let tid = unsafe { GetCurrentThreadId() };
    let flag = LPARAM(if dark { 1 } else { 0 });
    unsafe {
        let _ = EnumThreadWindows(tid, Some(enum_theme_cb), flag);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_real_memory_and_system_drive() {
        let mem = get_memory_snapshot();
        assert!(mem.total_gb > 1.0);
        assert!(mem.free_gb >= 0.0 && mem.free_gb <= mem.total_gb);
        let (free_c, total_c) = disk_usage_gb("C:\\").expect("C: disponible");
        assert!(total_c > 10.0 && free_c <= total_c);
    }
}
