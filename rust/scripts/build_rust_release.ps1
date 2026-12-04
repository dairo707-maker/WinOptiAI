$ErrorActionPreference = "Stop"

# Compila WinOptiAI (Rust), genera las notas en HTML y empaqueta el instalador.
# Salida en dist_rust\: WinOptiAI-Setup.exe, WinOptiAI-Portable.exe, SHA256SUMS.txt y docs\*.html.
# Este archivo se mantiene en ASCII (PowerShell 5.1 lee los .ps1 sin BOM como ANSI).

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$RustDir = Join-Path $RepoRoot "rust"
$DistDir = Join-Path $RepoRoot "dist_rust"
$DocsOut = Join-Path $DistDir "docs"

$env:PATH = (Join-Path $env:USERPROFILE ".cargo\bin") + ";" + $env:PATH
Set-Location $RustDir

# Version unica: [workspace.package] de rust/Cargo.toml (la misma que muestra la app).
$CargoToml = Get-Content (Join-Path $RustDir "Cargo.toml") -Raw
if ($CargoToml -notmatch '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
    throw "No se encontro la version en rust/Cargo.toml"
}
$Version = $Matches[1]
Write-Host "Version a empaquetar: $Version"

Write-Host "[1/5] Compilando winopti-app.exe (--release --offline)..."
cargo build --release -p winopti-app --offline
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$ExePath = Join-Path $RustDir "target\release\winopti-app.exe"
if (-not (Test-Path $ExePath)) {
    throw "No se encontro $ExePath"
}

Write-Host "[2/5] Generando Novedades y guias en HTML (formato de lectura)..."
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

Write-Host "[3/5] Empaquetando WinOptiAI-Setup.exe con Inno Setup 6..."
$IssPath = Join-Path $RepoRoot "packaging\installer_rust.iss"
& $Iscc "/DMyAppVersion=$Version" $IssPath
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$SetupPath = Join-Path $DistDir "WinOptiAI-Setup.exe"
if (-not (Test-Path $SetupPath)) {
    throw "No se genero $SetupPath"
}

Write-Host "[4/5] Copiando WinOptiAI-Portable.exe (el mismo ejecutable, sin instalar)..."
$PortablePath = Join-Path $DistDir "WinOptiAI-Portable.exe"
Copy-Item -Path $ExePath -Destination $PortablePath -Force

Write-Host "[5/5] Generando SHA256SUMS.txt..."
$HashSetup = (Get-FileHash -Path $SetupPath -Algorithm SHA256).Hash.ToLower()
$HashPortable = (Get-FileHash -Path $PortablePath -Algorithm SHA256).Hash.ToLower()
$SumsPath = Join-Path $DistDir "SHA256SUMS.txt"
$Lines = @(
    "$HashSetup  WinOptiAI-Setup.exe",
    "$HashPortable  WinOptiAI-Portable.exe"
)
Set-Content -Path $SumsPath -Value $Lines -Encoding ASCII

Get-Item $SetupPath, $PortablePath, $SumsPath | Select-Object FullName, Length, LastWriteTime
