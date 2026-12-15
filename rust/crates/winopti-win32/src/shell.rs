use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::mem::size_of;
use std::path::{Path, PathBuf};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
    SHGetFileInfoW, SetCurrentProcessExplicitAppUserModelID, ShellExecuteW, FOS_FORCEFILESYSTEM,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, DestroyIcon, GetIconInfo, LoadImageW, ASFW_ANY, HICON, ICONINFO,
    IMAGE_ICON, LR_LOADFROMFILE, SW_SHOWNORMAL,
};

use crate::fs::{is_cloud_only_file, is_local_disk_path, to_wide_null};

/// Permite que la ventana que abre Windows (Explorador, el programa del archivo, el navegador)
/// pase al frente. Sin esto, si el Explorador ya estaba abierto, su ventana nueva podia quedar
/// detras de WinOptiAI. Solo vale mientras WinOptiAI es la ventana activa (el clic de la persona).
fn allow_opened_window_to_front() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Abre el Explorador de Windows seleccionando el archivo o carpeta local indicado.
pub fn reveal_in_explorer(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if !is_local_disk_path(&raw) {
        return false;
    }
    let clean = raw.trim().replace('/', "\\");
    let args = format!("/select,\"{clean}\"");
    let args_w = to_wide_null(args);
    allow_opened_window_to_front();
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
    allow_opened_window_to_front();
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

/// Abre una URI de configuracion (`ms-settings:...`), enlace web `https://`, borrador de correo
/// (`mailto:`, informe de fallos) o herramienta local del sistema (`SystemPropertiesProtection.exe`, etc.).
pub fn open_uri_or_tool(target: &str) -> bool {
    let trimmed = target.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let allowed = lower.starts_with("ms-settings:")
        || lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with("lenovo-vantage:")
        || (!trimmed.contains('\\')
            && !trimmed.contains('/')
            && !trimmed.contains("..")
            && lower.ends_with(".exe"));
    if !allowed {
        return false;
    }
    let target_w = to_wide_null(trimmed);
    allow_opened_window_to_front();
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

/// Inicializa COM en el hilo actual mientras viva (ShellExecute con UAC desde un hilo trabajador
/// lo necesita, igual que `CoInitializeEx` en `win32_bridge.run_elevated_command` de Python).
struct ComApartment {
    need_uninit: bool,
}

impl ComApartment {
    fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // S_OK y S_FALSE se equilibran con CoUninitialize; RPC_E_CHANGED_MODE (hilo MTA) no.
        Self {
            need_uninit: hr.is_ok(),
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.need_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

/// Ejecuta una herramienta del sistema con elevacion UAC (`ShellExecuteW` verbo `"runas"`).
///
/// Devuelve `true` apenas Windows abre la herramienta (la persona acepto el UAC); NO espera su
/// resultado. Para acciones que deben confirmar exito (servicios, Registro, hibernacion...) usar
/// [`run_elevated_command_wait`].
pub fn run_elevated_command(exe: &str, args: &str) -> bool {
    let exe_t = exe.trim();
    if exe_t.is_empty() || exe_t.contains('\0') || args.contains('\0') {
        return false;
    }
    let _com = ComApartment::enter();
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

/// Resultado de una herramienta abierta con UAC y esperada hasta que termine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevatedRun {
    /// La persona rechazo el UAC o Windows no pudo abrir la herramienta.
    NotStarted,
    /// La herramienta termino con este codigo de salida (0 = correcto en sc/schtasks/reg/powercfg).
    Exited(u32),
    /// Sigue trabajando al vencer la espera: no se cierra (queda visible para la persona).
    StillRunning,
}

impl ElevatedRun {
    pub fn succeeded(self) -> bool {
        self == ElevatedRun::Exited(0)
    }
}

/// Como [`run_elevated_command`], pero espera hasta `timeout` y devuelve el codigo de salida real.
/// Nunca termina la herramienta si se vence la espera. Llamar desde un hilo trabajador: bloquea.
pub fn run_elevated_command_wait(
    exe: &str,
    args: &str,
    timeout: std::time::Duration,
) -> ElevatedRun {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };

    let exe_t = exe.trim();
    if exe_t.is_empty() || exe_t.contains('\0') || args.contains('\0') {
        return ElevatedRun::NotStarted;
    }
    let _com = ComApartment::enter();
    let exe_w = to_wide_null(exe_t);
    let args_w = to_wide_null(args.trim());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe_w.as_ptr()),
        lpParameters: if args.trim().is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(args_w.as_ptr())
        },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut info) }.is_err() || info.hProcess.is_invalid() {
        return ElevatedRun::NotStarted;
    }
    let handle = info.hProcess;
    let wait_ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    let outcome = if unsafe { WaitForSingleObject(handle, wait_ms) } == WAIT_OBJECT_0 {
        let mut code = 0u32;
        if unsafe { GetExitCodeProcess(handle, &mut code) }.is_ok() {
            ElevatedRun::Exited(code)
        } else {
            ElevatedRun::StillRunning
        }
    } else {
        ElevatedRun::StillRunning
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    outcome
}

