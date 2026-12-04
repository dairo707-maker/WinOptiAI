use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=../../../assets/icons/winoptiai.ico");

    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        let ico = Path::new("../../../assets/icons/winoptiai.ico");
        if ico.exists() {
            res.set_icon(ico.to_str().unwrap_or(""));
        }
        res.set("CompanyName", "TRODAI");
        res.set("ProductName", "WinOptiAI");
        res.set(
            "FileDescription",
            "WinOptiAI - Optimizador de PC y Almacenamiento (Rust)",
        );
        res.set("LegalCopyright", "Copyright (c) TRODAI (Dairo)");
        // La version sale de rust/Cargo.toml (la misma que muestra la app y usa el instalador).
        let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
        let four_part = format!("{version}.0");
        res.set("FileVersion", &four_part);
        res.set("ProductVersion", &four_part);
        res.set("OriginalFilename", "WinOptiAI.exe");
        res.set("InternalName", "WinOptiAI");
        if let Err(e) = res.compile() {
            println!("cargo:warning=No se pudo incrustar recurso Win32: {e}");
        }
    }
}
