//! Firma de codigo con SignPath Foundation (version Rust). El workflow de release es manual, corre
//! en runners alojados por GitHub, compila por etapas (apps, instalador, manifiesto), firma por
//! dentro y luego por fuera, y nunca publica. Las configuraciones de artefacto de SignPath apuntan
//! a los mismos archivos que sube el workflow, con la version de cuatro partes del exe.

const RELEASE_YML: &str = include_str!("../../../../.github/workflows/release.yml");
const APPS_XML: &str = include_str!("../../../../packaging/signpath/apps.xml");
const SETUP_XML: &str = include_str!("../../../../packaging/signpath/setup.xml");
const INSTALLER_ISS: &str = include_str!("../../../../packaging/installer_rust.iss");
const APP_BUILD_RS: &str = include_str!("../../winopti-app/build.rs");
const POLICY: &str = include_str!("../../../../docs/CODE_SIGNING_POLICY.md");
const GUIDE: &str = include_str!("../../../../docs/FIRMA_DE_CODIGO.md");
const README: &str = include_str!("../../../../README.md");

/// Posicion de `needle` en el workflow (falla si no esta).
fn pos(needle: &str) -> usize {
    RELEASE_YML
        .find(needle)
        .unwrap_or_else(|| panic!("release.yml no contiene {needle:?}"))
}

/// Posicion del paso que corre una etapa del script (no la del comentario del encabezado, que
/// tambien nombra las etapas).
fn stage(name: &str) -> usize {
    pos(&format!(
        "run: powershell -NoProfile -File scripts\\build_rust_release.ps1 -Stage {name}"
    ))
}

#[test]
fn release_workflow_is_manual_hosted_and_never_publishes() {
    let on_block = RELEASE_YML
        .split("\non:")
        .nth(1)
        .and_then(|rest| rest.split("\npermissions:").next())
        .expect("bloque on:");
    assert!(on_block.contains("workflow_dispatch"));
    for trigger in ["push:", "pull_request:", "release:", "schedule:"] {
        assert!(!on_block.contains(trigger), "{trigger}");
    }
    assert!(RELEASE_YML.contains("runs-on: windows-latest"));
    assert!(!RELEASE_YML.contains("self-hosted"));
    // Nunca publica (sin gh release, acciones de release ni permiso de escritura) y compila sin
    // cache: el binario que se firma sale entero del codigo y de Cargo.lock.
    for banned in [
        "gh release",
        "action-gh-release",
        "contents: write",
        "actions/cache",
    ] {
        assert!(!RELEASE_YML.contains(banned), "{banned}");
    }
    // Dependencias fijadas, revisiones y pruebas antes de compilar; etapas en orden.
    let tests = pos("cargo test --workspace --offline");
    assert!(pos("cargo fetch --locked") < pos("cargo fmt --all -- --check"));
    assert!(pos("cargo clippy --workspace --all-targets --offline -- -D warnings") < tests);
    assert!(tests < stage("apps"));
    assert!(stage("apps") < stage("installer"));
    assert!(stage("installer") < stage("manifest"));
    // Cada etapa corre una sola vez.
    assert_eq!(
        RELEASE_YML
            .matches("scripts\\build_rust_release.ps1 -Stage")
            .count(),
        3
    );
}

#[test]
fn signing_goes_inside_out_with_the_four_part_version() {
    // Firma 1 (exe de la app y portable) antes del instalador; firma 2 (instalador) antes del
    // manifiesto, para que SHA256SUMS.txt describa los archivos firmados.
    let sign_apps = pos("artifact-configuration-slug: ${{ vars.SIGNPATH_ARTIFACT_CONFIG_APPS }}");
    let sign_setup = pos("artifact-configuration-slug: ${{ vars.SIGNPATH_ARTIFACT_CONFIG_SETUP }}");
    assert!(stage("apps") < sign_apps && sign_apps < stage("installer"));
    assert!(stage("installer") < sign_setup && sign_setup < stage("manifest"));
    assert_eq!(
        RELEASE_YML
            .matches("signpath/github-action-submit-signing-request@v3")
            .count(),
        2
    );
    assert!(RELEASE_YML.contains("secrets.SIGNPATH_API_TOKEN"));
    // SignPath compara la version con las propiedades del exe y del instalador: X.Y.Z.0.
    assert_eq!(
        RELEASE_YML
            .matches("version: \"${{ steps.version.outputs.four }}\"")
            .count(),
        2
    );
    assert!(RELEASE_YML.contains("\"four=$v.0\""));
    assert!(APP_BUILD_RS.contains("res.set(\"ProductVersion\", &four_part)"));
    assert!(INSTALLER_ISS.contains("VersionInfoProductTextVersion={#MyAppVersion}.0"));
    // Cada archivo firmado se comprueba antes de seguir.
    assert!(RELEASE_YML.matches("Get-AuthenticodeSignature").count() >= 3);
}

