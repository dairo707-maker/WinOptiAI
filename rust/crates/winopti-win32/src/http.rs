//! Descargas HTTPS dentro del propio proceso con WinHTTP de Windows.
//!
//! Sin `curl.exe` ni consolas ocultas: un proceso oculto que baja un .exe es justo el patron que
//! vigilan los antivirus por comportamiento (incidente Bitdefender ATC, v0.6.10). Solo HTTPS;
//! WinHTTP sigue las redirecciones https a https (GitHub Releases) y nunca baja a http.

use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::fs::to_wide_null;

/// Manejador de WinHTTP que se cierra solo.
struct HInternet(*mut c_void);

impl Drop for HInternet {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Opciones de una peticion GET.
#[derive(Debug, Clone, Copy)]
pub struct HttpGetOptions<'a> {
    pub user_agent: &'a str,
    pub accept: Option<&'a str>,
    /// Espera maxima de resolucion, conexion, envio y cada lectura (milisegundos).
    pub timeout_ms: i32,
    /// Tamano maximo aceptado de la respuesta (protege de respuestas infinitas).
    pub max_bytes: u64,
}

/// Divide `https://host[:puerto]/ruta` en sus partes. Rechaza http, credenciales y hosts vacios.
pub fn split_https_url(url: &str) -> Option<(String, u16, String)> {
    let rest = url.trim().strip_prefix("https://")?;
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host_port.is_empty() || host_port.contains('@') || host_port.contains('\\') {
        return None;
    }
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (host_port, INTERNET_DEFAULT_HTTPS_PORT),
    };
    if host.is_empty() || path.contains(['\r', '\n']) {
        return None;
    }
    Some((host.to_string(), port, path.to_string()))
}

/// Motivo en espanol de los errores de WinHTTP. Windows no los describe con el texto del sistema
/// (estan en winhttp.dll) y el aviso quedaba vacio: "No se pudo conectar con GitHub: envio:".
fn winhttp_reason(code: u32) -> Option<&'static str> {
    Some(match code {
        12002 => "se agotó el tiempo de espera",
        12007 => "no se encontró el servidor; revise la conexión a internet",
        12017 => "la operación se canceló",
        12029 => "no se pudo conectar con el servidor; revise internet, el firewall o el antivirus",
        12030 => "la conexión se cortó; puede ser la red, un firewall o el antivirus",
        12031 => "el servidor reinició la conexión",
        12152 => "el servidor envió una respuesta que no se entiende",
        12175 => {
            "falló la conexión segura; revise la fecha y la hora del equipo o la revisión HTTPS \
             del antivirus"
        }
        12037 | 12038 | 12044 | 12045 | 12057 | 12169 | 12179 => {
            "el certificado del servidor no es válido"
        }
        12166 | 12167 | 12178 | 12180 => "no se pudo usar la configuración de proxy del equipo",
        _ => return None,
    })
}

/// Paso que fallo, motivo y codigo de Windows (para buscarlo si hiciera falta).
fn win_err(step: &str, e: windows::core::Error) -> String {
    let hr = e.code().0 as u32;
    // HRESULT_FROM_WIN32: 0x8007xxxx lleva el codigo de Windows en los 16 bits bajos.
    let code = if hr & 0xFFFF_0000 == 0x8007_0000 {
        hr & 0xFFFF
    } else {
        hr
    };
    let system_text = e.message();
    let reason = match winhttp_reason(code) {
        Some(r) => r.to_string(),
        None if system_text.trim().is_empty() => "error de Windows".to_string(),
        None => system_text.trim().to_string(),
    };
    format!("{step}: {reason} (código {code})")
}

fn query_number(request: *mut c_void, level: u32) -> Option<u32> {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            level | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut value as *mut u32).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
    }
    .ok()
    .map(|_| value)
}

