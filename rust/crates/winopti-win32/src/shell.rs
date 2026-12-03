use std::path::{Path, PathBuf};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, ShellExecuteW,
    FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::fs::{is_local_disk_path, to_wide_null};

/// Abre el Explorador de Windows seleccionando el archivo o carpeta local indicado.
pub fn reveal_in_explorer(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if !is_local_disk_path(&raw) {
        return false;
    }
    let clean = raw.trim().replace('/', "\\");
    let args = format!("/select,\"{clean}\"");
    let args_w = to_wide_null(args);
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("explorer.exe"),
            PCWSTR(args_w.as_ptr()),
            None,
            SW_SHOWNORMAL,
        )
    };
    (res.0 as usize) > 32
}

/// Abre un archivo local con su aplicacion predeterminada en Windows (ej. PDF, video, imagen).
pub fn open_with_default_app(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if !is_local_disk_path(&raw) || !path.exists() {
        return false;
    }
    let path_w = to_wide_null(path.as_os_str());
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(path_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    (res.0 as usize) > 32
}

/// Abre una URI de configuracion (`ms-settings:...`), enlace web `https://` o herramienta local del sistema (`SystemPropertiesProtection.exe`, etc.).
pub fn open_uri_or_tool(target: &str) -> bool {
    let trimmed = target.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let allowed = lower.starts_with("ms-settings:")
        || lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("lenovo-vantage:")
        || (!trimmed.contains('\\')
            && !trimmed.contains('/')
            && !trimmed.contains("..")
            && lower.ends_with(".exe"));
    if !allowed {
        return false;
    }
    let target_w = to_wide_null(trimmed);
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(target_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    (res.0 as usize) > 32
}

/// Ejecuta una herramienta del sistema con elevacion UAC (`ShellExecuteW` verbo `"runas"`).
pub fn run_elevated_command(exe: &str, args: &str) -> bool {
    let exe_t = exe.trim();
    if exe_t.is_empty() || exe_t.contains('\0') || args.contains('\0') {
        return false;
    }
    let exe_w = to_wide_null(exe_t);
    let args_w = to_wide_null(args.trim());
    let params = if args.trim().is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(args_w.as_ptr())
    };
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe_w.as_ptr()),
            params,
            None,
            SW_SHOWNORMAL,
        )
    };
    (res.0 as usize) > 32
}

/// Abre el selector nativo de carpetas de Windows (`IFileOpenDialog`).
pub fn pick_folder_dialog(title: &str, initial_dir: Option<&Path>) -> Option<PathBuf> {
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let need_uninit = if hr.is_ok() {
        true
    } else if hr == RPC_E_CHANGED_MODE {
        false
    } else {
        return None;
    };

    let selected = (|| -> Option<PathBuf> {
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL) }.ok()?;
        let opts = unsafe { dialog.GetOptions() }.ok()?;
        unsafe {
            dialog
                .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
                .ok()?;
            let title_w = to_wide_null(title);
            let _ = dialog.SetTitle(PCWSTR(title_w.as_ptr()));
            if let Some(dir) = initial_dir.filter(|d| d.exists()) {
                let dir_w = to_wide_null(dir.as_os_str());
                if let Ok(item) =
                    SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(dir_w.as_ptr()), None)
                {
                    let _ = dialog.SetFolder(&item);
                }
            }
            if dialog.Show(None).is_err() {
                return None;
            }
            let result = dialog.GetResult().ok()?;
            let pwstr = result.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let chosen = pwstr.to_string().ok();
            CoTaskMemFree(Some(pwstr.0 as *const _));
            chosen.map(PathBuf::from)
        }
    })();

    if need_uninit {
        unsafe {
            CoUninitialize();
        }
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_rejects_empty_or_unsafe_targets() {
        assert!(!open_uri_or_tool(""));
        assert!(!open_uri_or_tool("../bad.exe"));
        assert!(!run_elevated_command("", ""));
    }
}
