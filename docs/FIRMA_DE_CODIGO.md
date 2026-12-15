# Firma de código gratuita con SignPath Foundation

Guía para Dairo. Explica por qué firmar, qué pide SignPath Foundation, qué te toca hacer a ti y cómo se conecta el workflow `.github/workflows/release.yml` cuando llegue la aprobación. Corresponde a la versión 1.0 en adelante (Rust).

> Requisitos revisados el 15/12/2026 en <https://signpath.org/terms>, <https://signpath.org/apply> y <https://docs.signpath.io/trusted-build-systems/github>. SignPath puede cambiarlos. Antes de enviar la solicitud, vuelve a leer la página de condiciones.

## 1. Por qué firmar

Un `.exe` sin firma no tiene editor verificable. SmartScreen muestra «Editor desconocido», y antivirus como Bitdefender ATC desconfían más de un programa anónimo que hace cambios en el sistema. Eso fue lo que pasó el 30/11/2026.

La firma Authenticode demuestra dos cosas: quién publica el archivo y que nadie lo modificó después de firmarlo. No es una garantía absoluta. SmartScreen además construye reputación con el tiempo y con las descargas, pero un instalador firmado parte de una posición mucho mejor.

**Qué ofrece SignPath Foundation:** un certificado de firma gratuito para proyectos de código abierto. El certificado está a nombre de **SignPath Foundation**, no de TRODAI ni de Dairo. En Windows, el editor que aparece es «SignPath Foundation». La fundación responde por el proceso: verifica que el binario sale del código público del repositorio, compilado en GitHub Actions.

## 2. Requisitos de elegibilidad y cómo cumple WinOptiAI

| Requisito de SignPath Foundation | Situación de WinOptiAI |
|---|---|
| Licencia aprobada por la OSI, sin licencia dual comercial, para **todos** los componentes | Cumple. La app es MIT. El exe lleva dentro sus bibliotecas de Rust (lista exacta con `cargo tree -e normal -p winopti-app`), todas con licencia aprobada por la OSI. La mayoría son MIT o Apache-2.0; las demás usan Unicode-3.0 (las bibliotecas ICU de Unicode), Zlib, BSD, ISC, BSL-1.0 o MPL-2.0 (resvg, que dibuja los iconos SVG). Las fuentes Space Grotesk y JetBrains Mono son OFL-1.1. Las fuentes que egui trae por defecto, entre ellas Ubuntu Light (su licencia no está aprobada por la OSI), ya no entran al exe: `rust/Cargo.toml` desactiva la opción `default_fonts` de egui y eframe, y la prueba `egui_default_fonts_stay_out_of_the_exe` falla si vuelven. |
| Sin código propietario, ni siquiera del propio autor | Cumple: todo el código está en el repositorio público. |
| Sin malware ni programas potencialmente no deseados (PUP) y sin herramientas de hacking | Cumple. Ojo: un optimizador que cierra procesos o borra archivos puede parecer PUP. Por eso cuentan las reglas antivirus de la v0.6.10, que la 1.0 mantiene, y que todo pida confirmación. |
| Mantenido activamente | Cumple: hay releases frecuentes (v0.6.3 a v0.6.10 en noviembre de 2026). |
| Ya publicado en la forma que se va a firmar | Cumple: `WinOptiAI-Setup.exe` y el portable ya están en GitHub Releases, con los mismos nombres en la 1.0. |
| Funcionalidad descrita en la página de descarga | El README describe las capacidades. Conviene que el texto del release diga qué hace la app. |
| Anunciar cambios al sistema y ofrecer desinstalación | La app pide confirmación antes de cambiar algo, y el instalador Inno tiene desinstalador. |
| **Política de firma de código** publicada en la página del proyecto | [`docs/CODE_SIGNING_POLICY.md`](CODE_SIGNING_POLICY.md), enlazada desde el README con el término «Code signing policy». |
| Roles del equipo: autores, revisores y aprobadores | En la política. Hoy Dairo cumple los tres roles. |
| Declaración de privacidad | En la política: qué conexiones hace la app y cuándo. |
| **MFA** (verificación en dos pasos) en GitHub y en SignPath para todo el equipo | **Te toca:** actívala en GitHub si no la tienes (ver paso 3.1). |
| Compilación en CI con origen verificable, en runners alojados por GitHub | Hecho: `release.yml` corre en `windows-latest` y SignPath verifica que el artefacto salió de ese workflow. |
| Aprobación manual de cada firma | Cada release requiere que alguien apruebe la solicitud en SignPath (ver sección 5). |

