//! User interface: the sensor status window (HWiNFO-style table),
//! per-sensor graph windows, system summary, settings and logging.

use crate::collect::{HelperStatus, Shared, SharedRef};
use crate::config::{Alert, Config};
use crate::sysinfo;
use crate::tray::TrayCmd;
use std::sync::mpsc::Receiver;
use crate::logger::CsvLogger;
use crate::model::Unit;
use crate::summary::Summary;
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

enum Row {
    Header(usize),
    Sensor(usize, usize),
}

pub struct App {
    shared: SharedRef,
    cfg: Config,
    saved_cfg: Config,
    applied_style: Option<(bool, f32)>,
    selected: Option<String>,
    graphs: Vec<String>,
    show_settings: bool,
    show_summary: bool,
    summary: Option<Summary>,
    rename: Option<(String, String)>,
    status: Option<String>,
    tray_rx: Receiver<TrayCmd>,
    /// (sensor id, label, unit, alert being edited)
    alert_edit: Option<(String, String, Unit, Alert)>,
    show_sysinfo: bool,
    sysinfo: Option<sysinfo::Node>,
    sysinfo_sel: Vec<usize>,
    nvidia_names: Vec<String>,
    dmi_loaded: bool,
    start_minimized: bool,
    quitting: bool,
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
        Self {
            tray_rx,
            alert_edit: None,
            show_sysinfo,
            sysinfo: None,
            sysinfo_sel: Vec::new(),
            nvidia_names: crate::collect::nvidia::Nvidia::new().names(),
            dmi_loaded: false,
            start_minimized,
            quitting: false,
            shared,
            saved_cfg: cfg.clone(),
            cfg,
            applied_style: None,
            selected: None,
            graphs: if debug_shots.is_some() { vec!["cpu0dts/pkg".into()] } else { Vec::new() },
            show_settings: false,
            show_summary,
            summary: None,
            rename: None,
            status: None,
            shots: debug_shots.map(|d| (d.into(), std::time::Instant::now(), Default::default())),
        }
    }

    fn apply_style(&mut self, ctx: &egui::Context) {
        let want = (self.cfg.dark, self.cfg.font_size);
        if self.applied_style == Some(want) {
            return;
        }
        ctx.set_theme(if self.cfg.dark { egui::Theme::Dark } else { egui::Theme::Light });
        let size = self.cfg.font_size;
        ctx.all_styles_mut(|s| {
            use egui::{FontFamily, FontId, TextStyle};
            s.text_styles = [
                (TextStyle::Small, FontId::new(size - 2.0, FontFamily::Proportional)),
                (TextStyle::Body, FontId::new(size, FontFamily::Proportional)),
                (TextStyle::Button, FontId::new(size, FontFamily::Proportional)),
                (TextStyle::Heading, FontId::new(size + 5.0, FontFamily::Proportional)),
                (TextStyle::Monospace, FontId::new(size, FontFamily::Monospace)),
            ]
            .into();
            s.spacing.item_spacing.y = 2.0;
            s.interaction.selectable_labels = false;
        });
        self.applied_style = Some(want);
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
}

fn unit_icon(u: Unit) -> (&'static str, Color32) {
    match u {
        Unit::Celsius => ("🌡", Color32::from_rgb(230, 80, 40)),
        Unit::MHz | Unit::Ratio => ("⏱", Color32::from_rgb(40, 120, 220)),
        Unit::Percent => ("📊", Color32::from_rgb(40, 160, 70)),
        Unit::Rpm => ("🌀", Color32::from_rgb(20, 160, 170)),
        Unit::Watt | Unit::Amp => ("⚡", Color32::from_rgb(220, 170, 0)),
        Unit::Volt => ("🔌", Color32::from_rgb(150, 80, 200)),
        Unit::MB => ("💾", Color32::from_rgb(110, 110, 130)),
        Unit::MBps | Unit::KBps => ("⇅", Color32::from_rgb(40, 120, 220)),
        Unit::Wh => ("🔋", Color32::from_rgb(40, 160, 70)),
        Unit::YesNo => ("⚠", Color32::from_rgb(220, 140, 0)),
        Unit::GB => ("💾", Color32::from_rgb(110, 110, 130)),
        Unit::Count => ("#", Color32::from_rgb(110, 110, 130)),
        Unit::Hours => ("🕑", Color32::from_rgb(110, 110, 130)),
        Unit::Dbm => ("📶", Color32::from_rgb(40, 120, 220)),
    }
}

