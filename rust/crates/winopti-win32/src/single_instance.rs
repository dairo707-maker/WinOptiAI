use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE,
};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA1_ALG_HANDLE};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND,
};

use crate::fs::to_wide_null;

/// `true` si algun proceso ya creo el mutex `mutex_name`, aunque sea una copia elevada
/// (en ese caso Windows niega el acceso, pero el mutex existe). Solo consulta: no lo toma.
pub fn named_mutex_exists(mutex_name: &str) -> bool {
    let wide = to_wide_null(mutex_name);
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(wide.as_ptr())) } {
        Ok(handle) => {
            unsafe {
                let _ = CloseHandle(handle);
            }
            true
        }
        Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
    }
}

/// Mutex de instancia unica de la version Python (v0.6.x, `core/single_instance.instance_key`):
/// `Local\WinOptiAI-<sha1("WinOptiAI|usuario")[:12]>`.
pub fn legacy_python_mutex_name_for(user: &str) -> Option<String> {
    let mut digest = [0u8; 20];
    let input = format!("WinOptiAI|{user}");
    let status = unsafe { BCryptHash(BCRYPT_SHA1_ALG_HANDLE, None, input.as_bytes(), &mut digest) };
    if status.is_err() {
        return None;
    }
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("Local\\WinOptiAI-{}", &hex[..12]))
}

/// El mismo usuario que `getpass.getuser()` de Python: LOGNAME, USER, LNAME o USERNAME.
pub fn legacy_python_mutex_name() -> Option<String> {
    let user = ["LOGNAME", "USER", "LNAME", "USERNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "user".to_string());
    legacy_python_mutex_name_for(&user)
}

/// Cuadro de aviso nativo de Windows (antes de abrir la ventana de la app).
pub fn show_info_message(title: &str, text: &str) {
    let title_w = to_wide_null(title);
    let text_w = to_wide_null(text);
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(text_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
        );
    }
}

/// Guardia de instancia unica respaldada por un Mutex nombrado de Windows.
pub struct SingleInstanceGuard {
    handle: Option<HANDLE>,
    pub mutex_name: String,
    pub acquired: bool,
}

impl SingleInstanceGuard {
    /// Intenta tomar la instancia unica durante `timeout` (cada 250 ms). Lo usa el relanzamiento
    /// elevado de "Elevar": la ventana anterior tarda un instante en cerrarse y soltar el mutex.
    pub fn acquire_with_wait(mutex_name: &str, timeout: std::time::Duration) -> Self {
        let started = std::time::Instant::now();
        loop {
            let guard = Self::try_acquire(mutex_name);
            if guard.acquired || started.elapsed() >= timeout {
                return guard;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }

    pub fn try_acquire(mutex_name: &str) -> Self {
        let wide = to_wide_null(mutex_name);
        match unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) } {
            Ok(handle) => {
                let err = unsafe { GetLastError() };
                if err == ERROR_ALREADY_EXISTS {
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                    Self {
                        handle: None,
                        mutex_name: mutex_name.to_string(),
                        acquired: false,
                    }
                } else {
                    Self {
                        handle: Some(handle),
                        mutex_name: mutex_name.to_string(),
                        acquired: true,
                    }
                }
            }
            Err(e) => {
                let is_denied = e.code() == ERROR_ACCESS_DENIED.to_hresult();
                let _ = is_denied;
                Self {
                    handle: None,
                    mutex_name: mutex_name.to_string(),
                    acquired: false,
                }
            }
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_python_mutex_matches_python_formula() {
        // Valores de hashlib.sha1(f"WinOptiAI|{user}".encode("utf-8")).hexdigest()[:12].
        assert_eq!(
            legacy_python_mutex_name_for("alguien").as_deref(),
            Some("Local\\WinOptiAI-51b61f21b420")
        );
        assert_eq!(
            legacy_python_mutex_name_for("Dairo \u{d1}and\u{fa}").as_deref(),
            Some("Local\\WinOptiAI-e87a80fffef7")
        );
    }

    #[test]
    fn named_mutex_exists_only_while_someone_holds_it() {
        let name = format!("Local\\WinOptiAIRustExists_{}", std::process::id());
        assert!(!named_mutex_exists(&name));
        let guard = SingleInstanceGuard::try_acquire(&name);
        assert!(guard.acquired);
        assert!(named_mutex_exists(&name));
        drop(guard);
        assert!(!named_mutex_exists(&name));
    }

    #[test]
    fn mutex_blocks_second_instance() {
        let name = format!("Local\\WinOptiAIRustTest_{}", std::process::id());
        let first = SingleInstanceGuard::try_acquire(&name);
        assert!(first.acquired);
        let second = SingleInstanceGuard::try_acquire(&name);
        assert!(!second.acquired);
        drop(first);
        let third = SingleInstanceGuard::try_acquire(&name);
        assert!(third.acquired);
    }

    #[test]
    fn elevated_relaunch_waits_until_previous_instance_releases() {
        let name = format!("Local\\WinOptiAIRustWait_{}", std::process::id());
        // La "instancia anterior" vive en otro hilo y suelta el mutex a los 600 ms.
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let holder_name = name.clone();
        let releaser = std::thread::spawn(move || {
            let first = SingleInstanceGuard::try_acquire(&holder_name);
            ready_tx.send(first.acquired).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(600));
            drop(first);
        });
        assert!(
            ready_rx.recv().unwrap(),
            "la primera instancia debe tomar el mutex"
        );
        let started = std::time::Instant::now();
        let waited =
            SingleInstanceGuard::acquire_with_wait(&name, std::time::Duration::from_secs(5));
        releaser.join().unwrap();
        assert!(
            waited.acquired,
            "la copia elevada debe tomar la instancia al cerrarse la anterior"
        );
        assert!(started.elapsed() >= std::time::Duration::from_millis(500));
        let busy =
            SingleInstanceGuard::acquire_with_wait(&name, std::time::Duration::from_millis(300));
        assert!(!busy.acquired, "sin liberar, la espera termina sin tomarla");
    }
}
