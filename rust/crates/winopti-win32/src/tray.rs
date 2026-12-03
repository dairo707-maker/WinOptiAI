//! Bandeja del sistema nativa Win32 (`Shell_NotifyIconW`) con ventana propia, icono real y menu TRODAI.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    KillTimer, LoadIconW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, TrackPopupMenu, TranslateMessage, HICON,
    ICONINFO, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::fs::to_wide_null;

const TRAY_WND_CLASS: PCWSTR = w!("TRODAI_WinOptiAI_TrayWnd");
const WM_TRAYICON: u32 = WM_APP + 1;
const WM_APP_RESTORE_EXISTING: u32 = WM_APP + 2;

const ID_TRAY_STATUS: usize = 1000;
const ID_TRAY_SHOW: usize = 1001;
const ID_TRAY_UPDATE: usize = 1002;
const ID_TRAY_BOOST: usize = 1003;
const ID_TRAY_FOCUS: usize = 1004;
const ID_TRAY_COOL: usize = 1005;
const ID_TRAY_THERMAL_COOL: usize = 1006;
const ID_TRAY_THERMAL_BALANCED: usize = 1007;
const ID_TRAY_THERMAL_AI: usize = 1008;
const ID_TRAY_SRE: usize = 1009;
const ID_TRAY_THEME: usize = 1010;
const ID_TRAY_CHECK_UPDATES: usize = 1011;
const ID_TRAY_QUIT: usize = 1012;
const ID_TRAY_HUD: usize = 1013;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    AiBoost,
    ToggleFocus,
    ToggleCool,
    SetThermal(String),
    ToggleHud,
    ToggleSre,
    ToggleTheme,
    CheckUpdates,
    Quit,
}

#[derive(Debug, Clone)]
pub struct TrayMenuState {
    pub status_text: String,
    pub focus_active: bool,
    pub cool_active: bool,
    pub thermal_profile: String,
    pub hud_visible: bool,
    pub sre_enabled: bool,
    pub is_light_theme: bool,
    pub available_update: String,
}

impl Default for TrayMenuState {
    fn default() -> Self {
        Self {
            status_text: String::new(),
            focus_active: false,
            cool_active: false,
            thermal_profile: "balanced".to_string(),
            hud_visible: false,
            sre_enabled: true,
            is_light_theme: false,
            available_update: String::new(),
        }
    }
}

type WakeCallback = Arc<dyn Fn(&TrayCommand) + Send + Sync>;

struct TrayThreadCtx {
    tx: Sender<TrayCommand>,
    state: Arc<Mutex<TrayMenuState>>,
    wake: Arc<Mutex<Option<WakeCallback>>>,
    taskbar_created_msg: u32,
    hicon_raw: isize,
    tooltip: String,
    icon_added: bool,
    retry_left: u8,
}

thread_local! {
    static TRAY_CTX: RefCell<Option<TrayThreadCtx>> = const { RefCell::new(None) };
}

pub fn write_wide_fixed<const N: usize>(buf: &mut [u16; N], text: &str) {
    buf.fill(0);
    if N <= 1 {
        return;
    }
    for (dst, unit) in buf[..N - 1].iter_mut().zip(text.encode_utf16()) {
        *dst = unit;
    }
}

fn emit_cmd(cmd: TrayCommand) {
    let wake_cb = TRAY_CTX.with(|slot| {
        if let Some(ref ctx) = *slot.borrow() {
            let _ = ctx.tx.send(cmd.clone());
            ctx.wake.lock().ok().and_then(|g| g.clone())
        } else {
            None
        }
    });
    if let Some(cb) = wake_cb {
        cb(&cmd);
    }
}

fn base_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

