//! Dashboard, CPU details, device pages (GPU / Memory / Storage / Network),
//! Diagnostics and Settings.

use super::icons;
use super::theme::{self, Pal};
use super::widgets::{self, card, card_title, chart, columns, columns_w, kv_row, tile};
use super::{App, HelperStatus, unit_icon};
use crate::model::{Group, Model, Sensor, Unit};
use eframe::egui::{self, Color32, RichText};

const WINDOW: f64 = 60.0;

// ---------------------------------------------------------------- model helpers

pub fn sensor<'a>(m: &'a Model, id: &str) -> Option<&'a Sensor> {
    m.find(id)
}

pub fn val(m: &Model, id: &str) -> Option<f64> {
    m.find(id).and_then(|s| s.value)
}

pub fn hist(m: &Model, id: &str) -> Vec<[f64; 2]> {
    m.find(id).map(|s| recent(&s.history)).unwrap_or_default()
}

/// The part of a history the charts draw: the last `WINDOW` seconds, plus one older
/// point so the line starts at the left edge. Copying the whole history (up to
/// `HISTORY_LEN` points) for every chart on every frame adds up.
pub fn recent(h: &std::collections::VecDeque<[f64; 2]>) -> Vec<[f64; 2]> {
    let now = h.back().map_or(0.0, |p| p[0]);
    let start = h.partition_point(|p| p[0] < now - WINDOW).saturating_sub(1);
    h.range(start..).copied().collect()
}

fn groups<'a>(m: &'a Model, prefix: &'a str) -> impl Iterator<Item = &'a Group> + 'a {
    m.groups.iter().filter(move |g| g.id.starts_with(prefix))
}

/// First GPU group (DRM or NVIDIA).
fn gpu_group(m: &Model) -> Option<&Group> {
    m.groups.iter().find(|g| g.id.starts_with("gpu") || g.id.starts_with("nvgpu"))
}

fn first_with<'a>(g: &'a Group, suffixes: &[&str]) -> Option<&'a Sensor> {
    suffixes.iter().find_map(|s| g.sensors.iter().find(|x| x.id.ends_with(s)))
}

fn fmt_or_dash(v: Option<f64>, f: impl Fn(f64) -> String) -> String {
    v.map(f).unwrap_or_else(|| "—".into())
}

pub fn uptime() -> String {
    let s = crate::collect::util::read_str("/proc/uptime")
        .and_then(|u| u.split_whitespace().next()?.parse::<f64>().ok())
        .unwrap_or(0.0) as u64;
    format!("{}d {}h {}m", s / 86400, (s / 3600) % 24, (s / 60) % 60)
}

impl App {
    // ------------------------------------------------------------ Dashboard

