//! Controlador termico y de planes de energia: escribe con `powercfg.exe` (sin PowerShell) y
//! lee con la API nativa de Windows (`powrprof.dll`), que ve los ajustes ocultos en cualquier idioma.

use std::os::windows::process::CommandExt;
use std::process::Command;

use serde::{Deserialize, Serialize};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_win32::{active_power_scheme, read_power_setting};

const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
pub const PERFBOOSTMODE: &str = "be337238-0d82-4146-a960-4f3749d470c7";
pub const PERFEPP: &str = "36687f9e-e3a5-4dbf-b1dc-15eb381c6863";
pub const PROCTHROTTLEMAX: &str = "bc5038f7-23e0-4960-96da-33abaf5935ec";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThermalProfileSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub boost_ac: u32,
    pub boost_dc: u32,
    pub epp_ac: u32,
    pub epp_dc: u32,
    pub max_freq_pct_ac: u32,
    pub max_freq_pct_dc: u32,
    pub description: &'static str,
}

const PROFILES: [ThermalProfileSpec; 3] = [
    ThermalProfileSpec {
        key: "cool",
        label: "Frio / Silencioso",
        boost_ac: 3, // Enabled Efficient
        boost_dc: 0, // Disabled on battery
        epp_ac: 65,
        epp_dc: 80,
        max_freq_pct_ac: 99,
        max_freq_pct_dc: 85,
        description: "Evita picos termicos al compilar o navegar. Reduce temperatura ~10-18 C.",
    },
    ThermalProfileSpec {
        key: "balanced",
        label: "Equilibrado Pro",
        boost_ac: 4, // Efficient Aggressive
        boost_dc: 3, // Enabled Efficient
        epp_ac: 40,
        epp_dc: 60,
        max_freq_pct_ac: 100,
        max_freq_pct_dc: 95,
        description: "Balance ideal entre fluidez de escritorio, bateria y acustica.",
    },
    ThermalProfileSpec {
        key: "ai_local",
        label: "IA Local / Maximo",
        boost_ac: 2, // Aggressive
        boost_dc: 3,
        epp_ac: 15,
        epp_dc: 40,
        max_freq_pct_ac: 100,
        max_freq_pct_dc: 100,
        description: "Desbloquea turbo completo cuando ejecutas LLMs o Docker pesados en CA.",
    },
];

pub fn all_profiles() -> &'static [ThermalProfileSpec] {
    &PROFILES
}

pub fn get_profile_spec(key: &str) -> Option<&'static ThermalProfileSpec> {
    PROFILES.iter().find(|p| p.key == key)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivePowerStatus {
    pub active_scheme_guid: String,
    pub active_scheme_name: String,
    pub boost_ac: Option<u32>,
    pub boost_dc: Option<u32>,
    pub epp_ac: Option<u32>,
    pub epp_dc: Option<u32>,
    pub max_ac: Option<u32>,
    pub max_dc: Option<u32>,
}

fn run_powercfg(args: &[&str]) -> Result<String, String> {
    let out = Command::new("powercfg.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Error lanzando powercfg: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        let msg = if stderr.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            stderr.trim().to_string()
        };
        Err(msg)
    }
}

