//! Empaquetado de la version Rust: compilacion por etapas para poder firmar entre una y otra,
//! ficha de version comprobada y firma local opcional (adaptado del PR de firma de la v0.6.10).
//! Ademas, los exe no dependen del runtime de Visual C++ (arrancan en un Windows recien instalado).

const BUILD: &str = include_str!("../../../scripts/build_rust_release.ps1");
const ISS: &str = include_str!("../../../../packaging/installer_rust.iss");
const APP_BUILD_RS: &str = include_str!("../../winopti-app/build.rs");
const CARGO_CONFIG: &str = include_str!("../../../.cargo/config.toml");
const APP_MAIN: &str = include_str!("../../winopti-app/src/main.rs");

/// Cuerpo de una funcion del script (desde su `function` hasta la siguiente o el `switch` final).
fn ps_function(name: &str) -> &'static str {
    let start = BUILD
        .find(&format!("function {name}"))
        .unwrap_or_else(|| panic!("falta la funcion {name}"));
    let rest = &BUILD[start + 1..];
    let end = ["\nfunction ", "\nswitch "]
        .iter()
        .filter_map(|m| rest.find(m))
        .min()
        .map_or(BUILD.len(), |e| start + 1 + e);
    &BUILD[start..end]
}

#[test]
fn build_script_is_ascii_and_has_three_stages() {
    // PowerShell 5.1 lee los .ps1 sin BOM como ANSI: una tilde romperia el script.
    assert!(
        BUILD.is_ascii(),
        "build_rust_release.ps1 debe quedar en ASCII"
    );
    assert!(BUILD.contains(r#"[ValidateSet("all", "apps", "installer", "manifest")]"#));
    assert!(BUILD.contains(r#"[string]$Stage = "all""#));
    for (stage, func) in [
        ("apps", "Invoke-AppsStage"),
        ("installer", "Invoke-InstallerStage"),
        ("manifest", "Invoke-ManifestStage"),
    ] {
        assert!(
            BUILD.contains(&format!("\"{stage}\" {{ {func} }}")),
            "{stage}"
        );
    }
    // Reglas antivirus de la v0.6.10 tambien en el script de compilacion. Los textos van por
    // partes: security_and_parity.rs revisa que ningun .rs los contenga escritos tal cual.
    let build = BUILD.to_ascii_lowercase();
    for banned in [
        concat!("-Encoded", "Command"),
        concat!("-ExecutionPolicy", " Bypass"),
        concat!("-WindowStyle", " Hidden"),
        concat!("task", "kill"),
        concat!("Add", "-Type"),
        concat!("vss", "admin"),
    ] {
        assert!(!build.contains(&banned.to_ascii_lowercase()), "{banned}");
    }
}

#[test]
fn apps_stage_checks_version_resource_and_signs_before_packaging() {
    let apps = ps_function("Invoke-AppsStage");
    assert!(apps.contains("cargo build --release -p winopti-app --offline"));
    assert!(apps.contains("$vi.ProductVersion -ne $FourPartVersion"));
    assert!(apps.contains(r#"$vi.ProductName -ne "WinOptiAI""#));
    let sign_app = apps
        .find("Invoke-LocalSign $AppExe")
        .expect("firma del exe");
    assert!(apps.contains("Invoke-LocalSign $PortablePath"));
    assert!(
        apps.find("Copy-Item -Path $built -Destination $AppExe")
            .unwrap()
            < sign_app
    );
    // La version de 4 partes del script es la que build.rs pone en el recurso del exe.
    assert!(BUILD.contains(r#"$FourPartVersion = "$Version.0""#));
    assert!(APP_BUILD_RS.contains(r#"format!("{version}.0")"#));
    assert!(APP_BUILD_RS.contains(r#"res.set("ProductName", "WinOptiAI")"#));
    assert!(APP_BUILD_RS.contains(r#"res.set("CompanyName", "TRODAI")"#));
}

#[test]
fn installer_packages_the_staged_exe_and_can_sign_with_inno() {
    let installer = ps_function("Invoke-InstallerStage");
    assert!(installer.contains(r#""/DRustReleaseExe=$AppExe""#));
    assert!(installer.contains(r#""/DSignToolName=winoptiai", "/Swinoptiai=$innoSign""#));
    let setup = ISS
        .split("[Setup]")
        .nth(1)
        .and_then(|s| s.split("[Languages]").next())
        .expect("seccion [Setup]");
    assert!(ISS.contains("#ifndef RustReleaseExe"));
    for line in [
        "#ifdef SignToolName",
        "SignTool={#SignToolName}",
        "SignedUninstaller=yes",
        "VersionInfoCompany=TRODAI",
        "VersionInfoProductName={#MyAppName}",
        "VersionInfoProductTextVersion={#MyAppVersion}.0",
        "VersionInfoVersion={#MyAppVersion}.0",
    ] {
        assert!(setup.contains(line), "{line}");
    }
}

#[test]
fn installer_waits_for_the_app_to_close_itself_when_updating() {
    // Prueba real del 04/12/2026: con AppMutex, el instalador revisaba el mutex apenas abria y
    // pedia "cierrelo ahora" aunque la app ya se estuviera cerrando para actualizar; si la
    // persona cancelaba, la app quedaba cerrada y sin actualizar. Ahora, en modo silencioso (el
    // del actualizador) espera hasta 30 s y solo entonces pregunta.
    assert!(
        !ISS.lines().any(|l| l.trim_start().starts_with("AppMutex=")),
        "AppMutex volvio a installer_rust.iss"
    );
    let code = ISS.split("\n[Code]").nth(1).expect("seccion [Code]");
    for part in [
        "function InitializeSetup(): Boolean;",
        "if WizardSilent() then\n    WaitForAppExit(30000);",
        "SetupMessage(msgSetupAppRunningError)",
        "function InitializeUninstall(): Boolean;",
        "SetupMessage(msgUninstallAppRunningError)",
        "if MsgBox(Msg, mbError, MB_OKCANCEL) <> IDOK then",
    ] {
        assert!(code.replace("\r\n", "\n").contains(part), "{part}");
    }
    // Mismo mutex en el instalador y en la app.
    let iss_name = code
        .split("AppMutexName = '")
        .nth(1)
        .and_then(|s| s.split('\'').next())
        .expect("AppMutexName");
    let app_name = APP_MAIN
        .split("const SINGLE_INSTANCE_MUTEX: &str = \"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("SINGLE_INSTANCE_MUTEX")
        .replace("\\\\", "\\");
    assert_eq!(iss_name, app_name);
    // La app se cierra sola en cuanto el instalador abre (ver about_updater_dialog::poll_bg).
    assert!(APP_MAIN
        .replace("\r\n", "\n")
        .contains("if self.about_updater.poll_bg() {\n            self.perform_clean_exit(ctx);"));
    // Y el instalador la vuelve a abrir al terminar en modo silencioso.
    assert!(ISS.contains(r#"Filename: "{app}\{#MyAppExeName}"; Flags: nowait skipifnotsilent"#));
}

#[test]
fn open_with_windows_is_owned_by_the_app_after_the_first_install() {
    let iss = ISS.replace("\r\n", "\n");
    // La casilla del asistente solo aparece en una instalacion nueva: una actualizacion silenciosa
    // (la de Acerca de) no vuelve a activar el inicio si la persona lo quito en Configuracion.
    let task = iss
        .lines()
        .find(|l| l.starts_with("Name: \"autostart\""))
        .expect("tarea autostart");
    assert!(task.ends_with("Check: IsFreshInstall"), "{task}");
    assert!(iss.contains("function IsFreshInstall(): Boolean;"));
    // Mismo valor que escribe la app (own_autostart.rs) y limpieza al desinstalar.
    let run_line = iss
        .lines()
        .find(|l| l.contains("Tasks: autostart"))
        .expect("valor Run del instalador");
    assert!(run_line.contains(r#"Subkey: "Software\Microsoft\Windows\CurrentVersion\Run""#));
    assert!(run_line.contains(r#"ValueName: "{#MyAppName}""#) && run_line.contains("--minimized"));
    for part in [
        "procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);",
        "RegDeleteValue(HKCU, RunKey, '{#MyAppName}');",
        "RegDeleteValue(HKCU, ApprovedKey, '{#MyAppName}');",
    ] {
        assert!(iss.contains(part), "{part}");
    }
    let own = include_str!("../../winopti-apps/src/own_autostart.rs");
    assert!(own.contains(
        r#"pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";"#
    ));
    assert!(own.contains(r#"pub const RUN_VALUE: &str = "WinOptiAI";"#));
    assert!(own.contains(r#"pub const MINIMIZED_ARG: &str = "--minimized";"#));
}

#[test]
fn local_signing_is_off_without_certificate_and_uses_sha256_with_timestamp() {
    let test = ps_function("Test-LocalSigning");
    assert!(test.contains("WINOPTIAI_SIGN_PFX") && test.contains("WINOPTIAI_SIGN_SHA1"));
    let sign = ps_function("Invoke-LocalSign");
    assert!(sign.contains("if (-not (Test-LocalSigning)) { return $false }"));
    let args = ps_function("Get-SignArgs");
    for part in [
        r#""/fd", "SHA256""#,
        r#""/td", "SHA256""#,
        r#""/tr""#,
        "http://timestamp.digicert.com",
    ] {
        assert!(args.contains(part), "{part}");
    }
    // Inno ya pone comillas a $f; las rutas con espacios van entre $q.
    let inno = ps_function("Get-InnoSignTool");
    assert!(inno.contains("' $f'") && inno.contains("'$q'"));
}

/// DLL que importa un ejecutable PE (tabla normal y diferida), en minusculas.
fn pe_imports(data: &[u8]) -> Vec<String> {
    let u16_at = |o: usize| usize::from(u16::from_le_bytes([data[o], data[o + 1]]));
    let u32_at =
        |o: usize| u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]) as usize;
    let pe = u32_at(0x3C);
    assert_eq!(&data[pe..pe + 4], b"PE\0\0", "no es un ejecutable PE");
    let opt = pe + 24;
    let opt_size = u16_at(pe + 20);
    // Los directorios de datos empiezan a 112 bytes en PE32+ (64 bits) y a 96 en PE32.
    let dirs = opt + if u16_at(opt) == 0x20B { 112 } else { 96 };
    // (direccion virtual, tamano, posicion en el archivo) de cada seccion.
    let sections: Vec<(usize, usize, usize)> = (0..u16_at(pe + 6))
        .map(|i| {
            let s = opt + opt_size + i * 40;
            (
                u32_at(s + 12),
                u32_at(s + 8).max(u32_at(s + 16)),
                u32_at(s + 20),
            )
        })
        .collect();
    let file_offset = |rva: usize| {
        sections
            .iter()
            .find(|(va, size, _)| (*va..va + size).contains(&rva))
            .map(|(va, _, raw)| rva - va + raw)
            .expect("direccion fuera de las secciones")
    };
    let name_at = |off: usize| {
        let len = data[off..].iter().position(|&b| b == 0).unwrap_or(0);
        String::from_utf8_lossy(&data[off..off + len]).to_ascii_lowercase()
    };
    let mut names = Vec::new();
    // Directorio 1: importaciones (descriptor de 20 bytes, nombre en +12).
    // Directorio 13: importaciones diferidas (descriptor de 32 bytes, nombre en +4).
    for (dir, desc_len, name_field) in [(1, 20, 12), (13, 32, 4)] {
        let rva = u32_at(dirs + dir * 8);
        if rva == 0 {
            continue;
        }
        let mut off = file_offset(rva);
        while data[off..off + desc_len].iter().any(|&b| b != 0) {
            names.push(name_at(file_offset(u32_at(off + name_field))));
            off += desc_len;
        }
    }
    names
}

#[test]
fn executables_do_not_need_the_visual_cpp_redistributable() {
    // Sin esto la app no arranca en un Windows 11 recien instalado: falta VCRUNTIME140.dll, que
    // trae el paquete Microsoft Visual C++ Redistributable y que el instalador no incluye.
    assert!(CARGO_CONFIG.contains(r#"[target.'cfg(all(windows, target_env = "msvc"))']"#));
    assert!(CARGO_CONFIG.contains(r#"rustflags = ["-C", "target-feature=+crt-static"]"#));
    // Las pruebas se compilan con las mismas banderas que la app: el exe de esta prueba lo demuestra.
    let exe = std::fs::read(std::env::current_exe().expect("ruta del exe")).expect("leer el exe");
    let imports = pe_imports(&exe);
    assert!(
        imports.iter().any(|d| d == "kernel32.dll"),
        "lectura de importaciones: {imports:?}"
    );
    // El runtime universal (api-ms-win-crt-*) es parte de Windows 10 y 11; estas DLL no.
    let redistributable: Vec<&String> = imports
        .iter()
        .filter(|d| d.starts_with("vcruntime") || d.starts_with("msvcp"))
        .collect();
    assert!(
        redistributable.is_empty(),
        "el exe depende del paquete Visual C++ Redistributable: {redistributable:?}"
    );
}
