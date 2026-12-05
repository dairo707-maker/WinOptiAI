//! Lectura nativa de los planes de energia (`powrprof.dll`), solo lectura.
//!
//! No depende del idioma de Windows ni de si el ajuste esta oculto: `powercfg /q` no muestra el
//! Modo de impulso ni el EPP (ajustes ocultos) y en espanol escribe "corriente alterna/continua".

use windows::core::GUID;
use windows::Win32::Foundation::{LocalFree, ERROR_MORE_DATA, ERROR_SUCCESS, HLOCAL};
use windows::Win32::System::Power::{
    PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex, PowerReadFriendlyName,
};

/// Convierte "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx" (con o sin llaves) en GUID; `None` si no es valido.
pub fn parse_guid(text: &str) -> Option<GUID> {
    let t = text.trim().trim_start_matches('{').trim_end_matches('}');
    let b = t.as_bytes();
    if b.len() != 36 {
        return None;
    }
    for (i, c) in b.iter().enumerate() {
        let dash = matches!(i, 8 | 13 | 18 | 23);
        if dash != (*c == b'-') || (!dash && !c.is_ascii_hexdigit()) {
            return None;
        }
    }
    let hex: String = t.chars().filter(|c| *c != '-').collect();
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

/// GUID en minusculas con guiones, como lo escribe `powercfg`.
pub fn format_guid(guid: &GUID) -> String {
    let h = format!("{:032x}", guid.to_u128());
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

fn friendly_name(scheme: &GUID) -> Option<String> {
    let mut size: u32 = 0;
    let first = unsafe {
        PowerReadFriendlyName(
            None,
            Some(scheme as *const GUID),
            None,
            None,
            None,
            &mut size,
        )
    };
    if (first != ERROR_SUCCESS && first != ERROR_MORE_DATA) || size < 2 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let second = unsafe {
        PowerReadFriendlyName(
            None,
            Some(scheme as *const GUID),
            None,
            None,
            Some(buf.as_mut_ptr()),
            &mut size,
        )
    };
    if second != ERROR_SUCCESS {
        return None;
    }
    let units: Vec<u16> = buf
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    let name = String::from_utf16_lossy(&units[..end]).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// GUID y nombre visible del plan de energia activo.
pub fn active_power_scheme() -> Option<(String, String)> {
    let mut ptr: *mut GUID = std::ptr::null_mut();
    let res = unsafe { PowerGetActiveScheme(None, &mut ptr) };
    if res != ERROR_SUCCESS || ptr.is_null() {
        return None;
    }
    let guid = unsafe { *ptr };
    unsafe {
        let _ = LocalFree(HLOCAL(ptr.cast()));
    }
    Some((format_guid(&guid), friendly_name(&guid).unwrap_or_default()))
}

/// Valores (corriente alterna, bateria) de un ajuste del plan `scheme`. Funciona tambien con los
/// ajustes ocultos y no requiere permisos de administrador.
pub fn read_power_setting(
    scheme: &str,
    subgroup: &str,
    setting: &str,
) -> (Option<u32>, Option<u32>) {
    let (Some(s), Some(g), Some(p)) = (
        parse_guid(scheme),
        parse_guid(subgroup),
        parse_guid(setting),
    ) else {
        return (None, None);
    };
    let (sp, gp, pp) = (&s as *const GUID, &g as *const GUID, &p as *const GUID);
    let mut ac = 0u32;
    let mut dc = 0u32;
    let ra = unsafe { PowerReadACValueIndex(None, Some(sp), Some(gp), Some(pp), &mut ac) };
    let rd = unsafe { PowerReadDCValueIndex(None, Some(sp), Some(gp), Some(pp), &mut dc) };
    (
        (ra == ERROR_SUCCESS).then_some(ac),
        (rd == ERROR_SUCCESS.0).then_some(dc),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
    const PERFBOOSTMODE: &str = "be337238-0d82-4146-a960-4f3749d470c7";

    #[test]
    fn guid_round_trip_and_rejects_garbage() {
        let g = parse_guid("{54533251-82BE-4824-96C1-47B60B740D00}").unwrap();
        assert_eq!(format_guid(&g), SUB_PROCESSOR);
        assert!(parse_guid("54533251-82be-4824-96c1").is_none());
        assert!(parse_guid("54533251x82be-4824-96c1-47b60b740d00").is_none());
        assert!(parse_guid("zzzzzzzz-82be-4824-96c1-47b60b740d00").is_none());
    }

    #[test]
    fn reads_active_plan_and_hidden_boost_setting() {
        let (guid, _name) = active_power_scheme().expect("Windows siempre tiene un plan activo");
        assert!(parse_guid(&guid).is_some());
        // El Modo de impulso esta oculto en `powercfg /q`, pero la lectura nativa lo obtiene.
        let (ac, dc) = read_power_setting(&guid, SUB_PROCESSOR, PERFBOOSTMODE);
        assert!(
            ac.is_some() && dc.is_some(),
            "lectura nativa del modo de impulso"
        );
    }
}
