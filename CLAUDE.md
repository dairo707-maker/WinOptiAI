# CLAUDE.md — Contexto de Ingenieria para Agentes (Claude Code / Antigravity / Codex)

Este archivo contiene el contexto operativo, arquitectonico y de diseno actual de **WinOptiAI · by TRODAI** para garantizar continuidad exacta entre sesiones de agentes y desarrolladores. En esta rama (`rust-v1`) la app es **WinOptiAI 1.0.0, reescrita en Rust + egui**; las secciones `v0.6.x` describen la version Python (publicada hasta `v0.6.10`) y sus reglas de seguridad y de diseno siguen vigentes: el port Rust las mantiene con los mismos nombres de modulo (`safety_guard`, `program_guard`, `ps_runner`, `app_manager`...).

## Perfil del Proyecto y Propietario

- **Propietario / Creditos:** Dairo (`dairo707-maker`, `https://github.com/dairo707-maker/WinOptiAI`). Economista; comunicarse en espanol claro en UI y documentacion.
- **Perfilado Multi-Equipo:** validado inicialmente en Lenovo `82FE` (`FKCN51WW(V3.14)`, i5-1135G7, Iris Xe `30.0.101.1960`, 16 GB RAM, Kingston NVMe, Windows 11 Build 26200), pero `bios_auditor.py` perfila dinamicamente cualquier hardware (Intel/AMD/ARM64, NVIDIA/AMD/Intel, SSD/HDD, RAM 8–128 GB) y calibra los umbrales SRE automaticamente.

## WinOptiAI 1.0.0 (Rust + egui) — rama `rust-v1` (revisada por Claude Code el 04-05/12/2026)

