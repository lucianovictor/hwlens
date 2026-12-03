//! User interface shell: sidebar navigation, page header, status bar, and the
//! floating windows (sensor graphs, alert editor, rename).

mod icons;
mod pages;
mod sensors;
mod system;
mod theme;
mod widgets;

use crate::collect::{HelperStatus, SharedRef};
use crate::config::{Alert, Config};
use crate::logger::CsvLogger;
use crate::model::Unit;
use crate::summary::Summary;
use crate::sysinfo;
use crate::tray::TrayCmd;
use eframe::egui::{self, Color32, RichText};
use std::sync::mpsc::Receiver;
use theme::Pal;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Dashboard,
    Sensors,
    Cpu,
    Gpu,
    Memory,
    Storage,
    Network,
    System,
    Diagnostics,
    Settings,
}

const PAGES: &[(Page, &str, &str)] = &[
    (Page::Dashboard, icons::HOUSE, "Dashboard"),
    (Page::Sensors, icons::THERMOMETER, "Sensors"),
    (Page::Cpu, icons::CPU, "CPU"),
    (Page::Gpu, icons::GPU, "GPU"),
    (Page::Memory, icons::MEMORY, "Memory"),
    (Page::Storage, icons::DRIVE, "Storage"),
    (Page::Network, icons::NETWORK, "Network"),
    (Page::System, icons::DESKTOP, "System"),
    (Page::Diagnostics, icons::STETHOSCOPE, "Diagnostics"),
    (Page::Settings, icons::GEAR, "Settings"),
];

pub struct App {
    shared: SharedRef,
    cfg: Config,
    saved_cfg: Config,
    applied_style: Option<(bool, f32)>,
    page: Page,
    cpu_tab: usize,
    system_tab: usize,
    sensor_filter: String,
    selected: Option<String>,
    graphs: Vec<String>,
    summary: Option<Summary>,
    sys_overview: Vec<(String, String)>,
    rename: Option<(String, String)>,
    status: Option<String>,
    tray_rx: Receiver<TrayCmd>,
    /// (sensor id, label, unit, alert being edited)
    alert_edit: Option<(String, String, Unit, Alert)>,
    sysinfo: Option<sysinfo::Node>,
    sysinfo_sel: Vec<usize>,
    nvidia_names: Vec<String>,
    dmi_loaded: bool,
    start_minimized: bool,
    quitting: bool,
    logo: Option<egui::TextureHandle>,
    /// Debug: HWLENS_SCREENSHOT_DIR makes each window save a screenshot once.
    shots: Option<(std::path::PathBuf, std::time::Instant, std::collections::HashSet<String>)>,
}

/// Saves the current viewport as a PPM image (debug aid, no extra deps).
fn take_shot(ctx: &egui::Context, path: std::path::PathBuf) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
        let mut data = format!("P6\n{} {}\n255\n", img.resolution()[0], img.resolution()[1]).into_bytes();
        for p in img.pixels().iter() {
            data.extend_from_slice(&[p.r(), p.g(), p.b()]);
        }
        let _ = std::fs::write(path, data);
    })));
}

fn os_overview() -> Vec<(String, String)> {
    let distro = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())))
        .unwrap_or_else(|| "Linux".into());
    let kernel = crate::collect::util::read_str("/proc/sys/kernel/osrelease").unwrap_or_default();
    vec![
        ("Distro".into(), distro),
        ("Kernel".into(), kernel),
        ("Architecture".into(), std::env::consts::ARCH.into()),
        ("Desktop".into(), format!("{} ({})", std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(), std::env::var("XDG_SESSION_TYPE").unwrap_or_default())),
    ]
}

