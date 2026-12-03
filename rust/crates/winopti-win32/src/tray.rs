//! Bandeja del sistema nativa Win32 (`Shell_NotifyIconW`) sin dependencias externas.

use std::cell::RefCell;
use std::mem::size_of;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PostMessageW, PostQuitMessage,
    SetForegroundWindow, SetWindowLongPtrW, TrackPopupMenu, TranslateMessage, CW_USEDEFAULT,
    GWLP_WNDPROC, HWND_MESSAGE, IDI_APPLICATION, MF_SEPARATOR, MF_STRING, MSG, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
};

use crate::fs::to_wide_null;

const WM_TRAYICON: u32 = WM_APP + 1;
const ID_TRAY_SHOW: usize = 1001;
const ID_TRAY_FOCUS: usize = 1002;
const ID_TRAY_UPDATES: usize = 1003;
const ID_TRAY_QUIT: usize = 1004;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    ToggleFocus,
    CheckUpdates,
    Quit,
}

thread_local! {
    static TRAY_TX: RefCell<Option<Sender<TrayCommand>>> = const { RefCell::new(None) };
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
    TRAY_TX.with(|slot| {
        if let Some(ref tx) = *slot.borrow() {
            let _ = tx.send(cmd);
        }
    });
}

fn base_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAYICON => {
            let ev = lparam.0 as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                emit_cmd(TrayCommand::Show);
            } else if ev == WM_RBUTTONUP {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                if let Ok(hmenu) = CreatePopupMenu() {
                    let s_open = to_wide_null("Abrir WinOptiAI");
                    let s_focus = to_wide_null("Modo Enfoque");
                    let s_upd = to_wide_null("Buscar actualizaciones");
                    let s_quit = to_wide_null("Salir de WinOptiAI");
                    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_SHOW, PCWSTR(s_open.as_ptr()));
                    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_FOCUS, PCWSTR(s_focus.as_ptr()));
                    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_UPDATES, PCWSTR(s_upd.as_ptr()));
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
                    let _ = AppendMenuW(hmenu, MF_STRING, ID_TRAY_QUIT, PCWSTR(s_quit.as_ptr()));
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
                    let _ = DestroyMenu(hmenu);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd_id = wparam.0 & 0xFFFF;
            match cmd_id {
                ID_TRAY_SHOW => emit_cmd(TrayCommand::Show),
                ID_TRAY_FOCUS => emit_cmd(TrayCommand::ToggleFocus),
                ID_TRAY_UPDATES => emit_cmd(TrayCommand::CheckUpdates),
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

pub struct SystemTrayHandle {
    hwnd_raw: isize,
    join: Option<JoinHandle<()>>,
}

impl SystemTrayHandle {
    pub fn start(tooltip: &str) -> Option<(Self, Receiver<TrayCommand>)> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Option<isize>>(1);
        let tip_owned = tooltip.to_string();

        let join = thread::spawn(move || {
            TRAY_TX.with(|slot| *slot.borrow_mut() = Some(cmd_tx));
            let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
            let win_w = to_wide_null("WinOptiAI Tray");
            let hwnd = match unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    PCWSTR(win_w.as_ptr()),
                    WINDOW_STYLE(0),
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    0,
                    0,
                    HWND_MESSAGE,
                    None,
                    hinst,
                    None,
                )
            } {
                Ok(h) if !h.0.is_null() => h,
                _ => {
                    let _ = ready_tx.send(None);
                    TRAY_TX.with(|slot| *slot.borrow_mut() = None);
                    return;
                }
            };
            let proc_fn: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
                tray_wnd_proc;
            unsafe {
                let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc_fn as usize as isize);
            }

            let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
            let mut nid = base_nid(hwnd);
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_TRAYICON;
            nid.hIcon = icon;
            write_wide_fixed(&mut nid.szTip, &tip_owned);
            let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool();
            if !added {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                let _ = ready_tx.send(None);
                TRAY_TX.with(|slot| *slot.borrow_mut() = None);
                return;
            }
            let _ = ready_tx.send(Some(hwnd.0 as isize));

            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            TRAY_TX.with(|slot| *slot.borrow_mut() = None);
        });

        match ready_rx.recv().ok().flatten() {
            Some(hwnd_raw) => Some((
                Self {
                    hwnd_raw,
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

    pub fn set_tooltip(&self, tooltip: &str) {
        if self.hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(self.hwnd_raw as *mut core::ffi::c_void);
        let mut nid = base_nid(hwnd);
        nid.uFlags = NIF_TIP;
        write_wide_fixed(&mut nid.szTip, tooltip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_balloon(&self, title: &str, body: &str) {
        if self.hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(self.hwnd_raw as *mut core::ffi::c_void);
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
            let hwnd = HWND(self.hwnd_raw as *mut core::ffi::c_void);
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
}
