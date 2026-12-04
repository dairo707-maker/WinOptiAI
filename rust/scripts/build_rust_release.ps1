# Compila WinOptiAI (Rust), genera las notas en HTML y empaqueta el instalador.
# Salida en dist_rust\: WinOptiAI-Setup.exe, WinOptiAI-Portable.exe, SHA256SUMS.txt y docs\*.html.
# Este archivo se mantiene en ASCII (PowerShell 5.1 lee los .ps1 sin BOM como ANSI).
#
# Etapas (-Stage), para poder firmar entre una y otra (ver docs\FIRMA_DE_CODIGO.md):
#   apps       compila el exe, verifica su recurso de version, genera las notas en HTML y deja
#              dist_rust\app\WinOptiAI.exe (el que empaqueta el instalador) y WinOptiAI-Portable.exe
#   installer  empaqueta WinOptiAI-Setup.exe con el dist_rust\app\WinOptiAI.exe que haya (firmado o no)
#   manifest   SHA256SUMS.txt con los binarios finales
#   all        las tres seguidas (por defecto)
#
# Firma local opcional, solo si algun dia hay certificado propio: WINOPTIAI_SIGN_PFX (y
# WINOPTIAI_SIGN_PASS si el pfx tiene clave) o WINOPTIAI_SIGN_SHA1 (certificado instalado en
# Windows); WINOPTIAI_SIGN_TSA cambia el sello de tiempo. Sin esas variables no se firma nada.
# En GitHub Actions firma SignPath entre etapas (.github\workflows\release.yml).
param(
    [ValidateSet("all", "apps", "installer", "manifest")]
    [string]$Stage = "all"
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$RustDir = Join-Path $RepoRoot "rust"
$DistDir = Join-Path $RepoRoot "dist_rust"
$AppDir = Join-Path $DistDir "app"
$DocsOut = Join-Path $DistDir "docs"
$AppExe = Join-Path $AppDir "WinOptiAI.exe"
$PortablePath = Join-Path $DistDir "WinOptiAI-Portable.exe"
$SetupPath = Join-Path $DistDir "WinOptiAI-Setup.exe"
$SumsPath = Join-Path $DistDir "SHA256SUMS.txt"

$env:PATH = (Join-Path $env:USERPROFILE ".cargo\bin") + ";" + $env:PATH
Set-Location $RustDir

# Version unica: [workspace.package] de rust/Cargo.toml (la misma que muestra la app).
$CargoToml = Get-Content (Join-Path $RustDir "Cargo.toml") -Raw
if ($CargoToml -notmatch '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
    throw "No se encontro la version en rust/Cargo.toml"
}
$Version = $Matches[1]
# build.rs de winopti-app pone ProductVersion = version + ".0" (la que valida SignPath).
$FourPartVersion = "$Version.0"
Write-Host "Version a empaquetar: $Version (recurso del exe: $FourPartVersion). Etapa: $Stage"

# ------------------------------------------------------------------ firma local (opcional)

function Find-SignTool {
    $cmd = Get-Command "signtool.exe" -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $kits = "C:\Program Files (x86)\Windows Kits\10\bin"
    if (Test-Path $kits) {
        $found = Get-ChildItem -Path $kits -Recurse -Filter "signtool.exe" -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    return $null
}

function Test-LocalSigning {
    return [bool](("$env:WINOPTIAI_SIGN_PFX").Trim() -or ("$env:WINOPTIAI_SIGN_SHA1").Trim())
}

# Argumentos de signtool sin el archivo: SHA-256, sello de tiempo RFC 3161, nombre y URL.
function Get-SignArgs {
    $tsa = ("$env:WINOPTIAI_SIGN_TSA").Trim()
    if (-not $tsa) { $tsa = "http://timestamp.digicert.com" }
    $signArgs = @("sign", "/fd", "SHA256", "/tr", $tsa, "/td", "SHA256",
        "/d", "WinOptiAI", "/du", "https://github.com/dairo707-maker/WinOptiAI")
    $pfx = ("$env:WINOPTIAI_SIGN_PFX").Trim()
    if ($pfx) {
        $signArgs += @("/f", $pfx)
        $pass = ("$env:WINOPTIAI_SIGN_PASS").Trim()
        if ($pass) { $signArgs += @("/p", $pass) }
    } else {
        $signArgs += @("/sha1", ("$env:WINOPTIAI_SIGN_SHA1").Trim())
    }
    return $signArgs
}

# Firma Authenticode local. Sin certificado configurado no hace nada y devuelve $false.
function Invoke-LocalSign([string]$Path) {
    if (-not (Test-LocalSigning)) { return $false }
    $signtool = Find-SignTool
    if (-not $signtool) {
        Write-Warning "Firma configurada pero no se encontro signtool.exe: $(Split-Path $Path -Leaf) queda sin firmar."
        return $false
    }
    $signArgs = Get-SignArgs
    & $signtool @signArgs $Path
    if ($LASTEXITCODE -ne 0) { throw "signtool fallo con $Path (codigo $LASTEXITCODE)" }
    Write-Host "Firmado: $(Split-Path $Path -Leaf)"
    return $true
}

# Valor para ISCC /Swinoptiai=...: Inno firma el instalador y su desinstalador. Inno cambia $f por
# la ruta del archivo ya entre comillas y $q por una comilla doble. $null si no hay firma local.
function Get-InnoSignTool {
    if (-not (Test-LocalSigning)) { return $null }
    $signtool = Find-SignTool
    if (-not $signtool) { return $null }
    $parts = @($signtool) + @(Get-SignArgs) | ForEach-Object {
        if ($_ -match ' ' -or $_ -eq '') { '$q' + $_ + '$q' } else { $_ }
    }
    return ($parts -join ' ') + ' $f'
}

# ------------------------------------------------------------------ etapas

function Invoke-AppsStage {
    Write-Host "[apps 1/4] Compilando winopti-app.exe (--release --offline)..."
    cargo build --release -p winopti-app --offline
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $built = Join-Path $RustDir "target\release\winopti-app.exe"
    if (-not (Test-Path $built)) { throw "No se encontro $built" }

    # Sin este recurso SignPath rechaza el archivo y los antivirus desconfian mas.
    Write-Host "[apps 2/4] Verificando el recurso de version (editor, producto y version)..."
    $vi = (Get-Item $built).VersionInfo
    if ($vi.ProductName -ne "WinOptiAI" -or $vi.CompanyName -ne "TRODAI" -or $vi.ProductVersion -ne $FourPartVersion) {
        throw ("Recurso de version inesperado: '{0}' '{1}' '{2}' (se esperaba WinOptiAI, TRODAI, {3})" -f
            $vi.ProductName, $vi.CompanyName, $vi.ProductVersion, $FourPartVersion)
    }

    Write-Host "[apps 3/4] Generando Novedades y guias en HTML (formato de lectura)..."
    if (Test-Path $DocsOut) { Remove-Item -Recurse -Force $DocsOut }
    $Docs = @(
        @{ Kind = "novedades"; Src = "CHANGELOG.md"; Out = "Novedades.html" },
        @{ Kind = "guia-instalacion"; Src = "docs\INSTALL_GUIDE.md"; Out = "Guia-de-instalacion.html" },
        @{ Kind = "guia-bios"; Src = "docs\BIOS_AND_THERMAL_GUIDE_LENOVO_82FE.md"; Out = "Guia-termica-BIOS-Lenovo-82FE.html" }
    )
    foreach ($d in $Docs) {
        $src = Join-Path $RepoRoot $d.Src
        $dst = Join-Path $DocsOut $d.Out
        # Falla si la primera version del CHANGELOG no es la que se empaqueta.
        cargo run --release -q -p winopti-core --example export_notes --offline -- $d.Kind $src $dst $Version
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "[apps 4/4] Dejando dist_rust\app\WinOptiAI.exe y WinOptiAI-Portable.exe..."
    New-Item -ItemType Directory -Path $AppDir -Force | Out-Null
    Copy-Item -Path $built -Destination $AppExe -Force
    Copy-Item -Path $built -Destination $PortablePath -Force
    # Firma local opcional antes de empaquetar: el instalador lleva dentro el exe ya firmado.
    $null = Invoke-LocalSign $AppExe
    $null = Invoke-LocalSign $PortablePath
}

function Invoke-InstallerStage {
    if (-not (Test-Path $AppExe)) { throw "Falta $AppExe : corre antes la etapa apps" }
    $IsccCandidates = @(
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"),
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe"
    )
    $Iscc = $IsccCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $Iscc) {
        # En otros equipos (por ejemplo GitHub Actions) ISCC puede estar solo en el PATH.
        $IsccCmd = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
        if ($IsccCmd) { $Iscc = $IsccCmd.Source }
    }
    if (-not $Iscc) {
        throw "No se encontro Inno Setup 6 (ISCC.exe)"
    }

    New-Item -ItemType Directory -Path $DistDir -Force | Out-Null
    Write-Host "[installer] Empaquetando WinOptiAI-Setup.exe con Inno Setup 6..."
    $IssPath = Join-Path $RepoRoot "packaging\installer_rust.iss"
    $isccArgs = @("/DMyAppVersion=$Version", "/DRustReleaseExe=$AppExe")
    $innoSign = Get-InnoSignTool
    if ($innoSign) {
        # Inno firma el instalador y el desinstalador, y comprueba que la firma quedo puesta.
        $isccArgs += @("/DSignToolName=winoptiai", "/Swinoptiai=$innoSign")
    }
    & $Iscc @isccArgs $IssPath
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    if (-not (Test-Path $SetupPath)) {
        throw "No se genero $SetupPath"
    }
}

function Invoke-ManifestStage {
    foreach ($f in @($SetupPath, $PortablePath)) {
        if (-not (Test-Path $f)) { throw "Falta $f : corre antes las etapas apps e installer" }
    }
    Write-Host "[manifest] Generando SHA256SUMS.txt..."
    $HashSetup = (Get-FileHash -Path $SetupPath -Algorithm SHA256).Hash.ToLower()
    $HashPortable = (Get-FileHash -Path $PortablePath -Algorithm SHA256).Hash.ToLower()
    $Lines = @(
        "$HashSetup  WinOptiAI-Setup.exe",
        "$HashPortable  WinOptiAI-Portable.exe"
    )
    Set-Content -Path $SumsPath -Value $Lines -Encoding ASCII
    Get-Item $SetupPath, $PortablePath, $SumsPath | Select-Object FullName, Length, LastWriteTime
}

switch ($Stage) {
    "apps" { Invoke-AppsStage }
    "installer" { Invoke-InstallerStage }
    "manifest" { Invoke-ManifestStage }
    default {
        Invoke-AppsStage
        Invoke-InstallerStage
        Invoke-ManifestStage
    }
}