/// Linea para `cmd.exe` que conserva las comillas de `command` tal cual: `/d /s /c "<command>"`.
/// Con `/s`, cmd quita solo la primera y la ultima comilla; sin el, una linea que empieza con
/// comillas ("C:\Program Files\...") llega rota. `/d` evita los AutoRun del Registro.
pub fn cmd_shell_line(command: &str) -> String {
    format!("/d /s /c \"{}\"", command.trim())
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

/// Fija el AppUserModelID en Windows para agrupar ventana y notificaciones bajo `TRODAI.WinOptiAI`.
pub fn set_app_user_model_id(app_id: &str) -> bool {
    let trimmed = app_id.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return false;
    }
    let wide = to_wide_null(trimmed);
    unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(wide.as_ptr())).is_ok() }
}

/// Abre de forma visible un instalador oficial verificado `.exe` en disco local (sin .cmd ocultos).
pub fn launch_installer_visible(setup_path: &Path, args: &str, work_dir: &Path) -> bool {
    let raw = setup_path.to_string_lossy();
    let lower = raw.to_ascii_lowercase();
    if !is_local_disk_path(&raw) || !lower.ends_with(".exe") || !setup_path.is_file() {
        return false;
    }
    if args.contains('\0') {
        return false;
    }
    let path_w = to_wide_null(setup_path.as_os_str());
    let args_w = to_wide_null(args.trim());
    let params = if args.trim().is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(args_w.as_ptr())
    };
    let wd_str = work_dir.to_string_lossy();
    let wd_w = to_wide_null(work_dir.as_os_str());
    let dir_ptr = if is_local_disk_path(&wd_str) && work_dir.is_dir() {
        PCWSTR(wd_w.as_ptr())
    } else {
        PCWSTR::null()
    };
    allow_opened_window_to_front();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(path_w.as_ptr()),
            params,
            dir_ptr,
            SW_SHOWNORMAL,
        )
    };
    (res.0 as usize) > 32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IconHeaderKind {
    Ico,
    Pe,
    Other,
}

/// Separa `"ruta,indice"` (p. ej. `DisplayIcon` del Registro) en `(ruta_limpia, Option<i32>)`.
pub fn split_icon_spec(raw: &str) -> (String, Option<i32>) {
    let s = raw.trim().trim_matches('"').trim();
    if let Some((left, right)) = s.rsplit_once(',') {
        let idx_s = right.trim().trim_matches('"').trim();
        if !idx_s.is_empty() {
            if let Ok(idx) = idx_s.parse::<i32>() {
                let path_part = left.trim().trim_matches('"').trim();
                return (path_part.to_string(), Some(idx));
            }
        }
    }
    (s.to_string(), None)
}

fn sniff_icon_header(path: &Path) -> IconHeaderKind {
    let Ok(mut f) = File::open(path) else {
        return IconHeaderKind::Other;
    };
    let mut hdr = [0u8; 4];
    let Ok(n) = f.read(&mut hdr) else {
        return IconHeaderKind::Other;
    };
    if n >= 4 && hdr[0] == 0 && hdr[1] == 0 && (hdr[2] == 1 || hdr[2] == 2) && hdr[3] == 0 {
        return IconHeaderKind::Ico;
    }
    if n >= 2 && hdr[0] == b'M' && hdr[1] == b'Z' {
        return IconHeaderKind::Pe;
    }
    IconHeaderKind::Other
}

fn extract_via_load_image(wide: &[u16], large: bool) -> Option<HICON> {
    let dim = if large { 32 } else { 16 };
    let handle = unsafe {
        LoadImageW(
            None,
            PCWSTR(wide.as_ptr()),
            IMAGE_ICON,
            dim,
            dim,
            LR_LOADFROMFILE,
        )
    }
    .ok()?;
    if handle.0.is_null() {
        None
    } else {
        Some(HICON(handle.0))
    }
}

fn extract_via_extract_icon_ex(wide: &[u16], index: i32, large: bool) -> Option<HICON> {
    let mut large_arr = [HICON::default(); 1];
    let mut small_arr = [HICON::default(); 1];
    let count = unsafe {
        ExtractIconExW(
            PCWSTR(wide.as_ptr()),
            index,
            if large {
                Some(large_arr.as_mut_ptr())
            } else {
                None
            },
            if large {
                None
            } else {
                Some(small_arr.as_mut_ptr())
            },
            1,
        )
    };
    if count == 0 || count == u32::MAX {
        return None;
    }
    let chosen = if large { large_arr[0] } else { small_arr[0] };
    let unused = if large { small_arr[0] } else { large_arr[0] };
    if !unused.0.is_null() && unused.0 != chosen.0 {
        unsafe {
            let _ = DestroyIcon(unused);
        }
    }
    if chosen.0.is_null() {
        None
    } else {
        Some(chosen)
    }
}

