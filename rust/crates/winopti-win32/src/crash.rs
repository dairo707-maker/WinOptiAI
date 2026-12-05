//! Aviso de errores graves de Windows (por ejemplo 0xC0000005) justo antes de que cierren el
//! proceso, para anotarlos en crash.log. Solo lee los datos del error: nunca lo "arregla" ni hace
//! seguir la ejecucion; Windows continua con su manejo normal (Informe de errores de Windows).

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

/// Error grave de Windows que va a cerrar el proceso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeCrash {
    /// Codigo de la excepcion (por ejemplo 0xC0000005, acceso a memoria no valida).
    pub code: u32,
    /// Programa o biblioteca donde ocurrio ("WinOptiAI.exe", "nvoglv64.dll"...), si se sabe.
    pub module: String,
    /// Posicion dentro de ese modulo (o la direccion, si no se sabe el modulo).
    pub offset: usize,
}

/// `EXCEPTION_RECORD` de Windows (solo se leen el codigo y la direccion).
#[repr(C)]
struct ExceptionRecord {
    code: u32,
    flags: u32,
    next: *const ExceptionRecord,
    address: *const c_void,
    params_count: u32,
    params: [usize; 15],
}

/// `EXCEPTION_POINTERS` de Windows.
#[repr(C)]
struct ExceptionPointers {
    record: *const ExceptionRecord,
    context: *const c_void,
}

type UnhandledFilter = unsafe extern "system" fn(*const ExceptionPointers) -> i32;

#[link(name = "kernel32")]
extern "system" {
    fn SetUnhandledExceptionFilter(filter: Option<UnhandledFilter>) -> Option<UnhandledFilter>;
}

/// Windows sigue con su manejo normal del error (la app se cierra igual).
const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

static HANDLER: OnceLock<fn(&NativeCrash)> = OnceLock::new();

/// Llama a `handler` cuando un error grave de Windows va a cerrar el proceso. Solo cuenta la
/// primera llamada.
pub fn set_native_crash_handler(handler: fn(&NativeCrash)) {
    if HANDLER.set(handler).is_ok() {
        unsafe {
            SetUnhandledExceptionFilter(Some(on_unhandled_exception));
        }
    }
}

unsafe extern "system" fn on_unhandled_exception(info: *const ExceptionPointers) -> i32 {
    let record = info.as_ref().and_then(|i| i.record.as_ref());
    if let (Some(handler), Some(record)) = (HANDLER.get(), record) {
        let (module, offset) = module_at(record.address);
        handler(&NativeCrash {
            code: record.code,
            module,
            offset,
        });
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// Nombre del programa o biblioteca que contiene `addr` y la posicion dentro de el. Sin modulo
/// conocido devuelve un nombre vacio y la direccion tal cual.
pub fn module_at(addr: *const c_void) -> (String, usize) {
    let mut module = HMODULE::default();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // Con FROM_ADDRESS, Windows lee el segundo parametro como una direccion, no como un nombre.
    let found = unsafe { GetModuleHandleExW(flags, PCWSTR(addr as *const u16), &mut module) };
    if found.is_err() || module.is_invalid() {
        return (String::new(), addr as usize);
    }
    let mut buf = [0u16; 520];
    let len = unsafe { GetModuleFileNameW(module, &mut buf) } as usize;
    let path = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
    let name = path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_string();
    (name, (addr as usize).wrapping_sub(module.0 as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_module_that_contains_an_address() {
        let this_test: fn() = finds_the_module_that_contains_an_address;
        let addr = this_test as *const c_void;
        let (name, offset) = module_at(addr);
        let exe = std::env::current_exe().unwrap();
        let exe_name = exe.file_name().unwrap().to_string_lossy();
        assert!(
            name.eq_ignore_ascii_case(&exe_name),
            "{name} frente a {exe_name}"
        );
        assert!(
            offset > 0 && offset < 512 * 1024 * 1024,
            "posicion {offset:#x}"
        );
        // Una direccion que no pertenece a ningun modulo no se inventa uno.
        let (none, raw) = module_at(std::ptr::dangling::<c_void>());
        assert!(none.is_empty());
        assert_eq!(raw, std::ptr::dangling::<c_void>() as usize);
    }
}