/// GET por HTTPS que entrega el cuerpo por partes a `sink(parte, recibido, total_anunciado)`;
/// `sink` devuelve `false` para cancelar. Solo acepta la respuesta 200 completa.
pub fn https_get<F>(url: &str, opts: HttpGetOptions<'_>, mut sink: F) -> Result<u64, String>
where
    F: FnMut(&[u8], u64, Option<u64>) -> bool,
{
    let (host, port, path) =
        split_https_url(url).ok_or_else(|| "dirección no permitida (solo https)".to_string())?;
    let agent_w = to_wide_null(opts.user_agent);
    let session = HInternet(unsafe {
        WinHttpOpen(
            PCWSTR(agent_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    });
    if session.0.is_null() {
        return Err(win_err("WinHttpOpen", windows::core::Error::from_win32()));
    }
    let t = opts.timeout_ms.max(1_000);
    unsafe { WinHttpSetTimeouts(session.0, t, t, t, t) }.map_err(|e| win_err("tiempos", e))?;

    let host_w = to_wide_null(&host);
    let connect = HInternet(unsafe { WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), port, 0) });
    if connect.0.is_null() {
        return Err(win_err("conexión", windows::core::Error::from_win32()));
    }
    let path_w = to_wide_null(&path);
    let request = HInternet(unsafe {
        WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    });
    if request.0.is_null() {
        return Err(win_err("petición", windows::core::Error::from_win32()));
    }
    if let Some(accept) = opts.accept {
        let header: Vec<u16> = format!("Accept: {accept}").encode_utf16().collect();
        unsafe { WinHttpAddRequestHeaders(request.0, &header, WINHTTP_ADDREQ_FLAG_ADD) }
            .map_err(|e| win_err("encabezados", e))?;
    }
    unsafe { WinHttpSendRequest(request.0, None, None, 0, 0, 0) }
        .map_err(|e| win_err("envío", e))?;
    unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) }
        .map_err(|e| win_err("respuesta", e))?;

    let status = query_number(request.0, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    let announced = query_number(request.0, WINHTTP_QUERY_CONTENT_LENGTH).map(u64::from);
    if announced.is_some_and(|n| n > opts.max_bytes) {
        return Err("la respuesta supera el tamaño permitido".to_string());
    }

    let mut received = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut read = 0u32;
        unsafe {
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
            )
        }
        .map_err(|e| win_err("lectura", e))?;
        if read == 0 {
            break;
        }
        received += u64::from(read);
        if received > opts.max_bytes {
            return Err("la respuesta supera el tamaño permitido".to_string());
        }
        if !sink(&buf[..read as usize], received, announced) {
            return Err("descarga cancelada".to_string());
        }
    }
    if announced.is_some_and(|n| n != received) {
        return Err(format!(
            "descarga incompleta ({received} de {} bytes)",
            announced.unwrap_or(0)
        ));
    }
    Ok(received)
}

/// GET de texto (UTF-8) por HTTPS.
pub fn https_get_text(url: &str, opts: HttpGetOptions<'_>) -> Result<String, String> {
    let mut body = Vec::new();
    https_get(url, opts, |chunk, _, _| {
        body.extend_from_slice(chunk);
        true
    })?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_https_urls_are_accepted() {
        assert_eq!(
            split_https_url("https://api.github.com/repos/a/b/releases/latest"),
            Some((
                "api.github.com".to_string(),
                443,
                "/repos/a/b/releases/latest".to_string()
            ))
        );
        assert_eq!(
            split_https_url("https://example.org:8443"),
            Some(("example.org".to_string(), 8443, "/".to_string()))
        );
        assert!(split_https_url("http://api.github.com/x").is_none());
        assert!(split_https_url("https://user:pw@evil.example/x").is_none());
        assert!(split_https_url("https:///sin-host").is_none());
        assert!(split_https_url("https://h/x\r\nInyectado: 1").is_none());
    }

    #[test]
    fn winhttp_errors_say_why_and_keep_their_code() {
        use windows::core::{Error, HRESULT};
        let msg = win_err("envío", Error::from(HRESULT::from_win32(12029)));
        assert!(msg.starts_with("envío: no se pudo conectar"), "{msg}");
        assert!(msg.ends_with("(código 12029)"), "{msg}");
        // Un codigo sin motivo propio conserva el texto de Windows; nunca queda vacio.
        let msg = win_err("lectura", Error::from(HRESULT::from_win32(5)));
        assert!(msg.ends_with("(código 5)"), "{msg}");
        assert!(!msg.contains(":  (") && !msg.contains(": (código"), "{msg}");
    }

    /// Consulta real a la API de GitHub, como la del actualizador (necesita internet). A mano:
    /// cargo test -p winopti-win32 --offline -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_request_to_github_releases_api() {
        let result = https_get_text(
            "https://api.github.com/repos/dairo707-maker/WinOptiAI/releases/latest",
            HttpGetOptions {
                user_agent: "WinOptiAI-prueba",
                accept: Some("application/vnd.github+json"),
                timeout_ms: 15_000,
                max_bytes: 4 * 1024 * 1024,
            },
        );
        match &result {
            Ok(body) => println!("respuesta de {} bytes", body.len()),
            Err(e) => println!("fallo: {e}"),
        }
        assert!(result.is_ok());
    }
}