fn extract_via_shgetfileinfo(wide: &[u16], large: bool) -> Option<HICON> {
    let mut shfi = SHFILEINFOW::default();
    let flags = SHGFI_ICON
        | if large {
            SHGFI_LARGEICON
        } else {
            SHGFI_SMALLICON
        };
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut shfi),
            size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if ok == 0 || shfi.hIcon.0.is_null() {
        None
    } else {
        Some(shfi.hIcon)
    }
}

/// Extrae el icono local de un ejecutable, DLL, `.ico` o archivo sin extension (como `ProductIcon`
/// de MSI) en formato RGBA8888 (solo disco local, nunca archivos en la nube).
pub fn extract_file_icon_rgba(spec: &str, large: bool) -> Option<(Vec<u8>, u32, u32)> {
    let (clean, idx) = split_icon_spec(spec);
    if clean.is_empty() || !is_local_disk_path(&clean) {
        return None;
    }
    let clean_path = Path::new(&clean);
    if !clean_path.is_file() || is_cloud_only_file(clean_path) {
        return None;
    }
    let ext = clean_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let kind = sniff_icon_header(clean_path);
    let wide = to_wide_null(&clean);

    let hicon = if matches!(kind, IconHeaderKind::Ico) || ext == "ico" {
        extract_via_load_image(&wide, large).or_else(|| extract_via_shgetfileinfo(&wide, large))
    } else if let Some(icon_idx) = idx {
        extract_via_extract_icon_ex(&wide, icon_idx, large)
            .or_else(|| {
                if icon_idx != 0 {
                    extract_via_extract_icon_ex(&wide, 0, large)
                } else {
                    None
                }
            })
            .or_else(|| extract_via_shgetfileinfo(&wide, large))
    } else if matches!(kind, IconHeaderKind::Pe) {
        extract_via_extract_icon_ex(&wide, 0, large)
            .or_else(|| extract_via_shgetfileinfo(&wide, large))
    } else if ext.is_empty() {
        extract_via_load_image(&wide, large)
            .or_else(|| extract_via_extract_icon_ex(&wide, 0, large))
            .or_else(|| extract_via_shgetfileinfo(&wide, large))
    } else {
        extract_via_shgetfileinfo(&wide, large)
            .or_else(|| extract_via_extract_icon_ex(&wide, 0, large))
    }?;

    let rgba = hicon_to_rgba(hicon);
    unsafe {
        let _ = DestroyIcon(hicon);
    }
    rgba
}

