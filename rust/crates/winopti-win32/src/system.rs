use core::ffi::c_void;
use std::mem::size_of;
use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetWindowRect, IsWindowVisible, SetWindowPos, SystemParametersInfoW,
    SPI_GETCLIENTAREAANIMATION, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE, SW_HIDE,
    SW_SHOW, SW_SHOWNOACTIVATE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

use crate::fs::{is_local_disk_path, to_wide_null};
use crate::registry::{read_reg_values, RegHive};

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

/// Aplica modo oscuro/claro nativo en barra de titulo, borde sutil y esquinas `0px` (`DWMWCP_DONOTROUND`).
pub fn apply_window_theme(hwnd_val: isize, dark: bool) {
    if hwnd_val == 0 {
        return;
    }
    let hwnd = HWND(hwnd_val as *mut c_void);
    let dark_val = BOOL::from(dark);
    let corner_pref: i32 = DWMWCP_DONOTROUND.0;
    // 0x00BBGGRR: pizarra sutil en oscuro, gris frio en claro (igual a win32_bridge.py).
    let border_color: u32 = if dark { 0x002C_2621 } else { 0x00D0_C8C0 };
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
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_color as *const _ as *const c_void,
            size_of::<u32>() as u32,
        );
    }
}

/// Estilo extendido original de la ventana principal antes de estacionarla (0 = sin guardar).
static PARKED_ORIGINAL_EX_STYLE: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);

/// Estaciona (o devuelve) la ventana principal al ir a la bandeja.
///
/// Windows no redibuja una ventana oculta, y egui solo procesa la ventana principal (y el
/// widget flotante, que depende de ella) cuando se redibuja: al ocultarla con `Visible(false)`
/// el widget quedaba congelado, sin datos ni botones, y la vigilancia en segundo plano se
/// detenia. Estacionada, la ventana sigue "visible" para Windows pero DWM no la muestra
/// (`DWMWA_CLOAK`) y no tiene boton en la barra de tareas ni en Alt+Tab (`WS_EX_TOOLWINDOW`).
/// Devuelve `false` si no se pudo; quien llama oculta entonces la ventana como antes.
pub fn park_window(hwnd_val: isize, parked: bool) -> bool {
    use std::sync::atomic::Ordering;
    if hwnd_val == 0 {
        return false;
    }
    let hwnd = HWND(hwnd_val as *mut c_void);
    let set_cloak = |on: bool| unsafe {
        let val = BOOL::from(on);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &val as *const _ as *const c_void,
            size_of::<BOOL>() as u32,
        )
        .is_ok()
    };
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if parked {
            if !set_cloak(true) {
                return false;
            }
            if PARKED_ORIGINAL_EX_STYLE.load(Ordering::SeqCst) == 0 {
                PARKED_ORIGINAL_EX_STYLE.store(ex, Ordering::SeqCst);
            }
            // Ocultar y volver a mostrar es lo que hace que la barra de tareas quite el boton.
            let _ = ShowWindow(hwnd, SW_HIDE);
            let tool = WS_EX_TOOLWINDOW.0 as isize;
            let app = WS_EX_APPWINDOW.0 as isize;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | tool) & !app);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            let _ = ShowWindow(hwnd, SW_HIDE);
            let original = PARKED_ORIGINAL_EX_STYLE.swap(0, Ordering::SeqCst);
            if original != 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, original);
            }
            let _ = set_cloak(false);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
    true
}

