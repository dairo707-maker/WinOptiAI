use std::collections::HashSet;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
};

use crate::fs::to_wide_null;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneDriveRegistryAccount {
    pub display_name: String,
    pub user_folder: String,
    pub user_email: String,
    pub is_business: bool,
}

fn read_reg_string(hkey: HKEY, value_name: &str) -> Option<String> {
    let name_w = to_wide_null(value_name);
    let mut ty = REG_VALUE_TYPE::default();
    let mut bytes_len: u32 = 0;
    let q1 = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut bytes_len),
        )
    };
    if (q1 != ERROR_SUCCESS && q1 != ERROR_MORE_DATA) || bytes_len == 0 {
        return None;
    }
    if ty != REG_SZ && ty != REG_EXPAND_SZ {
        return None;
    }
    let words = (bytes_len as usize).div_ceil(2) + 1;
    let mut buf = vec![0u16; words];
    let mut actual_bytes = (words * 2) as u32;
    let q2 = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut actual_bytes),
        )
    };
    if q2 != ERROR_SUCCESS {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn enum_subkey_names(hkey: HKEY) -> Vec<String> {
    let mut out = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let res = unsafe {
            RegEnumKeyExW(
                hkey,
                idx,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        if res == ERROR_NO_MORE_ITEMS {
            break;
        }
        if res == ERROR_SUCCESS {
            let name = String::from_utf16_lossy(&buf[..len as usize]);
            out.push(name);
        }
        idx += 1;
    }
    out
}

/// Lee tokens de programas instalados en claves Uninstall del Registro (sin usar Python ni winreg).
pub fn read_uninstall_program_tokens() -> HashSet<String> {
    let mut tokens = HashSet::new();
    let roots = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];

    for (hive, subkey) in roots {
        let sub_w = to_wide_null(subkey);
        let mut hroot = HKEY::default();
        if unsafe { RegOpenKeyExW(hive, PCWSTR(sub_w.as_ptr()), 0, KEY_READ, &mut hroot) }
            != ERROR_SUCCESS
        {
            continue;
        }
        for child_name in enum_subkey_names(hroot) {
            let child_w = to_wide_null(&child_name);
            let mut hitem = HKEY::default();
            if unsafe { RegOpenKeyExW(hroot, PCWSTR(child_w.as_ptr()), 0, KEY_READ, &mut hitem) }
                != ERROR_SUCCESS
            {
                continue;
            }
            for val_name in ["DisplayName", "Publisher", "InstallLocation"] {
                if let Some(val) = read_reg_string(hitem, val_name) {
                    let clean = val.to_lowercase().replace(['-', '_'], " ");
                    for part in clean.split_whitespace() {
                        let tok = part.trim_matches(['\\', '/']);
                        if tok.chars().count() >= 3 {
                            tokens.insert(tok.to_string());
                        }
                    }
                }
            }
            unsafe {
                let _ = RegCloseKey(hitem);
            }
        }
        unsafe {
            let _ = RegCloseKey(hroot);
        }
    }
    tokens
}

/// Descubre cuentas sincronizadas de OneDrive en `HKCU\Software\Microsoft\OneDrive\Accounts`.
pub fn read_onedrive_accounts() -> Vec<OneDriveRegistryAccount> {
    let mut out = Vec::new();
    let base_w = to_wide_null(r"Software\Microsoft\OneDrive\Accounts");
    let mut hroot = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(base_w.as_ptr()),
            0,
            KEY_READ,
            &mut hroot,
        )
    } != ERROR_SUCCESS
    {
        return out;
    }

    for sub_name in enum_subkey_names(hroot) {
        let sub_w = to_wide_null(&sub_name);
        let mut hacc = HKEY::default();
        if unsafe { RegOpenKeyExW(hroot, PCWSTR(sub_w.as_ptr()), 0, KEY_READ, &mut hacc) }
            != ERROR_SUCCESS
        {
            continue;
        }
        let user_folder = read_reg_string(hacc, "UserFolder").unwrap_or_default();
        if !user_folder.is_empty() {
            let user_email = read_reg_string(hacc, "UserEmail").unwrap_or_default();
            let display_name = read_reg_string(hacc, "DisplayName").unwrap_or_else(|| {
                std::path::Path::new(&user_folder)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&sub_name)
                    .to_string()
            });
            out.push(OneDriveRegistryAccount {
                display_name,
                user_folder,
                user_email,
                is_business: sub_name.to_lowercase().contains("business"),
            });
        }
        unsafe {
            let _ = RegCloseKey(hacc);
        }
    }
    unsafe {
        let _ = RegCloseKey(hroot);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_uninstall_tokens_and_onedrive_accounts_without_panic() {
        let tokens = read_uninstall_program_tokens();
        assert!(!tokens.is_empty());
        let _accounts = read_onedrive_accounts();
    }
}
