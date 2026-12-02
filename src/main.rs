mod alerts;
mod collect;
mod config;
mod helper;
mod logger;
mod model;
mod summary;
mod sysinfo;
mod tray;
mod ui;
mod widget;

use eframe::egui;
use std::sync::{Arc, Mutex};

fn main() -> eframe::Result {
    if std::env::args().nth(1).as_deref() == Some("--helper") {
        helper::run_helper();
    }
    let cfg = config::Config::load();
    if std::env::args().any(|a| a == "--dump") {
        dump();
        return Ok(());
    }
    let show_summary = std::env::args().any(|a| a == "--summary");
    let show_sysinfo = std::env::args().any(|a| a == "--info");

    let shared = Arc::new(Mutex::new(collect::Shared::new(cfg.interval_ms)));
    let (tray_tx, tray_rx) = std::sync::mpsc::channel();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("HWLens — Sensor Status")
            .with_app_id("hwlens")
            .with_inner_size([820.0, 900.0])
            .with_min_inner_size([480.0, 300.0]),
        ..Default::default()
    };

    eframe::run_native(
        "HWLens",
        options,
        Box::new(move |cc| {
            collect::spawn(shared.clone(), cc.egui_ctx.clone(), tray_tx);
            Ok(Box::new(ui::App::new(shared, cfg, show_summary, show_sysinfo, tray_rx)))
        }),
    )
}

/// Prints every sensor to stdout (two polls, 1 s apart, so rates have values).
fn dump() {
    let mut c = collect::Collectors::new();
    let mut m = model::Model::new();
    m.apply(c.poll(None));
    std::thread::sleep(std::time::Duration::from_secs(1));
    m.apply(c.poll(None));
    for g in &m.groups {
        println!("\n[{}]", g.name);
        for s in &g.sensors {
            let v = s.value.map(|v| s.unit.format(v)).unwrap_or_else(|| "—".into());
            println!("  {:<40} {}", s.label, v);
        }
    }
    if c.cpu.rapl_denied {
        println!("\n(RAPL power counters are root-only: CPU power not shown)");
    }
}