- **Estado:** otra IA migro la app completa a Rust; Claude Code la reviso accion por accion y corrigio lo encontrado. Worktree `C:\Users\datg2\dev\WinOptiAI-Rust` (fuera de OneDrive), rama `rust-v1`, todavia sin publicar ni fusionar con `main`. Commit, push, release e instalacion solo con el "si" explicito del propietario para esa accion.
- **Version unica:** `[workspace.package] version` de `rust/Cargo.toml` (hoy `1.0.0`). La leen la app (`env!("CARGO_PKG_VERSION")`), el instalador (`build_rust_release.ps1` pasa `/DMyAppVersion`) y `export_notes`, que falla si la primera version del `CHANGELOG.md` no es la que se empaqueta. `VERSION` y `pyproject.toml` siguen en `0.6.10` mientras el codigo Python viva en el arbol.
- **Crates (`rust/crates/`, mapa completo en `AGENTS.md`):** `winopti-win32` (puente Win32 con el crate `windows` 0.58: registro, procesos, PDH, energia, bandeja, instancia unica, WinHTTP, vista previa WinRT), `winopti-core` (Boveda/`safety_guard`, `sre_policy`, `ps_runner`, actualizador, i18n, avisos, historial SQLite, Markdown), `winopti-storage`, `winopti-process`, `winopti-system`, `winopti-apps` y `winopti-app` (interfaz egui/eframe 0.30).
- **Datos compatibles con Python:** misma carpeta `%LOCALAPPDATA%\WinOptiAI\` (`config.json`, `notifications.json`, `metrics.sqlite`, `hash_cache.sqlite`, Boveda y `manifest.json`). El instalador Rust (`packaging/installer_rust.iss`) usa el mismo `AppId` que el de Python: actualiza encima y borra `{app}\_internal` y los `.md` viejos en `[InstallDelete]`. Instancia unica: mutex `Local\TRODAI_WinOptiAI_Rust_Instance`. El instalador ya no usa `AppMutex` (Inno avisaba "cierrelo ahora" aunque la app se estuviera cerrando para actualizar): su `[Code]` (`InitializeSetup`/`InitializeUninstall`) espera hasta 30 s en modo silencioso a que la app suelte ese mutex y solo entonces pregunta; abierto a mano pregunta de una vez. Al arrancar, si existe el mutex de la version Python (`legacy_python_mutex_name`: `Local\WinOptiAI-<sha1("WinOptiAI|usuario")[:12]>`, SHA-1 con `BCryptHash`), avisa y sale para que nunca corran las dos. El instalador no mata procesos: cierra la app vieja con Restart Manager (`CloseApplications`).
- **Notas en formato de lectura (decision del propietario):** `winopti-core/src/markdown.rs` (lector acotado) alimenta tres salidas. (1) App: `whats_new_dialog.rs` incluye el `CHANGELOG.md` con `include_str!` y se abre sola una vez tras cada actualizacion (`config.last_seen_version`) y siempre desde Acerca de; `markdown_view.rs` dibuja titulos, vinetas cuadradas, negritas, codigo, citas y enlaces. (2) Actualizador: las notas del release de GitHub se ven igual. (3) Instalador: `cargo run -p winopti-core --example export_notes` genera `Novedades.html` y las guias HTML que el instalador deja en el menu Inicio.
- **Vista previa (decision del propietario: PDF dentro de la app):** `winopti-win32/src/preview_render.rs` usa WinRT (`Windows.Data.Pdf` y `Windows.Graphics.Imaging`), sin WebView ni descargas; `winopti-app/src/preview.rs` lo corre en el hilo `winopti-preview` (fuera de la cola de tareas) y junta pedidos seguidos. Nunca abre archivos solo-nube ni rutas de red (fuga NTLM). Sin audio, video ni SVG; texto limitado a unos 3,5 KB.
- **Cola de tareas (`task_queue.rs`, decision del propietario):** se pueden lanzar acciones seguidas; corren hasta `MAX_RUNNING = 3` a la vez (de esas, `MAX_DISK_HEAVY = 2` de disco pesado) y el resto espera en fila.
- **Actualizar apps:** "Actualizar Seguras (N)" y cualquier actualizacion manual con advertencias abren `ConfirmUpgrades` (que se actualiza, que se omite y por que, saltos de version mayor, runtimes compartidos como Visual C++ o .NET, apps abiertas) antes de llamar a winget. Nunca instalar con un solo clic. NUNCA matar winget ni el instalador.
- **Ventana:** minimo `980x650` de area util (igual que Python); arranca en `1140x650`, que cabe en 1366x768 con la barra de tareas.
- **Ayuda al pasar el mouse (decision del propietario):** todo boton o control explica, para cualquier persona, que hace y si se deshace. Textos en `winopti-app/src/help.rs` (tablas por texto del boton) y `.help("...")` en cada widget. Las pruebas `every_button_with_fixed_text_has_help` y `every_raw_control_has_help` recorren los archivos de `SOURCES` (hoy 19): un boton nuevo sin ayuda hace fallar la suite; una ventana nueva se agrega a `SOURCES`.
- **Botones flotantes (decision del propietario):** sin borde y con esquinas rectas; el principal de cada vista va relleno y los demas son transparentes con realce al pasar el mouse. Las listas desplegables abiertas siguen el mismo estilo.
- **Progreso en segundo plano (decision del propietario):** cada tarea de `task_queue` informa su avance (`Progress`); con porcentaje real se ve el %, sin el una barra animada y el tiempo que lleva. Se muestra en el Centro de avisos y en la barra superior (la primera tarea, con una linea de avance al pie). Si el % real no cambia en 2 s (`STALL_AFTER`), la tarea queda `stalled`: la barra conserva el relleno real y un tramo tenue recorre lo que falta; el % mostrado es siempre el real (caso: Analizar Temporales queda en 18 % mientras indexa mas de 84.000 archivos).
- **Registro de fallos (04/12/2026, decision del propietario: registro y aviso):** `winopti-core::crash_guard` + `winopti-win32::crash`. Escribe `crash.log` en `%LOCALAPPDATA%\WinOptiAI` (rota a 512 KB en `crash.old.log`): panics del hilo principal ("la app se cerro") y de otros hilos ("tarea fallida"), y errores graves de Windows con `SetUnhandledExceptionFilter` (solo anota codigo y modulo+posicion y devuelve `EXCEPTION_CONTINUE_SEARCH`). `crash_session.lock` guarda el PID de la sesion; si al abrir sigue ahi y hay un cierre anotado despues de su inicio, se abre "WinOptiAI se cerro de forma inesperada" con el informe anonimizado (usuario, equipo, dominio y carpeta de perfil; palabra completa), copia en `reports\informe-fallo-*.txt`, borrador de correo a `REPORT_EMAIL` (hasta 1900 caracteres) o issue de GitHub (hasta 3000). Nada se envia solo. `end_session` en cada salida limpia, tambien en Salir de la bandeja. `task_queue` atrapa el panic de cada tarea y `take_failures` alimenta el aviso "Una tarea se detuvo por un fallo". Tambien se abre desde Acerca de, "Informe de fallos".
- **Busqueda automatica de versiones (04/12/2026, decision del propietario: sola cada 12 h):** `poll_auto_update` en `main.rs`: primera consulta unos 60 s despues de abrir, luego cada 12 h (`AUTO_CHECK_EVERY_SECS`), reintento en 1 h sin red. Respeta `auto_check_updates`, `last_update_check_ts` y `last_notified_version` de `config.json` (los mismos campos de la v0.6). Avisa una vez por version (campana, globo y "Actualizar a X disponible" en la bandeja). Nunca descarga ni instala sin el "si".
- **Actualizar desde la app (05/12/2026):** Acerca de muestra el motivo completo (`winopti-win32::http` traduce los errores 12xxx de WinHTTP con su codigo), que revisar (internet, antivirus, cortafuegos) y los botones «Descargar desde GitHub» (`/releases/latest`) y «Reportar»; si el hilo de fondo muere sin responder, deja de "consultar" y lo dice. `updater::download_verified_setup` hace los pasos 1 a 3 (huella de `SHA256SUMS.txt`, descarga y verificacion) sin abrir el instalador; `winopti-core/tests/updater_real_download.rs` (`#[ignore]`, se corre a mano con `--ignored`) baja el instalador publicado, lo verifica y borra todo. Caso real: el "No se pudo conectar con GitHub" de la copia instalada era una regla del cortafuegos de Bitdefender que bloqueaba `%LOCALAPPDATA%\Programs\WinOptiAI\WinOptiAI.exe` desde el incidente ATC del 30/11; con permiso del propietario se cambio a Permitir (queda una entrada duplicada bloqueada que decide el propietario).
- **Errores en pantalla y «Reportar» (05/12/2026, decision del propietario: informe + boton Reportar):** `crash_guard::record_error` anota en `crash.log` el tipo `KIND_ACTION_ERROR` ("la app siguio abierta"); `closes_app` deja ese tipo fuera del aviso de cierre al abrir. `winopti-app/src/error_report.rs`: `note_shown` anota cada error visible una vez por sesion (tope 50, nada en pruebas) y `looks_like_error` separa errores de la app de hallazgos del equipo ("errores de disco"), resultados sin errores y cancelaciones. «Reportar» sale en la barra de estado de las 6 vistas (`draw_summary_bar(.., place)`), en los avisos ERROR del Centro de avisos (el de `TASK_FAILED_TITLE` abre los ultimos fallos) y en Acerca de; abre `crash_report_dialog` con `ReportKind::Error` (`crash_guard::error_report`, anonimizado; correo, GitHub y archivo `informe-error-*.txt`). Nada se envia solo.
- **Configuracion (05/12/2026, decision del propietario: 4 secciones):** `winopti-app/src/settings_dialog.rs`, engranaje `IconId::Settings` al final de la barra superior. Devuelve `SettingChange` y `main.rs::apply_setting` guarda con `save_config_with` (motor nuevo, `save_config`, copia a `self.config` y `sre_guard.config`); los deslizadores guardan al soltar. Abrir con Windows: `winopti-apps::own_autostart` escribe el MISMO valor que el instalador (`HKCU\...\Run\WinOptiAI` = `"<exe>" [--minimized]`) con la API del Registro (`winopti-win32::set_reg_string_value`/`delete_reg_value`; nunca reg.exe ni PowerShell) y, si estaba en pausa, lo reanuda en `StartupApproved\Run`. Campos nuevos de `config.json` (`#[serde(default)]`): `animations_enabled` y `last_disk_alert_ts`. Alerta de disco con `storage_alert_threshold_gb` (2 GB, 0 = apagada, `disk_alert_due`, una por dia). `auto_ecoqos_background_browsers` se respeta como en Python (`process_manager::boost_applies_ecoqos`: AI Boost y alivio automatico solo con EcoQoS activado, Enfriar siempre); apagado, el alivio automatico solo avisa. El Vigia diario copia solo sus 3 campos al terminar (no pisa cambios hechos mientras revisa). Instalador: la casilla de inicio solo en instalaciones nuevas (`Check: IsFreshInstall`; una actualizacion silenciosa no la reactiva) y al desinstalar borra `Run\WinOptiAI` si apunta a esa instalacion.
- **Runtime de C dentro del exe:** `rust/.cargo/config.toml` agrega `+crt-static` para MSVC; el exe ya no importa `VCRUNTIME140.dll` ni las `api-ms-win-crt-*` (un Windows recien instalado no las trae). `release_packaging.rs` lee las importaciones del exe de prueba y falla si aparece `vcruntime*` o `msvcp*`. Cambiar `rustflags` invalida toda la compilacion: en este equipo la suite tardo unas 4,7 h en recompilar con `-j 2`.
- **Release por etapas y firma:** `build_rust_release.ps1 -Stage apps|installer|manifest|all`; la etapa apps comprueba ProductName, CompanyName y ProductVersion (`X.Y.Z.0`, la que valida SignPath). Firma local opcional con `WINOPTIAI_SIGN_PFX` o `WINOPTIAI_SIGN_SHA1` (mas `_PASS` y `_TSA`). El workflow de SignPath, sus configuraciones y las guias de firma para Rust estan en la rama local `ci/firma-signpath-rust` (sin push).
- **Fuentes de egui fuera del exe (04/12/2026, decision del propietario):** la app dibuja solo con Space Grotesk y JetBrains Mono (`theme::install_embedded_fonts` arma las fuentes desde cero). eframe va con `default-features = false, features = ["accesskit", "glow"]` y egui con `default-features = false` en `rust/Cargo.toml`, asi que `epaint_default_fonts` (unos 1,4 MB; Ubuntu Light tiene licencia UFL, no aprobada por la OSI, requisito de SignPath) ya no entra al exe: quedan 201 bibliotecas externas, todas con licencia aprobada por la OSI. Lo cuida `theme::tests::egui_default_fonts_stay_out_of_the_exe`. No volver a activar las opciones por defecto de eframe/egui ni agregar dependencias de egui sin `default-features = false`.

### Reglas egui aprendidas (no repetir los fallos de la migracion)

