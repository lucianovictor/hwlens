//! System page: hardware tree with Feature / Description (HWiNFO's main window)
//! and a summary overview; report export.

use super::icons;
use super::theme::{self, Pal};
use super::widgets::{self, card, card_title, columns, kv_row};
use super::App;
use crate::sysinfo;
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

impl App {
    fn ensure_sysinfo(&mut self) {
        let have_dmi = self.shared.lock().unwrap().dmi.is_some();
        // Rebuild once the helper has delivered the DMI tables (memory modules).
        if self.sysinfo.is_none() || (have_dmi && !self.dmi_loaded) {
            let dmi = self.shared.lock().unwrap().dmi.clone();
            self.dmi_loaded = dmi.is_some();
            self.sysinfo = Some(sysinfo::gather(dmi.as_deref(), &self.nvidia_names));
        }
    }

    pub(super) fn save_report(&mut self, ext: &str) {
        self.ensure_sysinfo();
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

    pub(super) fn system_page(&mut self, ui: &mut egui::Ui, p: &Pal) {
        self.ensure_sysinfo();
        ui.horizontal(|ui| {
            widgets::tabs(ui, p, &["Hardware", "Summary"], &mut self.system_tab);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("TXT").on_hover_text("Save report as plain text").clicked() {
                    self.save_report("txt");
                }
                if ui.button("\u{E248} Save Report").clicked() {
                    self.save_report("html");
                }
                if ui.button("\u{E036} Refresh").clicked() {
                    self.sysinfo = None;
                    self.summary = None;
                    self.ensure_sysinfo();
                }
            });
        });
        ui.add_space(10.0);
        if self.system_tab == 0 {
            let root = self.sysinfo.as_ref().unwrap();
            let sel = &mut self.sysinfo_sel;
            widgets::columns_w(ui, &[1.0, 2.1], 12.0, |i, ui| {
                card(ui, p, |ui| {
                    let h = (ui.ctx().content_rect().height() - 210.0).max(260.0);
                    ui.set_min_height(h);
                    if i == 0 {
                        egui::ScrollArea::vertical().id_salt("tree").min_scrolled_height(h).max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                            tree_ui(ui, root, &mut Vec::new(), sel, 0);
                        });
                    } else {
                        let node = sel.iter().try_fold(root, |n, &i| n.children.get(i)).unwrap_or(root);
                        ui.label(RichText::new(format!("{}  {}", super::icons::for_node(node.icon), node.label)).font(theme::semibold(16.0)).color(p.text));
                        ui.add_space(4.0);
                        ui.allocate_ui(egui::vec2(ui.available_width(), h - 30.0), |ui| props_table(ui, node, p));
                    }
                });
            });
        } else {
            self.summary_overview(ui, p);
        }
    }

    fn summary_overview(&mut self, ui: &mut egui::Ui, p: &Pal) {
        let sm = self.summary.get_or_insert_with(crate::summary::Summary::gather);
        let gap = 12.0;
        let mhz = |v: Option<f64>| v.map(|v| format!("{:.2} GHz", v / 1000.0)).unwrap_or("—".into());
        columns(ui, 2, gap, |i, ui| {
            if i == 0 {
                card(ui, p, |ui| {
                    card_title(ui, p, icons::CPU, theme::CPU, &sm.cpu_name, None);
                    ui.add_space(4.0);
                    kv_row(ui, p, "Name", &sm.cpu_raw);
                    kv_row(ui, p, "CPUID", &sm.family_model);
                    kv_row(ui, p, "Cores / Threads", &format!("{} / {}", sm.cores, sm.threads));
                    kv_row(ui, p, "Base / Max", &format!("{} / {}", mhz(sm.base_mhz), mhz(sm.max_mhz)));
                    for c in &sm.caches {
                        kv_row(ui, p, &format!("L{}{} Cache", c.level, c.kind), &format!("{} × {}", c.count, c.size));
                    }
                });
            } else {
                card(ui, p, |ui| {
                    card_title(ui, p, icons::DESKTOP, p.accent, "System", None);
                    ui.add_space(4.0);
                    kv_row(ui, p, "Computer", &sm.system);
                    kv_row(ui, p, "Motherboard", &sm.board);
                    kv_row(ui, p, "Chipset", &sm.chipset);
                    kv_row(ui, p, "BIOS", &format!("{} ({})", sm.bios, sm.bios_date));
                    kv_row(ui, p, "Memory", &format!("{:.1} GB", sm.mem_total_gb));
                    kv_row(ui, p, "OS", &sm.os);
                    kv_row(ui, p, "Kernel", &sm.kernel);
                    kv_row(ui, p, "Desktop", &sm.desktop);
                });
                ui.add_space(gap);
                for (name, driver, details) in &sm.gpus {
                    card(ui, p, |ui| {
                        card_title(ui, p, icons::GPU, theme::GPU, name, None);
                        kv_row(ui, p, "Driver", driver);
                        ui.label(RichText::new(details).small().color(p.weak));
                    });
                    ui.add_space(gap);
                }
                card(ui, p, |ui| {
                    card_title(ui, p, icons::DRIVE, theme::STORAGE, "Drives", None);
                    for (model, details) in &sm.drives {
                        ui.label(RichText::new(model).color(p.text));
                        ui.label(RichText::new(details).small().color(p.weak));
                    }
                });
            }
        });
    }
}