**Sobre builds reproducibles:** las páginas oficiales revisadas no exigen compilación reproducible bit a bit. Lo que SignPath sí exige es que el binario se compile en GitHub Actions desde el código del repositorio, y que el artefacto se suba como artefacto del workflow antes de pedir la firma. Ellos verifican ese origen con su conector de GitHub. El workflow fija las bibliotecas con `rust/Cargo.lock` (`cargo fetch --locked` y luego compilación sin red) y compila sin caché, así que dos compilaciones de la misma versión usan exactamente las mismas bibliotecas.

**Advertencia de la propia fundación:** no tienen obligación de aceptar ningún proyecto y no hay instancia de apelación. Si rechazan la solicitud, la alternativa es un certificado de pago, que puede ser de tipo OV (para organización) o una cuenta de Azure Trusted Signing.

## 3. Lo que tienes que hacer tú (Dairo)

Nadie puede hacer estos pasos por ti: son cuentas, verificaciones y aceptación de condiciones a tu nombre.

### 3.1 Antes de la solicitud
1. **Activa la verificación en dos pasos en GitHub:** en *Settings*, entra a *Password and authentication* y luego a *Two-factor authentication*. Usa una app autenticadora o una llave de seguridad.
2. **Fusiona en `main`** la versión actual (1.0.2) y este cambio, para que la política de firma y el workflow queden en la rama principal. SignPath revisa el repositorio público.
3. **Ejecuta una vez el workflow sin firma:** en la pestaña *Actions* de GitHub, elige «Release (firma SignPath)», pulsa *Run workflow* y deja `sign` desmarcado. Comprueba que termina en verde y que el artefacto `WinOptiAI-<versión>-Windows-x64-sin-firma` trae el instalador y el portable. Así demuestras que la compilación en CI funciona.
4. Revisa [`docs/CODE_SIGNING_POLICY.md`](CODE_SIGNING_POLICY.md). Si alguien más llega a tener permiso de escritura en el repositorio, agrégalo a la tabla de roles.

### 3.2 Solicitud
5. Entra a <https://signpath.org/apply> y llena el formulario. Datos útiles:
   - **Proyecto:** WinOptiAI
   - **Repositorio:** `https://github.com/dairo707-maker/WinOptiAI`
   - **Licencia:** MIT
   - **Página de descarga:** `https://github.com/dairo707-maker/WinOptiAI/releases`
   - **Política de firma:** `https://github.com/dairo707-maker/WinOptiAI/blob/main/docs/CODE_SIGNING_POLICY.md`
   - **Sistema de compilación:** GitHub Actions (runners `windows-latest` alojados por GitHub), workflow `.github/workflows/release.yml`
   - **Qué se firma:** `WinOptiAI.exe` (la app instalada), `WinOptiAI-Portable.exe` y `WinOptiAI-Setup.exe` (instalador Inno Setup)
   - **Descripción breve (en inglés):** *"Open-source Windows 11 PC and storage optimizer, written in Rust (a single native executable). Every destructive action asks for confirmation and goes through a restorable quarantine. Built from source on GitHub-hosted runners."*
6. Acepta las condiciones solo después de leerlas. Quedas comprometido a cumplir la política de firma.

