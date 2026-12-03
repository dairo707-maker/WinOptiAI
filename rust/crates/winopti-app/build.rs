use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=../../../assets/icons/winoptiai.ico");
    println!("cargo:rerun-if-changed=../../../VERSION");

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
        res.set("FileVersion", "1.0.0.0");
        res.set("ProductVersion", "1.0.0.0");
        if let Err(e) = res.compile() {
            println!("cargo:warning=No se pudo incrustar recurso Win32: {e}");
        }
    }
}
