//! Ejecutor unico de PowerShell compatible con antivirus (reglas Bitdefender ATC v0.6.10).
//! Prohibido usar flags de evasion u ofuscacion de comandos.

use std::os::windows::process::CommandExt;
use std::process::Command;

use thiserror::Error;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const MAX_SCRIPT_CHARS: usize = 24_000;

pub const FORBIDDEN_PS_FLAGS: &[&str] = &[
    "-encodedcommand",
    "-enc ",
    "-executionpolicy bypass",
    "-windowstyle hidden",
    "add-type",
];

#[derive(Debug, Clone)]
pub struct PsResult {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Error)]
pub enum PsError {
    #[error("Patron no permitido en scripts de WinOptiAI: {0}")]
    ForbiddenPattern(String),
    #[error("Script demasiado largo ({0} caracteres)")]
    TooLong(usize),
}

pub fn check_script(script: &str) -> Result<(), PsError> {
    let low = script.to_ascii_lowercase();
    for flag in FORBIDDEN_PS_FLAGS {
        if low.contains(flag) {
            return Err(PsError::ForbiddenPattern(flag.trim().to_string()));
        }
    }
    if script.len() > MAX_SCRIPT_CHARS {
        return Err(PsError::TooLong(script.len()));
    }
    Ok(())
}

pub fn ps_single_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

pub fn run_ps(script: &str) -> Result<PsResult, PsError> {
    check_script(script)?;
    let full = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n{}\n",
        script.trim()
    );
    match Command::new("powershell.exe")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &full,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(out) => Ok(PsResult {
            returncode: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).to_string(),
            stderr: String::from_utf8_lossy(&out.stderr).to_string(),
        }),
        Err(e) => Ok(PsResult {
            returncode: -3,
            stdout: String::new(),
            stderr: e.to_string(),
        }),
    }
}
