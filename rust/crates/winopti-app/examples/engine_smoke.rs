//! Prueba de humo de solo lectura de todas las integraciones con el sistema (no modifica nada).
//! Uso: cargo run --release -p winopti-app --example engine_smoke

use std::time::Instant;

fn step<T, F: FnOnce() -> T>(name: &str, f: F) -> T {
    let t = Instant::now();
    let out = f();
    eprintln!("[{:>6.1}s] {name}", t.elapsed().as_secs_f64());
    out
}

fn trunc(s: String, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}...", s.chars().take(n).collect::<String>())
    } else {
        s
    }
}

fn main() {
    println!("== Telemetria PDH ==");
    let mut sampler = winopti_process::telemetry::TelemetrySampler::new();
    let _ = sampler.sample();
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let live = step("telemetry.sample", || sampler.sample());
    println!("{}", trunc(format!("{live:?}"), 900));

    println!("\n== Memoria / disco ==");
    println!("{:?}", winopti_win32::get_memory_snapshot());
    println!("{:?}", winopti_win32::disk_usage_gb("C:\\"));

    println!("\n== Energia (powercfg) ==");
    let p = step(
        "get_active_power_status",
        winopti_system::get_active_power_status,
    );
    println!("{p:?}");

    println!("\n== Unidades (Get-Volume) ==");
    match step("list_volumes", winopti_system::list_volumes) {
        Ok(v) => {
            for x in &v {
                println!("{x:?}");
            }
            println!("{:?}", winopti_system::ssd_health_summary(&v));
        }
        Err(e) => println!("ERROR list_volumes: {e}"),
    }
    for it in winopti_system::system_space_items() {
        println!("{it:?}");
    }

    println!("\n== Registro (solo escaneo) ==");
    let broken = step("scan_registry", || winopti_system::scan_registry(|_, _| {}));
    println!("entradas rotas: {}", broken.len());
    for b in broken.iter().take(15) {
        println!("  {} | {} | {}", b.category, b.full_key(), b.reason);
    }

    println!("\n== Temporales (solo escaneo) ==");
    let junk = step("scan_junk_targets", || {
        winopti_storage::junk_scanner::scan_junk_targets(None, None, None)
    });
    for j in &junk {
        println!("{}", trunc(format!("{j:?}"), 300));
    }

    println!("\n== Apps en segundo plano ==");
    let bg = step("list_closable_background_apps", || {
        winopti_process::background_apps::list_closable_background_apps(40.0, 2.0)
    });
    for b in bg.iter().take(12) {
        println!("{}", trunc(format!("{b:?}"), 260));
    }

    println!("\n== Inicio de Windows ==");
    let st = step("scan_startup_items", || {
        winopti_apps::scan_startup_items(|_, _| {})
    });
    println!("elementos: {}", st.len());
    for s in st.iter().take(40) {
        println!("{}", trunc(format!("{s:?}"), 260));
    }
    println!("{:?}", winopti_apps::read_last_boot_summary());

    println!("\n== Aplicaciones instaladas ==");
    let mut apps = step("list_installed_apps", || {
        winopti_apps::list_installed_apps(|_, _| {})
    });
    println!("apps: {}", apps.len());
    let usage_known = apps
        .iter()
        .filter(|a| !format!("{a:?}").contains("last_used_ts: 0.0"))
        .count();
    println!("apps con ULTIMO USO conocido (aprox): {usage_known}");
    let (n, msg) = step("check_app_updates_winget", || {
        winopti_apps::check_app_updates_winget(&mut apps)
    });
    println!("winget: {n} | {msg}");
    for a in apps.iter().filter(|a| winopti_apps::can_upgrade(a)) {
        println!(
            "  ACTUALIZAR {} | {} -> {} | id={} | lote: {}",
            a.name,
            a.version,
            a.available_version,
            a.winget_id,
            winopti_apps::bulk_upgrade_skip_reason(a)
        );
    }
    for a in apps.iter().take(6) {
        println!("{}", trunc(format!("{a:?}"), 420));
    }
    if let Some(a) = apps.iter().find(|a| !a.winget_id.is_empty()) {
        let info = step("winget_package_info", || {
            winopti_apps::winget_package_info(a)
        });
        println!("info {}: {}", a.name, trunc(format!("{info:?}"), 600));
    }

    println!("\n== Hardware / BIOS ==");
    let rep = step(
        "audit_hardware_and_bios",
        winopti_system::audit_hardware_and_bios,
    );
    println!("{}", trunc(format!("{rep:?}"), 2500));

    println!("\n== Drivers / firmware (Windows Update) ==");
    let dr = step(
        "check_pending_driver_updates",
        winopti_system::check_pending_driver_updates,
    );
    println!("{}", trunc(format!("{dr:?}"), 1500));

    println!("\n== Actualizador (solo consulta) ==");
    let up = step("check_for_updates", || {
        winopti_core::updater::check_for_updates(winopti_core::updater::APP_VERSION)
    });
    println!(
        "{}",
        trunc(
            format!(
                "{:?} | {}",
                up.1.as_ref().map(|r| (
                    &r.tag,
                    r.update_available,
                    r.setup_url.is_some(),
                    r.checksums_url.is_some()
                )),
                up.2
            ),
            600
        )
    );
    println!(
        "detect_installed_dir: {:?}",
        winopti_core::updater::detect_installed_dir()
    );

    println!("\nFIN");
}
