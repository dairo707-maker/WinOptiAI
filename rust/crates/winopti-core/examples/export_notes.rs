//! Convierte un Markdown del repositorio en HTML legible y autonomo (sin recursos externos)
//! para acompanar al instalador: Novedades (CHANGELOG) y las guias de `docs/`.
//!
//! Uso (lo llama `rust/scripts/build_rust_release.ps1`):
//!   cargo run -p winopti-core --example export_notes -- <tipo> <entrada.md> <salida.html> <version>
//!
//! Tipos: `novedades`, `guia-instalacion`, `guia-bios`. Los titulos viven aqui (UTF-8) para
//! que el script de PowerShell siga siendo ASCII. El primer titulo `#` del archivo se omite
//! (el HTML trae su propio encabezado). En `novedades` la primera version del CHANGELOG debe
//! ser la que se esta empaquetando: si no, falla y no se genera un instalador con notas viejas.

use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use winopti_core::markdown::{
    parse, plain_text, to_html_document, version_heading, Block, HtmlDoc,
};

const FOOTER: &str = "Documento incluido con el instalador de WinOptiAI. Proyecto de código abierto (licencia MIT): github.com/dairo707-maker/WinOptiAI";

fn fail(msg: String) -> ExitCode {
    eprintln!("{msg}");
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let [kind, input, output, version] = args.as_slice() else {
        eprintln!("Uso: export_notes <novedades|guia-instalacion|guia-bios> <entrada.md> <salida.html> <version>");
        return ExitCode::from(2);
    };
    let (title, subtitle, from_versions) = match kind.as_str() {
        "novedades" => (
            "Novedades de WinOptiAI".to_string(),
            format!("Versión {version} y anteriores"),
            true,
        ),
        "guia-instalacion" => (
            "Guía de instalación".to_string(),
            format!("WinOptiAI {version}"),
            false,
        ),
        "guia-bios" => (
            "Guía térmica, drivers y BIOS (Lenovo 82FE)".to_string(),
            "Parámetros verificados en el equipo de referencia".to_string(),
            false,
        ),
        other => return fail(format!("Tipo desconocido: {other}")),
    };

    let md = match fs::read_to_string(input) {
        Ok(text) => text,
        Err(e) => return fail(format!("No se pudo leer {input}: {e}")),
    };
    let mut blocks = parse(&md);
    if matches!(blocks.first(), Some(Block::Heading { level: 1, .. })) {
        blocks.remove(0);
    }
    if from_versions {
        let first = blocks.iter().position(|b| {
            matches!(b, Block::Heading { level: 2, spans } if version_heading(&plain_text(spans)).is_some())
        });
        let Some(idx) = first else {
            return fail(format!("{input} no tiene versiones (## [x.y.z])"));
        };
        if let Block::Heading { spans, .. } = &blocks[idx] {
            let newest = version_heading(&plain_text(spans)).map(|v| v.0);
            if newest.as_deref() != Some(version.as_str()) {
                return fail(format!(
                    "La primera version de {input} es {newest:?}, pero se empaqueta la {version}: agregue su entrada al CHANGELOG"
                ));
            }
        }
        blocks.drain(..idx);
    }

    let html = to_html_document(
        &HtmlDoc {
            title: &title,
            subtitle: &subtitle,
            footer: FOOTER,
        },
        &blocks,
    );
    let out = Path::new(output);
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(e) = fs::create_dir_all(parent) {
            return fail(format!("No se pudo crear {}: {e}", parent.display()));
        }
    }
    if let Err(e) = fs::write(out, html) {
        return fail(format!("No se pudo escribir {}: {e}", out.display()));
    }
    println!("{} generado ({} bloques)", out.display(), blocks.len());
    ExitCode::SUCCESS
}