### 3.3 Si aprueban
7. SignPath te crea una organización en <https://app.signpath.io>. Inicia sesión y **activa MFA también en SignPath**.
8. Instala la **GitHub App de SignPath** en el repositorio si te lo piden. La conexión de GitHub (*Trusted Build System*) normalmente la configura SignPath para proyectos de la fundación; si no, sigue <https://docs.signpath.io/trusted-build-systems/github>.
9. En SignPath crea o confirma:
   - Proyecto con slug `winoptiai`, ligado al repositorio.
   - Dos **Artifact configurations**: `apps`, con el contenido de [`packaging/signpath/apps.xml`](../packaging/signpath/apps.xml), y `setup`, con [`packaging/signpath/setup.xml`](../packaging/signpath/setup.xml).
   - **Signing policy** de release, que usa el certificado de la fundación, con aprobación manual y tú como aprobador. El slug lo define SignPath, por ejemplo `release-signing`.
   - Un **usuario de CI** (*CI user*) con permiso de *submitter* en esa política. Genera su **API token** y cópialo: solo se muestra una vez.
10. En GitHub, en *Settings*, entra a *Environments* y crea el entorno **`firma-signpath`** (el workflow lo usa con ese nombre exacto; si ya corriste el workflow, GitHub lo creó vacío y solo tienes que configurarlo):
    - En **Deployment branches and tags**, elige *Selected branches and tags* y agrega solo `main`. Así ninguna otra rama puede usar el token, aunque alguien lance el workflow desde ella.
    - Activa **Required reviewers** y ponte a ti. Cada ejecución del workflow espera tu aprobación antes de empezar.
    - En **Environment secrets**, crea `SIGNPATH_API_TOKEN` con el token del paso anterior. Va en el entorno y **no** en los secretos del repositorio: así solo lo recibe el job de firma que corre desde `main`.
11. En *Settings*, entra a *Secrets and variables* y luego a *Actions*. En **Variables**, crea:

    | Variable | Valor |
    |---|---|
    | `SIGNPATH_ORGANIZATION_ID` | ID de la organización (está en la URL o en la configuración de SignPath) |
    | `SIGNPATH_PROJECT_SLUG` | `winoptiai` (o el que te asignen) |
    | `SIGNPATH_SIGNING_POLICY_SLUG` | slug de la política de release |
    | `SIGNPATH_ARTIFACT_CONFIG_APPS` | `apps` |
    | `SIGNPATH_ARTIFACT_CONFIG_SETUP` | `setup` |

    El token es secreto. Los IDs y slugs no lo son, por eso van como variables.
12. **Agrega al README y a las notas de cada release** la frase exigida (está lista en la política, sección «After approval»): *"Free code signing provided by SignPath.io, certificate by SignPath Foundation"*, con enlaces a <https://about.signpath.io> y <https://signpath.org>. No la publiques antes de la aprobación: sería falsa.

## 4. Cómo funciona el workflow `release.yml`

Se ejecuta **solo a mano**, con `workflow_dispatch`. **No publica releases**: deja los archivos como artefacto del workflow, y tú los descargas, los revisas y los subes al release como hasta ahora.

1. Formato, clippy y pruebas automáticas.
2. `build_rust_release.ps1 -Stage apps`: compila el exe, comprueba sus propiedades (nombre, empresa y versión) y deja `dist_rust\app\WinOptiAI.exe`, `WinOptiAI-Portable.exe` y las notas en HTML.
3. Firma 1 (configuración `apps`): `WinOptiAI.exe` de la app y el portable.
4. `build_rust_release.ps1 -Stage installer`: `WinOptiAI-Setup.exe`, que ya lleva dentro el `WinOptiAI.exe` firmado.
5. Firma 2 (configuración `setup`): `WinOptiAI-Setup.exe`.
6. `build_rust_release.ps1 -Stage manifest`: `SHA256SUMS.txt` con los binarios finales.
7. Artefacto `WinOptiAI-<versión>-Windows-x64-firmado`, con el instalador, el portable, `SHA256SUMS.txt` y las notas en HTML.

