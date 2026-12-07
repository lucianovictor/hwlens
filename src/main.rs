mod alerts;
mod collect;
mod config;
mod helper;
mod logger;
mod model;
mod platform;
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
    if std::env::args().any(|a| a == "--bench" || a == "--dump") {
        // Terminal modes: exit quietly when piped into `head` etc. instead of panicking on EPIPE.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    }
    if std::env::args().any(|a| a == "--bench") {
        bench();
        return Ok(());
    }
    if std::env::args().any(|a| a == "--dump") {
        dump();
        return Ok(());
    }
    let show_summary = std::env::args().any(|a| a == "--summary");
    let show_sysinfo = std::env::args().any(|a| a == "--info");
    let start_minimized = std::env::args().any(|a| a == "--minimized");
    config::desktop_integration();

    let shared = Arc::new(Mutex::new(collect::Shared::new(cfg.interval_ms)));
    let (tray_tx, tray_rx) = std::sync::mpsc::channel();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("HWLens — Sensor Status")
            .with_app_id(platform::app_id())
            .with_inner_size(debug_window_size().unwrap_or([1280.0, 820.0]))
            .with_min_inner_size([900.0, 560.0])
            .with_icon(Arc::new(eframe::icon_data::from_png_bytes(include_bytes!("../assets/hwlens-256.png")).expect("bundled icon"))),
        ..Default::default()
    };

    eframe::run_native(
        "HWLens",
        options,
        Box::new(move |cc| {
            collect::spawn(shared.clone(), cc.egui_ctx.clone(), tray_tx);
            Ok(Box::new(ui::App::new(shared, cfg, show_summary, show_sysinfo, start_minimized, tray_rx)))
        }),
    )
}

/// Debug: HWLENS_WINDOW_SIZE=WxH opens the window at that size (UI testing).
fn debug_window_size() -> Option<[f32; 2]> {
    let v = std::env::var("HWLENS_WINDOW_SIZE").ok()?;
    let (w, h) = v.split_once('x')?;
    Some([w.trim().parse().ok()?, h.trim().parse().ok()?])
}

/// Times each collector over 50 polls (200 ms apart) and prints the averages.
fn bench() {
    let mut c = collect::Collectors::new();
    let mut total: Vec<(&str, f64, f64, f64)> = Vec::new(); // name, avg wall, max wall, avg cpu
    let n = 50;
    for i in 0..n {
        for (j, (name, wall, cpu)) in c.poll_timed().into_iter().enumerate() {
            let (ms, cpu_ms) = (wall.as_secs_f64() * 1000.0, cpu.as_secs_f64() * 1000.0);
            if i == 0 {
                total.push((name, 0.0, 0.0, 0.0));
            }
            total[j].1 += ms / n as f64;
            total[j].2 = total[j].2.max(ms);
            total[j].3 += cpu_ms / n as f64;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    println!("{:<10} {:>9} {:>9} {:>9}", "collector", "avg ms", "max ms", "cpu ms");
    for (name, avg, max, cpu) in &total {
        println!("{name:<10} {avg:>9.3} {max:>9.3} {cpu:>9.3}");
    }
    println!("{:<10} {:>9.3} {:>9} {:>9.3}", "total", total.iter().map(|t| t.1).sum::<f64>(), "", total.iter().map(|t| t.3).sum::<f64>());
}

/// Prints every sensor to stdout (two polls, 1 s apart, so rates have values).
fn dump() {
    // `--dump --root` also starts the privileged helper (asks for the password).
    let mut helper = if std::env::args().any(|a| a == "--root") {
        match helper::HelperClient::start() {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("root helper failed: {e}");
                None
            }
        }
    } else {
        None
    };
    let mut c = collect::Collectors::new();
    let mut m = model::Model::new();
    m.apply(c.poll(helper.as_mut().and_then(|h| h.poll()).as_ref()));
    std::thread::sleep(std::time::Duration::from_secs(1));
    m.apply(c.poll(helper.as_mut().and_then(|h| h.poll()).as_ref()));
    for g in &m.groups {
        println!("\n[{}]", g.name);
        for s in &g.sensors {
            let v = s.value.map(|v| s.unit.format(v)).unwrap_or_else(|| "—".into());
            println!("  {:<40} {}", s.label, v);
        }
    }
    if let Some(h) = helper.as_mut() {
        let dmi = h.dmi().unwrap_or_default();
        let tree = sysinfo::gather(Some(&dmi), &[]);
        if let Some(mem) = tree.children.iter().find(|n| n.label == "Memory") {
            println!("\n[Memory modules (DMI, {} bytes)]", dmi.len());
            for m in &mem.children {
                println!("  {}", m.label);
                for (k, v) in m.props.iter().filter(|(k, _)| !k.starts_with('#')) {
                    println!("    {k:<22} {v}");
                }
            }
        }
    } else if c.cpu.rapl_denied {
        println!("\n(RAPL power counters are root-only: CPU power not shown)");
    }
}
