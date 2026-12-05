//! Prueba real del actualizador con Internet. No corre en la suite normal; se lanza a mano:
//! `cargo test -p winopti-core --test updater_real_download -- --ignored --nocapture`.
//!
//! Lee el ultimo release publicado en GitHub, baja `SHA256SUMS.txt` y el instalador a una carpeta
//! temporal y comprueba la huella SHA-256 con el mismo codigo del boton «Descargar e Instalar».
//! Borra todo al terminar y nunca ejecuta el instalador.

use winopti_core::updater::{check_for_updates, download_verified_setup, SETUP_ASSET_NAME};

#[test]
#[ignore = "usa Internet y baja el instalador publicado (unos 40 MB)"]
fn downloads_and_verifies_the_published_setup_without_running_it() {
    // Una version vieja a proposito, para que el ultimo release cuente como actualizacion.
    let (ok, info, msg) = check_for_updates("0.0.1");
    assert!(ok, "{msg}");
    let info = info.expect("datos del release");
    assert!(info.update_available, "{msg}");
    assert!(
        info.setup_url.is_some(),
        "el release {} no trae {SETUP_ASSET_NAME}",
        info.tag
    );

    let dir =
        std::env::temp_dir().join(format!("winoptiai-prueba-descarga-{}", std::process::id()));
    let mut steps: Vec<(u8, String)> = Vec::new();
    let result = download_verified_setup(&info, &dir, |pct, txt: &str| {
        steps.push((pct, txt.to_string()))
    });
    let size = result
        .as_ref()
        .ok()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .unwrap_or(0);
    // Se borra antes de cualquier comprobacion: nunca queda el instalador en la carpeta temporal.
    let _ = std::fs::remove_dir_all(&dir);
    let path = result.unwrap_or_else(|e| panic!("{e}"));

    println!(
        "{} descargado y verificado: {size} bytes ({})",
        info.tag,
        path.display()
    );
    assert!(size > 1_000_000, "{size} bytes");
    assert!(steps.iter().any(|(p, _)| *p == 88), "{steps:?}");
    assert!(
        steps.iter().any(|(p, _)| *p == 85),
        "faltó el 100 % de la descarga: {steps:?}"
    );
    assert!(!dir.exists(), "la carpeta temporal debe quedar borrada");
}