fn group_icon(id: &str) -> &'static str {
    match id {
        i if i.starts_with("system") => "🖥",
        i if i.starts_with("cpu") => "🔲",
        i if i.starts_with("gpu") => "🎮",
        i if i.starts_with("smart") || i.starts_with("drive") => "💾",
        i if i.starts_with("net") => "🌐",
        i if i.starts_with("bat") => "🔋",
        _ => "🔧",
    }
}

fn fmt_elapsed(secs: f64) -> String {
    let s = secs as u64;
    format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

fn header_bg(dark: bool) -> Color32 {
    if dark { Color32::from_rgb(38, 52, 72) } else { Color32::from_rgb(214, 228, 245) }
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

        // Mirror settings the collector thread needs (interval, alerts, tray, widget).
        {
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

        if let Some(p) = self.want_shot("main") {
            take_shot(&ctx, p);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        self.toolbar(ui);
        self.sensor_table(ui);
        self.graph_windows(&ctx);
        self.summary_window(&ctx);
        self.settings_window(&ctx);
        self.rename_window(&ctx);
        self.alert_window(&ctx);
        self.sysinfo_window(&ctx);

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
    /// True once per window name, after the UI has had time to fill with data.
    fn want_shot(&mut self, name: &str) -> Option<std::path::PathBuf> {
        let (dir, start, done) = self.shots.as_mut()?;
        if start.elapsed().as_secs_f32() < 5.0 || done.contains(name) {
            return None;
        }
        done.insert(name.to_string());
        Some(dir.join(format!("{name}.ppm")))
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("toolbar").show(ui, |ui| {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                let (elapsed, logging, rows, poll_ms, rapl_denied) = {
                    let s = self.shared.lock().unwrap();
                    let denied = s.rapl_denied && s.helper_status != HelperStatus::On;
                    (s.model.elapsed_secs(), s.logger.is_some(), s.logger.as_ref().map_or(0, |l| l.rows), s.model.last_poll_ms, denied)
                };

                if ui.button("🕑 Reset").on_hover_text("Reset Min/Max/Average and the timer").clicked() {
                    self.shared.lock().unwrap().model.reset();
                }
                let log_btn = if logging {
                    egui::Button::new(RichText::new("⏹ Stop Log").color(Color32::WHITE)).fill(Color32::from_rgb(200, 40, 40))
                } else {
                    egui::Button::new("⏺ Start Log")
                };
                if ui.add(log_btn).on_hover_text("Log all visible sensors to CSV").clicked() {
                    self.toggle_logging();
                }
                if ui.button("🖥 System Info").clicked() {
                    self.show_sysinfo = true;
                }
                if ui.button("ℹ Summary").clicked() {
                    self.show_summary = true;
                }
                let helper = self.shared.lock().unwrap().helper_status.clone();
                match helper {
                    HelperStatus::Off | HelperStatus::Failed(_) => {
                        let r = ui.button("🔒 Root sensors").on_hover_text(
                            "Start the privileged helper (asks for your password via polkit).\n\
                             Adds effective clocks, core VID, CPU power, full NVMe S.M.A.R.T. and memory module details.",
                        );
                        if r.clicked() {
                            crate::collect::start_helper(&self.shared);
                        }
                        if let HelperStatus::Failed(e) = helper {
                            ui.label(RichText::new("⚠").color(Color32::from_rgb(220, 140, 0))).on_hover_text(format!("Helper: {e}"));
                        }
                    }
                    HelperStatus::Starting => {
                        ui.spinner();
                        ui.label(RichText::new("Waiting for authentication…").small());
                    }
                    HelperStatus::On => {
                        ui.label(RichText::new("🔓 Root").color(Color32::from_rgb(40, 160, 70)))
                            .on_hover_text("Privileged helper running");
                    }
                }
                if ui.button("⚙ Settings").clicked() {
                    self.show_settings = !self.show_settings;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("🕑 {}", fmt_elapsed(elapsed))).strong())
                        .on_hover_text(format!("Polling every {} ms · last poll took {poll_ms:.1} ms", self.cfg.interval_ms));
                    if logging {
                        ui.label(RichText::new(format!("● REC {rows}")).color(Color32::from_rgb(220, 40, 40)));
                    }
                    if rapl_denied {
                        ui.label(RichText::new("⚠ CPU power unavailable").color(Color32::from_rgb(220, 140, 0))).on_hover_text(
                            "The RAPL energy counters (/sys/class/powercap/intel-rapl*/energy_uj) are root-only.\n\
                             Click 🔒 Root sensors, or run ./install-permissions.sh once.",
                        );
                    }
                    if let Some(st) = &self.status {
                        ui.add(egui::Label::new(RichText::new(st).small()).truncate());
                    }
                });
            });
            ui.add_space(1.0);
        });
    }

    fn sensor_table(&mut self, ui: &mut egui::Ui) {
        let shared = self.shared.clone();
        let s = shared.lock().unwrap();
        let Shared { model, firing, .. } = &*s;

        let mut rows = Vec::new();
        for (gi, g) in model.groups.iter().enumerate() {
            rows.push(Row::Header(gi));
            if self.cfg.collapsed.contains(&g.id) {
                continue;
            }
            for (si, x) in g.sensors.iter().enumerate() {
                if self.cfg.show_hidden || !self.cfg.hidden.contains(&x.id) {
                    rows.push(Row::Sensor(gi, si));
                }
            }
        }

        let dark = self.cfg.dark;
        let row_h = (self.cfg.font_size + 6.0).round();
        let mut toggle_group: Option<String> = None;
        let mut open_graph: Option<String> = None;
        let mut select: Option<String> = None;
        let mut hide: Option<String> = None;
        let mut rename: Option<(String, String)> = None;
        let mut reset_one: Option<String> = None;
        let mut edit_alert: Option<(String, String, Unit)> = None;
        let mut toggle_tray: Option<String> = None;
        let mut toggle_widget: Option<String> = None;

        egui::CentralPanel::default().show(ui, |ui| {
            let table_clip = ui.clip_rect();
            TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::initial(320.0).at_least(120.0).clip(true))
                .column(Column::initial(110.0).at_least(60.0).clip(true))
                .column(Column::initial(110.0).at_least(60.0).clip(true))
                .column(Column::initial(110.0).at_least(60.0).clip(true))
                .column(Column::remainder().at_least(60.0).clip(true))
                .min_scrolled_height(0.0)
                .header(row_h + 2.0, |mut h| {
                    for t in ["Sensor", "Current", "Minimum", "Maximum", "Average"] {
                        h.col(|ui| {
                            ui.strong(t);
                        });
                    }
                })
                .body(|body| {
                    body.rows(row_h, rows.len(), |mut row| {
                        match rows[row.index()] {
                            Row::Header(gi) => {
                                let g = &model.groups[gi];
                                let collapsed = self.cfg.collapsed.contains(&g.id);
                                // Paint the background in every cell, then draw the title last so it
                                // spans the whole row instead of being clipped by the first column.
                                let mut first: Option<(egui::Pos2, egui::Rect)> = None;
                                for c in 0..5 {
                                    row.col(|ui| {
                                        let r = ui.max_rect().expand2(egui::vec2(4.0, 1.0));
                                        ui.painter().rect_filled(r, 0.0, header_bg(dark));
                                        if c == 0 {
                                            first = Some((ui.max_rect().left_center(), ui.clip_rect()));
                                        }
                                        if c == 4 {
                                            if let Some((pos, clip)) = first {
                                                let clip = egui::Rect::from_x_y_ranges(table_clip.x_range(), clip.y_range());
                                                let arrow = if collapsed { "⏵" } else { "⏷" };
                                                let text = format!("{arrow} {} {}", group_icon(&g.id), g.name);
                                                let font = egui::TextStyle::Body.resolve(ui.style());
                                                // Note: with_clip_rect() intersects with the cell's clip; we need to widen it.
                                                let mut painter = ui.painter().clone();
                                                painter.set_clip_rect(clip);
                                                painter.text(
                                                    pos,
                                                    egui::Align2::LEFT_CENTER,
                                                    text,
                                                    egui::FontId::new(font.size, font.family.clone()),
                                                    ui.visuals().strong_text_color(),
                                                );
                                            }
                                        }
                                    });
                                }
                                let resp = row.response();
                                if resp.clicked() {
                                    toggle_group = Some(g.id.clone());
                                }
                            }
                            Row::Sensor(gi, si) => {
                                let x = &model.groups[gi].sensors[si];
                                let hidden = self.cfg.hidden.contains(&x.id);
                                row.set_selected(self.selected.as_deref() == Some(x.id.as_str()));
                                let label = self.cfg.label(&x.id, &x.label).to_string();
                                let (icon, color) = unit_icon(x.unit);
                                let dim = |t: String| if hidden { RichText::new(t).weak().italics() } else { RichText::new(t) };
                                let alarm = firing.contains(&x.id);
                                let has_alert = self.cfg.alerts.get(&x.id).is_some_and(|a| a.enabled);
                                row.col(|ui| {
                                    ui.add_space(14.0);
                                    ui.label(RichText::new(icon).color(color));
                                    ui.label(dim(label.clone()));
                                    if has_alert {
                                        ui.label(RichText::new("🔔").small().color(if alarm { Color32::RED } else { Color32::GRAY }));
                                    }
                                    if self.cfg.tray.contains(&x.id) {
                                        ui.label(RichText::new("📌").small().weak()).on_hover_text("Shown in the system tray");
                                    }
                                });
                                let fmt = |v: Option<f64>| v.map(|v| x.unit.format(v)).unwrap_or_default();
                                for (i, v) in [x.value, x.min, x.max, x.avg()].into_iter().enumerate() {
                                    row.col(|ui| {
                                        let t = dim(fmt(v));
                                        // Like HWiNFO, a value in alarm turns red.
                                        let out = match (alarm, i, v, self.cfg.alerts.get(&x.id)) {
                                            (true, 0, _, _) => true,
                                            (_, _, Some(v), Some(a)) => crate::alerts::is_out_of_range(a, v),
                                            _ => false,
                                        };
                                        ui.label(if out { t.color(Color32::from_rgb(230, 30, 30)).strong() } else { t });
                                    });
                                }
                                let resp = row.response();
                                if resp.double_clicked() {
                                    open_graph = Some(x.id.clone());
                                } else if resp.clicked() {
                                    select = Some(x.id.clone());
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("📈 Show Graph").clicked() {
                                        open_graph = Some(x.id.clone());
                                    }
                                    if ui.button("✏ Rename…").clicked() {
                                        rename = Some((x.id.clone(), label.clone()));
                                    }
                                    if ui.button(if hidden { "👁 Show" } else { "🚫 Hide" }).clicked() {
                                        hide = Some(x.id.clone());
                                    }
                                    if ui.button("🕑 Reset Min/Max/Avg").clicked() {
                                        reset_one = Some(x.id.clone());
                                    }
                                    ui.separator();
                                    if ui.button("🔔 Alert Settings…").clicked() {
                                        edit_alert = Some((x.id.clone(), label.clone(), x.unit));
                                    }
                                    let in_tray = self.cfg.tray.contains(&x.id);
                                    if ui.button(if in_tray { "📌 Remove from Tray" } else { "📌 Show in Tray" }).clicked() {
                                        toggle_tray = Some(x.id.clone());
                                    }
                                    let in_widget = self.cfg.widget.contains(&x.id);
                                    if ui.button(if in_widget { "🧩 Remove from Plasma Widget" } else { "🧩 Show in Plasma Widget" }).clicked() {
                                        toggle_widget = Some(x.id.clone());
                                    }
                                });
                            }
                        }
                    });
                });
        });
        drop(s);

        if let Some(id) = toggle_group {
            if !self.cfg.collapsed.remove(&id) {
                self.cfg.collapsed.insert(id);
            }
        }
        if let Some(id) = open_graph {
            if !self.graphs.contains(&id) {
                self.graphs.push(id);
            }
        }
        if select.is_some() {
            self.selected = select;
        }
        if let Some(id) = hide {
            if !self.cfg.hidden.remove(&id) {
                self.cfg.hidden.insert(id);
            }
        }
        if rename.is_some() {
            self.rename = rename;
        }
        if let Some((id, label, unit)) = edit_alert {
            let a = self.cfg.alerts.get(&id).cloned().unwrap_or_default();
            self.alert_edit = Some((id, label, unit, a));
        }
        for (id, list) in [(toggle_tray, &mut self.cfg.tray), (toggle_widget, &mut self.cfg.widget)] {
            if let Some(id) = id {
                if list.contains(&id) {
                    list.retain(|t| *t != id);
                } else {
                    list.push(id);
                }
            }
        }
        if let Some(id) = reset_one {
            let mut s = self.shared.lock().unwrap();
            if let Some(x) = s.model.groups.iter_mut().flat_map(|g| &mut g.sensors).find(|x| x.id == id) {
                x.reset();
            }
        }
    }

    fn graph_windows(&mut self, ctx: &egui::Context) {
        let mut closed = Vec::new();
        let ids = self.graphs.clone();
        for id in &ids {
            let shot = self.want_shot(&format!("graph-{}", id.replace('/', "_")));
            let s = self.shared.lock().unwrap();
            let Some(x) = s.model.find(id) else { continue };
            let label = self.cfg.label(id, &x.label).to_string();
            let unit = x.unit;
            let pts: Vec<[f64; 2]> = x.history.iter().copied().collect();
            let stats = [("Current", x.value), ("Min", x.min), ("Max", x.max), ("Avg", x.avg())];
            drop(s);

            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(("graph", id)),
                egui::ViewportBuilder::default().with_title(format!("{label} — HWLens")).with_inner_size([480.0, 240.0]),
                |ui, _class| {
                    egui::Panel::top("stats").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (n, v) in stats {
                                ui.label(RichText::new(format!("{n}:")).weak());
                                ui.label(RichText::new(v.map(|v| unit.format(v)).unwrap_or_default()).strong());
                                ui.add_space(8.0);
                            }
                        });
                    });
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ui, |ui| {
                        let line_color = Color32::from_rgb(0, 230, 60);
                        ui.visuals_mut().extreme_bg_color = Color32::BLACK;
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
                        plot.show(ui, |p| {
                            p.line(egui_plot::Line::new(label.clone(), pts.clone()).color(line_color));
                        });
                    });
                    if let Some(p) = shot.clone() {
                        take_shot(ui.ctx(), p);
                    }
                    if ui.input(|i| i.viewport().close_requested()) {
                        closed.push(id.clone());
                    }
                },
            );
        }
        self.graphs.retain(|g| !closed.contains(g));
    }

    fn summary_window(&mut self, ctx: &egui::Context) {
        if !self.show_summary {
            return;
        }
        let shot = self.want_shot("summary");
        let sm = self.summary.get_or_insert_with(Summary::gather);
        let mut close = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("summary"),
            egui::ViewportBuilder::default().with_title("System Summary — HWLens").with_inner_size([820.0, 560.0]),
            |ui, _| {
                egui::CentralPanel::default().show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| summary_ui(ui, sm));
                });
                if let Some(p) = shot.clone() {
                    take_shot(ui.ctx(), p);
                }
                if ui.input(|i| i.viewport().close_requested()) {
                    close = true;
                }
            },
        );
        if close {
            self.show_summary = false;
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        egui::Window::new("⚙ Settings").open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
            egui::Grid::new("settings").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                ui.label("Scan interval");
                egui::ComboBox::from_id_salt("interval")
                    .selected_text(format!("{} ms", self.cfg.interval_ms))
                    .show_ui(ui, |ui| {
                        for ms in [100, 250, 500, 1000, 2000, 3000, 5000, 10000] {
                            ui.selectable_value(&mut self.cfg.interval_ms, ms, format!("{ms} ms"));
                        }
                    });
                ui.end_row();

                ui.label("Theme");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.cfg.dark, false, "Light");
                    ui.selectable_value(&mut self.cfg.dark, true, "Dark");
                });
                ui.end_row();

                ui.label("Font size");
                ui.add(egui::Slider::new(&mut self.cfg.font_size, 10.0..=20.0).step_by(1.0));
                ui.end_row();

                ui.label("Hidden sensors");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.cfg.show_hidden, "Show");
                    if ui.button(format!("Unhide all ({})", self.cfg.hidden.len())).clicked() {
                        self.cfg.hidden.clear();
                    }
                });
                ui.end_row();

                ui.label("Custom names");
                if ui.button(format!("Reset all ({})", self.cfg.renamed.len())).clicked() {
                    self.cfg.renamed.clear();
                }
                ui.end_row();

                ui.label("System tray");
                ui.vertical(|ui| {
                    ui.checkbox(&mut self.cfg.tray_main, "Show HWLens icon in the tray");
                    ui.add_enabled(self.cfg.tray_main, egui::Checkbox::new(&mut self.cfg.close_to_tray, "Minimize instead of closing"));
                });
                ui.end_row();

                ui.label("Startup");
                ui.checkbox(&mut self.cfg.autostart, "Start with the system (minimized)");
                ui.end_row();

                ui.label("Root helper");
                ui.checkbox(&mut self.cfg.helper_autostart, "Start automatically (asks for password)");
                ui.end_row();

                ui.label("Logs & reports folder");
                let mut dir = self.cfg.log_dir.display().to_string();
                if ui.add(egui::TextEdit::singleline(&mut dir).desired_width(260.0)).changed() {
                    self.cfg.log_dir = dir.into();
                }
                ui.end_row();
            });
        });
        self.show_settings = open;
    }

    fn rename_window(&mut self, ctx: &egui::Context) {
        let Some((id, text)) = &mut self.rename else { return };
        let mut done = None;
        egui::Window::new("✏ Rename Sensor").collapsible(false).resizable(false).show(ctx, |ui| {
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
}

impl App {
    fn alert_window(&mut self, ctx: &egui::Context) {
        let Some((id, label, unit, a)) = &mut self.alert_edit else { return };
        let mut done: Option<bool> = None;
        let current = self.shared.lock().unwrap().model.find(id).and_then(|x| x.value);
        egui::Window::new(format!("🔔 Alert: {label}")).collapsible(false).resizable(false).show(ctx, |ui| {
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

    fn sysinfo_window(&mut self, ctx: &egui::Context) {
        if !self.show_sysinfo {
            return;
        }
        let shot = self.want_shot("sysinfo");
        if self.sysinfo.is_none() {
            let dmi = self.shared.lock().unwrap().dmi.clone();
            self.dmi_loaded = dmi.is_some();
            self.sysinfo = Some(sysinfo::gather(dmi.as_deref(), &self.nvidia_names));
        }
        let have_dmi = self.shared.lock().unwrap().dmi.is_some();
        let mut close = false;
        let mut refresh = false;
        let mut save: Option<&'static str> = None;
        let root = self.sysinfo.as_ref().unwrap();
        let sel = &mut self.sysinfo_sel;
        let dark = self.cfg.dark;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("sysinfo"),
            egui::ViewportBuilder::default().with_title("System Information — HWLens").with_inner_size([980.0, 640.0]),
            |ui, _| {
                egui::Panel::left("tree").resizable(true).default_size(330.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("⟳ Refresh").clicked() {
                            refresh = true;
                        }
                        if ui.button("💾 Save Report (HTML)").clicked() {
                            save = Some("html");
                        }
                        if ui.button("TXT").on_hover_text("Save Report as plain text").clicked() {
                            save = Some("txt");
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                        tree_ui(ui, root, &mut Vec::new(), sel, 0);
                    });
                });
                egui::CentralPanel::default().show(ui, |ui| {
                    let node = sel.iter().try_fold(root, |n, &i| n.children.get(i)).unwrap_or(root);
                    ui.horizontal(|ui| {
                        ui.heading(format!("{} {}", node.icon, node.label));
                    });
                    ui.separator();
                    props_table(ui, node, dark);
                });
                if let Some(p) = shot.clone() {
                    take_shot(ui.ctx(), p);
                }
                if ui.input(|i| i.viewport().close_requested()) {
                    close = true;
                }
            },
        );
        if let Some(ext) = save {
            let root = self.sysinfo.as_ref().unwrap();
            let body = if ext == "html" { sysinfo::to_html(root) } else { sysinfo::to_text(root) };
            let name = chrono::Local::now().format("HWLens_Report_%Y-%m-%d_%H-%M-%S").to_string();
            let path = self.cfg.log_dir.join(format!("{name}.{ext}"));
            let res = std::fs::create_dir_all(&self.cfg.log_dir).and_then(|_| std::fs::write(&path, body));
            self.status = Some(match res {
                Ok(()) => {
                    let _ = std::process::Command::new("xdg-open").arg(&path).spawn().map(|mut c| std::thread::spawn(move || c.wait()));
                    format!("Report saved: {}", path.display())
                }
                Err(e) => format!("Could not save report: {e}"),
            });
        }
        // Rebuild on demand, or once the helper has delivered the DMI tables.
        if refresh || (have_dmi && !self.dmi_loaded) {
            self.sysinfo = None;
        }
        if close {
            self.show_sysinfo = false;
        }
    }
}

fn tree_ui(ui: &mut egui::Ui, node: &sysinfo::Node, path: &mut Vec<usize>, sel: &mut Vec<usize>, depth: usize) {
    let selected = path == sel;
    let text = format!("{} {}", node.icon, node.label);
    if node.children.is_empty() {
        if ui.selectable_label(selected, text).clicked() {
            *sel = path.clone();
        }
        return;
    }
    let id = ui.make_persistent_id(("node", path.clone()));
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, depth < 2)
        .show_header(ui, |ui| {
            if ui.selectable_label(selected, text).clicked() {
                *sel = path.clone();
            }
        })
        .body(|ui| {
            for (i, c) in node.children.iter().enumerate() {
                path.push(i);
                tree_ui(ui, c, path, sel, depth + 1);
                path.pop();
            }
        });
}

fn props_table(ui: &mut egui::Ui, node: &sysinfo::Node, dark: bool) {
    if node.props.is_empty() {
        ui.label(RichText::new(format!("{} item(s) — select one on the left.", node.children.len())).weak());
        return;
    }
    let h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
    TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(260.0).at_least(100.0).clip(true))
        .column(Column::remainder().clip(true))
        .header(h, |mut r| {
            r.col(|ui| {
                ui.strong("Feature");
            });
            r.col(|ui| {
                ui.strong("Description");
            });
        })
        .body(|body| {
            body.rows(h, node.props.len(), |mut row| {
                let (k, v) = &node.props[row.index()];
                if let Some(title) = k.strip_prefix('#') {
                    for c in 0..2 {
                        row.col(|ui| {
                            ui.painter().rect_filled(ui.max_rect().expand2(egui::vec2(4.0, 1.0)), 0.0, header_bg(dark));
                            if c == 0 {
                                ui.label(RichText::new(title).strong());
                            }
                        });
                    }
                } else {
                    row.col(|ui| {
                        ui.add_space(12.0);
                        ui.label(k);
                    });
                    row.col(|ui| {
                        let color = match v.as_str() {
                            "Supported" => Some(Color32::from_rgb(30, 150, 60)),
                            "Not Supported" => Some(Color32::GRAY),
                            _ => None,
                        };
                        let t = RichText::new(v);
                        ui.label(if let Some(c) = color { t.color(c) } else { t });
                    });
                }
            });
        });
}

fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).inner_margin(8.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).strong().size(ui.style().text_styles[&egui::TextStyle::Body].size + 2.0));
        ui.separator();
        add(ui);
    });
}

fn kv(ui: &mut egui::Ui, k: &str, v: impl Into<String>) {
    ui.label(RichText::new(k).weak());
    ui.label(v.into());
    ui.end_row();
}

fn summary_ui(ui: &mut egui::Ui, sm: &Summary) {
    let mhz = |v: Option<f64>| v.map(|v| Unit::MHz.format(v)).unwrap_or("—".into());
    ui.columns(2, |cols| {
        section(&mut cols[0], &format!("🔲 CPU: {}", sm.cpu_name), |ui| {
            egui::Grid::new("cpu").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                kv(ui, "Name", &sm.cpu_raw);
                kv(ui, "Vendor", &sm.vendor);
                kv(ui, "CPUID", &sm.family_model);
                kv(ui, "Microcode", &sm.microcode);
                kv(ui, "Cores / Threads", format!("{} / {}", sm.cores, sm.threads));
                kv(ui, "Base Clock", mhz(sm.base_mhz));
                kv(ui, "Max Turbo", mhz(sm.max_mhz));
                kv(ui, "Min Clock", mhz(sm.min_mhz));
                let caches = sm
                    .caches
                    .iter()
                    .map(|c| format!("L{}{}: {}× {}", c.level, c.kind, c.count, c.size))
                    .collect::<Vec<_>>()
                    .join("\n");
                kv(ui, "Cache", caches);
            });
            ui.add_space(6.0);
            ui.label(RichText::new("Features").weak());
            egui::Grid::new("features").num_columns(6).spacing([6.0, 2.0]).show(ui, |ui| {
                for (i, (name, has)) in sm.features.iter().enumerate() {
                    let c = if *has { Color32::from_rgb(30, 160, 60) } else { Color32::GRAY };
                    let t = RichText::new(*name).color(c).monospace();
                    ui.label(if *has { t.strong() } else { t.strikethrough() });
                    if i % 6 == 5 {
                        ui.end_row();
                    }
                }
            });
        });
        for (i, (name, driver, details)) in sm.gpus.iter().enumerate() {
            section(&mut cols[1], &format!("🎮 GPU [#{i}]: {name}"), |ui| {
                egui::Grid::new(("gpu", i)).num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                    kv(ui, "Driver", driver);
                    kv(ui, "Details", details);
                });
            });
        }
        section(&mut cols[1], "🖥 System", |ui| {
            egui::Grid::new("sys").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                kv(ui, "Computer", &sm.system);
                kv(ui, "Motherboard", &sm.board);
                kv(ui, "Chipset", &sm.chipset);
                kv(ui, "BIOS", format!("{} ({})", sm.bios, sm.bios_date));
                kv(ui, "Memory", format!("{:.1} GB", sm.mem_total_gb));
                kv(ui, "OS", &sm.os);
                kv(ui, "Kernel", &sm.kernel);
                kv(ui, "Desktop", &sm.desktop);
            });
        });
        section(&mut cols[1], "💾 Drives", |ui| {
            for (model, details) in &sm.drives {
                ui.label(RichText::new(model).strong());
                ui.label(RichText::new(details).weak());
            }
        });
    });
}
