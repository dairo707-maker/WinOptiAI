use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileAttributesW, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FILE_ATTRIBUTE_UNPINNED,
    INVALID_FILE_ATTRIBUTES,
};
use windows::Win32::System::RestartManager::{
    RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY,
    RM_PROCESS_INFO,
};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

pub const CLOUD_ONLY_MASK: u32 = FILE_ATTRIBUTE_OFFLINE.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_UNPINNED.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;

pub const CLOUD_ONLY_DIR_MASK: u32 = FILE_ATTRIBUTE_OFFLINE.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockingProcess {
    pub pid: u32,
    pub app_name: String,
    pub service_name: String,
}

pub(crate) fn to_wide_null<S: AsRef<OsStr>>(s: S) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

pub fn get_file_attributes(path: &Path) -> Option<u32> {
    let wide = to_wide_null(path);
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        None
    } else {
        Some(attrs)
    }
}

pub fn attrs_is_cloud_only(attrs: Option<u32>) -> bool {
    attrs.is_some_and(|a| (a & CLOUD_ONLY_MASK) != 0)
}

pub fn attrs_is_reparse_or_system(attrs: Option<u32>) -> bool {
    let mask = FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_SYSTEM.0;
    attrs.is_some_and(|a| (a & mask) != 0)
}

pub fn attrs_skip_entry(attrs: Option<u32>, is_dir: bool) -> bool {
    let Some(a) = attrs else {
        return false;
    };
    if (a & (FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_SYSTEM.0)) != 0 {
        return true;
    }
    let cloud_mask = if is_dir {
        CLOUD_ONLY_DIR_MASK
    } else {
        CLOUD_ONLY_MASK
    };
    (a & cloud_mask) != 0
}

pub fn is_cloud_only_file(path: &Path) -> bool {
    attrs_is_cloud_only(get_file_attributes(path))
}

pub fn is_reparse_or_system_file(path: &Path) -> bool {
    attrs_is_reparse_or_system(get_file_attributes(path))
}

/// Solo acepta rutas locales en discos fijos o extraibles (rechaza UNC `\\`, dispositivo y unidades de red).
pub fn is_local_disk_path(path: &str) -> bool {
    let raw = path.trim();
    if raw.len() < 3 || raw.starts_with("\\\\") || raw.starts_with("//") {
        return false;
    }
    let bytes = raw.as_bytes();
    if !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || (bytes[2] != b'\\' && bytes[2] != b'/')
    {
        return false;
    }
    let drive_root = format!("{}:\\", raw.chars().next().unwrap_or('C'));
    let wide = to_wide_null(drive_root);
    let kind = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
    kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE
}

/// Consulta Windows Restart Manager (`Rstrtmgr.dll`) para detectar procesos bloqueando archivos.
pub fn get_locking_processes(paths: &[&Path]) -> Vec<LockingProcess> {
    let existing: Vec<Vec<u16>> = paths
        .iter()
        .filter(|p| p.exists())
        .map(|p| to_wide_null(p.as_os_str()))
        .collect();
    if existing.is_empty() {
        return Vec::new();
    }

    let mut session_handle: u32 = 0;
    let mut session_key = vec![0u16; (CCH_RM_SESSION_KEY as usize) + 1];
    let res = unsafe { RmStartSession(&mut session_handle, 0, PWSTR(session_key.as_mut_ptr())) };
    if res != ERROR_SUCCESS {
        return Vec::new();
    }

    let ptrs: Vec<PCWSTR> = existing.iter().map(|w| PCWSTR(w.as_ptr())).collect();
    let mut out = Vec::new();

    let reg = unsafe { RmRegisterResources(session_handle, Some(&ptrs), None, None) };
    if reg == ERROR_SUCCESS {
        let mut needed: u32 = 0;
        let mut count: u32 = 0;
        let mut reasons: u32 = 0;
        let q1 = unsafe { RmGetList(session_handle, &mut needed, &mut count, None, &mut reasons) };
        if q1 == ERROR_MORE_DATA && needed > 0 {
            let mut buf = vec![RM_PROCESS_INFO::default(); needed as usize];
            count = needed;
            let q2 = unsafe {
                RmGetList(
                    session_handle,
                    &mut needed,
                    &mut count,
                    Some(buf.as_mut_ptr()),
                    &mut reasons,
                )
            };
            if q2 == ERROR_SUCCESS {
                let mut seen_pids = HashSet::new();
                for info in buf.iter().take(count as usize) {
                    let pid = info.Process.dwProcessId;
                    if !seen_pids.insert(pid) {
                        continue;
                    }
                    let app_name = utf16_z_to_string(&info.strAppName);
                    let service_name = utf16_z_to_string(&info.strServiceShortName);
                    out.push(LockingProcess {
                        pid,
                        app_name,
                        service_name,
                    });
                }
            }
        }
    }

    unsafe {
        let _ = RmEndSession(session_handle);
    }
    out
}

fn utf16_z_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use tempfile::tempdir;

    #[test]
    fn rejects_unc_and_network_paths() {
        assert!(!is_local_disk_path(r"\\servidor\compartido\app.exe"));
        assert!(!is_local_disk_path("//servidor/compartido/app.exe"));
        assert!(!is_local_disk_path("relative\\path.exe"));
        assert!(is_local_disk_path(r"C:\Windows\System32\notepad.exe"));
    }

    #[test]
    fn local_temp_file_is_not_cloud_or_system() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("sample.txt");
        File::create(&file).unwrap();
        let attrs = get_file_attributes(&file);
        assert!(attrs.is_some());
        assert!(!is_cloud_only_file(&file));
        assert!(!is_reparse_or_system_file(&file));
        assert!(!attrs_skip_entry(attrs, false));
    }
}