fn expand_env_vars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == '%') {
                let var: String = chars[i + 1..i + 1 + rel].iter().collect();
                if let Ok(val) = std::env::var(&var) {
                    out.push_str(&val);
                    i = i + rel + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Resuelve el archivo WAV asignado al vaciado de Papelera (respeta el esquema ".None" en silencio).
pub fn recycle_sound_path() -> Option<String> {
    let scheme_vals = read_reg_values(RegHive::HKCU, r"AppEvents\Schemes");
    if let Some(scheme) = scheme_vals.iter().find(|v| v.name.is_empty()) {
        if scheme.value_str.trim().eq_ignore_ascii_case(".None") {
            return None;
        }
    }
    let recycle_vals = read_reg_values(
        RegHive::HKCU,
        r"AppEvents\Schemes\Apps\Explorer\EmptyRecycleBin\.Current",
    );
    if let Some(raw) = recycle_vals.iter().find(|v| v.name.is_empty()) {
        let expanded = expand_env_vars(raw.value_str.trim().trim_matches('"'));
        if !expanded.is_empty() && is_local_disk_path(&expanded) && Path::new(&expanded).is_file() {
            return Some(expanded);
        }
    }
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let fallback = format!(r"{windir}\Media\Windows Recycle.wav");
    if is_local_disk_path(&fallback) && Path::new(&fallback).is_file() {
        Some(fallback)
    } else {
        None
    }
}

/// Reproduce de forma asincrona y sutil el sonido nativo de Papelera si el sistema tiene audio habilitado.
pub fn play_recycle_sound() -> bool {
    let Some(path) = recycle_sound_path() else {
        return false;
    };
    let wide = to_wide_null(&path);
    unsafe {
        PlaySoundW(
            PCWSTR(wide.as_ptr()),
            None,
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        )
    }
    .as_bool()
}

unsafe extern "system" fn enum_theme_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if unsafe { IsWindowVisible(hwnd) }.as_bool() {
        apply_window_theme(hwnd.0 as isize, lparam.0 != 0);
    }
    BOOL(1)
}

/// Devuelve el area de trabajo del monitor principal `(left, top, right, bottom)` en pixeles fisicos.
pub fn primary_work_area() -> Option<(i32, i32, i32, i32)> {
    let mut rc = windows::Win32::Foundation::RECT::default();
    let ok = unsafe {
        SystemParametersInfoW(
            windows::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA,
            0,
            Some((&mut rc as *mut windows::Win32::Foundation::RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    if ok && rc.right > rc.left && rc.bottom > rc.top {
        Some((rc.left, rc.top, rc.right, rc.bottom))
    } else {
        None
    }
}

/// Origen `(x, y)` que centra un rectangulo de `size` (ancho, alto) dentro de `work`
/// `(left, top, right, bottom)`. Si no cabe, queda pegado al borde superior izquierdo.
pub fn centered_origin(work: (i32, i32, i32, i32), size: (i32, i32)) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    let x = left + ((right - left) - size.0).max(0) / 2;
    let y = top + ((bottom - top) - size.1).max(0) / 2;
    (x, y)
}

/// Centra una ventana en el area de trabajo del monitor principal (sin la barra de tareas).
/// Todo va en pixeles fisicos (rectangulo de la ventana y area de trabajo), asi que vale para
/// cualquier escala de pantalla. Devuelve `false` si Windows no dio los datos.
pub fn center_window_in_primary_work_area(hwnd_val: isize) -> bool {
    let Some(work) = primary_work_area() else {
        return false;
    };
    let hwnd = HWND(hwnd_val as *mut c_void);
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_err() {
        return false;
    }
    let (x, y) = centered_origin(work, (rc.right - rc.left, rc.bottom - rc.top));
    unsafe {
        SetWindowPos(
            hwnd,
            HWND::default(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .is_ok()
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

    /// La ventana inicial (1156x689 con marco) cabe entera sobre la barra de tareas en 1366x768.
    #[test]
    fn centered_origin_keeps_the_window_inside_the_work_area() {
        // Pantalla de 1366x768 con barra de tareas de 48 px: el pie queda en 704 (antes 767).
        assert_eq!(centered_origin((0, 0, 1366, 720), (1156, 689)), (105, 15));
        // Barra de tareas arriba o a la izquierda: se respeta el origen del area de trabajo.
        assert_eq!(centered_origin((0, 48, 1366, 768), (1156, 689)), (105, 63));
        assert_eq!(centered_origin((60, 0, 1366, 768), (1156, 689)), (135, 39));
        // Si no cabe, se pega arriba a la izquierda (nunca coordenadas negativas).
        assert_eq!(centered_origin((0, 0, 1280, 672), (1156, 689)), (62, 0));
        assert_eq!(centered_origin((0, 0, 1000, 600), (1156, 689)), (0, 0));
    }

    #[test]
    fn reads_real_memory_and_system_drive() {
        let mem = get_memory_snapshot();
        assert!(mem.total_gb > 1.0);
        assert!(mem.free_gb >= 0.0 && mem.free_gb <= mem.total_gb);
        let (free_c, total_c) = disk_usage_gb("C:\\").expect("C: disponible");
        assert!(total_c > 10.0 && free_c <= total_c);
        if let Some(snd) = recycle_sound_path() {
            assert!(is_local_disk_path(&snd));
            assert!(Path::new(&snd).is_file());
        }
    }
}
