//! «Abrir con Windows» de la propia app (ventana Configuracion, v1.0.0).
//!
//! Usa el mismo valor que crea el instalador con su tarea "autostart": `HKCU\...\Run`, valor
//! "WinOptiAI", con la ruta entre comillas y `--minimized` si abre en la bandeja. Solo HKCU, asi
//! que no pide permisos de administrador, y siempre con la API del Registro (nunca reg.exe ni
//! PowerShell: reglas antivirus de la v0.6.10).

use std::path::Path;

use winopti_win32::{
    delete_reg_value, read_reg_raw_values, read_reg_values, set_reg_binary_value,
    set_reg_string_value, RegHive,
};

use crate::startup_manager::startup_approved_payload;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Donde Windows anota los programas de inicio pausados (Administrador de tareas, Configuracion
/// de Windows o la pestaña Inicio de la app).
pub const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
pub const RUN_VALUE: &str = "WinOptiAI";
pub const MINIMIZED_ARG: &str = "--minimized";

/// Estado de «Abrir con Windows» leido del Registro (solo lectura).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnAutostart {
    /// Comando del valor "WinOptiAI" en Run, si existe.
    pub command: Option<String>,
    /// `false` si Windows lo tiene pausado.
    pub approved: bool,
}

impl OwnAutostart {
    /// Windows abrira la app al iniciar sesion.
    pub fn active(&self) -> bool {
        self.command.is_some() && self.approved
    }

    /// El valor existe pero esta pausado: Windows no lo abre.
    pub fn paused(&self) -> bool {
        self.command.is_some() && !self.approved
    }

    pub fn minimized(&self) -> bool {
        self.command.as_deref().is_some_and(command_is_minimized)
    }

    /// Programa que abre Windows (sin comillas ni argumentos).
    pub fn exe_path(&self) -> Option<String> {
        self.command.as_deref().map(command_exe)
    }
}

/// `"C:\...\WinOptiAI.exe"` y, si abre en la bandeja, ` --minimized` (como el instalador).
pub fn autostart_command(exe: &Path, minimized: bool) -> String {
    let mut cmd = format!("\"{}\"", exe.display());
    if minimized {
        cmd.push(' ');
        cmd.push_str(MINIMIZED_ARG);
    }
    cmd
}

/// El comando lleva `--minimized` como argumento.
pub fn command_is_minimized(cmd: &str) -> bool {
    let rest = &cmd[command_exe_end(cmd)..];
    rest.split_whitespace()
        .any(|a| a.trim_matches('"').eq_ignore_ascii_case(MINIMIZED_ARG))
}

/// Ruta del programa de un comando de inicio, con o sin comillas.
pub fn command_exe(cmd: &str) -> String {
    let cmd = cmd.trim();
    if let Some(rest) = cmd.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("").trim().to_string();
    }
    cmd[..command_exe_end(cmd)].trim().to_string()
}

/// Donde termina la ruta del programa dentro del comando (despues de la comilla de cierre, o
/// despues de ".exe" si no lleva comillas).
fn command_exe_end(cmd: &str) -> usize {
    let trimmed_start = cmd.len() - cmd.trim_start().len();
    let body = &cmd[trimmed_start..];
    if let Some(rest) = body.strip_prefix('"') {
        return match rest.find('"') {
            Some(i) => trimmed_start + 1 + i + 1,
            None => cmd.len(),
        };
    }
    let lower = body.to_ascii_lowercase();
    match lower.find(".exe") {
        Some(i) => trimmed_start + i + 4,
        None => trimmed_start + body.find(char::is_whitespace).unwrap_or(body.len()),
    }
}

/// Primer byte de StartupApproved: par (0x02, 0x06) activo, impar (0x03, 0x07) pausado.
pub fn approved_flag(data: &[u8]) -> bool {
    data.first().is_none_or(|b| b % 2 == 0)
}