/// Extrae `(guid, nombre)` de la salida de `powercfg /getactivescheme` en cualquier idioma de Windows.
pub fn parse_active_scheme_output(stdout: &str) -> (String, String) {
    let line = stdout.trim();
    let guid = extract_guid(line).unwrap_or_default();
    let name = if let (Some(open), Some(close)) = (line.rfind('('), line.rfind(')')) {
        if close > open + 1 {
            line[open + 1..close].trim().to_string()
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    (guid, name)
}

fn extract_guid(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    if bytes.len() < 36 {
        return None;
    }
    for i in 0..=bytes.len() - 36 {
        let slice = &bytes[i..i + 36];
        if slice[8] == b'-'
            && slice[13] == b'-'
            && slice[18] == b'-'
            && slice[23] == b'-'
            && slice
                .iter()
                .enumerate()
                .all(|(idx, &b)| matches!(idx, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
        {
            return Some(lower[i..i + 36].to_string());
        }
    }
    None
}

/// Parsea valores AC y DC (`0x...`) de `powercfg /q <scheme> <subgroup> <setting>` independientemente del idioma.
pub fn parse_powercfg_indices(stdout: &str) -> (Option<u32>, Option<u32>) {
    let mut ac = None;
    let mut dc = None;
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        let lower = line.to_ascii_lowercase();
        // Windows en espanol: "Indice de configuracion de corriente alterna/continua actual".
        let is_ac = lower.contains(" ac ")
            || lower.contains(" ca ")
            || lower.contains("ac power setting")
            || lower.contains("alimentacion de ca")
            || lower.contains("alimentación de ca")
            || lower.contains("corriente alterna");
        let is_dc = lower.contains(" dc ")
            || lower.contains(" cc ")
            || lower.contains("dc power setting")
            || lower.contains("alimentacion de cc")
            || lower.contains("alimentación de cc")
            || lower.contains("corriente continua");
        if (is_ac || is_dc) && lower.contains("0x") {
            if let Some(pos) = lower.rfind("0x") {
                let hex_part: String = lower[pos + 2..]
                    .chars()
                    .take_while(|c| c.is_ascii_hexdigit())
                    .collect();
                if let Ok(val) = u32::from_str_radix(&hex_part, 16) {
                    if is_ac {
                        ac = Some(val);
                    } else if is_dc {
                        dc = Some(val);
                    }
                }
            }
        }
    }
    (ac, dc)
}

fn query_power_setting(scheme_guid: &str, setting_guid: &str) -> (Option<u32>, Option<u32>) {
    if scheme_guid.is_empty() {
        return (None, None);
    }
    // Lectura nativa primero: `powercfg /q` no muestra los ajustes ocultos (impulso, EPP).
    let native = read_power_setting(scheme_guid, SUB_PROCESSOR, setting_guid);
    if native.0.is_some() || native.1.is_some() {
        return native;
    }
    match run_powercfg(&["/q", scheme_guid, SUB_PROCESSOR, setting_guid]) {
        Ok(out) => parse_powercfg_indices(&out),
        Err(_) => (None, None),
    }
}

pub fn get_active_power_status() -> ActivePowerStatus {
    let mut status = ActivePowerStatus::default();
    if let Some((guid, name)) = active_power_scheme() {
        status.active_scheme_guid = guid;
        status.active_scheme_name = name;
    } else if let Ok(out) = run_powercfg(&["/getactivescheme"]) {
        let (guid, name) = parse_active_scheme_output(&out);
        status.active_scheme_guid = guid;
        status.active_scheme_name = name;
    }
    if !status.active_scheme_guid.is_empty() {
        let (b_ac, b_dc) = query_power_setting(&status.active_scheme_guid, PERFBOOSTMODE);
        let (e_ac, e_dc) = query_power_setting(&status.active_scheme_guid, PERFEPP);
        let (m_ac, m_dc) = query_power_setting(&status.active_scheme_guid, PROCTHROTTLEMAX);
        status.boost_ac = b_ac;
        status.boost_dc = b_dc;
        status.epp_ac = e_ac;
        status.epp_dc = e_dc;
        status.max_ac = m_ac;
        status.max_dc = m_dc;
    }
    status
}

pub fn apply_thermal_profile(profile_key: &str, engine: &mut SREPolicyEngine) -> (bool, String) {
    let Some(spec) = get_profile_spec(profile_key) else {
        return (false, format!("Perfil termico desconocido: {profile_key}"));
    };
    let status = get_active_power_status();
    if status.active_scheme_guid.is_empty() {
        return (
            false,
            "No se pudo obtener el plan de energia activo.".to_string(),
        );
    }
    let guid = &status.active_scheme_guid;
    let ops: [(&str, &str, u32); 6] = [
        ("/setacvalueindex", PERFBOOSTMODE, spec.boost_ac),
        ("/setdcvalueindex", PERFBOOSTMODE, spec.boost_dc),
        ("/setacvalueindex", PERFEPP, spec.epp_ac),
        ("/setdcvalueindex", PERFEPP, spec.epp_dc),
        ("/setacvalueindex", PROCTHROTTLEMAX, spec.max_freq_pct_ac),
        ("/setdcvalueindex", PROCTHROTTLEMAX, spec.max_freq_pct_dc),
    ];

    let mut errors = Vec::new();
    for (flag, setting, val) in ops {
        let v_str = val.to_string();
        if let Err(err) = run_powercfg(&[flag, guid, SUB_PROCESSOR, setting, &v_str]) {
            if !err.is_empty() {
                errors.push(err);
            }
        }
    }
    if let Err(err) = run_powercfg(&["/setactive", guid]) {
        errors.push(err);
    }

    if !errors.is_empty() {
        return (
            false,
            format!("Algunos ajustes powercfg fallaron: {}", errors[0]),
        );
    }

    // Verificacion por lectura (regla de la app): el perfil solo cuenta como aplicado si Windows
    // devuelve exactamente los valores escritos.
    let mismatches = verify_profile_applied(spec, &get_active_power_status());
    if !mismatches.is_empty() {
        return (
            false,
            format!(
                "Windows no conservo todos los valores del perfil '{}' ({}). Puede que una directiva de la organizacion los bloquee.",
                spec.label,
                mismatches.join(", ")
            ),
        );
    }

    engine.config.active_thermal_profile = spec.key.to_string();
    let _ = engine.save_config();
    let _ = engine.record_audit_event(
        "USER",
        "THERMAL_PROFILE",
        &format!(
            "Aplicado perfil '{}' en esquema {} ({})",
            spec.label, status.active_scheme_name, guid
        ),
        0.0,
    );

    (
        true,
        format!(
            "Perfil '{}' aplicado (EPP CA={}%, Boost CA={}, Max CPU CA={}%).",
            spec.label, spec.epp_ac, spec.boost_ac, spec.max_freq_pct_ac
        ),
    )
}

/// Ajustes del perfil que Windows no devolvio con el valor escrito (vacio = todo aplicado).
pub fn verify_profile_applied(
    spec: &ThermalProfileSpec,
    status: &ActivePowerStatus,
) -> Vec<String> {
    let checks = [
        ("impulso CA", status.boost_ac, spec.boost_ac),
        ("impulso bateria", status.boost_dc, spec.boost_dc),
        ("EPP CA", status.epp_ac, spec.epp_ac),
        ("EPP bateria", status.epp_dc, spec.epp_dc),
        ("CPU max. CA", status.max_ac, spec.max_freq_pct_ac),
        ("CPU max. bateria", status.max_dc, spec.max_freq_pct_dc),
    ];
    checks
        .iter()
        .filter(|(_, read, want)| *read != Some(*want))
        .map(|(label, read, want)| match read {
            Some(v) => format!("{label}: {v} en vez de {want}"),
            None => format!("{label}: sin lectura"),
        })
        .collect()
}

pub fn restore_windows_power_defaults(engine: &mut SREPolicyEngine) -> (bool, String) {
    match run_powercfg(&["/restoredefaultschemes"]) {
        Ok(_) => {
            engine.config.active_thermal_profile = "balanced".to_string();
            let _ = engine.save_config();
            let _ = engine.record_audit_event(
                "USER",
                "THERMAL_RESTORE_DEFAULTS",
                "Esquemas de energia de Windows restaurados a valores de fabrica",
                0.0,
            );
            (
                true,
                "Esquemas de energia restaurados a los valores predeterminados de Windows."
                    .to_string(),
            )
        }
        Err(err) => (
            false,
            if err.is_empty() {
                "No se pudieron restaurar los esquemas de energia.".to_string()
            } else {
                err
            },
        ),
    }
}
