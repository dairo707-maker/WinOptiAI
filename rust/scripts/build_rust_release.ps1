$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$RustDir = Join-Path $RepoRoot "rust"
$DistDir = Join-Path $RepoRoot "dist_rust"

$env:PATH = (Join-Path $env:USERPROFILE ".cargo\bin") + ";" + $env:PATH
Set-Location $RustDir

Write-Host "[1/3] Compilando winopti-app.exe (--release --offline)..."
cargo build --release -p winopti-app --offline
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$ExePath = Join-Path $RustDir "target\release\winopti-app.exe"
if (-not (Test-Path $ExePath)) {
    throw "No se encontro $ExePath"
}

$IsccCandidates = @(
    (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"),
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe"
)
$Iscc = $IsccCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $Iscc) {
    throw "No se encontro Inno Setup 6 (ISCC.exe)"
}

New-Item -ItemType Directory -Path $DistDir -Force | Out-Null

Write-Host "[2/3] Empaquetando WinOptiAI-Setup.exe con Inno Setup 6..."
$IssPath = Join-Path $RepoRoot "packaging\installer_rust.iss"
& $Iscc "/DMyAppVersion=1.0.0" $IssPath
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$SetupPath = Join-Path $DistDir "WinOptiAI-Setup.exe"
if (-not (Test-Path $SetupPath)) {
    throw "No se genero $SetupPath"
}

Write-Host "[3/3] Generando SHA256SUMS.txt..."
$HashSetup = (Get-FileHash -Path $SetupPath -Algorithm SHA256).Hash.ToLower()
$HashApp = (Get-FileHash -Path $ExePath -Algorithm SHA256).Hash.ToLower()
$SumsPath = Join-Path $DistDir "SHA256SUMS.txt"
$Lines = @(
    "$HashSetup  WinOptiAI-Setup.exe",
    "$HashApp  winopti-app.exe"
)
Set-Content -Path $SumsPath -Value $Lines -Encoding ASCII

Get-Item $SetupPath, $SumsPath | Select-Object FullName, Length, LastWriteTime