impl App {
    pub fn new(
        shared: SharedRef,
        cfg: Config,
        show_summary: bool,
        show_sysinfo: bool,
        start_minimized: bool,
        tray_rx: Receiver<TrayCmd>,
    ) -> Self {
        let debug_shots = std::env::var_os("HWLENS_SCREENSHOT_DIR");
        if cfg.helper_autostart {
            crate::collect::start_helper(&shared);
        }
        let page = if show_summary || show_sysinfo { Page::System } else { Page::Dashboard };
        let page = match std::env::var("HWLENS_PAGE").ok().as_deref() {
            Some(name) => PAGES.iter().find(|(_, _, l)| l.eq_ignore_ascii_case(name)).map_or(page, |p| p.0),
            None => page,
        };
        Self {
            shared,
            saved_cfg: cfg.clone(),
            cfg,
            applied_style: None,
            page,
            cpu_tab: 0,
            system_tab: if show_summary && !show_sysinfo { 1 } else { 0 },
            sensor_filter: String::new(),
            selected: None,
            graphs: Vec::new(),
            summary: None,
            sys_overview: os_overview(),
            rename: None,
            status: None,
            tray_rx,
            alert_edit: None,
            sysinfo: None,
            sysinfo_sel: Vec::new(),
            nvidia_names: crate::collect::nvidia::Nvidia::new().names(),
            dmi_loaded: false,
            start_minimized,
            quitting: false,
            logo: None,
            shots: debug_shots.map(|d| (d.into(), std::time::Instant::now(), Default::default())),
        }
    }

    fn pal(&self) -> Pal {
        theme::pal(self.cfg.dark)
    }

    fn apply_style(&mut self, ctx: &egui::Context) {
        if self.applied_style.is_none() {
            theme::install_fonts(ctx);
            if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/hwlens-64.png")) {
                let img = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
                self.logo = Some(ctx.load_texture("logo", img, egui::TextureOptions::LINEAR));
            }
        }
        let want = (self.cfg.dark, self.cfg.font_size);
        if self.applied_style != Some(want) {
            theme::apply(ctx, self.pal(), self.cfg.font_size);
            self.applied_style = Some(want);
        }
    }

    fn toggle_logging(&mut self) {
        let mut s = self.shared.lock().unwrap();
        if let Some(l) = s.logger.take() {
            self.status = Some(match l.finish() {
                Ok(p) => format!("Log saved: {}", p.display()),
                Err(e) => format!("Log error: {e}"),
            });
            return;
        }
        let columns: Vec<(String, String, String)> = s
            .model
            .groups
            .iter()
            .flat_map(|g| {
                g.sensors
                    .iter()
                    .filter(|x| !self.cfg.hidden.contains(&x.id))
                    .map(|x| (x.id.clone(), self.cfg.label(&x.id, &x.label).to_string(), g.name.clone()))
            })
            .collect();
        let name = chrono::Local::now().format("HWLens_%Y-%m-%d_%H-%M-%S.csv").to_string();
        let path = self.cfg.log_dir.join(name);
        match CsvLogger::start(path.clone(), columns, &s.model) {
            Ok(l) => {
                s.logger = Some(l);
                s.log_error = None;
                self.status = Some(format!("Logging to {}", path.display()));
            }
            Err(e) => self.status = Some(format!("Could not start log: {e}")),
        }
    }

    /// True once per window name, after the UI has had time to fill with data.
    fn want_shot(&mut self, name: &str) -> Option<std::path::PathBuf> {
        let (dir, start, done) = self.shots.as_mut()?;
        if start.elapsed().as_secs_f32() < 6.0 || done.contains(name) {
            return None;
        }
        done.insert(name.to_string());
        Some(dir.join(format!("{name}.ppm")))
    }
}

pub(crate) fn unit_icon(u: Unit) -> (&'static str, Color32) {
    match u {
        Unit::Celsius => (icons::THERMOMETER, theme::TEMP),
        Unit::MHz | Unit::Ratio => (icons::TIMER, theme::CPU),
        Unit::Percent => (icons::CHART_BAR, theme::GPU),
        Unit::Rpm => (icons::FAN, theme::NETWORK),
        Unit::Watt | Unit::Amp => (icons::LIGHTNING, theme::POWER),
        Unit::Volt => (icons::PLUG, theme::RAM),
        Unit::MB => (icons::MEMORY, theme::RAM),
        Unit::GB => (icons::DRIVE, theme::STORAGE),
        Unit::MBps | Unit::KBps => (icons::ARROWS_DOWN_UP, theme::NETWORK),
        Unit::Wh => (icons::BATTERY, theme::GPU),
        Unit::YesNo => (icons::WARNING, theme::POWER),
        Unit::Count => ("#", Color32::from_rgb(130, 140, 160)),
        Unit::Hours => (icons::RESET, Color32::from_rgb(130, 140, 160)),
        Unit::Dbm => (icons::SIGNAL, theme::NETWORK),
    }
}

