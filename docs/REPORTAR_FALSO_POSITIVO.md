# Cómo reportar un falso positivo de antivirus

Guía breve para cuando Bitdefender, Microsoft Defender o SmartScreen bloqueen WinOptiAI aunque el archivo sea legítimo.

> Páginas oficiales verificadas el 02/12/2026. Si alguna cambió, búscala desde el sitio de soporte del fabricante. No uses enlaces que lleguen por correo.

## Antes de reportar

1. **Usa el binario más reciente**, descargado de <https://github.com/dairo707-maker/WinOptiAI/releases>. Desde la v0.6.10 se quitaron los patrones que activaron Bitdefender ATC el 30/11/2026, y la versión 1.0 (Rust) mantiene esas reglas. Reportar una versión vieja no sirve.
2. **Comprueba el hash** contra `SHA256SUMS.txt` del mismo release:

   ```powershell
   Get-FileHash .\WinOptiAI-Setup.exe -Algorithm SHA256
   ```

3. **Anota el nombre exacto de la detección**, por ejemplo `Atc4.Detection` o `Trojan:Win32/...`, junto con la fecha y la hora, y toma una captura de pantalla del aviso.
4. **Tamaños:** desde la versión 1.0 el instalador pesa unos 7 MB y el portable unos 15 MB, así que los dos caben en los formularios de abajo sin comprimirlos.

## Bitdefender

**Formulario oficial:** <https://www.bitdefender.com/submit/>. Es la página «Sample or URL Submit»; para empresas también existe <https://www.bitdefender.com/business/submit>.

1. Elige tu producto Bitdefender y la categoría **False Positive**.
2. Escribe el **nombre de la detección** y adjunta las **capturas** (jpg, png o gif).
3. Adjunta el archivo. **Límite: 25 MB**, así que el instalador y el portable de la 1.0 caben. Si algún día pesara más, pega en el formulario el enlace de descarga del release de GitHub junto con el hash SHA-256.
4. Si la detección fue de **ATC (comportamiento)**, explica en pocas líneas qué hacía la app en ese momento, por ejemplo «AI Boost» o «Modo Enfoque». Aclara que desde la v0.6.10 la app ya no usa PowerShell codificado, `vssadmin` ni `taskkill`.
5. Bitdefender dice que corrige los falsos positivos confirmados en pocas horas, y la respuesta llega por correo.

Guía oficial para empresas (GravityZone): [«Resolving legitimate applications detected as threats»](https://www.bitdefender.com/business/support/en/77209-343054-resolving-legitimate-applications-detected-as-threats-by-bitdefender.html). Recomienda probar primero con una exclusión y enviar el archivo si eso no basta.

**Para recuperar el archivo en tu PC mientras tanto:** restáuralo desde la cuarentena de Bitdefender y agrega una excepción para la carpeta de instalación (`%LOCALAPPDATA%\Programs\WinOptiAI`) en la sección de excepciones del antivirus. El nombre exacto del menú cambia según la versión de Bitdefender. Hazlo solo si el hash coincide con el publicado.

## Microsoft Defender y SmartScreen (WDSI)

**Formulario oficial:** <https://www.microsoft.com/en-us/wdsi/filesubmission>
**Guía oficial:** <https://learn.microsoft.com/en-us/defender-xdr/submission-guide>

1. Inicia sesión con una cuenta Microsoft. Así puedes seguir el caso, y la guía oficial dice que no se puede enviar sin iniciar sesión.
2. En *Submit file as a*, elige **Software developer**: eres el autor y quieres validar la detección de tu propio programa.
3. En el producto, elige el que bloqueó el archivo: **Microsoft Defender Antivirus (Windows 11)**, **Microsoft Defender SmartScreen** o **Smart App Control**.
4. Sube el archivo. **Límite: 50 MB**: el instalador y el portable caben. Si algún día tuvieras que comprimirlo en ZIP, Microsoft pide cifrarlo con la contraseña `infected`.
5. En *What do you believe this file is?*, elige **Incorrectly detected as malware/malicious**.
6. Llena el **nombre de la detección** (obligatorio) y, si lo tienes, la versión de definiciones. La encuentras en *Seguridad de Windows*, dentro de *Protección antivirus y contra amenazas*, en *Actualizaciones de protección*.
7. En *Additional information*, escribe en inglés y en menos de 1.900 caracteres. Ejemplo:

   > *WinOptiAI is an open-source (MIT) Windows 11 PC optimizer written in Rust: https://github.com/dairo707-maker/WinOptiAI. This file is the official release vX.Y.Z, SHA-256 <hash>. It is built from source on GitHub Actions. It asks for confirmation before every change and moves deleted files to a restorable quarantine.*

8. Prioridad: **Medium**, que según Microsoft es revisión en pocos días. *High* es solo para emergencias.
9. Sigue el estado en <https://www.microsoft.com/wdsi/submissionhistory>. Cuando Microsoft limpie la detección, actualiza las definiciones de Defender (`Update-MpSignature` o *Buscar actualizaciones*) y vuelve a probar.

**SmartScreen («Windows protegió su PC»):** no es una detección de virus. Significa que el archivo todavía tiene poca reputación. Mejora con la firma de código (ver [FIRMA_DE_CODIGO.md](FIRMA_DE_CODIGO.md)) y con las descargas. Si el aviso persiste en un archivo ya firmado, envíalo por el mismo formulario y elige el producto *Microsoft Defender SmartScreen*.

## Después de cada release

Si un antivirus marca una versión nueva, repórtala apenas la publiques, con el mismo hash del `SHA256SUMS.txt`. Cada versión es un archivo distinto, así que la reputación y las exclusiones de una versión anterior no la cubren.