    pub(super) fn dashboard_page(&mut self, ui: &mut egui::Ui, p: &Pal) {
        let s = self.shared.lock().unwrap();
        let m = &s.model;
        let gap = 12.0;

        // CPU / GPU / RAM
        let cpu_use = val(m, "cpu0/totaluse");
        let clocks: Vec<f64> = groups(m, "cpu0").filter(|g| g.id == "cpu0").flat_map(|g| &g.sensors).filter(|x| x.id.contains("/clk")).filter_map(|x| x.value).collect();
        let cpu_clk = (!clocks.is_empty()).then(|| clocks.iter().sum::<f64>() / clocks.len() as f64);
        let gpu = gpu_group(m);
        let gpu_use = gpu.and_then(|g| first_with(g, &["/busy", "/load"]));
        let gpu_clk = gpu.and_then(|g| first_with(g, &["/clk"])).and_then(|x| x.value);
        let ram_used = val(m, "system/pmused");
        let ram_avail = val(m, "system/pmavail");
        let ram_load = val(m, "system/pmload");

        columns(ui, 3, gap, |i, ui| {
            card(ui, p, |ui| match i {
                0 => {
                    card_title(ui, p, icons::CPU, theme::CPU, "CPU", Some(RichText::new(fmt_or_dash(cpu_use, |v| format!("{v:.0}%"))).font(theme::mono(20.0)).color(p.text)));
                    ui.label(RichText::new(fmt_or_dash(cpu_clk.map(|c| c / 1000.0), |v| format!("{v:.2} GHz"))).font(theme::mono(12.0)).color(p.weak));
                    widgets::sparkline(ui, egui::vec2(ui.available_width(), 52.0), &hist(m, "cpu0/totaluse"), theme::CPU, Some((0.0, 100.0)), WINDOW);
                }
                1 => {
                    let u = gpu_use.and_then(|x| x.value);
                    card_title(ui, p, icons::GPU, theme::GPU, "GPU", Some(RichText::new(fmt_or_dash(u, |v| format!("{v:.0}%"))).font(theme::mono(20.0)).color(p.text)));
                    ui.label(RichText::new(fmt_or_dash(gpu_clk.map(|c| c / 1000.0), |v| format!("{v:.2} GHz"))).font(theme::mono(12.0)).color(p.weak));
                    let h = gpu_use.map(|x| recent(&x.history)).unwrap_or_default();
                    widgets::sparkline(ui, egui::vec2(ui.available_width(), 52.0), &h, theme::GPU, Some((0.0, 100.0)), WINDOW);
                }
                _ => {
                    card_title(ui, p, icons::MEMORY, theme::RAM, "RAM", Some(RichText::new(fmt_or_dash(ram_load, |v| format!("{v:.0}%"))).font(theme::mono(20.0)).color(p.text)));
                    let total = ram_used.zip(ram_avail).map(|(u, a)| u + a);
                    ui.label(
                        RichText::new(match (ram_used, total) {
                            (Some(u), Some(t)) => format!("{:.1} / {:.1} GiB", u / 1024.0, t / 1024.0),
                            _ => "—".into(),
                        })
                        .font(theme::mono(12.0))
                        .color(p.weak),
                    );
                    ui.add_space(18.0);
                    widgets::bar(ui, p, ui.available_width(), 12.0, (ram_load.unwrap_or(0.0) / 100.0) as f32, theme::RAM);
                    ui.add_space(18.0);
                }
            });
        });
        ui.add_space(gap);

        // Storage / Network
        let drive = groups(m, "drive-").next();
        let net = groups(m, "net-").next();
        columns(ui, 2, gap, |i, ui| {
            card(ui, p, |ui| {
                if i == 0 {
                    card_title(ui, p, icons::DRIVE, theme::STORAGE, "Storage", None);
                    widgets::subtitle(ui, p, drive.map_or("", |d| d.name.trim_start_matches("Drive: ")));
                    let (rid, wid) = drive.map(|d| (format!("{}/readrate", d.id), format!("{}/writerate", d.id))).unwrap_or_default();
                    columns_w(ui, &[1.0, 2.2], 8.0, |j, ui| {
                        if j == 0 {
                            kv_row(ui, p, "R:", &fmt_or_dash(val(m, &rid), |v| format!("{v:.1} MB/s")));
                            kv_row(ui, p, "W:", &fmt_or_dash(val(m, &wid), |v| format!("{v:.1} MB/s")));
                        } else {
                            let (r, w) = (hist(m, &rid), hist(m, &wid));
                            chart(ui, p, 56.0, &[("Read", theme::STORAGE, &r), ("Write", theme::TEMP, &w)], None, WINDOW, false, &|v| format!("{v:.0}"));
                        }
                    });
                } else {
                    card_title(ui, p, icons::NETWORK, theme::NETWORK, "Network", None);
                    widgets::subtitle(ui, p, net.map_or("", |n| n.name.trim_start_matches("Network: ")));
                    let (did, uid) = net.map(|n| (format!("{}/dlrate", n.id), format!("{}/ulrate", n.id))).unwrap_or_default();
                    columns_w(ui, &[1.0, 2.2], 8.0, |j, ui| {
                        if j == 0 {
                            let f = |v: Option<f64>| v.map(|v| { let (n, u) = widgets::rate_kb(v); format!("{n} {u}") }).unwrap_or("—".into());
                            kv_row(ui, p, icons::ARROW_DOWN, &f(val(m, &did)));
                            kv_row(ui, p, icons::ARROW_UP, &f(val(m, &uid)));
                        } else {
                            let (d, u) = (hist(m, &did), hist(m, &uid));
                            chart(ui, p, 56.0, &[("Down", theme::NETWORK, &d), ("Up", theme::RAM, &u)], None, WINDOW, false, &|v| format!("{v:.0}"));
                        }
                    });
                }
            });
        });
        ui.add_space(gap);

        // Temperatures / System information
        let mut temps: Vec<(&str, Option<f64>, Color32)> = vec![("CPU", val(m, "cpu0dts/pkg"), theme::CPU)];
        if let Some(t) = gpu.and_then(|g| g.sensors.iter().find(|x| x.unit == Unit::Celsius)) {
            temps.push(("GPU", t.value, theme::GPU));
        }
        if let Some(t) = groups(m, "smart-").next().and_then(|g| g.sensors.iter().find(|x| x.unit == Unit::Celsius)) {
            temps.push(("SSD", t.value, theme::STORAGE));
        }
        if let Some(t) = groups(m, "hwmon-").flat_map(|g| &g.sensors).find(|x| x.unit == Unit::Rpm) {
            temps.push(("Fan", t.value, theme::NETWORK));
        }
        let sysinfo = self.sys_overview.clone();
        columns(ui, 2, gap, |i, ui| {
            card(ui, p, |ui| {
                if i == 0 {
                    card_title(ui, p, icons::THERMOMETER, theme::TEMP, "Temperatures", None);
                    ui.add_space(4.0);
                    for (name, v, color) in &temps {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(*name).color(p.weak));
                            ui.add_space(30.0 - ui.min_rect().width().min(30.0));
                            let is_fan = *name == "Fan";
                            let frac = if is_fan { v.unwrap_or(0.0) / 6000.0 } else { v.unwrap_or(0.0) / 100.0 };
                            let hot = !is_fan && v.is_some_and(|t| t >= 85.0);
                            widgets::bar(ui, p, (ui.available_width() - 90.0).max(40.0), 8.0, frac as f32, if hot { theme::ALERT } else { *color });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let text = if is_fan { fmt_or_dash(*v, |t| format!("{t:.0} RPM")) } else { fmt_or_dash(*v, |t| format!("{t:.0} °C")) };
                                ui.label(RichText::new(text).font(theme::mono(13.0)).color(p.text));
                            });
                        });
                    }
                } else {
                    card_title(ui, p, icons::DESKTOP, p.accent, "System Information", None);
                    ui.add_space(4.0);
                    for (k, v) in &sysinfo {
                        kv_row(ui, p, k, v);
                    }
                    kv_row(ui, p, "Uptime", &uptime());
                }
            });
        });
    }

    // ------------------------------------------------------------ CPU

    pub(super) fn cpu_page(&mut self, ui: &mut egui::Ui, p: &Pal) {
        let sm = self.summary.get_or_insert_with(crate::summary::Summary::gather);
        let title = format!("{} ({} Cores / {} Threads)", sm.cpu_name, sm.cores, sm.threads);
        ui.label(RichText::new(title).font(theme::semibold(16.0)).color(p.text));
        ui.add_space(6.0);
        widgets::tabs(ui, p, &["Overview", "Cores", "Frequencies", "Power", "Cache", "Instructions"], &mut self.cpu_tab);
        ui.add_space(10.0);
        let gap = 12.0;
        let s = self.shared.lock().unwrap();
        let m = &s.model;
        let main = m.groups.iter().find(|g| g.id == "cpu0");
        let dts = m.groups.iter().find(|g| g.id == "cpu0dts");
        let enh = m.groups.iter().find(|g| g.id == "cpu0enh");
        let cst = m.groups.iter().find(|g| g.id == "cpu0cstate");
        let sm = self.summary.as_ref().unwrap();

        match self.cpu_tab {
            0 => {
                columns_w(ui, &[2.0, 1.0], gap, |i, ui| {
                    card(ui, p, |ui| {
                        if i == 0 {
                            let u = val(m, "cpu0/totaluse");
                            card_title(ui, p, "", p.accent, "CPU Usage", Some(RichText::new(fmt_or_dash(u, |v| format!("{v:.0}%"))).font(theme::mono(26.0)).color(p.text)));
                            chart(ui, p, 150.0, &[("Total", theme::CPU, &hist(m, "cpu0/totaluse"))], Some((0.0, 100.0)), WINDOW, false, &|v| format!("{v:.0}%"));
                        } else {
                            card_title(ui, p, "", p.accent, "Key Specifications", None);
                            ui.add_space(4.0);
                            kv_row(ui, p, "Vendor", &sm.vendor);
                            kv_row(ui, p, "Base Frequency", &fmt_or_dash(sm.base_mhz, |v| format!("{:.2} GHz", v / 1000.0)));
                            kv_row(ui, p, "Max Boost", &fmt_or_dash(sm.max_mhz, |v| format!("{:.2} GHz", v / 1000.0)));
                            kv_row(ui, p, "Cores", &sm.cores);
                            kv_row(ui, p, "Threads", &sm.threads.to_string());
                            kv_row(ui, p, "Microcode", &sm.microcode);
                            if let Some(pl1) = val(m, "cpu0enh/PL1PowerLimit") {
                                kv_row(ui, p, "PL1 / TDP", &format!("{pl1:.0} W"));
                            }
                            ui.add_space(4.0);
                        }
                    });
                });
                ui.add_space(gap);
                let clocks: Vec<f64> = main.map(|g| g.sensors.iter().filter(|x| x.id.contains("/clk")).filter_map(|x| x.value).collect()).unwrap_or_default();
                let freq = (!clocks.is_empty()).then(|| clocks.iter().cloned().fold(0.0, f64::max));
                columns(ui, 3, gap, |i, ui| match i {
                    0 => tile(ui, p, icons::THERMOMETER, theme::TEMP, "Temperature", &fmt_or_dash(val(m, "cpu0dts/pkg"), |v| format!("{v:.1} °C"))),
                    1 => tile(ui, p, icons::LIGHTNING, theme::POWER, "Package Power", &fmt_or_dash(val(m, "cpu0enh/CPUPackagePower"), |v| format!("{v:.1} W"))),
                    _ => tile(ui, p, icons::TIMER, theme::CPU, "Current Frequency (max core)", &fmt_or_dash(freq, |v| format!("{:.2} GHz", v / 1000.0))),
                });
                ui.add_space(gap);
                columns_w(ui, &[2.0, 1.0], gap, |i, ui| {
                    card(ui, p, |ui| {
                        if i == 0 {
                            card_title(ui, p, "", p.accent, "Per-Thread Usage", None);
                            let bars: Vec<(String, Option<f64>)> = main
                                .map(|g| g.sensors.iter().filter(|x| x.id.contains("/use") && !x.id.ends_with("totaluse")).map(|x| (x.id.rsplit("use").next().unwrap_or("").to_string(), x.value)).collect())
                                .unwrap_or_default();
                            widgets::bar_chart(ui, p, 120.0, &bars, theme::CPU);
                        } else {
                            card_title(ui, p, "", p.accent, "Cache", None);
                            ui.add_space(4.0);
                            for c in &sm.caches {
                                kv_row(ui, p, &format!("L{}{}", c.level, c.kind), &format!("{} × {}", c.count, c.size));
                            }
                        }
                    });
                });
            }
            1 => {
                // One row per core: clock, ratio, temp, usage per thread, effective clock, VID, C0.
                card(ui, p, |ui| {
                    egui::Grid::new("cores").striped(true).num_columns(7).spacing([18.0, 6.0]).show(ui, |ui| {
                        for h in ["Core", "Clock", "Ratio", "Temperature", "Usage", "VID", "C0 Residency"] {
                            ui.label(RichText::new(h).small().color(p.weak));
                        }
                        ui.end_row();
                        let Some(g) = main else { return };
                        for clk in g.sensors.iter().filter(|x| x.id.contains("/clk")) {
                            let core = clk.label.trim_end_matches(" Clock").to_string();
                            let cid = clk.id.rsplit("clk").next().unwrap_or("");
                            let mono = |t: String| RichText::new(t).font(theme::mono(12.5)).color(p.text);
                            ui.label(RichText::new(&core).color(p.text));
                            ui.label(mono(fmt_or_dash(clk.value, |v| format!("{v:.0} MHz"))));
                            ui.label(mono(fmt_or_dash(val(m, &format!("cpu0/ratio{cid}")), |v| format!("{v:.1}x"))));
                            ui.label(mono(fmt_or_dash(val(m, &format!("cpu0dts/t{cid}")), |v| format!("{v:.0} °C"))));
                            let threads: Vec<String> = g
                                .sensors
                                .iter()
                                .filter(|x| x.label.starts_with(&format!("{core} T")) && x.label.ends_with("Usage"))
                                .map(|x| fmt_or_dash(x.value, |v| format!("{v:.0}%")))
                                .collect();
                            ui.label(mono(threads.join(" / ")));
                            ui.label(mono(fmt_or_dash(val(m, &format!("cpu0/vid{cid}")), |v| format!("{v:.3} V"))));
                            ui.label(mono(fmt_or_dash(val(m, &format!("cpu0cstate/{cid}C0")), |v| format!("{v:.1}%"))));
                            ui.end_row();
                        }
                    });
                    if val(m, "cpu0/effavg").is_none() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("\u{E2FA} Start Root sensors for VID and effective clocks.").small().color(p.weak));
                    }
                });
            }
            2 => {
                card(ui, p, |ui| {
                    card_title(ui, p, "", p.accent, "Core Clocks", None);
                    let palette = [theme::CPU, theme::GPU, theme::RAM, theme::STORAGE, theme::NETWORK, theme::TEMP, theme::POWER, theme::ALERT];
                    let series: Vec<(String, Color32, Vec<[f64; 2]>)> = main
                        .map(|g| {
                            g.sensors
                                .iter()
                                .filter(|x| x.id.contains("/clk"))
                                .enumerate()
                                .map(|(i, x)| (x.label.trim_end_matches(" Clock").to_string(), palette[i % palette.len()], recent(&x.history)))
                                .collect()
                        })
                        .unwrap_or_default();
                    let refs: Vec<(&str, Color32, &[[f64; 2]])> = series.iter().map(|(l, c, h)| (l.as_str(), *c, h.as_slice())).collect();
                    chart(ui, p, 260.0, &refs, None, WINDOW * 2.0, true, &|v| format!("{v:.0}"));
                    if let Some(e) = val(m, "cpu0/effavg") {
                        kv_row(ui, p, "Average Effective Clock", &format!("{e:.0} MHz"));
                    }
                });
            }
            3 => {
                columns(ui, 2, gap, |i, ui| {
                    card(ui, p, |ui| {
                        if i == 0 {
                            card_title(ui, p, icons::LIGHTNING, theme::POWER, "Power", None);
                            match enh {
                                Some(g) => {
                                    for x in &g.sensors {
                                        kv_row(ui, p, &x.label, &fmt_or_dash(x.value, |v| x.unit.format(v)));
                                    }
                                    let pk = hist(m, "cpu0enh/CPUPackagePower");
                                    if !pk.is_empty() {
                                        chart(ui, p, 120.0, &[("Package", theme::POWER, &pk)], None, WINDOW, false, &|v| format!("{v:.0} W"));
                                    }
                                }
                                None => {
                                    ui.label(RichText::new("No power data.").color(p.weak));
                                }
                            }
                            if s.rapl_denied && s.helper_status != HelperStatus::On {
                                ui.label(RichText::new("\u{E2FA} Start Root sensors to read CPU power (RAPL).").small().color(p.weak));
                            }
                        } else {
                            card_title(ui, p, "", p.accent, "C-State Residency (average of cores)", None);
                            if let Some(g) = cst {
                                let mut names: Vec<String> = Vec::new();
                                for x in &g.sensors {
                                    let n = x.label.split(' ').nth(2).unwrap_or("").to_string();
                                    if !names.contains(&n) {
                                        names.push(n);
                                    }
                                }
                                for n in names {
                                    let vals: Vec<f64> = g.sensors.iter().filter(|x| x.label.split(' ').nth(2) == Some(n.as_str())).filter_map(|x| x.value).collect();
                                    let avg = (!vals.is_empty()).then(|| vals.iter().sum::<f64>() / vals.len() as f64);
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&n).font(theme::mono(12.0)).color(p.weak));
                                        widgets::bar(ui, p, (ui.available_width() - 70.0).max(40.0), 8.0, (avg.unwrap_or(0.0) / 100.0) as f32, theme::CPU);
                                        ui.label(RichText::new(fmt_or_dash(avg, |v| format!("{v:.1}%"))).font(theme::mono(12.0)).color(p.text));
                                    });
                                }
                            }
                        }
                    });
                });
                if let Some(g) = dts {
                    ui.add_space(gap);
                    card(ui, p, |ui| {
                        card_title(ui, p, icons::THERMOMETER, theme::TEMP, "Thermals", None);
                        for x in g.sensors.iter().filter(|x| x.unit == Unit::YesNo || x.id.ends_with("/pkg") || x.id.ends_with("/coremax")) {
                            let text = fmt_or_dash(x.value, |v| x.unit.format(v));
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&x.label).color(p.weak));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let c = if x.unit == Unit::YesNo && x.value.is_some_and(|v| v >= 0.5) { theme::ALERT } else { p.text };
                                    ui.label(RichText::new(text).font(theme::mono(12.5)).color(c));
                                });
                            });
                        }
                    });
                }
            }
            4 => {
                card(ui, p, |ui| {
                    card_title(ui, p, "", p.accent, "Cache Hierarchy", None);
                    for c in &sm.caches {
                        let kind = match c.kind.as_str() {
                            "D" => "Data",
                            "I" => "Instruction",
                            _ => "Unified",
                        };
                        kv_row(ui, p, &format!("Level {} {kind}", c.level), &format!("{} × {}", c.count, c.size));
                    }
                });
            }
            _ => {
                card(ui, p, |ui| {
                    card_title(ui, p, "", p.accent, "Instruction Set Extensions", None);
                    ui.add_space(4.0);
                    egui::Grid::new("isa").num_columns(6).spacing([10.0, 6.0]).show(ui, |ui| {
                        for (i, (name, has)) in sm.features.iter().enumerate() {
                            let (bg, fg) = if *has { (theme::OK.gamma_multiply(0.18), theme::OK) } else { (p.card_hi, p.weak) };
                            egui::Frame::new().fill(bg).corner_radius(5).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
                                let t = RichText::new(*name).font(theme::mono(12.0)).color(fg);
                                ui.label(if *has { t } else { t.strikethrough() });
                            });
                            if i % 6 == 5 {
                                ui.end_row();
                            }
                        }
                    });
                });
            }
        }
    }

    // ------------------------------------------------------------ generic device pages

    /// Cards for every group whose id starts with one of `prefixes`: a chart of the
    /// chosen sensors plus a compact table of all sensors.
    pub(super) fn device_page(&mut self, ui: &mut egui::Ui, p: &Pal, prefixes: &[&str], chart_suffixes: &[&str], color: Color32, empty: &str) {
        let s = self.shared.lock().unwrap();
        let m = &s.model;
        let gs: Vec<&Group> = m.groups.iter().filter(|g| prefixes.iter().any(|pre| g.id.starts_with(pre))).collect();
        if gs.is_empty() {
            card(ui, p, |ui| {
                ui.label(RichText::new(empty).color(p.weak));
            });
            return;
        }
        // Page color first, then distinct series colors (never the page color twice).
        let palette: Vec<Color32> = std::iter::once(color)
            .chain([theme::TEMP, theme::NETWORK, theme::RAM, theme::GPU, theme::STORAGE].into_iter().filter(|c| *c != color))
            .collect();
        let mut open_graph = None;
        for g in gs {
            card(ui, p, |ui| {
                card_title(ui, p, super::group_icon(&g.id), color, &g.name, None);
                // Chart only the sensors sharing the first match's unit (one y axis).
                let found: Vec<&crate::model::Sensor> = chart_suffixes.iter().filter_map(|suf| g.sensors.iter().find(|x| x.id.ends_with(suf))).collect();
                let unit = found.first().map_or(Unit::Percent, |x| x.unit);
                let series: Vec<(&str, Color32, Vec<[f64; 2]>)> = found
                    .iter()
                    .filter(|x| x.unit == unit)
                    .enumerate()
                    .map(|(i, x)| (x.label.as_str(), palette[i % palette.len()], recent(&x.history)))
                    .collect();
                if !series.is_empty() {
                    let refs: Vec<(&str, Color32, &[[f64; 2]])> = series.iter().map(|(l, c, h)| (*l, *c, h.as_slice())).collect();
                    let fixed = (unit == Unit::Percent).then_some((0.0, 100.0));
                    chart(ui, p, 120.0, &refs, fixed, WINDOW, series.len() > 1, &|v| unit.format_axis(v));
                    ui.add_space(6.0);
                }
                egui::Grid::new(("dev", &g.id)).striped(true).num_columns(5).spacing([16.0, 4.0]).min_col_width(70.0).show(ui, |ui| {
                    for h in ["Sensor", "Current", "Min", "Max", "Avg"] {
                        ui.label(RichText::new(h).small().color(p.weak));
                    }
                    ui.end_row();
                    for x in &g.sensors {
                        let (icon, c) = unit_icon(x.unit);
                        let r = ui.horizontal(|ui| {
                            ui.label(RichText::new(icon).color(c));
                            ui.label(RichText::new(self.cfg.label(&x.id, &x.label)).color(p.text));
                        });
                        if r.response.interact(egui::Sense::click()).double_clicked() {
                            open_graph = Some(x.id.clone());
                        }
                        for v in [x.value, x.min, x.max, x.avg()] {
                            ui.label(RichText::new(v.map(|v| x.unit.format(v)).unwrap_or_default()).font(theme::mono(12.5)).color(p.text));
                        }
                        ui.end_row();
                    }
                });
            });
            ui.add_space(12.0);
        }
        drop(s);
        if let Some(id) = open_graph {
            if !self.graphs.contains(&id) {
                self.graphs.push(id);
            }
        }
    }

    // ------------------------------------------------------------ Diagnostics

    pub(super) fn diagnostics_page(&mut self, ui: &mut egui::Ui, p: &Pal) {
        let gap = 12.0;
        let (checks, helper, logging, rows, firing) = {
            let s = self.shared.lock().unwrap();
            let m = &s.model;
            let mut checks: Vec<(bool, String, String)> = Vec::new(); // (ok, title, detail)
            let throttling: Vec<&str> = m
                .groups
                .iter()
                .flat_map(|g| &g.sensors)
                .filter(|x| x.unit == Unit::YesNo && x.label.contains("Throttling") && x.max.is_some_and(|v| v >= 0.5))
                .map(|x| x.label.as_str())
                .collect();
            checks.push((
                throttling.is_empty(),
                "CPU thermal throttling".into(),
                if throttling.is_empty() { "No throttling since monitoring started".into() } else { format!("Throttled: {}", throttling.join(", ")) },
            ));
            if let Some(t) = sensor(m, "cpu0dts/pkg").and_then(|x| x.max) {
                checks.push((t < 90.0, "CPU peak temperature".into(), format!("{t:.0} °C maximum")));
            }
            for g in groups(m, "smart-") {
                let life = g.sensors.iter().find(|x| x.id.ends_with("/life")).and_then(|x| x.value);
                let warn = g.sensors.iter().find(|x| x.id.ends_with("/warning")).and_then(|x| x.value);
                // NVMe reports several sensors (composite, controller, NAND): use the hottest.
                let temp = g.sensors.iter().filter(|x| x.unit == Unit::Celsius).filter_map(|x| x.max).reduce(f64::max);
                let ok = warn.is_none_or(|w| w < 0.5) && life.is_none_or(|l| l > 10.0) && temp.is_none_or(|t| t < 70.0);
                let mut d = Vec::new();
                if let Some(l) = life {
                    d.push(format!("{l:.0}% life left"));
                }
                if let Some(t) = temp {
                    d.push(format!("max {t:.0} °C"));
                }
                if life.is_none() {
                    d.push("start Root sensors for full health".into());
                }
                checks.push((ok, format!("Drive health: {}", g.name.trim_start_matches("S.M.A.R.T.: ")), d.join(" · ")));
            }
            for g in groups(m, "bat-") {
                if let Some(w) = g.sensors.iter().find(|x| x.id.ends_with("/wear")).and_then(|x| x.value) {
                    checks.push((w < 30.0, "Battery wear".into(), format!("{w:.1}% capacity lost")));
                }
            }
            let firing: Vec<String> = s.firing.iter().map(|id| m.find(id).map(|x| x.label.clone()).unwrap_or(id.clone())).collect();
            checks.push((firing.is_empty(), "Sensor alerts".into(), if firing.is_empty() { "No alert active".into() } else { firing.join(", ") }));
            (checks, s.helper_status.clone(), s.logger.is_some(), s.logger.as_ref().map_or(0, |l| l.rows), firing)
        };
        let _ = firing;

        card(ui, p, |ui| {
            card_title(ui, p, icons::STETHOSCOPE, p.accent, "Health Checks", None);
            ui.add_space(4.0);
            for (ok, title, detail) in &checks {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if *ok { icons::CHECK } else { icons::WARNING }).color(if *ok { theme::OK } else { theme::ALERT }));
                    ui.label(RichText::new(title).color(p.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(detail).small().color(p.weak));
                    });
                });
            }
        });
        ui.add_space(gap);
        columns(ui, 3, gap, |i, ui| {
            card(ui, p, |ui| match i {
                0 => {
                    card_title(ui, p, icons::LOCK, theme::POWER, "Root Sensors", None);
                    let (txt, col) = match &helper {
                        HelperStatus::On => ("Running".to_string(), theme::OK),
                        HelperStatus::Starting => ("Waiting for authentication…".into(), theme::POWER),
                        HelperStatus::Off => ("Not running".into(), p.weak),
                        HelperStatus::Failed(e) => (format!("Failed: {e}"), theme::ALERT),
                    };
                    ui.label(RichText::new(txt).color(col));
                    ui.label(RichText::new("Effective clocks, VID, CPU power, NVMe health, memory modules").small().color(p.weak));
                    if matches!(helper, HelperStatus::Off | HelperStatus::Failed(_)) && ui.button("Start helper").clicked() {
                        crate::collect::start_helper(&self.shared);
                    }
                }
                1 => {
                    card_title(ui, p, icons::RECORD, theme::ALERT, "Logging", None);
                    ui.label(RichText::new(if logging { format!("Recording · {rows} rows") } else { "Idle".into() }).color(if logging { theme::ALERT } else { p.weak }));
                    ui.label(RichText::new(self.cfg.log_dir.display().to_string()).small().color(p.weak));
                    if ui.button(if logging { "\u{E46C} Stop" } else { "\u{E3EE} Start CSV log" }).clicked() {
                        self.toggle_logging();
                    }
                }
                _ => {
                    card_title(ui, p, icons::FILE_TEXT, p.accent, "System Report", None);
                    ui.label(RichText::new("Full hardware report (HTML or TXT)").small().color(p.weak));
                    ui.horizontal(|ui| {
                        if ui.button("\u{E248} HTML").clicked() {
                            self.save_report("html");
                        }
                        if ui.button("TXT").clicked() {
                            self.save_report("txt");
                        }
                    });
                }
            });
        });
        ui.add_space(gap);
        card(ui, p, |ui| {
            card_title(ui, p, icons::BELL, theme::ALERT, "Configured Alerts", None);
            if self.cfg.alerts.is_empty() {
                ui.label(RichText::new("None. Right-click a sensor in Sensors → Alert Settings…").small().color(p.weak));
            }
            let mut remove = None;
            let s = self.shared.lock().unwrap();
            for (id, a) in &self.cfg.alerts {
                let x = s.model.find(id);
                let label = x.map(|x| self.cfg.label(id, &x.label).to_string()).unwrap_or(id.clone());
                let unit = x.map(|x| x.unit).unwrap_or(Unit::Count);
                ui.horizontal(|ui| {
                    let on = s.firing.contains(id);
                    widgets::status(ui, Some(!on));
                    ui.label(RichText::new(label).color(p.text));
                    let mut lim = Vec::new();
                    if let Some(v) = a.above {
                        lim.push(format!("> {}", unit.format(v)));
                    }
                    if let Some(v) = a.below {
                        lim.push(format!("< {}", unit.format(v)));
                    }
                    ui.label(RichText::new(lim.join("  ")).font(theme::mono(12.0)).color(p.weak));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Remove").clicked() {
                            remove = Some(id.clone());
                        }
                    });
                });
            }
            drop(s);
            if let Some(id) = remove {
                self.cfg.alerts.remove(&id);
            }
        });
    }

    // ------------------------------------------------------------ Settings

    pub(super) fn settings_page(&mut self, ui: &mut egui::Ui, p: &Pal) {
        card(ui, p, |ui| {
            card_title(ui, p, icons::GEAR, p.accent, "General", None);
            ui.add_space(6.0);
            egui::Grid::new("settings").num_columns(2).spacing([24.0, 10.0]).show(ui, |ui| {
                ui.label(RichText::new("Scan interval").color(p.weak));
                egui::ComboBox::from_id_salt("interval").selected_text(format!("{} ms", self.cfg.interval_ms)).show_ui(ui, |ui| {
                    for ms in [100, 250, 500, 1000, 2000, 3000, 5000, 10000] {
                        ui.selectable_value(&mut self.cfg.interval_ms, ms, format!("{ms} ms"));
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Theme").color(p.weak));
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.cfg.dark, true, "\u{E330} Dark");
                    ui.selectable_value(&mut self.cfg.dark, false, "\u{E472} Light");
                });
                ui.end_row();

                ui.label(RichText::new("Font size").color(p.weak));
                ui.add(egui::Slider::new(&mut self.cfg.font_size, 11.0..=18.0).step_by(1.0).fixed_decimals(0));
                ui.end_row();

                ui.label(RichText::new("Hidden sensors").color(p.weak));
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.cfg.show_hidden, "Show");
                    if ui.button(format!("Unhide all ({})", self.cfg.hidden.len())).clicked() {
                        self.cfg.hidden.clear();
                    }
                });
                ui.end_row();

                ui.label(RichText::new("Custom names").color(p.weak));
                if ui.button(format!("Reset all ({})", self.cfg.renamed.len())).clicked() {
                    self.cfg.renamed.clear();
                }
                ui.end_row();

                ui.label(RichText::new("System tray").color(p.weak));
                ui.vertical(|ui| {
                    ui.checkbox(&mut self.cfg.tray_main, "Show HWLens icon in the tray");
                    ui.add_enabled(self.cfg.tray_main, egui::Checkbox::new(&mut self.cfg.close_to_tray, "Minimize instead of closing"));
                });
                ui.end_row();

                ui.label(RichText::new("Startup").color(p.weak));
                ui.checkbox(&mut self.cfg.autostart, "Start with the system (minimized)");
                ui.end_row();

                ui.label(RichText::new("Root helper").color(p.weak));
                ui.checkbox(&mut self.cfg.helper_autostart, "Start automatically (asks for password)");
                ui.end_row();

                ui.label(RichText::new("Logs & reports folder").color(p.weak));
                let mut dir = self.cfg.log_dir.display().to_string();
                if ui.add(egui::TextEdit::singleline(&mut dir).desired_width(320.0)).changed() {
                    self.cfg.log_dir = dir.into();
                }
                ui.end_row();
            });
        });
    }
}