/// One-line tree entry: long names are cut with "…" (full name on hover) instead of
/// wrapping onto a second line or being clipped mid-word by the narrow tree panel.
fn tree_label(ui: &mut egui::Ui, selected: bool, text: String, full: &str) -> egui::Response {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    let resp = ui.selectable_label(selected, text);
    if resp.intrinsic_size().is_some_and(|s| s.x > resp.rect.width() + 0.5) {
        resp.on_hover_text(full)
    } else {
        resp
    }
}

fn tree_ui(ui: &mut egui::Ui, node: &sysinfo::Node, path: &mut Vec<usize>, sel: &mut Vec<usize>, depth: usize) {
    let selected = path == sel;
    let text = format!("{}  {}", super::icons::for_node(node.icon), node.label);
    if node.children.is_empty() {
        if tree_label(ui, selected, text, &node.label).clicked() {
            *sel = path.clone();
        }
        return;
    }
    let id = ui.make_persistent_id(("node", path.clone()));
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, depth < 2)
        .show_header(ui, |ui| {
            if tree_label(ui, selected, text, &node.label).clicked() {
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

fn props_table(ui: &mut egui::Ui, node: &sysinfo::Node, p: &Pal) {
    if node.props.is_empty() {
        ui.label(RichText::new(format!("{} item(s) — select one on the left.", node.children.len())).color(p.weak));
        return;
    }
    let h = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
    TableBuilder::new(ui)
        .striped(false)
        .resizable(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(240.0).at_least(100.0).clip(true))
        .column(Column::remainder().clip(true))
        .header(h, |mut r| {
            r.col(|ui| {
                ui.label(RichText::new("Feature").small().color(p.weak));
            });
            r.col(|ui| {
                ui.label(RichText::new("Description").small().color(p.weak));
            });
        })
        .body(|body| {
            body.rows(h, node.props.len(), |mut row| {
                let (k, v) = &node.props[row.index()];
                if let Some(title) = k.strip_prefix('#') {
                    for c in 0..2 {
                        row.col(|ui| {
                            ui.painter().rect_filled(ui.max_rect().expand2(egui::vec2(4.0, 1.0)), 0.0, p.group_bg);
                            if c == 0 {
                                ui.label(RichText::new(title).font(theme::semibold(13.0)).color(p.text));
                            }
                        });
                    }
                } else {
                    row.col(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new(k).color(p.weak));
                    });
                    row.col(|ui| {
                        let color = match v.as_str() {
                            "Supported" => theme::OK,
                            "Not Supported" => p.weak,
                            _ => p.text,
                        };
                        ui.label(RichText::new(v).color(color));
                    });
                }
            });
        });
}