- **Ancho:** una ventana egui crece con su contenido; fijar `ui.set_min_width(ui.available_width())` donde haga falta.
- **Texto que no se corta:** en filas horizontales las etiquetas no se ajustan solas. Patron: botones primero en `Layout::right_to_left(Align::Center)` y despues un hijo `top_down`/`left_to_right` con `egui::Label::new(..).wrap()` que usa solo el ancho que queda (`widgets::draw_view_header`, `draw_guide_strip`, `draw_kpi_card_v2`).
- **Etiquetas de estado:** `theme::draw_status_tag` mide el texto y reserva su tamano exacto (como `StatusTag` con `QSizePolicy.Fixed`); en filas que se ajustan, comparar `theme::status_tag_width` con `ui.available_size_before_wrap().x` (no `available_width()`, que da el ancho completo) y llamar `ui.end_row()` si no cabe.
- `ui.set_min_height(h)` agranda el rectangulo: lo centrado se centra dentro de `h`.
- **Ventanas al frente:** `widgets::RaiseRequest` mantiene el pedido 2 cuadros (en el primero compite con la ventana donde se hizo clic).
- Depurar clics: `ctx.viewport(|vp| vp.hits.clone())` y `style.debug.show_widget_hits`.
- Botones por rol con `widgets::ActionRole` (`Primary`, `Ghost`, `Restore`, `Move`, `Risk`, `ModeTab`), tablas con `table::draw_data_table` (seleccion multiple Ctrl/Mayus, columnas redimensionables y guardadas en `table_column_widths`).

### Pruebas visuales en este equipo (lecciones del 03-04/12/2026)

- **La copia de prueba actua sobre el sistema REAL** (winget, energia, Inicio, Registro). Aislar datos con `LOCALAPPDATA` y `USERPROFILE` apuntando a carpetas de prueba, y no pulsar acciones que cambian el equipo sin permiso. Ejemplo: un clic en "Actualizar Seguras" actualizo 4 apps reales; desde entonces pide confirmacion.
- La ventana de Claude (escritorio) puede quedar encima de la mitad derecha de la pantalla: no sale en las capturas pero se traga los clics. Ubicar la ventana de prueba a la izquierda (x < 818 en 1366x768).
- 980x650 de area util equivale a 996x689 de ventana exterior; la barra de titulo mide 23 px.
- No interferir con las ventanas de la persona (Chrome, Explorador, VS Code) si esta usando el equipo.
- PowerShell 5.1: `*>` o `2>&1` sobre `cargo` con `$ErrorActionPreference = "Stop"` aborta el script por el stderr normal de cargo; usar `Start-Process -RedirectStandardOutput/-RedirectStandardError`.
- El permiso de control del escritorio de Claude es por ruta del exe: la copia instalada y la de `target\release` cuentan como apps distintas.
- Si varios worktrees comparten `CARGO_TARGET_DIR`, cargo reutiliza binarios de otra rama: para probar `ci/firma-signpath-rust` usar un directorio de compilacion propio.
- Los heredocs (`python - <<'EOF'`) lanzados desde la herramienta Bash a veces colapsan `\\`: escribir codigo con barras invertidas (rutas, `\r\n`) con Write/Edit y comprobarlo con grep.

## Reglas Inviolables de Diseno UI/UX

1. **Estetica "Obsidian Acrylic" / Dual Tema (`Alabaster Frost`):**
   - Bordes estrictamente rectos (`border-radius: 0px` en QSS y `DWMWCP_DONOTROUND` en `dwmapi.dll`). **Unica excepcion (decision del propietario, `v0.5.6`):** botones y etiquetas del panel superior (`QWidget#TopBar`) con `border-radius: 6px`.
   - **Roles de botones (`v0.5.6`):** `PrimaryAction` (1 por vista), `GhostAction` (neutro), `ModeTab` (pestanas de modo, subrayado al activarse) y acciones especificas de cada pestana por efecto: `RestoreAction` (salvia, restaurar/restablecer), `MoveAction` (ambar, mover a Cuarentena/Papelera/hardlink), `RiskAction` (oxido, eliminar definitivo o cerrar procesos). Asignar con `widgets.set_button_role()`; tonos apagados de la paleta (`tag_ok/warn/risk`), nunca neon.
   - **Texto nunca recortado (`v0.5.6`):** filas de botones con `widgets.FlowLayout` (pasan a otra fila), textos dinamicos con `widgets.AdaptiveButton.set_variants([largo, ..., corto])`, dialogos con `setMinimumSize` (nunca `setFixedSize`) y subtitulos con `setWordWrap(True)`. `tests/test_v056_ui_polish.py` recorre todas las vistas a 980x650 en oscuro y claro con `find_clipped_buttons`.
   - Lineas divisorias `1px` hairline, fondo translucido DWM Acrylic (`DWMWA_SYSTEMBACKDROP_TYPE = 3`).
   - Paleta corporativa **TRODAI**: Oscuro **Obsidian Navy** (`#0A0F1D` / `#0F1628`) y Claro **Crisp White** (`#F8FAFC` / `#EEF2F7`) con acentos **Cyber Cyan** (`#0EA5E9`) y **Governance Blue** (`#3B82F6`) y semaforos legibles. **Prohibidos los brillos neon, gradientes llamativos o colores saturados de "estetica IA".**
2. **Cero Emojis — 100% SVG Minimalistas:**
   - Prohibido usar emojis Unicode en `src/winoptiai/` (verificado por `tests/test_sre_and_hardware.py`), UI, etiquetas, notificaciones Tray o botones.
   - Usar exclusivamente iconos SVG geometricos de `assets/icons/*.svg` via `winoptiai.ui.svg_icons.load_svg_icon()`.
3. **Tipografia Embebida OFL:**
   - `Space Grotesk` (UI: Light 300, Regular 400, Medium 500, Bold 700; nunca 600) + `JetBrains Mono` (solo KPIs, ejes de graficas, rutas, hashes, tags y logs), cargadas desde `assets/fonts/` (con respaldo legacy `Instrument Sans` / `IBM Plex Mono`).
