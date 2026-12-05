# Arquitectura Tecnica — WinOptiAI · by TRODAI

## Vision General

**WinOptiAI 1.0.0** es una aplicacion nativa en Rust + egui: un solo ejecutable, sin Python ni archivos que se desempacan en cada arranque. El codigo vive en `rust/` como un workspace de crates desacoplados; la interfaz nunca hace trabajo pesado en su hilo (las tareas largas van a la cola de `task_queue.rs`, hasta 3 a la vez, con pausa y cancelacion cooperativas).

1. **Puente Win32 (`winopti-win32`):** crate oficial `windows`. Atributos solo-nube de OneDrive (`fs.rs`, nunca hidrata), Registro, procesos (EcoQoS, `EmptyWorkingSet` acotado), PDH, planes de energia con `powrprof.dll`, bandeja (`Shell_NotifyIconW`), instancia unica, descargas HTTPS con WinHTTP, vista previa WinRT y registro de fallos graves.
2. **Nucleo y guardias (`winopti-core`):** Boveda/Cuarentena transaccional y rutas protegidas (`safety_guard.rs`), politica SRE y configuracion (`sre_policy.rs`), unico ejecutor de PowerShell con las reglas antivirus de la v0.6.10 (`ps_runner.rs`), actualizador con SHA-256 obligatorio (`updater.rs`), historial `metrics.sqlite`, avisos, Vigia diario, textos ES/EN/PT y `crash_guard.rs`.
3. **Motores (`winopti-storage`, `winopti-process`, `winopti-system`, `winopti-apps`):** temporales, duplicados BLAKE3 con `program_guard.rs` (nunca programas, entornos ni carpetas copiadas), arbol, huerfanos y OneDrive; telemetria y AI Boost/Modo Enfoque reversibles (excluyen agentes IA e instaladores); termica, BIOS, controladores, unidades y Registro roto; inventario y actualizaciones con winget, inicio de Windows reversible y ULTIMO USO.
4. **Interfaz (`winopti-app`):** egui/eframe 0.30 con paleta TRODAI, esquinas rectas, `Space Grotesk` + `JetBrains Mono` e iconos SVG (`resvg`). Siete pestanas, Configuracion, Novedades en formato de lectura, Centro de avisos, Tour con Prueba rapida y ayuda al pasar el mouse en cada control (`help.rs`).

Los datos estan en `%LOCALAPPDATA%\WinOptiAI\` y son los mismos de la v0.6.10 (configuracion, historial, avisos y Boveda), por lo que la migracion no pide configurar nada. El instalador (`packaging/installer_rust.iss`) usa el mismo `AppId` que la version Python y quita sus restos al actualizar.

Detalle por modulo: `AGENTS.md` (mapa de crates) y `CLAUDE.md` (reglas de diseno y seguridad).