pub(crate) fn group_icon(id: &str) -> &'static str {
    match id {
        i if i.starts_with("system") => icons::DESKTOP,
        i if i.starts_with("cpu") => icons::CPU,
        i if i.starts_with("gpu") || i.starts_with("nvgpu") => icons::GPU,
        i if i.starts_with("smart") || i.starts_with("drive") => icons::DRIVE,
        i if i.starts_with("net") => icons::NETWORK,
        i if i.starts_with("bat") => icons::BATTERY,
        _ => icons::WRENCH,
    }
}

fn fmt_elapsed(secs: f64) -> String {
    let s = secs as u64;
    format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.apply_style(&ctx);
        if std::mem::take(&mut self.start_minimized) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        // "Close to tray": the window's X minimizes instead of quitting.
        if ctx.input(|i| i.viewport().close_requested()) && self.cfg.close_to_tray && self.cfg.tray_main && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        self.sync_shared();

        if let Some(p) = self.want_shot("main") {
            take_shot(&ctx, p);
        }
        // New data triggers its own repaint (collector thread). Besides that, only the
        // status-bar timer changes, so wake up exactly when it ticks to the next second.
        let elapsed_ms = (self.shared.lock().unwrap().model.elapsed_secs() * 1000.0) as u64;
        ctx.request_repaint_after(std::time::Duration::from_millis(1000 - elapsed_ms % 1000 + 5));

        let p = self.pal();
        self.sidebar(ui, &p);
        self.status_bar(ui, &p);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 20, right: 20, top: 14, bottom: 10 }))
            .show(ui, |ui| {
                self.page_header(ui, &p);
                ui.add_space(10.0);
                if self.page == Page::Sensors {
                    self.sensors_page(ui, &p);
                    return;
                }
                egui::ScrollArea::vertical().id_salt(("page", self.page as u8)).auto_shrink([false, false]).show(ui, |ui| {
                    match self.page {
                        Page::Dashboard => self.dashboard_page(ui, &p),
                        Page::Sensors => self.sensors_page(ui, &p),
                        Page::Cpu => self.cpu_page(ui, &p),
                        Page::Gpu => self.device_page(ui, &p, &["gpu", "nvgpu"], &["/busy", "/load", "/eng-video", "/eng-vcs", "/eng-dec", "/memload"], theme::GPU, "No GPU sensors found."),
                        Page::Memory => self.memory_page(ui, &p),
                        Page::Storage => self.device_page(ui, &p, &["smart-", "drive-"], &["/readrate", "/writerate", "/DriveTemperature"], theme::STORAGE, "No drives found."),
                        Page::Network => self.device_page(ui, &p, &["net-"], &["/dlrate", "/ulrate"], theme::NETWORK, "No network adapters found."),
                        Page::System => self.system_page(ui, &p),
                        Page::Diagnostics => self.diagnostics_page(ui, &p),
                        Page::Settings => self.settings_page(ui, &p),
                    }
                    ui.add_space(8.0);
                });
            });

        self.graph_windows(&ctx);
        self.rename_window(&ctx);
        self.alert_window(&ctx);

        if self.cfg != self.saved_cfg {
            if self.cfg.autostart != self.saved_cfg.autostart {
                if let Err(e) = crate::config::set_autostart(self.cfg.autostart) {
                    self.status = Some(format!("Autostart: {e}"));
                }
            }
            self.cfg.save();
            self.saved_cfg = self.cfg.clone();
        }
    }

    /// Runs even while the window is minimized: handles tray menu commands.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(cmd) = self.tray_rx.try_recv() {
            match cmd {
                TrayCmd::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayCmd::Reset => self.shared.lock().unwrap().model.reset(),
                TrayCmd::ToggleLog => self.toggle_logging(),
                TrayCmd::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                TrayCmd::RemoveSensor(id) => self.cfg.tray.retain(|t| *t != id),
            }
        }
    }

    fn on_exit(&mut self) {
        if let Some(l) = self.shared.lock().unwrap().logger.take() {
            let _ = l.finish();
        }
    }
}

