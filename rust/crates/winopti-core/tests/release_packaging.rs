//! Empaquetado de la version Rust: compilacion por etapas para poder firmar entre una y otra,
//! ficha de version comprobada y firma local opcional (adaptado del PR de firma de la v0.6.10).

const BUILD: &str = include_str!("../../../scripts/build_rust_release.ps1");
const ISS: &str = include_str!("../../../../packaging/installer_rust.iss");
const APP_BUILD_RS: &str = include_str!("../../winopti-app/build.rs");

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
    // Reglas antivirus de la v0.6.10 tambien en el script de compilacion.
    for banned in [
        "-EncodedCommand",
        "-ExecutionPolicy Bypass",
        "-WindowStyle Hidden",
        "taskkill",
        "Add-Type",
    ] {
        assert!(!BUILD.contains(banned), "{banned}");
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