4. **Limpieza, Arranque Fluido y Concurrencia Segura:**
   - Arranque en 2 fases: pintar ventana principal antes de lanzar escaneos WMI/disco/retencion en `QThreadPool`. Telemetria PDH diferida en hilo secundario (`lazy_init=True` + `ensure_initialized`).
   - Limite de concurrencia: maximo **2 tareas de almacenamiento simultaneas** (`storage_view.MAX_STORAGE_TASKS = 2`; global `main_window.MAX_CONCURRENT_TASKS = 4`) y proteccion por RAM libre minima; control cooperativo global (`Pausar`, `Guardar Pausa`, `Cancelar`, `Retomar Sesion`) en barra superior y cajon de tareas.
   - **Reglas criticas de PySide6 / Shiboken6 (lecciones P0 de `v0.5.1`–`v0.5.3`):**
     - **NUNCA** llamar a `super().__lt__()` dentro de `NumericTableItem.__lt__` o `NumericTreeItem.__lt__` (`ui/widgets.py`): en PySide6 vuelve a despachar al override de Python hasta desbordar la pila (`0xc0000005` en `shiboken6.abi3.dll`). Usar comparacion de texto propia en Python.
     - **NUNCA** llamar `setRowCount()` ni destruir widgets hijos (`deleteLater()` / `removeCellWidget()`) de forma sincrona dentro de un slot `clicked` (`thermal_bios_view.py`, `notifications_drawer.py`): diferir siempre la reconstruccion con `QTimer.singleShot(0, ...)`.
     - Conectar senales de `AsyncTask` con `Qt.QueuedConnection` explicita, limitar senales de progreso (~10/s o cambio de `%`) y usar carga perezosa (*lazy loading*) en `QTreeWidget` (`storage_view.py`).
     - En llamadas UAC (`ShellExecuteW`) fuera del hilo UI (`win32_bridge.run_elevated_command`), inicializar COM (`CoInitializeEx`) en el hilo trabajador.
   - **Monitoreo con historial (`v0.5.8`–`v0.6.1`):** `core/metrics_history.py` guarda 1 punto/min (promedio de lecturas de 2 s via `MinuteAggregator`) en `%LOCALAPPDATA%\WinOptiAI\metrics.sqlite` (retencion 7 dias) usando una hebra unica (`MetricsHistory.submit`, FIFO: escribir y luego recargar). `ui/history_charts.py` dibuja con QPainter (`TimeSeriesChart`, `FreedSpaceChart`, `_FreedLegend`, `SystemGaugesWidget` 2x2) con margenes dinamicos via `QFontMetrics` para no recortar ejes Y ni leyendas. Desde `v0.6.0`, `Resumen` va sin `QScrollArea` para caber limpio en `980x650`.
   - **Instancia unica (`v0.5.8` / `v0.6.2`, `core/single_instance.py`):** mutex `Local\WinOptiAI-<hash>` antes del crash guard; la segunda copia avisa por `QLocalSocket` y termina (tambien rechaza arranque duplicado en `ERROR_ACCESS_DENIED`). `--elevated-relaunch` espera 30 s al mutex y usa `run_elevated_command(..., track=False, directory=...)` para que `_shutdown_everything` no mate la nueva instancia elevada (`v0.6.2`). Causa de los AI Boost duplicados del 16/11: dos procesos abiertos.
   - **Modo Arbol (`v0.5.4`):** pestanas `Mapa jerarquico` (treemap squarified propio en `ui/treemap.py`, opaco con paleta por categoria, 2 niveles, clic = entrar, doble clic = Explorador, breadcrumbs clickables), `Carpetas y formatos` y `Archivos mas pesados` (top 100 global o agrupado por extension, filtro por categoria/extension, doble clic = Explorador con el archivo seleccionado). El analizador guarda solo tops acotados (60 subcarpetas por nivel, 30 archivos por extension, 100 global) para no inflar RAM.

## v0.6.10 — INCIDENTE BITDEFENDER ATC (30/11/2026) y reglas antivirus (Claude Code; release publicado)