impl App {
    /// Mirrors settings the collector thread needs (interval, alerts, tray, widget).
    fn sync_shared(&mut self) {
        let mut s = self.shared.lock().unwrap();
        s.interval_ms = self.cfg.interval_ms;
        if let Some(e) = s.log_error.take() {
            self.status = Some(format!("Logging stopped: {e}"));
        }
        let label = |id: &String| {
            let default = s.model.find(id).map(|x| x.label.clone()).unwrap_or_else(|| id.clone());
            (id.clone(), self.cfg.label(id, &default).to_string())
        };
        let tray: Vec<_> = self.cfg.tray.iter().map(label).collect();
        let widget: Vec<_> = self.cfg.widget.iter().map(label).collect();
        s.tray_items = tray;
        s.widget_items = widget;
        s.tray_main = self.cfg.tray_main;
        if s.alerts != self.cfg.alerts {
            s.alerts = self.cfg.alerts.clone();
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, p: &Pal) {
        egui::Panel::left("sidebar")
            .resizable(false)
            .exact_size(196.0)
            .frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin::symmetric(10, 14)).stroke(egui::Stroke::new(1.0, p.border)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(t) = &self.logo {
                        ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(34.0, 34.0)));
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new("HWLens").font(theme::semibold(17.0)).color(p.text));
                        ui.label(RichText::new("Hardware Monitor").small().color(p.weak));
                    });
                });
                ui.add_space(16.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                for (page, icon, label) in PAGES {
                    if *page == Page::Diagnostics {
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);
                    }
                    if widgets::nav_item(ui, p, icon, label, self.page == *page) {
                        self.page = *page;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    let helper = self.shared.lock().unwrap().helper_status.clone();
                    let (txt, col) = match helper {
                        HelperStatus::On => ("\u{E306} Root sensors on", theme::OK),
                        HelperStatus::Starting => ("\u{E2B2} Authenticating…", theme::POWER),
                        HelperStatus::Failed(_) => ("\u{E4E0} Root sensors failed", theme::ALERT),
                        HelperStatus::Off => ("\u{E2FA} Enable root sensors", p.weak),
                    };
                    let r = ui.add(egui::Button::new(RichText::new(txt).small().color(col)).frame(false));
                    if r.clicked() && matches!(helper, HelperStatus::Off | HelperStatus::Failed(_)) {
                        crate::collect::start_helper(&self.shared);
                    }
                    r.on_hover_text("Privileged helper (pkexec): effective clocks, VID, CPU power, NVMe health, memory modules");
                });
            });
    }

    fn page_header(&mut self, ui: &mut egui::Ui, p: &Pal) {
        let title = PAGES.iter().find(|x| x.0 == self.page).map_or("", |x| x.2);
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(theme::semibold(22.0)).color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let kernel = self.sys_overview.iter().find(|(k, _)| k == "Kernel").map(|(_, v)| v.as_str()).unwrap_or("");
                let distro = self.sys_overview.iter().find(|(k, _)| k == "Distro").map(|(_, v)| v.as_str()).unwrap_or("");
                ui.label(
                    RichText::new(format!("Uptime: {}   │   Distro: {distro}   │   Kernel: {kernel}", pages::uptime()))
                        .small()
                        .color(p.weak),
                );
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, p: &Pal) {
        egui::Panel::bottom("status")
            .frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin::symmetric(14, 5)).stroke(egui::Stroke::new(1.0, p.border)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (elapsed, logging, rows, poll_ms, rapl_denied) = {
                        let s = self.shared.lock().unwrap();
                        let denied = s.rapl_denied && s.helper_status != HelperStatus::On;
                        (s.model.elapsed_secs(), s.logger.is_some(), s.logger.as_ref().map_or(0, |l| l.rows), s.model.last_poll_ms, denied)
                    };
                    ui.label(RichText::new(format!("\u{E1A0} {}", fmt_elapsed(elapsed))).font(theme::mono(12.0)).color(p.weak))
                        .on_hover_text(format!("Monitoring time · polling every {} ms · last poll {poll_ms:.1} ms", self.cfg.interval_ms));
                    if logging {
                        ui.label(RichText::new(format!("\u{E3EE} REC {rows}")).small().color(theme::ALERT));
                    }
                    if rapl_denied {
                        ui.label(RichText::new("\u{E4E0} CPU power needs root sensors").small().color(theme::POWER));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("HWLens {}", env!("CARGO_PKG_VERSION"))).small().color(p.weak));
                        if let Some(st) = &self.status {
                            ui.add(egui::Label::new(RichText::new(st).small().color(p.weak)).truncate());
                        }
                    });
                });
            });
    }

    fn memory_page(&mut self, ui: &mut egui::Ui, p: &Pal) {
        self.device_page(ui, p, &["system"], &["/pmload", "/vmload", "/swapload"], theme::RAM, "No memory data.");
        let modules: Vec<(String, Vec<(String, String)>)> = self
            .sysinfo
            .as_ref()
            .and_then(|r| r.children.iter().find(|n| n.label == "Memory"))
            .map(|m| m.children.iter().map(|c| (c.label.clone(), c.props.iter().filter(|(k, _)| !k.starts_with('#')).cloned().collect())).collect())
            .unwrap_or_default();
        widgets::card(ui, p, |ui| {
            widgets::card_title(ui, p, icons::MEMORY, theme::RAM, "Memory Modules", None);
            if modules.is_empty() {
                let have = self.shared.lock().unwrap().dmi.is_some();
                ui.label(
                    RichText::new(if have { "Open System → Hardware once to load module details." } else { "\u{E2FA} Enable root sensors to read module details (SMBIOS)." })
                        .small()
                        .color(p.weak),
                );
                if have && self.sysinfo.is_none() {
                    self.sysinfo = Some(sysinfo::gather(self.shared.lock().unwrap().dmi.as_deref(), &self.nvidia_names));
                    self.dmi_loaded = true;
                }
            }
            for (name, props) in &modules {
                ui.label(RichText::new(name).font(theme::semibold(13.0)).color(p.text));
                for (k, v) in props {
                    widgets::kv_row(ui, p, k, v);
                }
                ui.add_space(6.0);
            }
        });
        if self.sysinfo.is_none() && self.shared.lock().unwrap().dmi.is_some() {
            self.sysinfo = Some(sysinfo::gather(self.shared.lock().unwrap().dmi.as_deref(), &self.nvidia_names));
            self.dmi_loaded = true;
        }
    }

    fn graph_windows(&mut self, ctx: &egui::Context) {
        let mut closed = Vec::new();
        let ids = self.graphs.clone();
        let p = self.pal();
        for id in &ids {
            let shot = self.want_shot(&format!("graph-{}", id.replace('/', "_")));
            let s = self.shared.lock().unwrap();
            let Some(x) = s.model.find(id) else { continue };
            let label = self.cfg.label(id, &x.label).to_string();
            let unit = x.unit;
            let pts: Vec<[f64; 2]> = x.history.iter().copied().collect();
            let stats = [("Current", x.value), ("Min", x.min), ("Max", x.max), ("Avg", x.avg())];
            drop(s);
            let color = unit_icon(unit).1;

            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(("graph", id)),
                egui::ViewportBuilder::default().with_title(format!("{label} — HWLens")).with_inner_size([560.0, 280.0]),
                |ui, _class| {
                    egui::Panel::top("stats").frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin::symmetric(12, 8))).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&label).font(theme::semibold(14.0)).color(p.text));
                            ui.add_space(10.0);
                            for (n, v) in stats {
                                ui.label(RichText::new(n).small().color(p.weak));
                                ui.label(RichText::new(v.map(|v| unit.format(v)).unwrap_or_default()).font(theme::mono(12.5)).color(p.text));
                                ui.add_space(6.0);
                            }
                        });
                    });
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.card).inner_margin(8)).show(ui, |ui| {
                        let mut plot = egui_plot::Plot::new(("plot", id))
                            .allow_drag(false)
                            .allow_zoom(false)
                            .allow_scroll(false)
                            .allow_boxed_zoom(false)
                            .show_x(false)
                            .x_axis_formatter(|m, _| fmt_elapsed(m.value.max(0.0)))
                            .y_axis_formatter(move |m, _| unit.format(m.value));
                        if matches!(unit, Unit::Percent) {
                            plot = plot.include_y(0.0).include_y(100.0);
                        }
                        if matches!(unit, Unit::YesNo) {
                            plot = plot.include_y(0.0).include_y(1.0);
                        }
                        plot.show(ui, |pl| {
                            pl.line(egui_plot::Line::new(label.clone(), pts.clone()).color(color).width(2.0).fill(0.0).fill_alpha(0.15));
                        });
                    });
                    if let Some(path) = shot.clone() {
                        take_shot(ui.ctx(), path);
                    }
                    if ui.input(|i| i.viewport().close_requested()) {
                        closed.push(id.clone());
                    }
                },
            );
        }
        self.graphs.retain(|g| !closed.contains(g));
    }

    fn rename_window(&mut self, ctx: &egui::Context) {
        let Some((id, text)) = &mut self.rename else { return };
        let mut done = None;
        egui::Window::new("\u{E3B4} Rename Sensor").collapsible(false).resizable(false).show(ctx, |ui| {
            let r = ui.add(egui::TextEdit::singleline(text).desired_width(280.0));
            r.request_focus();
            ui.horizontal(|ui| {
                if ui.button("OK").clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    done = Some(false);
                }
                if ui.button("Default").clicked() {
                    self.cfg.renamed.remove(id.as_str());
                    done = Some(false);
                }
            });
        });
        match done {
            Some(true) => {
                let (id, text) = self.rename.take().unwrap();
                if text.trim().is_empty() {
                    self.cfg.renamed.remove(&id);
                } else {
                    self.cfg.renamed.insert(id, text.trim().to_string());
                }
            }
            Some(false) => self.rename = None,
            None => {}
        }
    }

    fn alert_window(&mut self, ctx: &egui::Context) {
        let Some((id, label, unit, a)) = &mut self.alert_edit else { return };
        let mut done: Option<bool> = None;
        let current = self.shared.lock().unwrap().model.find(id).and_then(|x| x.value);
        egui::Window::new(format!("\u{E0CE} Alert: {label}")).collapsible(false).resizable(false).show(ctx, |ui| {
            if let Some(v) = current {
                ui.label(format!("Current value: {}", unit.format(v)));
                ui.separator();
            }
            ui.checkbox(&mut a.enabled, "Enable monitoring of this sensor");
            ui.add_enabled_ui(a.enabled, |ui| {
                egui::Grid::new("alert").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    for (text, limit) in [("Alert if value >", &mut a.above), ("Alert if value <", &mut a.below)] {
                        let mut on = limit.is_some();
                        ui.checkbox(&mut on, text);
                        if on && limit.is_none() {
                            *limit = Some(current.unwrap_or(0.0).round());
                        } else if !on {
                            *limit = None;
                        }
                        if let Some(l) = limit {
                            ui.add(egui::DragValue::new(l).speed(0.5).suffix(format!(" {}", unit.suffix())));
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
                ui.checkbox(&mut a.notify, "Show desktop notification");
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("OK").clicked() {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    done = Some(false);
                }
                if ui.button("Remove Alert").clicked() {
                    a.above = None;
                    a.below = None;
                    done = Some(true);
                }
            });
        });
        if let Some(save) = done {
            let (id, _, _, a) = self.alert_edit.take().unwrap();
            if save {
                if a.above.is_none() && a.below.is_none() {
                    self.cfg.alerts.remove(&id);
                } else {
                    self.cfg.alerts.insert(id, a);
                }
            }
        }
    }
}