/// Convierte pixeles RGBA8888 (top-down) en un `HICON` nativo con canal alfa para la bandeja.
pub fn create_hicon_from_rgba(rgba: &[u8], width: u32, height: u32) -> Option<HICON> {
    if width == 0 || height == 0 {
        return None;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if rgba.len() < expected {
        return None;
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let color_bmp: HBITMAP =
        unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }.ok()?;
    if color_bmp.0.is_null() || bits_ptr.is_null() {
        if !color_bmp.0.is_null() {
            unsafe {
                let _ = DeleteObject(color_bmp);
            }
        }
        return None;
    }

    let pixel_count = (width as usize) * (height as usize);
    let dst = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u8, pixel_count * 4) };
    for i in 0..pixel_count {
        let s = i * 4;
        dst[s] = rgba[s + 2]; // B
        dst[s + 1] = rgba[s + 1]; // G
        dst[s + 2] = rgba[s]; // R
        dst[s + 3] = rgba[s + 3]; // A
    }

    let mask_stride = (width as usize).div_ceil(16) * 2;
    let mask_bytes = vec![0u8; mask_stride * (height as usize)];
    let mask_bmp = unsafe {
        CreateBitmap(
            width as i32,
            height as i32,
            1,
            1,
            Some(mask_bytes.as_ptr() as *const c_void),
        )
    };
    let icon_info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    };
    let hicon = unsafe { CreateIconIndirect(&icon_info) }.ok();
    unsafe {
        let _ = DeleteObject(color_bmp);
        if !mask_bmp.0.is_null() {
            let _ = DeleteObject(mask_bmp);
        }
    }
    hicon.filter(|h| !h.0.is_null())
}

fn thermal_short_label(key: &str) -> &'static str {
    match key {
        "cool" => "Frio",
        "ai_local" => "IA Maxima",
        _ => "Equilibrado",
    }
}

fn append_menu_line(
    hmenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
    id: usize,
    text: &str,
) {
    let w = to_wide_null(text);
    unsafe {
        let _ = AppendMenuW(hmenu, flags, id, PCWSTR(w.as_ptr()));
    }
}