fn hicon_to_rgba(
    hicon: windows::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<(Vec<u8>, u32, u32)> {
    let mut info = ICONINFO::default();
    if unsafe { GetIconInfo(hicon, &mut info) }.is_err() {
        return None;
    }
    let color_bmp = info.hbmColor;
    let mask_bmp = info.hbmMask;
    let res = (|| -> Option<(Vec<u8>, u32, u32)> {
        if color_bmp.0.is_null() {
            return None;
        }
        let mut bmp = BITMAP::default();
        if unsafe {
            GetObjectW(
                color_bmp,
                size_of::<BITMAP>() as i32,
                Some(&mut bmp as *mut _ as *mut c_void),
            )
        } == 0
        {
            return None;
        }
        let w = u32::try_from(bmp.bmWidth).ok()?;
        let h = u32::try_from(bmp.bmHeight.abs()).ok()?;
        if w == 0 || h == 0 || w > 256 || h > 256 {
            return None;
        }
        let hdc = unsafe { CreateCompatibleDC(None) };
        if hdc.0.is_null() {
            return None;
        }
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
        let scan = unsafe {
            GetDIBits(
                hdc,
                color_bmp,
                0,
                h,
                Some(bgra.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        let mut any_alpha = false;
        let mut rgba = vec![0u8; bgra.len()];
        for (dst, src) in rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(bgra.as_chunks::<4>().0.iter())
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
            if src[3] != 0 {
                any_alpha = true;
            }
        }
        if scan != 0 && !any_alpha && !mask_bmp.0.is_null() {
            let mut mask_info = BITMAP::default();
            let got_mask = unsafe {
                GetObjectW(
                    mask_bmp,
                    size_of::<BITMAP>() as i32,
                    Some(&mut mask_info as *mut _ as *mut c_void),
                )
            } != 0;
            if got_mask && mask_info.bmWidth == w as i32 && mask_info.bmHeight.abs() == h as i32 {
                let mut mask_bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w as i32,
                        biHeight: -(h as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut mask_bgra = vec![0u8; bgra.len()];
                let m_scan = unsafe {
                    GetDIBits(
                        hdc,
                        mask_bmp,
                        0,
                        h,
                        Some(mask_bgra.as_mut_ptr() as *mut c_void),
                        &mut mask_bmi,
                        DIB_RGB_COLORS,
                    )
                };
                if m_scan != 0 && mask_bgra.as_chunks::<4>().0.iter().any(|m| m[0] == 0) {
                    for (px, m) in rgba
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(mask_bgra.as_chunks::<4>().0.iter())
                    {
                        px[3] = if m[0] == 0 { 255 } else { 0 };
                    }
                    any_alpha = true;
                }
            }
        }
        unsafe {
            let _ = DeleteDC(hdc);
        }
        if scan == 0 {
            return None;
        }
        if !any_alpha {
            for px in rgba.as_chunks_mut::<4>().0.iter_mut() {
                if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                    px[3] = 255;
                }
            }
        }
        Some((rgba, w, h))
    })();
    unsafe {
        if !color_bmp.0.is_null() {
            let _ = DeleteObject(color_bmp);
        }
        if !mask_bmp.0.is_null() {
            let _ = DeleteObject(mask_bmp);
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_rejects_empty_or_unsafe_targets() {
        assert!(!open_uri_or_tool(""));
        assert!(!open_uri_or_tool("../bad.exe"));
        assert!(!run_elevated_command("", ""));
        assert!(!launch_installer_visible(
            Path::new(r"\\servidor\compartido\setup.exe"),
            "",
            Path::new(r"C:\Temp"),
        ));
        assert!(!launch_installer_visible(
            Path::new(r"C:\Windows\System32\notepad.txt"),
            "",
            Path::new(r"C:\Windows\System32"),
        ));
        assert!(extract_file_icon_rgba(r"\\servidor\compartido\app.exe", false).is_none());
        assert!(extract_file_icon_rgba(r"C:\no_existe_winopti_123.exe", false).is_none());
        let np = extract_file_icon_rgba(r"C:\Windows\notepad.exe", false);
        assert!(np.is_some());
        let (px, w, h) = np.unwrap();
        assert_eq!(px.len(), (w as usize) * (h as usize) * 4);
    }

    #[test]
    fn splits_icon_specs_and_extracts_extensionless_ico_file() {
        assert_eq!(
            split_icon_spec(r#""C:\Program Files\OneDrive\OneDriveSetup.exe",-101"#),
            (
                r"C:\Program Files\OneDrive\OneDriveSetup.exe".to_string(),
                Some(-101)
            )
        );
        assert_eq!(
            split_icon_spec(r"C:\Windows\System32\shell32.dll,3"),
            (r"C:\Windows\System32\shell32.dll".to_string(), Some(3))
        );
        assert_eq!(
            split_icon_spec(r"C:\Temp\app,icon.ico"),
            (r"C:\Temp\app,icon.ico".to_string(), None)
        );

        // ICO 1x1x32bpp sin extension (similar a ProductIcon de MSI como NodeIcon).
        let dir = tempfile::tempdir().unwrap();
        let ico_path = dir.path().join("NodeIcon");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0, 0, 1, 0, 1, 0]); // ICONDIR
        bytes.extend_from_slice(&[1, 1, 0, 0, 1, 0, 32, 0]); // 1x1, 32bpp
        let bmp_size: u32 = 40 + 4 + 4;
        bytes.extend_from_slice(&bmp_size.to_le_bytes());
        bytes.extend_from_slice(&22u32.to_le_bytes()); // offset
        bytes.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER size
        bytes.extend_from_slice(&1i32.to_le_bytes()); // width
        bytes.extend_from_slice(&2i32.to_le_bytes()); // height * 2
        bytes.extend_from_slice(&1u16.to_le_bytes()); // planes
        bytes.extend_from_slice(&32u16.to_le_bytes()); // bpp
        bytes.extend_from_slice(&[0u8; 24]); // rest of BITMAPINFOHEADER
        bytes.extend_from_slice(&[0x11, 0x22, 0x33, 0xFF]); // BGRA pixel
        bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // AND mask
        std::fs::write(&ico_path, bytes).unwrap();

        let extracted = extract_file_icon_rgba(&ico_path.to_string_lossy(), false);
        assert!(extracted.is_some());
        let (px, w, h) = extracted.unwrap();
        assert_eq!(px.len(), (w as usize) * (h as usize) * 4);
        assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    }
}