- La versión sale de `[workspace.package]` en `rust/Cargo.toml`. SignPath recibe la versión de cuatro partes (por ejemplo `1.0.0.0`), que es la que llevan el exe y el instalador en sus propiedades.
- Si marcas `sign` pero faltan las variables, el workflow avisa y compila sin firma.
- Solo se firma desde `main`. Si lo lanzas desde otra rama con `sign` marcado, avisa y compila sin firma; con el entorno `firma-signpath` configurado (paso 10), desde otra rama ni siquiera arranca. Para compilar sin firma desde otra rama está el workflow `build-release.yml`.
- Cada paso de firma comprueba con `Get-AuthenticodeSignature` que el archivo quedó firmado; si no, falla.
- El resumen del workflow muestra el estado de firma y el tamaño de cada archivo.

## 5. Cada vez que publiques una versión firmada

1. Sube la versión en `rust/Cargo.toml`, agrega su entrada al inicio de `CHANGELOG.md` (la app muestra esas notas en Novedades) y fusiona a `main`.
2. En la pestaña *Actions* de GitHub, elige «Release (firma SignPath)», pulsa *Run workflow*, deja la rama `main`, marca **sign** y ejecútalo. GitHub te pide aprobar el entorno `firma-signpath` (botón *Review deployments*): apruébalo para que empiece.
3. Te llegarán **dos solicitudes** de aprobación en SignPath, una por cada firma. Ábrelas en <https://app.signpath.io> y apruébalas. El workflow espera hasta 1 hora por cada una.
4. Descarga el artefacto `...-firmado`. En tu PC, comprueba la firma con PowerShell:

   ```powershell
   Get-AuthenticodeSignature .\WinOptiAI-Setup.exe | Format-List Status, SignerCertificate
   ```

5. Haz la prueba del portable, como siempre, y crea el release a mano con `gh release create ... --notes-file`.

## 6. Firma local con certificado propio (opcional)

`rust\scripts\build_rust_release.ps1` también firma en tu PC si algún día tienes un certificado (`.pfx` o instalado en Windows):

```powershell
$env:WINOPTIAI_SIGN_PFX = "C:\ruta\certificado.pfx"   # o $env:WINOPTIAI_SIGN_SHA1 = "<huella>"
$env:WINOPTIAI_SIGN_PASS = "<contraseña del pfx>"       # solo si el pfx la tiene
powershell -NoProfile -File rust\scripts\build_rust_release.ps1
```

Con eso firma `dist_rust\app\WinOptiAI.exe` antes de empaquetarlo y también el portable. Además, Inno Setup recibe `/DSignToolName=winoptiai` y firma el instalador **y el desinstalador** (`SignedUninstaller=yes`); Inno verifica que la firma quedó puesta. Hace falta `signtool.exe`, que viene con el Windows SDK. El sello de tiempo usa `WINOPTIAI_SIGN_TSA`, que por defecto es DigiCert.

## 7. Limitaciones conocidas

- **Editor visible:** dirá «SignPath Foundation», no «TRODAI». El nombre del producto y la empresa siguen visibles en las *Propiedades* del archivo, pestaña *Detalles*.
- **Desinstalador (`unins000.exe`) sin firma en la vía SignPath:** Inno lo genera durante la compilación, y SignPath solo firma lo que sube el workflow. Se ejecuta desde la Configuración de Windows, en *Aplicaciones*, y no se descarga de Internet, así que SmartScreen no lo evalúa. Con certificado local sí queda firmado (sección 6).
- **Un solo ejecutable:** la versión Rust no trae DLL aparte (las bibliotecas y el runtime de C de Visual C++ van dentro del exe), así que todo lo que se instala y se ejecuta queda firmado, salvo el desinstalador en la vía SignPath.
- **SmartScreen:** la firma no da reputación instantánea. La reputación se acumula por certificado y por archivo, y el certificado de la fundación lo comparten muchos proyectos. Si después de firmar aparece una advertencia, reporta el archivo a Microsoft (ver [REPORTAR_FALSO_POSITIVO.md](REPORTAR_FALSO_POSITIVO.md)).