/// Lee si Windows abrira WinOptiAI al iniciar sesion (y con que comando).
pub fn read_own_autostart() -> OwnAutostart {
    let command = read_reg_values(RegHive::HKCU, RUN_KEY)
        .into_iter()
        .find(|v| v.name.eq_ignore_ascii_case(RUN_VALUE))
        .map(|v| v.value_str)
        .filter(|c| !c.trim().is_empty());
    let approved = read_reg_raw_values(RegHive::HKCU, APPROVED_KEY)
        .into_iter()
        .find(|v| v.name.eq_ignore_ascii_case(RUN_VALUE))
        .is_none_or(|v| approved_flag(&v.data));
    OwnAutostart { command, approved }
}

/// Activa (con este programa) o quita el inicio con Windows. Al activarlo tambien lo reanuda si
/// estaba pausado; al quitarlo borra el valor y su marca de pausa.
pub fn set_own_autostart(enable: bool, exe: &Path, minimized: bool) -> Result<(), String> {
    if enable {
        set_reg_string_value(
            RegHive::HKCU,
            RUN_KEY,
            RUN_VALUE,
            &autostart_command(exe, minimized),
        )?;
        if !read_own_autostart().approved {
            set_reg_binary_value(
                RegHive::HKCU,
                APPROVED_KEY,
                RUN_VALUE,
                &startup_approved_payload(true, None),
            )?;
        }
        Ok(())
    } else {
        delete_reg_value(RegHive::HKCU, RUN_KEY, RUN_VALUE)?;
        delete_reg_value(RegHive::HKCU, APPROVED_KEY, RUN_VALUE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_reads_the_same_command_as_the_installer() {
        let exe = Path::new(r"C:\Users\ana\AppData\Local\Programs\WinOptiAI\WinOptiAI.exe");
        let cmd = autostart_command(exe, true);
        assert_eq!(
            cmd,
            r#""C:\Users\ana\AppData\Local\Programs\WinOptiAI\WinOptiAI.exe" --minimized"#
        );
        assert!(command_is_minimized(&cmd));
        assert_eq!(command_exe(&cmd), exe.display().to_string());
        let plain = autostart_command(exe, false);
        assert!(!command_is_minimized(&plain));
        assert_eq!(command_exe(&plain), exe.display().to_string());

        // Rutas con espacios y sin comillas, y una carpeta que se llama como el argumento.
        let spaced = r"C:\Program Files\WinOptiAI\WinOptiAI.exe --minimized";
        assert_eq!(
            command_exe(spaced),
            r"C:\Program Files\WinOptiAI\WinOptiAI.exe"
        );
        assert!(command_is_minimized(spaced));
        let tricky = r#""C:\--minimized\WinOptiAI.exe""#;
        assert!(!command_is_minimized(tricky));
        assert_eq!(command_exe(tricky), r"C:\--minimized\WinOptiAI.exe");
    }

    #[test]
    fn active_means_registered_and_not_paused() {
        let paused = OwnAutostart {
            command: Some(r#""C:\x\WinOptiAI.exe" --minimized"#.into()),
            approved: false,
        };
        assert!(!paused.active() && paused.paused() && paused.minimized());
        assert_eq!(paused.exe_path().as_deref(), Some(r"C:\x\WinOptiAI.exe"));
        let on = OwnAutostart {
            approved: true,
            ..paused.clone()
        };
        assert!(on.active() && !on.paused());
        assert!(!OwnAutostart::default().active());
        assert!(approved_flag(&[]) && approved_flag(&[0x02, 0, 0]) && approved_flag(&[0x06]));
        assert!(!approved_flag(&[0x03, 1, 2]) && !approved_flag(&[0x07]));
        assert!(approved_flag(&startup_approved_payload(true, None)));
        assert!(!approved_flag(&startup_approved_payload(false, Some(1.0))));
    }

    #[test]
    fn reading_the_real_registry_never_fails() {
        // Solo lectura: que exista o no el valor depende de este equipo.
        let st = read_own_autostart();
        assert_eq!(st.active(), st.command.is_some() && st.approved);
    }
}
