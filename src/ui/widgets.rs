//! Reusable drawing pieces: cards, sparklines, area charts, bars, tiles, tabs, nav items.

use super::theme::{self, Pal};
use eframe::egui::{self, Color32, CornerRadius, Mesh, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2, epaint::Vertex};

pub fn card<R>(ui: &mut egui::Ui, p: &Pal, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Card title row: optional colored icon + title, with optional right-side value.
pub fn card_title(ui: &mut egui::Ui, p: &Pal, icon: &str, color: Color32, title: &str, right: Option<RichText>) {
    ui.horizontal(|ui| {
        if !icon.is_empty() {
            ui.label(RichText::new(icon).color(color));
        }
        ui.add(egui::Label::new(RichText::new(title).font(theme::semibold(14.0)).color(p.text)).truncate());
        if let Some(r) = right {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(r);
            });
        }
    });
}

/// Small secondary line under a card title (truncated to the card width).
pub fn subtitle(ui: &mut egui::Ui, p: &Pal, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).small().color(p.weak)).truncate());
}

/// Splits the available width into `n` equal columns with `gap` between them.
pub fn columns(ui: &mut egui::Ui, n: usize, gap: f32, mut add: impl FnMut(usize, &mut egui::Ui)) {
    let w = ((ui.available_width() - gap * (n as f32 - 1.0)) / n as f32).max(60.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for i in 0..n {
            ui.allocate_ui_with_layout(Vec2::new(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(w);
                add(i, ui);
            });
        }
    });
}

/// Weighted columns (e.g. [2.0, 1.0]).
pub fn columns_w(ui: &mut egui::Ui, weights: &[f32], gap: f32, mut add: impl FnMut(usize, &mut egui::Ui)) {
    let total: f32 = weights.iter().sum();
    let avail = ui.available_width() - gap * (weights.len() as f32 - 1.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (i, wt) in weights.iter().enumerate() {
            let w = (avail * wt / total).max(60.0);
            ui.allocate_ui_with_layout(Vec2::new(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(w);
                add(i, ui);
            });
        }
    });
}

fn y_bounds(series: &[&[[f64; 2]]], fixed: Option<(f64, f64)>) -> (f64, f64) {
    if let Some(r) = fixed {
        return r;
    }
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for s in series {
        for p in *s {
            lo = lo.min(p[1]);
            hi = hi.max(p[1]);
        }
    }
    if !lo.is_finite() {
        return (0.0, 1.0);
    }
    if (hi - lo).abs() < 1e-9 {
        return (lo - 1.0, hi + 1.0);
    }
    // Non-negative data close to zero (rates, loads) starts at zero.
    if lo >= 0.0 && lo < hi - lo {
        lo = 0.0;
    }
    // Four grid steps of a round size (1, 2, 2.5, 5 × 10ⁿ) so tick labels are round numbers.
    let mut step = nice_step((hi - lo) / 4.0);
    let mut base = (lo / step).floor() * step;
    while base + step * 4.0 < hi {
        step = nice_step(step * 1.01);
        base = (lo / step).floor() * step;
    }
    (base, base + step * 4.0)
}

/// Smallest 1/2/2.5/5 × 10ⁿ that is ≥ `x`.
fn nice_step(x: f64) -> f64 {
    let mag = 10f64.powf(x.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().map(|m| m * mag).find(|s| *s >= x).unwrap_or(10.0 * mag)
}

/// Draws one series as a line with a gradient area under it.
#[allow(clippy::too_many_arguments)]
fn draw_series(painter: &egui::Painter, rect: Rect, pts: &[[f64; 2]], t0: f64, t1: f64, (lo, hi): (f64, f64), color: Color32, fill: bool, width: f32) {
    if pts.len() < 2 {
        return;
    }
    let map = |p: &[f64; 2]| {
        let x = rect.left() + ((p[0] - t0) / (t1 - t0).max(1e-9)) as f32 * rect.width();
        let y = rect.bottom() - ((p[1] - lo) / (hi - lo).max(1e-9)) as f32 * rect.height();
        Pos2::new(x.clamp(rect.left(), rect.right()), y.clamp(rect.top(), rect.bottom()))
    };
    let line: Vec<Pos2> = pts.iter().map(map).collect();
    if fill {
        let mut mesh = Mesh::default();
        let top = color.gamma_multiply(0.35);
        let bottom = color.gamma_multiply(0.0);
        for (i, p) in line.iter().enumerate() {
            mesh.vertices.push(Vertex { pos: *p, uv: egui::epaint::WHITE_UV, color: top });
            mesh.vertices.push(Vertex { pos: Pos2::new(p.x, rect.bottom()), uv: egui::epaint::WHITE_UV, color: bottom });
            if i > 0 {
                let b = (i as u32) * 2;
                mesh.add_triangle(b - 2, b - 1, b);
                mesh.add_triangle(b - 1, b + 1, b);
            }
        }
        painter.add(Shape::mesh(mesh));
    }
    painter.add(Shape::line(line, Stroke::new(width, color)));
}

/// Small trend line (no axes). `window` = seconds shown.
pub fn sparkline(ui: &mut egui::Ui, size: Vec2, pts: &[[f64; 2]], color: Color32, fixed: Option<(f64, f64)>, window: f64) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let now = pts.last().map_or(0.0, |p| p[0]);
    let start = pts.partition_point(|p| p[0] < now - window);
    let slice = &pts[start..];
    let bounds = y_bounds(&[slice], fixed);
    draw_series(ui.painter(), rect.shrink2(Vec2::new(0.0, 1.0)), slice, now - window, now, bounds, color, true, 1.5);
    resp
}