- **Que paso:** a las 14:38 Bitdefender ATC (`Atc4.Detection`, comportamiento, no firma) marco `WinOptiAI.exe` (onefile sin firma) justo despues de 3 AI Boost seguidos y Modo Enfoque, y revirtio TODO lo creado por el proceso: `_MEI` en %TEMP%, `config.json`, `notifications.json`, `session_lock.json`, copias de `Backups`, acceso directo del menu Inicio y `Run\WinOptiAI`; el .exe quedo bloqueado ("Acceso denegado"). Aparte, a las 11:44 la app se cerro (0xC0000005 en python311.dll) al actualizar Visual C++ con ella abierta.
- **REGLAS INVIOLABLES (verificadas por `tests/test_v0610_av_friendly.py`):**
  - Todo PowerShell pasa por `core/ps_runner.run_ps` (script legible en `-Command`). PROHIBIDO: `-EncodedCommand`, `-ExecutionPolicy Bypass`, `-WindowStyle Hidden`, `Add-Type -TypeDefinition`/`DllImport` desde PowerShell, `vssadmin`, `taskkill`, `Set-MpPreference`.
  - Nunca bajar prioridad de disco (ionice) de procesos ajenos; EcoQoS solo a `ECOQOS_ELIGIBLE_NAMES`.
  - `EmptyWorkingSet` solo a `TRIM_ELIGIBLE_NAMES`, maximo `TRIM_MAX_PER_RUN` (12), y solo en AI Boost manual (el automatico `sre_auto` solo EcoQoS, sin copias). `prune_operation_snapshots("ai_boost", keep=20)`.
  - Standby: solo en proceso si la app ya es admin.
  - Actualizador: `_launch_setup_visible` + `build_setup_arguments` (/CLOSEAPPLICATIONS /RESTARTAPPLICATIONS); el .iss reabre la app con `skipifnotsilent`.
  - Build: el instalador empaqueta `dist\WinOptiAI\` (onedir, `--version-file` con CompanyName TRODAI); el portable onefile sigue aparte.
- **Para que ningun antivirus lo marque, falta lo que no depende del codigo:** firma de codigo (opcion gratuita para open source: SignPath Foundation) y reportar el falso positivo a Bitdefender/Microsoft con el binario nuevo.

## Cambios Consolidados v0.6.9 (28/11/2026, Claude Code; release v0.6.9 publicado)

- **Actualizaciones (`apps/app_manager.py`):** `upgrade_block_reason`/`can_upgrade` reemplazan el bloqueo por `protected_reason`: `_UPGRADE_OK_PROTECTED` (Visual C++, .NET, Desktop Runtime, ASP.NET Core) se actualiza pero nunca se desinstala; `_RETIRED_PACKAGES` (Teams clasico) -> `retired_reason`, estado RETIRADA. `classify_winget_failure` agrega `needs_interactive` (instalador 1603, p. ej. EULA de Epson) y `uninstall_failed` (1603 al quitar la version vieja). `upgrade_app_winget_interactive` = `winget upgrade --interactive` en consola nueva con PID protegido.
- **Subtareas (`ui/workers.py`):** `AsyncTask.subtasks` + `_emit_subtask(key, label, pct, state, detail)` inyectado como `subtask_cb` si la funcion lo declara; senal `subtask`. `main_window._run_async(..., subtask_ui_cb=)`; panel `notifications_drawer` con "Ver detalle (k/n)" y barra por elemento (`_toggle_task_detail` difiere con `QTimer.singleShot`). `upgrade_apps_winget(subtask_cb=)`; `apps_view._run_upgrades` quita cada app al terminar (`_on_item`).
- **Info de app:** `ui/dialogs/app_info_dialog.py`; `app_manager.parse_winget_show` (es/en), `winget_package_info`, `exe_version_info` (VerQueryValueW), `app_local_info` (descarta instaladores/desinstaladores).
- **Hardware/BIOS:** `thermal_bios/driver_updates.py` (`Microsoft.Update.Session`, Type='Driver', sin UAC, ~15 s); `thermal_bios_view.refresh_audit(announce=)` avisa solo si lo pide la persona (arranque: `announce=False`); boton `wu_btn` -> `ms-settings:windowsupdate-optionalupdates`.
- **Segundo plano:** `ai_optimizer/background_apps.py` (usuario actual, sin ventana visible, >=40 MB o >=2 % CPU; excluye sistema/escritorio, antivirus, instaladores, agentes IA); pestana en `processes_view.bottom_tabs`.
- **Mantenimiento (`maintenance/registry_cleaner.py`, `maintenance/drives.py`, `ui/views/maintenance_view.py`, 7.a pestana, icono `maintenance.svg`):** Registro solo rotas (Uninstall no-MSI con desinstalador y carpeta inexistentes, App Paths, Run, Classes\Applications) en discos FIJOS; `reg export` antes de `reg delete`; HKLM con UAC (`elevated_delete_command`); `restore_backup`. Unidades via `Get-Volume/Get-PhysicalDisk` (desgaste solo admin); `Optimize-Volume -ReTrim` (SSD) o `-Analyze -Defrag` (HDD) con UAC. Espacio: WinSxS (DISM StartComponentCleanup), `vssadmin resize shadowstorage 5%`, `powercfg /hibernate off|on`, pagefile informativo.
- **Enfriar:** `main_window._toggle_cool_mode` (perfil cool + `run_ai_boost(trim_heavy_apps=False)`), boton `overview_view.cool_btn`.
- **Previsualizador:** `ui/dialogs/file_preview_dialog.py` (imagen, texto 256 KB, QtPdf, QtMultimedia); `build_exe.py` ya NO excluye QtPdf/QtMultimedia. Nunca solo-nube ni red.
- **Reportes por correo:** `crash_reporter.REPORT_EMAIL = "datg.2007@hotmail.com"` (decision del propietario; queda publico en el repo), `build_mailto_url` (<=1900 caracteres; completo en portapapeles y `reports/`).
- **Tema:** `QScrollArea` y su viewport transparentes (Centro de notificaciones blanco en oscuro).
- **Pruebas:** `tests/test_v069_maintenance_updates.py`; `test_ui_smoke` ahora 7 pestanas.
- **Modo administrador:** Windows no permite elevar un proceso abierto; "Elevar Admin" siempre relanza. Las acciones puntuales (sensores, Standby, winget, Registro HKLM, unidades, espacio) piden UAC solo para esa accion.

## Cambios Consolidados v0.6.8 (27/11/2026, Antigravity + Claude Code; release v0.6.8 publicado)

- **Logo propio (`assets/icons/winoptiai_logo.svg`, Claude Code):** separa producto y organizacion como en PDF Lector. 100 % poligonal (sin curvas ni `path`), colores fijos (no `currentColor`): `load_svg_pixmap("winoptiai_logo", size=N)` lo dibuja tal cual. Usos: `main_window.brand_icon` (26 px, cabecera "WinOptiAI / vX"), `about_updater_dialog` (40 px), `tour_dialog` (28 px), `system_tray.build_high_contrast_tray_icon` (16-48 px; respaldo al emblema TRODAI si falta el SVG), `app._app_window_icon` (respaldo del `.ico`). `scripts/build_exe.render_logo` rasteriza el SVG con Qt para `winoptiai.ico` (16-256) y `wizard_large/small.bmp`. `brand.svg` se conserva: sello `org_seal` 12 px + "by TRODAI" al pie de la barra lateral y 14 px en Acerca de. Pruebas: `tests/test_v068_logo.py`.
- **Instalada localmente** la v0.6.8 (`%LOCALAPPDATA%\Programs\WinOptiAI`), primera muestra de `metrics.sqlite` a los ~14 s.
- **Pendientes:** (1) la suite completa pasa (199) pero el proceso de pytest a veces cae al salir (`0xC0000409`/`0xC0000005`) por hilos de monitoreo vivos tras las pruebas de v0.6.7/v0.6.8 (reproducido sin el logo, 2 de 5); la app real no lo sufre (`os._exit`). (2) `crash.log` registra en la v0.6.5 bloqueos de interfaz de 8-9 s el 27/11 (08:02 y 17:38): revisar si persisten en v0.6.8.

## Consolidado v0.6.6 (22/11/2026)

- **Estado de ramas/repos al 22/11/2026:**
  - `WinOptiAI` Windows `v0.6.6` verificada localmente (binario instalado anterior `v0.6.5` en `%LOCALAPPDATA%\Programs\WinOptiAI\WinOptiAI.exe`; pendiente compilar/publicar release `v0.6.6` o continuar hacia `v0.6.7` Monitoreo Pro cuando lo indique el propietario).
  - La carpeta local `.historial-ia/` queda sin rastrear en git.
- **Revision real de actualizaciones (22/11):** 6 de 7 correctas y verificadas en el Registro (Chrome 158.0.8127.37, Python 3.13.17, Zoom 7.2.5, WinRAR 7.23, Python Launcher 3.15.2, PDF24 11.35). Git 2.56.1 fallo porque `bash.exe` estaba abierto (Inno: "Please terminate those processes").
- `app_manager.installer_blocking_processes`: lee el registro del instalador que indica winget (solo ruta local) y nombra los programas abiertos; `upgrade_app_winget` lo usa en el mensaje de fallo.
- `apps_view`: `needs_refresh` (vacio, `mark_stale`, o >30 min; nunca durante una actualizacion), re-escaneo 1,5 s despues de `_run_upgrades`, auditoria tambien de fallos ("Actualizar App (fallo)"). `main_window._switch_tab` refresca al abrir Aplicaciones; el Vigia diario llama `mark_stale` si hay novedades.
- **Repo hermano Android (privado aparte):** `dairo707-maker/WinOptiAI-Android` (local `C:\Users\datg2\dev\WinOptiAI-Android`, fuera de OneDrive; `:core:test` **46/46**, `:app:assembleDebug` OK; ampliado con ficha unificada por item, seleccion externa, reproductor nativo offline video/audio, orden/filtro/agrupacion por tipo de archivo, `HashCache`, residuos WhatsApp/temporales/carpetas vacias, Papelera vaciar/huerfanos y registro semanal de espacio recuperado). Motivo de separacion: `core/updater.py` usa `/releases/latest` y busca `WinOptiAI-Setup.exe`; un release Android en este repo romperia las actualizaciones de Windows.

## Cambios Consolidados v0.6.5 (22/11/2026, Claude Code)

- **Pestanas `setDocumentMode(True)` (`theme.py`):** `QTabBar { qproperty-drawBase: 0 }` + fondo propio en `QTabBar::tab`; antes Windows pintaba una base blanca detras en modo oscuro.
- **Dialogos (`ui/dialog_localizer.py`):** filtro global instalado en `app.py`; al mostrarse un `QMessageBox`/`QDialogButtonBox` traduce los botones estandar (ES/EN/PT, `set_dialog_language` en `_on_language_changed`) y asigna roles (`PrimaryAction` / `GhostAction`, `RiskAction` si el icono es Advertencia/Critico). No hace falta tocar cada llamada a `QMessageBox`.
- **Menu contextual (`ui/context_menu.py`, decision del propietario):** muestra SOLO lo que aplica a la seleccion; nunca las acciones generales de la barra (Actualizar todas, Escanear, Buscar...) ni opciones que no aplican (se ocultan, no se desactivan). `install_action_menu(view, row_buttons, extras)`; extras = `(texto, fn, aplica)` y `None` = separador. Aplicaciones: "Actualizar a X" solo con nueva version, Desinstalar solo 1 app no protegida; Inicio: Desactivar/Reactivar segun estado; Almacenamiento: `_storage_selection_actions` por modo.
- **Iconos de apps (`ui/app_icons.py`, `app_manager.parse_display_icon/guess_app_icon_path/msi_packed_guid`):** `QFileIconProvider` 16 px opacidad 0.85, cache por ruta; fuentes: DisplayIcon -> `Installer\Products\<GUID empaquetado>\ProductIcon` -> .exe de InstallLocation -> `App Paths`. `apps_view._load_icon_batch` carga 6 por vuelta. Nunca lee archivos solo-nube.
- **Sensores UAC (`core/telemetry.probe_elevated_temperatures`):** script con `-EncodedCommand` (antes `$variables` se expandian en la PowerShell externa). **El proceso elevado NUNCA escribe archivos** (revision de seguridad: desvio por junction/TOCTOU): via UAC devuelve las lecturas en el codigo de salida (`PROBE_EXIT_BASE + cpu_decimas*1000 + nvme`, leido con `Start-Process -PassThru`, `decode_probe_exit_code`); si la app ya es admin, JSON por stdout. `clean_ps_stderr` quita CLIXML; `interpret_temperature_probe` da mensajes reales.
- **Rutas de red (`app_manager.is_local_disk_path`):** iconos y carpetas solo de discos locales (nunca UNC, dispositivo ni unidades de red mapeadas: fuga NTLM).
- **Pruebas:** `tests/test_v065_tabs_dark.py`, `tests/test_v065_menus_dialogs_icons.py`.

## Cambios Consolidados v0.6.4 (22/11/2026, Claude Code)

- **Actualizaciones confiables y rapidas (`apps/app_manager.py`):** diagnostico real con Antigravity IDE 2.8.0 desde la App.
  - `upgrade_app_winget` ya no usa `subprocess.run(timeout=240)`: lanza `Popen` con salida a `%LOCALAPPDATA%\WinOptiAI\logs\winget-upgrade-<id>.log`, `protect_child_pid(winget)` (sobrevive a `_shutdown_everything`) y espera sondeando (fase `winget_phase`, minutos). Cancelar o pasar `WINGET_UPGRADE_MAX_WAIT_S` (45 min) solo deja de esperar: **NUNCA matar winget ni el instalador**.
  - `interpret_winget_result`: 0 / "instalado correctamente" = ok; `0x8A15002B` o "ninguna actualizacion aplicable" = al dia.
  - `ensure_winget_direct_download`: `settings.json` de winget con `network.downloader = wininet` (Delivery Optimization fallaba con `0x80D02002` tras 60 s). Respaldo `settings.json.winoptiai.bak`; si el archivo tiene comentarios al final de linea, no se toca.
  - `running_app_processes` + `apps_view._confirm_apps_closed`: pide cerrar la app antes de actualizar.
  - `process_manager.is_installer_process_name`: AI Boost excluye instaladores.
  - La copia de archivos del instalador (miles de `.js` en apps Electron, ~15 ms c/u por el antivirus) es igual que en la actualizacion propia de la app; esa la hace en segundo plano.
- **Verificacion:** 167/167 pruebas (`tests/test_v064_upgrade_reliability.py`, 9) y prueba real: Antigravity IDE 2.7.0 -> 2.8.0 desde la App.

## Cambios Consolidados v0.6.3 (21/11/2026, Claude Code)

- **ULTIMO USO preciso (`core/usage_telemetry.py`):** auditado contra el registro real del equipo.
  - Antes, cualquier proceso vivo marcaba "Hoy" (21 apps falsas: Bitdefender, Lenovo, WebView2, OneDrive). Ahora solo cuentan los procesos con ventana principal visible (`visible_window_pids`, EnumWindows).
  - Nueva fuente `HKCU\...\Search\JumplistData` (sin UAC, mas fresca que UserAssist).
  - Los AUMID de navegador por perfil (`Chrome.UserData.Profile1`, `MSEdge.x.Default`) cuentan como el navegador; WebView2 se ignora.
  - Se descartan los segmentos numericos de los AUMID (`Microsoft.Office.EXCEL.EXE.15` -> `excel`).
  - Los accesos `.lnk` de UserAssist se resuelven a su `.exe` (`resolve_lnk_target`, lector MS-SHLLINK sin pywin32); se agrego el KNOWNFOLDERID de accesos anclados `{9E3995AB-...}`.
  - Alias de suites (`_SUITE_ALIASES`: Microsoft 365/Office, Stata, Power BI, Zoom, Teams, WhatsApp). Complementos e instaladores no heredan la fecha (`_COMPONENT_MARKERS`).
  - BAM y Prefetch solo se leen como administrador; sin UAC dan 0 claves.
  - "Sin registro" es honesto: Windows no guardo ninguna apertura.
- **Actualizar apps desde la App (`apps/app_manager.py`, `ui/views/apps_view.py`):**
  - Seleccion multiple (Ctrl/Mayus) con "Actualizar seleccionadas" y nuevo "Actualizar todas" (`upgrade_apps_winget`: una por una, cancelable entre apps).
  - `bulk_upgrade_skip_reason` excluye del lote las apps protegidas, los entornos de desarrollo (Python, Anaconda, R, Rtools, Node, Java, .NET, VC++, WSL, PHP) y los saltos de version mayor; esas se actualizan a mano, con advertencia.
- **Vigia diario (`core/daily_watch.py`, `main_window._maybe_run_daily_watch`):**
  - Revisa cada 5 min si paso un horario (`SREPolicyConfig.daily_watch_hours`, por defecto 9/14/19); si el equipo estaba suspendido, avisa al volver, una vez por horario.
  - Solo lectura: consulta winget y temporales seguros (desde 300 MB).
  - Entrega un aviso en la campana por cada hallazgo y un globo de Windows SIEMPRE; al hacer clic, abre la pestana correspondiente (`tray.on_watch_clicked`).
  - No repite el mismo resumen antes de 20 h (`daily_watch_last_signature`).
  - El asesor de 15 min ya no escanea temporales (evita avisos duplicados).
  - Bajo pytest no se ejecuta (`PYTEST_CURRENT_TEST`).
- **Pruebas:** `tests/test_v063_usage_updates_watch.py` (10).
- **Verificacion:** 158/158 pruebas aprobadas; publicado como release v0.6.3 tras el "si" del propietario.

## Cambios Consolidados v0.6.2

- **Tablas/arboles redimensionables y scroll horizontal (`widgets.py`, `theme.py`, `sre_policy.py`):** todas las 10 tablas/arboles (`Aplicaciones`, `Inicio Windows`, 5 sub-modos + arboles/formatos de `Almacenamiento`, `Procesos` + MCP, `Termica/BIOS`, `Resumen`) usan `configure_interactive_columns` (`Interactive`, `stretchLastSection(False)`, anchos minimos por `QFontMetrics`, doble clic auto-fit, tooltips de celda completa, persistencia en `SREPolicyConfig.table_column_widths`) y scrollbar horizontal `0px` (`ScrollPerPixel`), con `setSortIndicator(-1, AscendingOrder)` en `configure_sortable_table` para respetar orden prioritario (`ACTUALIZAR`/`DESACTIVAR` arriba).
- **Telemetria `ULTIMO USO` sin UAC y `winget` automatico (`usage_telemetry.py`, `app_manager.py`, `apps_view.py`):** lectura de `HKCU\...\Explorer\UserAssist` (ROT13 + KNOWNFOLDERIDs + AUMIDs) sin UAC; eliminacion de `_probe_dir_last_exe_ts` (`st_atime` generaba falsos `"Hoy"` tras antivirus), distincion `"++"`, bloqueo de tokens genericos y respaldo `Inst. YYYY-MM-DD`/`Sin registro`; escaneo de aplicaciones encadena `check_app_updates_winget` con estados honestos (`REVISANDO` -> `ACTUALIZAR`/`AL DIA`/`SIN REVISAR`).
- **Correccion critica de "Elevar Admin" (`win32_bridge.py`, `main_window.py`, `app.py`, `single_instance.py`):** `run_elevated_command(..., track=False, directory=...)` protege el PID nuevo via `protect_child_pid()` y cierra el handle sin meterlo en `_TRACKED_CHILDREN`, impidiendo que `terminate_app_child_processes()` mate la instancia elevada con `TerminateProcess` al salir; `_kernel32_proc()` fija `argtypes`/`restype` 64-bit, `SingleInstanceLock` espera 30 s en `--elevated-relaunch` y controla `ERROR_ACCESS_DENIED (5)`.
- **Verificacion:** `148/148` pruebas aprobadas (`tests/test_v062_tables_and_usage.py`) + capturas reales claras/oscuras en PC.

## Cambios Consolidados v0.6.1

Consolidado entre Claude Code y Antigravity (aprobado por el propietario y empaquetado para release):
- **Icono barra de tareas y bandeja:** `app.py` fija `SetCurrentProcessExplicitAppUserModelID("TRODAI.WinOptiAI")` y usa `winoptiai.ico` como icono de ventana; `installer.iss` agrega `AppUserModelID`, `ChangesAssociations=yes` y `ie4uinit.exe -show`; tooltip de bandeja en `system_tray.py` reducido a `"WinOptiAI"`.
- **Medidores de Salud (`history_charts.SystemGaugesWidget` + `overview_view._fourth_gauge`):** `css_qcolor()` traduce `rgba(...)` evitando fondo negro en modo claro; cuadricula 2x2 adaptable con 4.o medidor (`TEMP. CPU` o `MEM. VIRTUAL`) y detalle compacto bajo cada etiqueta.
- **Graficas sin recorte de ejes ni leyendas (`history_charts.py`):** `TimeSeriesChart` y `FreedSpaceChart` calculan dinamicamente `_layout_metrics(fm)` segun el ancho real del eje Y (`43.91 GB`, `128 GB`) y alto del eje X; `_FreedLegend` ajusta altura `max(22, fm.height()+6)`; `HistoryPanel.legend_lbl` pasa a linea propia (`Caption`) para evitar que `summary_lbl` comprima la grafica a `980x650`.
- **Jerarquia tipografica y badges sin recorte (`theme.py`, `widgets.py`, `i18n.py`, vistas y dialogos):** pesos estrictos `700`/`500`/`400`/`300` (cero `600`/`DemiBold`); todos los textos de prosa/resumenes/banners/guias usan `CardTitle`/`BodyText` en `Space Grotesk` (reservando `MonoValue` para cifras KPI, rutas y logs); `StatusTag` fija `QSizePolicy.Fixed` y tarjetas KPI usan `14px` compacto + titulos breves (`RAM`, `Disco C:`, `CPU / Temp`, `SRE Auto`).
- **Tour Guiado de 7 pasos y Prueba Rapida (`tour_dialog.py`, `onboarding_check.py`):** actualizado para recorrer las 6 pestanas reales (`0..5`, incluyendo Aplicaciones `winget`, Inicio Inteligente, Treemap moderno opaco, semaforos/anillos 2x2 y columna `ULTIMO USO`) y sumar una 6.a verificacion (`Aplicaciones e Inicio de Windows`) en la Prueba Rapida.
- **Intercambio minimalista TopBar / Barra lateral (`main_window.py`, `theme.py`):** boton de tema (`TopUtilityBtn`, `30x28`, fondo transparente) e idioma (`TopLangCombo`, `52x28`) arriba a la derecha junto a la campana; `admin_tag` (`MODO ESTANDAR` / `ADMIN UAC`) y `uac_btn` (`Elevar Admin`) al pie de `Sidebar`.
- **Verificacion:** capturas reales (Resumen claro/oscuro `980x650` y `1200x760` + pasos 5 y 6 del Tour) inspeccionadas sin recortes; suite completa `144/144` pruebas aprobadas (`uv run --no-sync pytest -v`, incluyendo `tests/test_v061_ui_polish.py`, `tests/test_v060_features.py` y `tests/test_v0511_features.py`).

## Invariantes de Seguridad del Sistema Operativo

- **INCIDENTE 17/11/2026 (Autolimpiar duplicados sobre todo el disco):** la v0.5.7 movio a Cuarentena 100.000+ copias "identicas" que NO sobraban (bibliotecas de Python de uv/Anaconda/3.13, DLL de Qt, `C:\Drivers`, datos de Teams/Zoom/navegadores), rompiendo esas instalaciones. Reglas desde `v0.5.9`:
  - `storage/program_guard.py`: Duplicados **nunca** recorre carpetas de programas, entornos, sistema ni configuracion (`AppData`, `Program Files`, `ProgramData`, `C:\Drivers`, `site-packages`, `.venv`, `node_modules`, `anaconda3`, carpetas ocultas `.algo`...) ni carpetas con marcas de instalacion (`pyvenv.cfg`, `conda-meta`, `.exe` junto a `.dll`).
  - "Carpetas copiadas" (dos carpetas con muchos archivos identicos) se marcan `protected_reason` y nunca se proponen: quitar archivos sueltos rompe la copia.
  - `select_duplicates_by_rule` conserva siempre al menos una copia del usuario; Autolimpiar muestra un resumen (copias, tamano, carpetas, protegidos) y pide confirmacion.
  - `create_operation_snapshot` guarda la lista COMPLETA (`snapshot_full.jsonl`); `quarantine_many` confirma el manifiesto cada 50 elementos y los lotes masivos cada 500 (si algo se interrumpe, lo movido queda registrado y restaurable).
  - `QuarantineVault.restore_items_bulk` restaura decenas de miles de elementos sin reescribir el manifiesto por cada uno y nunca sobrescribe un original existente.
- **Cierre total (`v0.5.9`):** `MainWindow._shutdown_everything` cancela todas las tareas (`controller.cancel()`), espera hasta `SHUTDOWN_WAIT_S` y llama `win32_bridge.terminate_app_child_processes()` (consolas elevadas rastreadas via `ShellExecuteExW` + descendientes con psutil), respetando `EXTERNAL_APP_NAMES` y PIDs protegidos (`protect_child_pid`, p. ej. el puente del actualizador). `app.main` remata con `os._exit` si quedara algun hilo activo: nunca debe quedar un proceso sin ventana. Todo bucle largo debe aceptar `controller` y detenerse en `stop_point`/`checkpoint`.
- **La Boveda y los datos de la app nunca se escanean (`v0.5.9`):** `safety_guard.is_internal_app_path` (carpeta `%LOCALAPPDATA%\WinOptiAI` y Bovedas registradas con `register_internal_root`) forma parte de `is_protected_path`; lo enviado a Cuarentena no reaparece en Arbol/Duplicados/Huerfanos.

- **NUNCA** leer contenido, previsualizar ni hidratar archivos con atributos `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`, `FILE_ATTRIBUTE_OFFLINE`, `FILE_ATTRIBUTE_RECALL_ON_OPEN` o `FILE_ATTRIBUTE_UNPINNED` (`win32_bridge.is_cloud_only_file`).
  - **Carpetas vs. archivos (`v0.5.4`):** OneDrive marca casi todas sus CARPETAS con `UNPINNED` (`0x100000`) aunque esten en disco. En recorridos usar `win32_bridge.attrs_skip_entry(attrs, is_dir)`: en carpetas solo se omiten `OFFLINE`/`RECALL_ON_OPEN`/`RECALL_ON_DATA_ACCESS` (listar no hidrata); en archivos se mantiene la mascara completa. Antes Arbol/Duplicados ignoraban todo el contenido de OneDrive.
- **OneDrive Hibrido (`onedrive_optimizer.py`):** en local usa unicamente atributos Win32 Files On-Demand (`SetFileAttributesW` `+U -P`) protegiendo `.git`/`.venv`/`node_modules`; en nube usa Microsoft Graph OAuth 2.0 PKCE + cifrado local DPAPI (`CryptProtectData`), excluyendo elementos compartidos de terceros por defecto y moviendo solo a Papelera de OneDrive.
- **Proteccion de Archivos y Bloqueos:** en directorios pequeños se verifica `Rstrtmgr.dll` (`get_locking_processes`); para temporales masivos (`> 400` archivos) `junk_scanner.py` evita sesiones RPC lentas delegando la proteccion al kernel NTFS (`os.replace` / `WinError 32`). Re-verificar tamano + hash BLAKE3 justo antes de crear hardlinks NTFS.
- **NUNCA** tocar `PROTECTED_PATH_PREFIXES` ni procesos criticos (`PROTECTED_PROCESS_NAMES`, `get_foreground_pid()`, `os.getpid()` y `AI_FOREGROUND_AGENTS`).
- **Cuarentena y Rollback (`safety_guard.py`):** toda depuracion usa `QuarantineVault` transaccional (`manifest.json` escrito con `atomic_write_text`), `PreOpBackupManager`, y auto-purga al arranque solo de lotes `Basura:*` mayores a 30 dias. La purga usa `force_remove_tree` (quita solo-lectura, rutas largas `\\?\`), conserva el registro con el tamano restante si algo queda bloqueado y lo informa; "Vaciar todo" limpia tambien restos de `items/` sin registro (`list_orphan_entries`).
- **OneDrive Nube:** requiere un registro de aplicacion propio en Microsoft Entra ID (Client ID, cliente publico, redirect `http://localhost` exacto (la app envia `http://localhost:<puerto>` sin ruta; Entra ignora el puerto pero no la ruta, ver AADSTS50011 en `v0.5.5`), permisos delegados `User.Read Files.ReadWrite offline_access`). Cuentas de la Fundacion pueden requerir consentimiento del administrador del tenant.
- **Auditorias Hardware, S.M.A.R.T. y CBS (`bios_auditor.py`, `thermal_controller.py`):** nunca modificar NVRAM/SPI directamente; verificar cambios `powercfg` por lectura (`/q`); detectar procesos activos `Dism.exe`/`sfc.exe` para no encimar sesiones CBS concurrentes.
- **Crash Guard y Reporte Anonimizado (`crash_guard.py`, `crash_reporter.py`):** `faulthandler` (todos los hilos) + `excepthooks` + vigilante de bloqueos GUI (8 s) hacia `%LOCALAPPDATA%\WinOptiAI\crash.log`, `session_lock.json`, `RegisterApplicationRestart` y consulta `wevtutil` decodificada en ANSI (`mbcs`). Todo envio a GitHub Issues es opcional y anonimizado bajo revision del usuario. La URL prellenada no debe superar `crash_reporter.MAX_ISSUE_URL_CHARS = 3000`: sin sesion GitHub duplica la URL en `/login?return_to=` y desde ~5.900 caracteres responde HTTP 500 ("Whoops"); el informe completo va al portapapeles y a `%LOCALAPPDATA%\WinOptiAI\reports`.
- **Cuarentena instantanea (`v0.5.9`):** Supr, clic derecho, icono de caneca por fila (`fx.TrashColumnDelegate`, pintado, sin `setCellWidget`) y arrastrar desde el Explorador a la pestana Boveda. Se mueve con `quarantine_many(hash_max_bytes=64 MB)` en un `AsyncTask` sin tarea visible; al terminar: sonido de Papelera de Windows (`win32_bridge.play_recycle_sound`, silencio solo con esquema "Sin sonidos"), filas que se desvanecen, contador en la pestana Boveda y aviso "Deshacer" (`fx.UndoToast`). Las acciones ya no reescanean: quitan de los listados lo movido (`_remove_moved_from_lists`).
- **Animaciones (`ui/fx.py`):** cortas y sobrias; respetan "Mostrar animaciones en Windows" (`animations_enabled`). En pruebas usar `fx.set_animations_enabled(False)`.
- **Sesiones retomables (`task_control.py`):** `stop_point(controller)` es el punto seguro de parada de los motores (lanza `TaskCanceledError` o `TaskSaveRequested`). Los analisis de Duplicados y Arbol se lanzan con `run_async(..., resume_meta={...})`: "Guardar Pausa" crea una sesion `kind="rescan"` y Duplicados reutiliza las huellas de `HashCache` (`hash_cache.sqlite`). `Pausar` congela cualquier tarea que llame `controller.checkpoint()`; `Guardar Pausa` solo funciona en tareas que manejan `"save_pause"` y guardan un `TaskSessionRecord` (hoy unicamente `junk_clean`: limpieza de temporales y su reanudacion). Lanzar esas tareas con `_run_async(..., supports_save=True)`; las demas no muestran el boton.