#[test]
fn signpath_configurations_match_the_uploaded_files() {
    // El zip de la firma 1 tiene la raiz en dist_rust/ (raiz comun de los dos archivos subidos).
    for uploaded in [
        "dist_rust/app/WinOptiAI.exe",
        "dist_rust/WinOptiAI-Portable.exe",
        "path: dist_rust/WinOptiAI-Setup.exe",
        "Copy-Item signed-apps/app/WinOptiAI.exe dist_rust/app/WinOptiAI.exe",
        "Copy-Item signed-apps/WinOptiAI-Portable.exe dist_rust/WinOptiAI-Portable.exe",
        "Copy-Item signed-setup/WinOptiAI-Setup.exe dist_rust/WinOptiAI-Setup.exe",
    ] {
        assert!(RELEASE_YML.contains(uploaded), "{uploaded}");
    }
    assert!(APPS_XML.contains(r#"path="app/WinOptiAI.exe""#));
    assert!(APPS_XML.contains(r#"path="WinOptiAI-Portable.exe""#));
    assert!(SETUP_XML.contains(r#"path="WinOptiAI-Setup.exe""#));
    for xml in [APPS_XML, SETUP_XML] {
        assert!(xml.contains(r#"product-name="WinOptiAI""#));
        assert!(xml.contains(r#"product-version="${version}""#));
        assert!(xml.contains(r#"<parameter name="version" required="true" />"#));
        assert!(xml.contains("<authenticode-sign />"));
    }
}

#[test]
fn signing_policy_is_linked_and_describes_the_rust_build() {
    assert!(README.contains("[Code signing policy](docs/CODE_SIGNING_POLICY.md)"));
    assert!(README.contains("(docs/REPORTAR_FALSO_POSITIVO.md)"));
    for fact in [
        ".github/workflows/release.yml",
        "rust/Cargo.lock",
        "rust/scripts/build_rust_release.ps1",
        "packaging/installer_rust.iss",
        "every 12 hours",
        "never sent automatically",
    ] {
        assert!(POLICY.contains(fact), "{fact}");
    }
    // Lo que la version 0.6 en Python tenia y la 1.0 ya no, no se declara.
    for gone in [
        "connects to Microsoft Graph",
        "PyInstaller",
        "uv.lock",
        "build_exe.py",
        "DPAPI",
        "onedir",
    ] {
        assert!(!POLICY.contains(gone), "politica: {gone}");
        assert!(!GUIDE.contains(gone), "guia: {gone}");
    }
}

#[test]
fn signing_only_from_main_in_a_protected_environment() {
    // Revision de seguridad del 04/12/2026: workflow_dispatch se puede lanzar desde cualquier
    // rama. La firma exige main y el job corre en el entorno protegido firma-signpath, el unico
    // lugar donde vive el token de SignPath (solo rama main y aprobacion del propietario).
    let sign_enabled = RELEASE_YML
        .lines()
        .find(|l| l.trim_start().starts_with("SIGN_ENABLED:"))
        .expect("SIGN_ENABLED");
    assert!(sign_enabled.contains("inputs.sign"), "{sign_enabled}");
    assert!(
        sign_enabled.contains("github.ref == 'refs/heads/main'"),
        "{sign_enabled}"
    );
    // A nivel del job (4 espacios); lines() quita el \r de los finales CRLF.
    assert!(RELEASE_YML
        .lines()
        .any(|l| l == "    environment: firma-signpath"));
    assert!(RELEASE_YML.contains("if: inputs.sign && github.ref != 'refs/heads/main'"));
    // El token solo se usa en los dos pasos de firma, y cada paso depende de SIGN_ENABLED.
    assert_eq!(RELEASE_YML.matches("secrets.").count(), 2);
    for step in RELEASE_YML.split("\n      - name: ") {
        if step.contains("secrets.SIGNPATH_API_TOKEN") {
            assert!(step.contains("if: env.SIGN_ENABLED == 'true'"), "{step}");
        }
    }
    // Ningun dato de la rama o del evento entra tal cual a un script.
    for risky in [
        "${{ github.ref_name",
        "${{ github.head_ref",
        "${{ github.event.",
    ] {
        assert!(!RELEASE_YML.contains(risky), "{risky}");
    }
    // La guia dice como configurar el entorno y la politica lo declara.
    for fact in [
        "`firma-signpath`",
        "Required reviewers",
        "Environment secrets",
        "Review deployments",
    ] {
        assert!(GUIDE.contains(fact), "guia: {fact}");
    }
    assert!(POLICY.contains("protected GitHub environment `firma-signpath`"));
}
