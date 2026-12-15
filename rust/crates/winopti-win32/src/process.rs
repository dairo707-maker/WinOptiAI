use core::ffi::c_void;
use std::collections::HashSet;
use std::mem::{size_of, transmute};

use windows::core::{s, w};
use windows::Win32::Foundation::{CloseHandle, GetLastError, BOOL, HWND, LPARAM, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessInformation, OpenProcess, OpenProcessToken,
    ProcessPowerThrottling, SetPriorityClass, SetProcessInformation, TerminateProcess,
    WaitForSingleObject, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    PROCESS_VM_READ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsHungAppWindow, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

use crate::system::is_user_admin;

const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
const MEMORY_PURGE_STANDBY_LIST: i32 = 4;

/// Devuelve el PID de la ventana activa en primer plano.
pub fn get_foreground_pid() -> Option<u32> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    (pid > 4).then_some(pid)
}

unsafe extern "system" fn enum_visible_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if (ex & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }
    if unsafe { GetWindowTextLengthW(hwnd) } <= 0 {
        return BOOL(1);
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid > 4 {
        let set = unsafe { &mut *(lparam.0 as *mut HashSet<u32>) };
        set.insert(pid);
    }
    BOOL(1)
}

/// Enumera los PIDs que tienen al menos una ventana visible con titulo en el escritorio.
pub fn visible_window_pids() -> HashSet<u32> {
    let mut pids = HashSet::new();
    let ptr = (&mut pids as *mut HashSet<u32>) as isize;
    unsafe {
        let _ = EnumWindows(Some(enum_visible_cb), LPARAM(ptr));
    }
    pids
}

unsafe extern "system" fn enum_hung_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // Solo ventanas visibles: una ventana oculta que no responde no le importa a nadie.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || !unsafe { IsHungAppWindow(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid > 4 {
        let set = unsafe { &mut *(lparam.0 as *mut HashSet<u32>) };
        set.insert(pid);
    }
    BOOL(1)
}

/// Enumera los PIDs con alguna ventana visible que Windows marca como no respondiendo
/// (`IsHungAppWindow`). Es la senal del caso real de Configuracion colgada.
pub fn hung_window_pids() -> HashSet<u32> {
    let mut pids = HashSet::new();
    let ptr = (&mut pids as *mut HashSet<u32>) as isize;
    unsafe {
        let _ = EnumWindows(Some(enum_hung_cb), LPARAM(ptr));
    }
    pids
}

/// Consulta si el PID ya esta en EcoQoS (Modo Eficiencia) leido de Windows, no de memoria local.
/// Sirve para no volver a aplicar el modo eficiencia sobre procesos que ya lo tienen.
pub fn is_process_ecoqos(pid: u32) -> bool {
    if pid <= 4 {
        return false;
    }
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: 0,
        StateMask: 0,
    };
    let ok = unsafe {
        GetProcessInformation(
            handle,
            ProcessPowerThrottling,
            &mut state as *mut _ as *mut c_void,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok && (state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED) != 0
}

/// Activa o desactiva EcoQoS (Modo Eficiencia) de Windows 11 sobre un PID especifico.
pub fn set_process_ecoqos(pid: u32, enable: bool) -> bool {
    if pid <= 4 {
        return false;
    }
    let Ok(handle) = (unsafe {
        OpenProcess(
            PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }) else {
        return false;
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if enable {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    let ok_throttle = unsafe {
        SetProcessInformation(
            handle,
            ProcessPowerThrottling,
            &state as *const _ as *const c_void,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .is_ok();
    let target_prio = if enable {
        BELOW_NORMAL_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    let ok_prio = unsafe { SetPriorityClass(handle, target_prio) }.is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok_throttle || ok_prio
}

/// Compacta paginas inactivas de memoria Working Set via `EmptyWorkingSet`.
pub fn trim_process_working_set(pid: u32) -> bool {
    if pid <= 4 {
        return false;
    }
    let Ok(handle) = (unsafe {
        OpenProcess(
            PROCESS_SET_QUOTA | PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
            false,
            pid,
        )
    }) else {
        return false;
    };
    let ok = unsafe { EmptyWorkingSet(handle) }.is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok
}

/// Evita suspension por inactividad durante Modo Enfoque sin impedir apagar pantalla.
pub fn set_focus_keep_awake(active: bool) -> bool {
    let flags = if active {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    unsafe { SetThreadExecutionState(flags) }.0 != 0
}

/// Termina un proceso confirmado y espera hasta `wait_ms` milisegundos.
pub fn terminate_process_pid(pid: u32, wait_ms: u32) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return false;
    }
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) })
    else {
        return false;
    };
    let ok = unsafe { TerminateProcess(handle, 1) }.is_ok();
    if ok && wait_ms > 0 {
        unsafe {
            let _ = WaitForSingleObject(handle, wait_ms);
        }
    }
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok
}

fn enable_token_privilege(priv_name: windows::core::PCWSTR) -> bool {
    let mut token = windows::Win32::Foundation::HANDLE::default();
    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
    }
    .is_err()
    {
        return false;
    }
    let mut luid = LUID::default();
    let ok_lookup = unsafe { LookupPrivilegeValueW(None, priv_name, &mut luid) }.is_ok();
    let mut ok = false;
    if ok_lookup {
        let mut tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            ..Default::default()
        };
        tp.Privileges[0].Luid = luid;
        tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        let adj = unsafe { AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None) };
        ok = adj.is_ok() && unsafe { GetLastError() }.is_ok();
    }
    unsafe {
        let _ = CloseHandle(token);
    }
    ok
}

/// Purga la lista Standby RAM directamente via `ntdll!NtSetSystemInformation` (requiere Admin).
pub fn purge_standby_memory_list() -> (bool, String) {
    if !is_user_admin() {
        return (
            false,
            "Purgar la memoria Standby requiere ejecutar WinOptiAI como administrador.".to_string(),
        );
    }
    if !enable_token_privilege(w!("SeProfileSingleProcessPrivilege")) {
        return (
            false,
            "No se pudo habilitar SeProfileSingleProcessPrivilege.".to_string(),
        );
    }
    let Ok(ntdll) = (unsafe { GetModuleHandleW(w!("ntdll.dll")) }) else {
        return (false, "No se encontró ntdll.dll.".to_string());
    };
    let Some(proc_addr) = (unsafe { GetProcAddress(ntdll, s!("NtSetSystemInformation")) }) else {
        return (
            false,
            "NtSetSystemInformation no disponible en ntdll.dll.".to_string(),
        );
    };
    type NtSetSystemInformationFn = unsafe extern "system" fn(i32, *const c_void, u32) -> i32;
    let nt_set: NtSetSystemInformationFn = unsafe { transmute(proc_addr) };
    let cmd: i32 = MEMORY_PURGE_STANDBY_LIST;
    let st = unsafe {
        nt_set(
            SYSTEM_MEMORY_LIST_INFORMATION,
            &cmd as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        )
    };
    if st == 0 {
        (
            true,
            "Lista Standby de Windows depurada (cache RAM liberada sin cerrar apps).".to_string(),
        )
    } else {
        (
            false,
            format!("NtSetSystemInformation devolvió 0x{:08X}.", st as u32),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerates_visible_windows_and_focus_keep_awake_cleanly() {
        let _vis = visible_window_pids();
        let _hung = hung_window_pids();
        let _fg = get_foreground_pid();
        assert!(set_focus_keep_awake(false));
        // Un PID propio vivo responde la consulta sin panic; los invalidos devuelven false.
        assert!(!is_process_ecoqos(0));
        let _self_state = is_process_ecoqos(std::process::id());
    }
}