## Comandos Clave

Rust (desde `rust\`; `--offline` porque las dependencias ya estan en la cache de cargo):

```powershell
# Pruebas, formato y lint (NUNCA declarar validado sin correr esto)
cargo test --workspace --offline
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --offline -- -D warnings

# Ejecutar la app en modo desarrollo
cargo run -p winopti-app --offline

# Release: exe, Novedades/guias en HTML, WinOptiAI-Setup.exe, Portable y SHA256SUMS en dist_rust\ (esperar exit code 0)
powershell -NoProfile -File scripts\build_rust_release.ps1
```

Python (version `v0.6.x`, siempre con `uv`; en carpeta OneDrive usar `--no-sync`):

```powershell
# Ejecutar pruebas automatizadas (NUNCA declarar validado sin correr esto)
uv run --no-sync pytest -v

# Sincronizar entorno solo si se cambiaron dependencias en pyproject.toml
uv sync --extra dev --link-mode=copy

# Ejecutar la aplicacion en modo desarrollo
uv run --no-sync python -m winoptiai.app

# Compilar WinOptiAI-Portable.exe y WinOptiAI-Setup.exe (esperar exit code 0 antes de leer dist\)
uv run --no-sync python scripts/build_exe.py
```

## Convenciones de Git, Versionado y Notas

- Rama principal: `main`.
- **Rust:** version unica en `rust/Cargo.toml` (`[workspace.package] version`, hoy `1.0.0`) y primera entrada de `CHANGELOG.md`; la prueba `whats_new_dialog::tests` y `export_notes` fallan si no coinciden.
- **Python:** version en `VERSION` (actualmente `0.6.10`), sincronizada con `pyproject.toml`, `packaging/installer.iss`, `tests/test_sre_and_hardware.py` y `CHANGELOG.md`.
- En Windows con `gh release create`, escribir notas en archivo temporal y pasar `--notes-file`.
- Usar commits semanticos descriptivos en espanol (`feat(core): ...`, `fix(ui): ...`, `docs: ...`).
- Adjuntar `git notes` tecnicas con contexto de verificacion a los commits principales (`git log --show-notes`, `git push origin main "refs/notes/*"`).
