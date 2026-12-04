//! Sensors page: the HWiNFO-style table (Current / Min / Max / Average) plus
//! Trend sparklines and alert Status, with search and per-sensor actions.

use super::icons;
use super::theme::{self, Pal};
use super::widgets;
use super::{App, group_icon, unit_icon};
use crate::collect::Shared;
use crate::model::Unit;
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

enum Row {
    Header(usize),
    Sensor(usize, usize),
}

impl App {
    pub(super) fn sensors_page(&mut self, ui: &mut egui::Ui, p: &Pal) {
        // Header actions
        ui.horizontal(|ui| {
            let logging = self.shared.lock().unwrap().logger.is_some();
            ui.add(
                egui::TextEdit::singleline(&mut self.sensor_filter)
                    .hint_text("\u{E30C} Filter sensors…")
                    .desired_width(220.0),
            );
            if ui.button("\u{E136} Expand all").clicked() {
                self.cfg.collapsed.clear();
            }
            if ui.button("\u{E13C} Collapse all").clicked() {
                let ids: Vec<String> = self.shared.lock().unwrap().model.groups.iter().map(|g| g.id.clone()).collect();
                self.cfg.collapsed.extend(ids);
            }
            ui.separator();
            if ui.button("\u{E1A0} Reset").on_hover_text("Reset Min/Max/Average and the timer").clicked() {
                self.shared.lock().unwrap().model.reset();
            }
            let log_btn = if logging {
                egui::Button::new(RichText::new("\u{E46C} Stop Log").color(Color32::WHITE)).fill(theme::ALERT)
            } else {
                egui::Button::new("\u{E3EE} Start Log")
            };
            if ui.add(log_btn).on_hover_text("Log all visible sensors to CSV").clicked() {
                self.toggle_logging();
            }
        });
        ui.add_space(6.0);
        widgets::card(ui, p, |ui| {
            ui.set_min_height(ui.available_height());
            self.sensor_table(ui, p)
        });
    }

