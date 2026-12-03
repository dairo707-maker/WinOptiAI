use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE,
};
use windows::Win32::System::Threading::CreateMutexW;

use crate::fs::to_wide_null;

/// Guardia de instancia unica respaldada por un Mutex nombrado de Windows.
pub struct SingleInstanceGuard {
    handle: Option<HANDLE>,
    pub mutex_name: String,
    pub acquired: bool,
}

impl SingleInstanceGuard {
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
}