/// Multi-series area chart with light grid, optional legend on the right.
#[allow(clippy::too_many_arguments)]
pub fn chart(
    ui: &mut egui::Ui,
    p: &Pal,
    height: f32,
    series: &[(&str, Color32, &[[f64; 2]])],
    fixed: Option<(f64, f64)>,
    window: f64,
    legend: bool,
    fmt: &dyn Fn(f64) -> String,
) {
    let legend_w = if legend {
        let widest = series.iter().map(|s| s.0.chars().count()).max().unwrap_or(0) as f32;
        (widest * 6.6 + 24.0).clamp(60.0, 190.0)
    } else {
        0.0
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect);
    let now = series.iter().filter_map(|s| s.2.last()).map(|p| p[0]).fold(0.0, f64::max);
    let slices: Vec<&[[f64; 2]]> = series.iter().map(|s| &s.2[s.2.partition_point(|q| q[0] < now - window)..]).collect();
    let mut bounds = y_bounds(&slices, fixed);
    // A narrow range shown with few decimals repeats labels ("32 °C, 32 °C, 31 °C"):
    // widen it to whole units, at least one per grid step.
    let tick = |b: (f64, f64), i: i32| fmt(b.0 + (b.1 - b.0) * f64::from(i) / 4.0);
    if fixed.is_none() && (0..4).any(|i| tick(bounds, i) == tick(bounds, i + 1)) {
        let lo = bounds.0.floor();
        bounds = (lo, bounds.1.ceil().max(lo + 4.0));
    }
    // Axis labels decide the axis width, so long values ("1,024.000 MB/s") are never cut.
    let labels: Vec<_> = (0..=4)
        .map(|i| painter.layout_no_wrap(fmt(bounds.0 + (bounds.1 - bounds.0) * f64::from(i) / 4.0), theme::mono(10.0), p.weak))
        .collect();
    let axis_w = labels.iter().map(|g| g.size().x).fold(0.0, f32::max) + 8.0;
    let plot = Rect::from_min_max(Pos2::new(rect.left() + axis_w, rect.top() + 4.0), Pos2::new(rect.right() - legend_w, rect.bottom() - 4.0));
    for (i, label) in labels.into_iter().enumerate() {
        let y = plot.bottom() - plot.height() * i as f32 / 4.0;
        painter.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0, p.grid));
        let pos = Pos2::new(plot.left() - 6.0 - label.size().x, y - label.size().y / 2.0);
        painter.galley(pos, label, p.weak);
    }
    for (s, slice) in series.iter().zip(&slices) {
        draw_series(&painter, plot, slice, now - window, now, bounds, s.1, series.len() <= 2, 1.8);
    }
    if legend {
        for (i, s) in series.iter().enumerate() {
            let y = plot.top() + 8.0 + i as f32 * 18.0;
            let x = plot.right() + 12.0;
            painter.circle_filled(Pos2::new(x, y), 4.0, s.1);
            painter.text(Pos2::new(x + 9.0, y), egui::Align2::LEFT_CENTER, s.0, egui::FontId::proportional(11.0), p.weak);
        }
    }
}

/// Rounded horizontal progress bar (fraction 0..1).
pub fn bar(ui: &mut egui::Ui, p: &Pal, width: f32, height: f32, frac: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let r = CornerRadius::same((height / 2.0) as u8);
    ui.painter().rect_filled(rect, r, p.grid);
    let mut f = rect;
    f.set_width(rect.width() * frac.clamp(0.0, 1.0));
    if f.width() > 0.5 {
        ui.painter().rect_filled(f, r, color);
    }
}

