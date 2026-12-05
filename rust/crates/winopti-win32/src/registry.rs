use std::collections::HashSet;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegHive {
    HKLM,
    HKCU,
    HKCR,
}

impl RegHive {
    fn as_hkey(self) -> HKEY {
        match self {
            RegHive::HKLM => HKEY_LOCAL_MACHINE,
            RegHive::HKCU => HKEY_CURRENT_USER,
            RegHive::HKCR => HKEY_CLASSES_ROOT,
        }
    }

    pub fn prefix(self) -> &'static str {
        match self {
            RegHive::HKLM => "HKLM",
            RegHive::HKCU => "HKCU",
            RegHive::HKCR => "HKCR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegVal {
    pub name: String,
    pub value_str: String,
    pub reg_type: u32,
}

/// Indica si sigue existiendo la clave `hive\\subkey` (o su valor `value_name`), solo lectura.
/// Ante cualquier error distinto de "no existe" (p. ej. acceso denegado) responde `true`: se usa
/// para confirmar borrados y nunca debe dar por borrado algo que no se pudo comprobar.
pub fn reg_entry_exists(hive: RegHive, subkey: &str, value_name: Option<&str>) -> bool {
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let res = unsafe {
        RegOpenKeyExW(
            hive.as_hkey(),
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    };
    if res == ERROR_FILE_NOT_FOUND {
        return false;
    }
    if res != ERROR_SUCCESS {
        return true;
    }
    let exists = match value_name {
        None => true,
        Some(name) => {
            let name_w = to_wide_null(name);
            let q =
                unsafe { RegQueryValueExW(hkey, PCWSTR(name_w.as_ptr()), None, None, None, None) };
            q != ERROR_FILE_NOT_FOUND
        }
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    exists
}

/// Lista los nombres de subclaves directas bajo `hive\\subkey` (solo lectura).
pub fn list_reg_subkeys(hive: RegHive, subkey: &str) -> Vec<String> {
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let res = unsafe {
        RegOpenKeyExW(
            hive.as_hkey(),
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    };
    if res != ERROR_SUCCESS {
        return Vec::new();
    }
    let out = enum_subkey_names(hkey);
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

/// Lee todos los valores directos (SZ, EXPAND_SZ, DWORD) bajo `hive\\subkey` (solo lectura).
pub fn read_reg_values(hive: RegHive, subkey: &str) -> Vec<RegVal> {
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let res = unsafe {
        RegOpenKeyExW(
            hive.as_hkey(),
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    };
    if res != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut name_buf = vec![0u16; 512];
        let mut name_len = name_buf.len() as u32;
        let mut reg_ty: u32 = 0;
        let mut data_buf = vec![0u8; 4096];
        let mut data_len = data_buf.len() as u32;
        let q = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                Some(&mut reg_ty),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        if q == ERROR_NO_MORE_ITEMS {
            break;
        }
        if q == ERROR_MORE_DATA && data_len > 0 {
            name_len = name_buf.len() as u32;
            data_buf.resize(data_len as usize + 4, 0);
            data_len = data_buf.len() as u32;
            let q2 = unsafe {
                RegEnumValueW(
                    hkey,
                    idx,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    Some(&mut reg_ty),
                    Some(data_buf.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };
            if q2 != ERROR_SUCCESS {
                idx += 1;
                continue;
            }
        } else if q != ERROR_SUCCESS {
            idx += 1;
            continue;
        }

        let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let actual = (data_len as usize).min(data_buf.len());
        let ty = REG_VALUE_TYPE(reg_ty);
        let value_str = if ty == REG_SZ || ty == REG_EXPAND_SZ {
            let u16s: Vec<u16> = data_buf[..actual]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
            String::from_utf16_lossy(&u16s[..end]).trim().to_string()
        } else if ty == REG_DWORD && actual >= 4 {
            let val = u32::from_le_bytes([data_buf[0], data_buf[1], data_buf[2], data_buf[3]]);
            val.to_string()
        } else {
            String::new()
        };
        if !value_str.is_empty() || !name.is_empty() {
            out.push(RegVal {
                name,
                value_str,
                reg_type: reg_ty,
            });
        }
        idx += 1;
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegRawVal {
    pub name: String,
    pub reg_type: u32,
    pub data: Vec<u8>,
}

/// Lee todos los valores directos bajo `hive\\subkey` devolviendo bytes crudos (REG_BINARY, REG_QWORD, etc.).
pub fn read_reg_raw_values(hive: RegHive, subkey: &str) -> Vec<RegRawVal> {
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let res = unsafe {
        RegOpenKeyExW(
            hive.as_hkey(),
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    };
    if res != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut name_buf = vec![0u16; 512];
        let mut name_len = name_buf.len() as u32;
        let mut reg_ty: u32 = 0;
        let mut data_buf = vec![0u8; 4096];
        let mut data_len = data_buf.len() as u32;
        let q = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                Some(&mut reg_ty),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        if q == ERROR_NO_MORE_ITEMS {
            break;
        }
        if q == ERROR_MORE_DATA && data_len > 0 {
            name_len = name_buf.len() as u32;
            data_buf.resize(data_len as usize + 4, 0);
            data_len = data_buf.len() as u32;
            let q2 = unsafe {
                RegEnumValueW(
                    hkey,
                    idx,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    Some(&mut reg_ty),
                    Some(data_buf.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };
            if q2 != ERROR_SUCCESS {
                idx += 1;
                continue;
            }
        } else if q != ERROR_SUCCESS {
            idx += 1;
            continue;
        }

        let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let actual = (data_len as usize).min(data_buf.len());
        out.push(RegRawVal {
            name,
            reg_type: reg_ty,
            data: data_buf[..actual].to_vec(),
        });
        idx += 1;
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

/// Motivos por los que Windows espera un reinicio (mismas fuentes que
/// `has_windows_reboot_pending` de la v0.6.x). Solo lectura y sin administrador.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PendingReboot {
    /// El servicio de componentes de Windows (CBS) instalo o quito componentes.
    pub component_servicing: bool,
    /// Windows Update termino de instalar actualizaciones y espera el reinicio.
    pub windows_update: bool,
    /// Hay archivos que Windows reemplaza o borra al reiniciar (`PendingFileRenameOperations`),
    /// casi siempre de instalaciones o actualizaciones de programas.
    pub file_renames: bool,
}

impl PendingReboot {
    pub fn any(&self) -> bool {
        self.component_servicing || self.windows_update || self.file_renames
    }
}

const CBS_REBOOT_PENDING_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending";
const WU_REBOOT_REQUIRED_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired";
const SESSION_MANAGER_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager";

/// La clave existe. Un "acceso denegado" tambien cuenta: el Registro solo lo responde cuando la
/// clave existe (si no existe responde "no encontrada"), y la de CBS solo la abre el sistema.
fn reg_key_present(hive: RegHive, subkey: &str) -> bool {
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let res = unsafe {
        RegOpenKeyExW(
            hive.as_hkey(),
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    };
    if res == ERROR_SUCCESS {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return true;
    }
    res == ERROR_ACCESS_DENIED
}

/// Un `REG_MULTI_SZ` (UTF-16 LE) con algun caracter; el vacio es solo ceros.
pub fn multi_sz_has_text(data: &[u8]) -> bool {
    data.as_chunks::<2>().0.iter().any(|c| *c != [0, 0])
}

/// Revisa si Windows espera un reinicio, sin cambiar nada.
pub fn pending_windows_reboot() -> PendingReboot {
    PendingReboot {
        component_servicing: reg_key_present(RegHive::HKLM, CBS_REBOOT_PENDING_KEY),
        windows_update: reg_key_present(RegHive::HKLM, WU_REBOOT_REQUIRED_KEY),
        file_renames: read_reg_raw_values(RegHive::HKLM, SESSION_MANAGER_KEY)
            .iter()
            .any(|v| {
                v.name.eq_ignore_ascii_case("PendingFileRenameOperations")
                    && multi_sz_has_text(&v.data)
            }),
    }
}

/// Escribe un valor `REG_BINARY` en `hive\\subkey\\value_name` (usado para StartupApproved).
pub fn set_reg_binary_value(
    hive: RegHive,
    subkey: &str,
    value_name: &str,
    data: &[u8],
) -> Result<(), String> {
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let res = unsafe {
        RegCreateKeyExW(
            hive.as_hkey(),
            PCWSTR(subkey_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if res != ERROR_SUCCESS {
        if res.0 == 5 {
            return Err("ACCESS_DENIED".to_string());
        }
        return Err(format!("RegCreateKeyExW error {}", res.0));
    }
    let val_w = to_wide_null(value_name);
    let w_res = unsafe { RegSetValueExW(hkey, PCWSTR(val_w.as_ptr()), 0, REG_BINARY, Some(data)) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if w_res != ERROR_SUCCESS {
        if w_res.0 == 5 {
            return Err("ACCESS_DENIED".to_string());
        }
        return Err(format!("RegSetValueExW error {}", w_res.0));
    }
    Ok(())
}

/// Escribe un valor de texto (`REG_SZ`) en `hive\subkey\value_name`; crea la clave si falta.
/// Lo usa «Abrir con Windows» (HKCU, sin permisos de administrador).
pub fn set_reg_string_value(
    hive: RegHive,
    subkey: &str,
    value_name: &str,
    data: &str,
) -> Result<(), String> {
    let mut bytes: Vec<u8> = Vec::with_capacity((data.len() + 1) * 2);
    for unit in to_wide_null(data) {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let res = unsafe {
        RegCreateKeyExW(
            hive.as_hkey(),
            PCWSTR(subkey_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if res != ERROR_SUCCESS {
        return Err(reg_error_text("RegCreateKeyExW", res.0));
    }
    let val_w = to_wide_null(value_name);
    let w_res = unsafe { RegSetValueExW(hkey, PCWSTR(val_w.as_ptr()), 0, REG_SZ, Some(&bytes)) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if w_res != ERROR_SUCCESS {
        return Err(reg_error_text("RegSetValueExW", w_res.0));
    }
    Ok(())
}

/// Borra el valor `value_name` de `hive\subkey`. Si la clave o el valor no existen, no hay nada
/// que borrar y cuenta como hecho.
pub fn delete_reg_value(hive: RegHive, subkey: &str, value_name: &str) -> Result<(), String> {
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let res = unsafe {
        RegOpenKeyExW(
            hive.as_hkey(),
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if res == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if res != ERROR_SUCCESS {
        return Err(reg_error_text("RegOpenKeyExW", res.0));
    }
    let val_w = to_wide_null(value_name);
    let d_res = unsafe { RegDeleteValueW(hkey, PCWSTR(val_w.as_ptr())) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if d_res != ERROR_SUCCESS && d_res != ERROR_FILE_NOT_FOUND {
        return Err(reg_error_text("RegDeleteValueW", d_res.0));
    }
    Ok(())
}

/// "ACCESS_DENIED" (como `set_reg_binary_value`) o "<paso> error <codigo>".
fn reg_error_text(step: &str, code: u32) -> String {
    if code == ERROR_ACCESS_DENIED.0 {
        "ACCESS_DENIED".to_string()
    } else {
        format!("{step} error {code}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_reads_and_deletes_a_text_value_in_a_private_test_key() {
        use windows::Win32::System::Registry::RegDeleteKeyW;
        // Clave propia de la prueba en HKCU: se borra al final (nunca toca claves de Windows).
        let key = format!(r"Software\WinOptiAI-pruebas-{}", std::process::id());
        let value = r#""C:\Program Files\Prueba ñ\app.exe" --minimized"#;
        let set = set_reg_string_value(RegHive::HKCU, &key, "Prueba", value);
        let read = read_reg_values(RegHive::HKCU, &key)
            .into_iter()
            .find(|v| v.name == "Prueba")
            .map(|v| v.value_str);
        let deleted = delete_reg_value(RegHive::HKCU, &key, "Prueba");
        let again = delete_reg_value(RegHive::HKCU, &key, "Prueba");
        let left = read_reg_values(RegHive::HKCU, &key).len();
        let key_w = to_wide_null(&key);
        unsafe {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(key_w.as_ptr()));
        }
        assert_eq!(set, Ok(()));
        assert_eq!(read.as_deref(), Some(value));
        assert_eq!(deleted, Ok(()));
        assert_eq!(
            again,
            Ok(()),
            "borrar lo que ya no existe cuenta como hecho"
        );
        assert_eq!(left, 0);
        assert!(!reg_entry_exists(RegHive::HKCU, &key, None));
        // Una clave que no existe tampoco es un error al borrar.
        assert_eq!(delete_reg_value(RegHive::HKCU, &key, "Prueba"), Ok(()));
    }

    #[test]
    fn reads_uninstall_tokens_and_onedrive_accounts_without_panic() {
        let tokens = read_uninstall_program_tokens();
        assert!(!tokens.is_empty());
        let _accounts = read_onedrive_accounts();
    }

    #[test]
    fn lists_subkeys_and_values_safely() {
        let subkeys = list_reg_subkeys(RegHive::HKLM, r"SOFTWARE\Microsoft\Windows\CurrentVersion");
        assert!(!subkeys.is_empty());
        let vals = read_reg_values(RegHive::HKLM, r"SOFTWARE\Microsoft\Windows\CurrentVersion");
        assert!(!vals.is_empty());
        assert!(list_reg_subkeys(RegHive::HKCU, r"SOFTWARE\WinOptiAI_NonExistent_M4").is_empty());
    }

    #[test]
    fn pending_reboot_reads_without_admin_and_parses_multi_sz() {
        // Lectura real: no debe fallar sin administrador (el resultado depende del equipo).
        let pending = pending_windows_reboot();
        assert_eq!(
            pending.any(),
            pending.component_servicing || pending.windows_update || pending.file_renames
        );
        assert!(!reg_key_present(
            RegHive::HKLM,
            r"SOFTWARE\WinOptiAI_NonExistent_Reboot"
        ));
        assert!(reg_key_present(
            RegHive::HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion"
        ));

        assert!(!multi_sz_has_text(&[]));
        assert!(!multi_sz_has_text(&[0, 0, 0, 0]));
        let one: Vec<u8> = "\\??\\C:\\x.tmp\0\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(multi_sz_has_text(&one));
        assert!(!PendingReboot::default().any());
    }

    #[test]
    fn reads_raw_registry_values_without_panic() {
        let _approved = read_reg_raw_values(
            RegHive::HKCU,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        );
        assert!(
            read_reg_raw_values(RegHive::HKCU, r"SOFTWARE\WinOptiAI_NonExistent_M5").is_empty()
        );
    }
}