fn add_tray_icon(hwnd: HWND, hicon: HICON, tooltip: &str) -> bool {
    let mut nid = base_nid(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = hicon;
    write_wide_fixed(&mut nid.szTip, tooltip);
    if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool() {
        return true;
    }
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool()
}

fn show_context_menu(hwnd: HWND) {
    let state = TRAY_CTX.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|ctx| ctx.state.lock().ok().map(|g| g.clone()))
    });
    let st = state.unwrap_or_default();

    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };

    let status_lbl = if st.status_text.trim().is_empty() {
        "Estado: En reposo".to_string()
    } else {
        format!("En curso: {}", st.status_text.trim())
    };
    append_menu_line(hmenu, MF_STRING | MF_GRAYED, ID_TRAY_STATUS, &status_lbl);
    unsafe {
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    }

    append_menu_line(hmenu, MF_STRING, ID_TRAY_SHOW, "Abrir WinOptiAI");
    if !st.available_update.trim().is_empty() {
        append_menu_line(
            hmenu,
            MF_STRING,
            ID_TRAY_UPDATE,
            &format!("Actualizar a {} disponible", st.available_update.trim()),
        );
    }
    append_menu_line(
        hmenu,
        MF_STRING,
        ID_TRAY_BOOST,
        "Ejecutar AI Boost (RAM + EcoQoS)",
    );
    append_menu_line(
        hmenu,
        MF_STRING
            | if st.focus_active {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
        ID_TRAY_FOCUS,
        "Modo Enfoque (EcoQoS + E/S)",
    );
    append_menu_line(
        hmenu,
        MF_STRING
            | if st.cool_active {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
        ID_TRAY_COOL,
        "Enfriar en un clic (Frio + EcoQoS)",
    );
    unsafe {
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    }

    if let Ok(sub) = unsafe { CreatePopupMenu() } {
        for (id, key, label) in [
            (ID_TRAY_THERMAL_COOL, "cool", "Frio / Silencioso"),
            (
                ID_TRAY_THERMAL_BALANCED,
                "balanced",
                "Equilibrado Inteligente",
            ),
            (ID_TRAY_THERMAL_AI, "ai_local", "IA Local Maxima"),
        ] {
            let chk = if st.thermal_profile == key {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            append_menu_line(sub, MF_STRING | chk, id, label);
        }
        let sub_title = format!(
            "Perfil Termico: {}",
            thermal_short_label(&st.thermal_profile)
        );
        let sub_w = to_wide_null(&sub_title);
        unsafe {
            let _ = AppendMenuW(hmenu, MF_POPUP, sub.0 as usize, PCWSTR(sub_w.as_ptr()));
        }
    }

    append_menu_line(
        hmenu,
        MF_STRING
            | if st.hud_visible {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
        ID_TRAY_HUD,
        "Widget Flotante (HUD)",
    );
    append_menu_line(
        hmenu,
        MF_STRING
            | if st.sre_enabled {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
        ID_TRAY_SRE,
        "Guardia SRE Automatico",
    );
    append_menu_line(
        hmenu,
        MF_STRING
            | if st.is_light_theme {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
        ID_TRAY_THEME,
        "Tema Claro (Crisp White)",
    );
    append_menu_line(
        hmenu,
        MF_STRING,
        ID_TRAY_CHECK_UPDATES,
        "Buscar actualizaciones",
    );
    unsafe {
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    }
    append_menu_line(hmenu, MF_STRING, ID_TRAY_QUIT, "Salir de WinOptiAI");

    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            hmenu,
            TPM_BOTTOMALIGN | TPM_LEFTALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(hmenu);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_msg = TRAY_CTX.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|c| c.taskbar_created_msg)
            .unwrap_or(0)
    });
    if taskbar_msg != 0 && msg == taskbar_msg {
        TRAY_CTX.with(|slot| {
            if let Some(ref mut c) = *slot.borrow_mut() {
                if c.hicon_raw != 0 {
                    c.icon_added =
                        add_tray_icon(hwnd, HICON(c.hicon_raw as *mut c_void), &c.tooltip);
                }
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_TIMER => {
            TRAY_CTX.with(|slot| {
                if let Some(ref mut c) = *slot.borrow_mut() {
                    if !c.icon_added && c.retry_left > 0 && c.hicon_raw != 0 {
                        c.retry_left -= 1;
                        c.icon_added =
                            add_tray_icon(hwnd, HICON(c.hicon_raw as *mut c_void), &c.tooltip);
                    }
                    if c.icon_added || c.retry_left == 0 {
                        let _ = KillTimer(hwnd, 1);
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_RESTORE_EXISTING => {
            emit_cmd(TrayCommand::Show);
            LRESULT(0)
        }
        WM_TRAYICON => {
            let ev = (lparam.0 as u32) & 0xFFFF;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                emit_cmd(TrayCommand::Show);
            } else if ev == WM_RBUTTONUP {
                show_context_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd_id = wparam.0 & 0xFFFF;
            match cmd_id {
                ID_TRAY_SHOW => emit_cmd(TrayCommand::Show),
                ID_TRAY_UPDATE | ID_TRAY_CHECK_UPDATES => emit_cmd(TrayCommand::CheckUpdates),
                ID_TRAY_BOOST => emit_cmd(TrayCommand::AiBoost),
                ID_TRAY_FOCUS => emit_cmd(TrayCommand::ToggleFocus),
                ID_TRAY_COOL => emit_cmd(TrayCommand::ToggleCool),
                ID_TRAY_THERMAL_COOL => emit_cmd(TrayCommand::SetThermal("cool".to_string())),
                ID_TRAY_THERMAL_BALANCED => {
                    emit_cmd(TrayCommand::SetThermal("balanced".to_string()))
                }
                ID_TRAY_THERMAL_AI => emit_cmd(TrayCommand::SetThermal("ai_local".to_string())),
                ID_TRAY_HUD => emit_cmd(TrayCommand::ToggleHud),
                ID_TRAY_SRE => emit_cmd(TrayCommand::ToggleSre),
                ID_TRAY_THEME => emit_cmd(TrayCommand::ToggleTheme),
                ID_TRAY_QUIT => emit_cmd(TrayCommand::Quit),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let nid = base_nid(hwnd);
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Pide a la instancia activa de WinOptiAI restaurar su ventana al frente.
pub fn notify_existing_instance() -> bool {
    if let Ok(hwnd) = unsafe { FindWindowW(TRAY_WND_CLASS, PCWSTR::null()) } {
        if !hwnd.0.is_null() {
            return unsafe { PostMessageW(hwnd, WM_APP_RESTORE_EXISTING, WPARAM(0), LPARAM(0)) }
                .is_ok();
        }
    }
    false
}

pub struct SystemTrayHandle {
    hwnd_raw: isize,
    state: Arc<Mutex<TrayMenuState>>,
    wake: Arc<Mutex<Option<WakeCallback>>>,
    join: Option<JoinHandle<()>>,
}

impl SystemTrayHandle {
    pub fn start(
        tooltip: &str,
        icon_rgba: Option<(&[u8], u32, u32)>,
    ) -> Option<(Self, Receiver<TrayCommand>)> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Option<isize>>(1);
        let tip_owned = tooltip.to_string();
        let icon_owned = icon_rgba.map(|(px, w, h)| (px.to_vec(), w, h));
        let state = Arc::new(Mutex::new(TrayMenuState::default()));
        let state_bg = Arc::clone(&state);
        let wake: Arc<Mutex<Option<WakeCallback>>> = Arc::new(Mutex::new(None));
        let wake_bg = Arc::clone(&wake);

        let join = thread::spawn(move || {
            let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: TRAY_WND_CLASS,
                ..Default::default()
            };
            unsafe {
                let _ = RegisterClassW(&wc);
            }

            let win_w = to_wide_null("WinOptiAI Tray");
            let hwnd = match unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    TRAY_WND_CLASS,
                    PCWSTR(win_w.as_ptr()),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    hinst,
                    None,
                )
            } {
                Ok(h) if !h.0.is_null() => h,
                _ => {
                    let _ = ready_tx.send(None);
                    return;
                }
            };

            let mut owned_custom_icon = false;
            #[allow(clippy::manual_dangling_ptr)]
            let res_id = PCWSTR(1 as *const u16);
            let res_icon =
                unsafe { LoadImageW(hinst, res_id, IMAGE_ICON, 32, 32, LR_DEFAULTCOLOR) };
            let icon = if let Ok(h) = res_icon {
                owned_custom_icon = true;
                HICON(h.0)
            } else if let Some((px, w, h)) = icon_owned {
                if let Some(hicon) = create_hicon_from_rgba(&px, w, h) {
                    owned_custom_icon = true;
                    hicon
                } else {
                    unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default()
                }
            } else {
                unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default()
            };

            let added = add_tray_icon(hwnd, icon, &tip_owned);
            if !added {
                unsafe {
                    let _ = SetTimer(hwnd, 1, 2500, None);
                }
            }
            let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
            TRAY_CTX.with(|slot| {
                *slot.borrow_mut() = Some(TrayThreadCtx {
                    tx: cmd_tx,
                    state: state_bg,
                    wake: wake_bg,
                    taskbar_created_msg,
                    hicon_raw: icon.0 as isize,
                    tooltip: tip_owned,
                    icon_added: added,
                    retry_left: if added { 0 } else { 6 },
                });
            });
            let _ = ready_tx.send(Some(hwnd.0 as isize));

            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if owned_custom_icon && !icon.0.is_null() {
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
            TRAY_CTX.with(|slot| *slot.borrow_mut() = None);
        });

        match ready_rx.recv().ok().flatten() {
            Some(hwnd_raw) => Some((
                Self {
                    hwnd_raw,
                    state,
                    wake,
                    join: Some(join),
                },
                cmd_rx,
            )),
            None => {
                let _ = join.join();
                None
            }
        }
    }

    pub fn set_wake_callback(&self, cb: impl Fn(&TrayCommand) + Send + Sync + 'static) {
        if let Ok(mut g) = self.wake.lock() {
            *g = Some(Arc::new(cb));
        }
    }

    pub fn remove_icon_now(&self) {
        if self.hwnd_raw != 0 {
            let hwnd = HWND(self.hwnd_raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn sync_state(&self, next: TrayMenuState) {
        if let Ok(mut g) = self.state.lock() {
            *g = next;
        }
    }

    pub fn set_tooltip(&self, tooltip: &str) {
        if self.hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        let mut nid = base_nid(hwnd);
        nid.uFlags = NIF_TIP | NIF_SHOWTIP;
        write_wide_fixed(&mut nid.szTip, tooltip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_balloon(&self, title: &str, body: &str) {
        if self.hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        let mut nid = base_nid(hwnd);
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;
        write_wide_fixed(&mut nid.szInfoTitle, title);
        write_wide_fixed(&mut nid.szInfo, body);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

impl Drop for SystemTrayHandle {
    fn drop(&mut self) {
        if self.hwnd_raw != 0 {
            let hwnd = HWND(self.hwnd_raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_wide_fixed_null_terminates_and_truncates() {
        let mut buf = [0xFFFFu16; 8];
        write_wide_fixed(&mut buf, "WinOptiAI-LongTitle");
        assert_eq!(buf[7], 0);
        let len = buf.iter().position(|&c| c == 0).unwrap();
        assert_eq!(len, 7);
    }

    #[test]
    fn create_hicon_from_rgba_builds_and_destroys_icon() {
        let pixels = vec![0xFFu8; 16 * 16 * 4];
        let hicon = create_hicon_from_rgba(&pixels, 16, 16).expect("HICON 16x16");
        assert!(!hicon.0.is_null());
        unsafe {
            let _ = DestroyIcon(hicon);
        }
        assert!(create_hicon_from_rgba(&[0u8; 4], 16, 16).is_none());
    }
}