/// Compact tile: icon, caption, value.
pub fn tile(ui: &mut egui::Ui, p: &Pal, icon: &str, color: Color32, caption: &str, value: &str) {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon).size(22.0).color(color));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new(caption).small().color(p.weak));
                    ui.label(RichText::new(value).font(theme::mono(17.0)).color(p.text));
                });
            });
        });
}

/// Colored status dot + text.
pub fn status(ui: &mut egui::Ui, ok: Option<bool>) {
    let (color, text) = match ok {
        Some(true) => (theme::OK, "OK"),
        Some(false) => (theme::ALERT, "ALERT"),
        None => (Color32::GRAY, "—"),
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
    ui.label(RichText::new(text).small().color(color));
}

/// Sidebar navigation entry. Returns true when clicked.
pub fn nav_item(ui: &mut egui::Ui, p: &Pal, icon: &str, label: &str, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, CornerRadius::same(7), p.nav_sel);
        painter.rect_filled(Rect::from_min_size(rect.min + Vec2::new(0.0, 7.0), Vec2::new(3.0, rect.height() - 14.0)), CornerRadius::same(2), p.accent);
    } else if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(7), p.card_hi);
    }
    let color = if selected { p.accent } else { p.weak };
    painter.text(rect.left_center() + Vec2::new(16.0, 0.0), egui::Align2::LEFT_CENTER, icon, egui::FontId::proportional(15.0), color);
    painter.text(
        rect.left_center() + Vec2::new(42.0, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        if selected { theme::semibold(13.5) } else { egui::FontId::proportional(13.5) },
        if selected { p.text } else { p.weak },
    );
    resp.clicked()
}

/// Pill-style tab bar. Returns the selected index.
pub fn tabs(ui: &mut egui::Ui, p: &Pal, labels: &[&str], sel: &mut usize) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (i, l) in labels.iter().enumerate() {
            let on = *sel == i;
            let text = RichText::new(*l).color(if on { Color32::WHITE } else { p.weak });
            let b = egui::Button::new(text)
                .fill(if on { p.accent.gamma_multiply(0.85) } else { p.card_hi })
                .stroke(Stroke::new(1.0, if on { p.accent } else { p.border }))
                .corner_radius(CornerRadius::same(6));
            if ui.add(b).clicked() {
                *sel = i;
            }
        }
    });
}

/// Vertical bars with labels (per-core usage).
pub fn bar_chart(ui: &mut egui::Ui, p: &Pal, height: f32, values: &[(String, Option<f64>)], color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect);
    let n = values.len().max(1) as f32;
    let slot = rect.width() / n;
    let plot_h = rect.height() - 16.0;
    for i in 0..=4 {
        let y = rect.top() + plot_h * i as f32 / 4.0;
        painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0, p.grid));
    }
    for (i, (label, v)) in values.iter().enumerate() {
        let x = rect.left() + slot * i as f32;
        let h = (v.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32 * plot_h;
        let bar = Rect::from_min_max(Pos2::new(x + slot * 0.18, rect.top() + plot_h - h), Pos2::new(x + slot * 0.82, rect.top() + plot_h));
        painter.rect_filled(bar, CornerRadius::same(3), color);
        painter.text(Pos2::new(x + slot / 2.0, rect.bottom()), egui::Align2::CENTER_BOTTOM, label, theme::mono(10.0), p.weak);
    }
}

/// "Feature  value" row used inside cards. The value is right-aligned; the label is
/// elided if both don't fit, so they never overlap.
pub fn kv_row(ui: &mut egui::Ui, p: &Pal, k: &str, v: &str) {
    let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let painter = ui.painter();
    let value = painter.layout_no_wrap(v.to_string(), theme::mono(12.5), p.text);
    let room = (rect.width() - value.size().x - 12.0).max(20.0);
    let mut job = egui::text::LayoutJob::simple_singleline(k.to_string(), egui::FontId::proportional(13.0), p.weak);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let label = painter.layout_job(job);
    let elided = label.elided;
    painter.galley(Pos2::new(rect.left(), rect.center().y - label.size().y / 2.0), label, p.weak);
    painter.galley(Pos2::new(rect.right() - value.size().x, rect.center().y - value.size().y / 2.0), value, p.text);
    if elided {
        resp.on_hover_text(format!("{k}: {v}"));
    }
}

/// Human-friendly rate from KB/s.
pub fn rate_kb(kb: f64) -> (String, &'static str) {
    if kb >= 1024.0 { (format!("{:.1}", kb / 1024.0), "MB/s") } else { (format!("{kb:.1}"), "KB/s") }
}