    fn sensor_table(&mut self, ui: &mut egui::Ui, p: &Pal) {
        let shared = self.shared.clone();
        let s = shared.lock().unwrap();
        let Shared { model, firing, .. } = &*s;

        let filter = self.sensor_filter.trim().to_lowercase();
        let mut rows = Vec::new();
        for (gi, g) in model.groups.iter().enumerate() {
            let matching: Vec<usize> = g
                .sensors
                .iter()
                .enumerate()
                .filter(|(_, x)| self.cfg.show_hidden || !self.cfg.hidden.contains(&x.id))
                .filter(|(_, x)| {
                    filter.is_empty()
                        || self.cfg.label(&x.id, &x.label).to_lowercase().contains(&filter)
                        || g.name.to_lowercase().contains(&filter)
                })
                .map(|(i, _)| i)
                .collect();
            if matching.is_empty() && !filter.is_empty() {
                continue;
            }
            rows.push(Row::Header(gi));
            if filter.is_empty() && self.cfg.collapsed.contains(&g.id) {
                continue;
            }
            rows.extend(matching.into_iter().map(|si| Row::Sensor(gi, si)));
        }

        let row_h = (self.cfg.font_size + 9.0).round();
        let mut toggle_group: Option<String> = None;
        let mut open_graph: Option<String> = None;
        let mut select: Option<String> = None;
        let mut hide: Option<String> = None;
        let mut rename: Option<(String, String)> = None;
        let mut reset_one: Option<String> = None;
        let mut edit_alert: Option<(String, String, Unit)> = None;
        let mut toggle_tray: Option<String> = None;
        let mut toggle_widget: Option<String> = None;
        let pal = *p;

        let table_clip = ui.clip_rect();
        let mono = theme::mono(self.cfg.font_size - 0.5);
        // Column widths are recomputed every frame from the space actually available
        // (minus the gaps between the 7 columns and the scrollbar), so the table never
        // overflows the card, also after the window is made smaller. Value columns aim
        // to fit "4,400.0 MHz"; the name column takes the rest.
        const NAME_MIN: f32 = 130.0;
        const STATUS_W: f32 = 64.0;
        let avail = ui.available_width();
        let gaps = ui.spacing().item_spacing.x * 6.0 + ui.spacing().scroll.bar_width + ui.spacing().scroll.bar_outer_margin * 2.0;
        let trend_w = (avail * 0.07).clamp(40.0, 96.0);
        let fit = (avail - gaps - NAME_MIN - STATUS_W - trend_w) / 4.0;
        let num_w = (avail * 0.105).clamp(86.0, 110.0).min(fit).max(56.0);
        TableBuilder::new(ui)
            .striped(false)
            .resizable(false)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::remainder().at_least(NAME_MIN).clip(true))
            .column(Column::exact(num_w).clip(true))
            .column(Column::exact(num_w).clip(true))
            .column(Column::exact(num_w).clip(true))
            .column(Column::exact(num_w).clip(true))
            .column(Column::exact(trend_w).clip(true))
            .column(Column::exact(STATUS_W).clip(true))
            .min_scrolled_height(0.0)
            .header(row_h, |mut h| {
                for t in ["Sensor", "Current", "Minimum", "Maximum", "Average", "Trend", "Status"] {
                    h.col(|ui| {
                        ui.label(RichText::new(t).small().color(pal.weak));
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, rows.len(), |mut row| match rows[row.index()] {
                    Row::Header(gi) => {
                        let g = &model.groups[gi];
                        let collapsed = filter.is_empty() && self.cfg.collapsed.contains(&g.id);
                        // Paint every cell, then draw the title last so it spans the row.
                        let mut first: Option<(egui::Pos2, egui::Rect)> = None;
                        for c in 0..7 {
                            row.col(|ui| {
                                ui.painter().rect_filled(ui.max_rect().expand2(egui::vec2(4.0, 1.0)), 0.0, pal.group_bg);
                                if c == 0 {
                                    first = Some((ui.max_rect().left_center(), ui.clip_rect()));
                                }
                                if c == 6 {
                                    if let Some((pos, clip)) = first {
                                        let clip = egui::Rect::from_x_y_ranges(table_clip.x_range(), clip.y_range());
                                        let mut painter = ui.painter().clone();
                                        painter.set_clip_rect(clip);
                                        let arrow = if collapsed { icons::CARET_RIGHT } else { icons::CARET_DOWN };
                                        painter.text(pos, egui::Align2::LEFT_CENTER, arrow, egui::FontId::proportional(12.0), pal.accent);
                                        painter.text(
                                            pos + egui::vec2(18.0, 0.0),
                                            egui::Align2::LEFT_CENTER,
                                            format!("{} {}", group_icon(&g.id), g.name),
                                            theme::semibold(13.0),
                                            pal.text,
                                        );
                                    }
                                }
                            });
                        }
                        if row.response().clicked() {
                            toggle_group = Some(g.id.clone());
                        }
                    }
                    Row::Sensor(gi, si) => {
                        let x = &model.groups[gi].sensors[si];
                        let hidden = self.cfg.hidden.contains(&x.id);
                        row.set_selected(self.selected.as_deref() == Some(x.id.as_str()));
                        let label = self.cfg.label(&x.id, &x.label).to_string();
                        let (icon, color) = unit_icon(x.unit);
                        let alert_cfg = self.cfg.alerts.get(&x.id).filter(|a| a.enabled);
                        let alarm = firing.contains(&x.id);
                        let dim = |t: RichText| if hidden { t.weak().italics() } else { t };
                        row.col(|ui| {
                            ui.add_space(18.0);
                            ui.label(RichText::new(icon).color(color));
                            ui.label(dim(RichText::new(label.clone()).color(pal.text)));
                            if alert_cfg.is_some() {
                                ui.label(RichText::new(icons::BELL).small().color(if alarm { theme::ALERT } else { pal.weak }));
                            }
                            if self.cfg.tray.contains(&x.id) {
                                ui.label(RichText::new(icons::PIN).small().color(pal.weak)).on_hover_text("Shown in the system tray");
                            }
                        });
                        for (i, v) in [x.value, x.min, x.max, x.avg()].into_iter().enumerate() {
                            row.col(|ui| {
                                let text = v.map(|v| x.unit.format(v)).unwrap_or_default();
                                let out = match (alarm, i, v, alert_cfg) {
                                    (true, 0, _, _) => true,
                                    (_, _, Some(v), Some(a)) => crate::alerts::is_out_of_range(a, v),
                                    _ => false,
                                };
                                let t = RichText::new(text).font(mono.clone()).color(if out { theme::ALERT } else { pal.text });
                                ui.label(dim(t));
                            });
                        }
                        row.col(|ui| {
                            let pts = super::pages::recent(&x.history);
                            let fixed = matches!(x.unit, Unit::Percent).then_some((0.0, 100.0));
                            widgets::sparkline(ui, egui::vec2(ui.available_width().min(90.0) - 6.0, row_h - 6.0), &pts, color, fixed, 60.0);
                        });
                        row.col(|ui| {
                            let st = match (x.value, alert_cfg) {
                                (None, _) => None,
                                (Some(_), None) => Some(true),
                                (Some(_), Some(_)) => Some(!alarm),
                            };
                            widgets::status(ui, st);
                        });
                        let resp = row.response();
                        if resp.double_clicked() {
                            open_graph = Some(x.id.clone());
                        } else if resp.clicked() {
                            select = Some(x.id.clone());
                        }
                        resp.context_menu(|ui| {
                            if ui.button("\u{E154} Show Graph").clicked() {
                                open_graph = Some(x.id.clone());
                            }
                            if ui.button("\u{E3B4} Rename…").clicked() {
                                rename = Some((x.id.clone(), label.clone()));
                            }
                            if ui.button(if hidden { "\u{E220} Show" } else { "\u{E224} Hide" }).clicked() {
                                hide = Some(x.id.clone());
                            }
                            if ui.button("\u{E1A0} Reset Min/Max/Avg").clicked() {
                                reset_one = Some(x.id.clone());
                            }
                            ui.separator();
                            if ui.button("\u{E0CE} Alert Settings…").clicked() {
                                edit_alert = Some((x.id.clone(), label.clone(), x.unit));
                            }
                            let in_tray = self.cfg.tray.contains(&x.id);
                            if ui.button(if in_tray { "\u{E3E2} Remove from Tray" } else { "\u{E3E2} Show in Tray" }).clicked() {
                                toggle_tray = Some(x.id.clone());
                            }
                            let in_widget = self.cfg.widget.contains(&x.id);
                            if ui.button(if in_widget { "\u{E596} Remove from Plasma Widget" } else { "\u{E596} Show in Plasma Widget" }).clicked() {
                                toggle_widget = Some(x.id.clone());
                            }
                        });
                    }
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
}
