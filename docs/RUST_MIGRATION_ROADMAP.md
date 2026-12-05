# Hoja de Ruta — Migración WinOptiAI a 100 % Rust + egui (`rust-v1` -> `v1.0.0`)

## Decisiones de Arquitectura

- **Idioma y UI:** 100 % Rust puro (`eframe` / `egui` / `egui_extras` / `Painter` 2D). Cero WebView2, cero JS/TS, cero PyInstaller.
- **Compatibilidad de datos:** Misma carpeta `%LOCALAPPDATA%\WinOptiAI\` (`config.json`, `metrics.sqlite`, `audit.jsonl`, `Quarantine\manifest.json`, `Backups\`, `notifications.json`).
- **Aislamiento de compilación:** Worktree dedicado en `C:\Users\datg2\dev\WinOptiAI-Rust` (rama `rust-v1`), dejando `main` (`v0.6.10` Python) intacto en OneDrive solo para hotfixes urgentes.
- **Identidad visual TRODAI (`0px`):** Obsidian Navy (`#0B0F19`) y Crisp White (`#F8FAFC`), superficies 100 % sólidas opacas sin acentos cian en botones/pestañas, tipografía `Space Grotesk` + `JetBrains Mono`, logo propio (`winoptiai_logo.svg`) separado de `by TRODAI` (`brand.svg`), cero emojis.
- **Invariantes antivirus (incidente Bitdefender ATC 30/11/2026):**
  - Todo uso puntual de PowerShell pasa por `winopti_core::ps_runner::run_ps` con script legible en `-Command` (prohibidos `-EncodedCommand`, `-ExecutionPolicy Bypass`, `-WindowStyle Hidden`, `Add-Type -TypeDefinition`, `vssadmin`, `taskkill`, `Set-MpPreference`).
  - Preferir llamadas directas Win32/WMI en Rust nativo (`windows` crate) sobre subprocesos.
  - Incrustar `CompanyName = "TRODAI"`, `ProductName = "WinOptiAI"` e icono en el `.exe` + firma SignPath para release `v1.0.0`.

## Workspace Cargo (`rust/`)

| Crate | Responsabilidad |
|---|---|
| `winopti-win32` | Puente Win32 puro (`GetFileAttributesW`, `GetDriveTypeW`, Restart Manager `Rstrtmgr.dll`, `GlobalMemoryStatusEx`, `GetDiskFreeSpaceExW`, `DwmSetWindowAttribute`, `GetSystemPowerStatus`, `SystemParametersInfoW`, `CreateMutexW`, PDH inglés `pdh.dll`, `GetPerformanceInfo`, EcoQoS, `EmptyWorkingSet`, `NtSetSystemInformation`). |
| `winopti-core` | `safety_guard` (listas blancas OS/Bitdefender, escritura atómica, `QuarantineVault`, `PreOpBackupManager`), `sre_policy` (22 campos de `config.json`, histéresis RAM 300 s, `audit.jsonl`), `metrics_history` (SQLite 11 cols, migración, `MinuteAggregator`), `ps_runner`. |
| `winopti-storage` | Escáner/hasher `blake3` paralelo en Rust respetando `is_cloud_only_file` y `is_protected_path`. |
| `winopti-process` | Telemetría PDH (`TelemetrySampler`), diagnóstico de cuellos (`SustainedBottleneckMonitor`), `AI Boost` acotado (tope 12), `FocusModeManager` reversible, apps en 2º plano sin ventana y cazador de workers MCP huérfanos. |
| `winopti-system` | Perfiles térmicos `powercfg.exe`, auditoría HW/BIOS/S.M.A.R.T./TPM/HVCI/eventos 14 d, catálogo WUA drivers/firmware, estado unidades TRIM/HDD, espacio Windows y limpiador de Registro Win32 con respaldo `.reg` obligatorio. |
| `winopti-apps` | Telemetría real `ULTIMO USO` (ventanas visibles + BAM/DAM + UserAssist ROT13 + Jumplist + `.lnk` + Prefetch), inventario + `winget` WinINet/UAC/interactivo/`show`/desinstalador y gestor de Inicio (`StartupApproved` + tareas + servicios + Uptime). |
| `winopti-app` | Aplicación gráfica `eframe`/`egui`, fuentes embebidas, SVG `resvg`, gráficas 2D, medidores 2×2 y pestañas. |

## Fases de Migración (`M0` – `M6`)

- **M0 (Completado):** Toolchain `stable-x86_64-pc-windows-msvc`, worktree `C:\Users\datg2\dev\WinOptiAI-Rust`, Cargo workspace y hoja de ruta.
- **M1 (Completado en alpha.1):** `winopti-win32`, `winopti-core`, base `winopti-storage` y shell `egui` TRODAI con barra lateral de 7 pestañas y vista **Resumen** en vivo (solo lectura sobre `%LOCALAPPDATA%\WinOptiAI\`).
- **M2 — Almacenamiento (Completado en `rust-v1`):** `junk_scanner`, `duplicate_finder` (`blake3` + Rayon + `HashCache` SQLite + `program_guard` + hardlinks NTFS), `tree_analyzer` + Treemap squarified `egui`, `orphan_hunter`, `QuarantineVault` transaccional (`BATCH:` + purga/vaciado), OneDrive local `+U -P` y previsualizador nativo de imágenes/texto (PDF/media vía app predeterminada de Windows).
- **M3 — Telemetría PDH y Procesos/IA (Completado en `rust-v1`):** Contadores PDH completos (`pdh.dll` + `GetPerformanceInfo`), diagnóstico de cuellos (`diagnose_bottleneck` + monitor 30 s), `AI Boost` acotado anti-Bitdefender (`TRIM_MAX_PER_RUN = 12`), `Modo Enfoque` reversible, apps en segundo plano sin ventana, cazador MCP zombis y Standby RAM directa (Admin).
- **M4 — Térmica/BIOS y Mantenimiento (Completado en `rust-v1`):** `powercfg`, S.M.A.R.T., eventos 14 d, TPM/BitLocker/HVCI, Windows Update drivers, limpiador de Registro Win32 con respaldo `.reg` verificado, SSD TRIM / HDD Defrag y espacio del sistema.
- **M5 — Aplicaciones e Inicio (Completado en `rust-v1`):** Inventario Registro + `winget` (`ULTIMO USO` UserAssist/Jumplist/EnumWindows, `SOLO EDITOR`, UAC, `INTERACTIVO`, progreso por ítem, Info de app, restos a Cuarentena) e Inicio (`Run`/`StartupApproved`/`schtasks`/servicios + Uptime).
- **M6 — Cierre `v1.0.0` (Completado en `rust-v1`):** Bandeja del sistema nativa Win32 (`Shell_NotifyIconW`), auto-actualizador GitHub Releases + `SHA256SUMS.txt` + lanzamiento visible, Tour guiado de 8 pasos (el último corre la Prueba rápida), Centro de Avisos (`notifications.json`), `daily_watch`, i18n `ES/EN/PT`, `AppUserModelID`, instancia única (`--minimized`) e instalador Inno Setup 6 (`packaging/installer_rust.iss` + `rust/scripts/build_rust_release.ps1`). Pendiente únicamente aprobación del usuario para fusión `rust-v1 -> main` y firma/publicación de release.
