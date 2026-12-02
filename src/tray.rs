//! System tray (StatusNotifierItem, native on KDE): a main HWLens icon plus one
//! icon per chosen sensor showing its value as text, like HWiNFO.

use crate::model::{Model, Unit};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use eframe::egui;
use ksni::blocking::{Handle, TrayMethods};
use std::collections::BTreeSet;
use std::sync::mpsc::Sender;

#[derive(Debug, Clone)]
pub enum TrayCmd {
    Show,
    Reset,
    ToggleLog,
    Quit,
    RemoveSensor(String),
}

#[derive(Clone)]
struct Link {
    tx: Sender<TrayCmd>,
    ctx: egui::Context,
}

impl Link {
    fn send(&self, c: TrayCmd) {
        let _ = self.tx.send(c);
        self.ctx.request_repaint();
    }
}

struct MainTray {
    link: Link,
    lines: Vec<String>,
}

impl ksni::Tray for MainTray {
    fn id(&self) -> String {
        "hwlens".into()
    }
    fn title(&self) -> String {
        "HWLens".into()
    }
    fn icon_name(&self) -> String {
        "hwlens".into() // installed by the package; falls back to the pixmap below
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        app_icon().into_iter().collect()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: "HWLens".into(), description: self.lines.join("\n"), ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.link.send(TrayCmd::Show);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let item = |label: &str, icon: &str, cmd: TrayCmd| {
            StandardItem {
                label: label.into(),
                icon_name: icon.into(),
                activate: Box::new(move |t: &mut Self| t.link.send(cmd.clone())),
                ..Default::default()
            }
            .into()
        };
        vec![
            item("Show HWLens", "hwlens", TrayCmd::Show),
            item("Reset Min/Max/Average", "view-refresh", TrayCmd::Reset),
            item("Start/Stop Logging", "media-record", TrayCmd::ToggleLog),
            ksni::MenuItem::Separator,
            item("Exit", "application-exit", TrayCmd::Quit),
        ]
    }
}

struct SensorTray {
    link: Link,
    n: usize,
    sensor_id: String,
    label: String,
    text: String,
    full: String,
    color: [u8; 3],
    alert: bool,
}

impl ksni::Tray for SensorTray {
    fn id(&self) -> String {
        format!("hwlens-sensor-{}", self.n)
    }
    fn title(&self) -> String {
        self.label.clone()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let color = if self.alert { [255, 60, 60] } else { self.color };
        vec![render_icon(&self.text, color, 32), render_icon(&self.text, color, 64)]
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: self.label.clone(), description: self.full.clone(), ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.link.send(TrayCmd::Show);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let id = self.sensor_id.clone();
        vec![
            StandardItem {
                label: "Show HWLens".into(),
                activate: Box::new(|t: &mut Self| t.link.send(TrayCmd::Show)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Remove from tray".into(),
                icon_name: "list-remove".into(),
                activate: Box::new(move |t: &mut Self| t.link.send(TrayCmd::RemoveSensor(id.clone()))),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// The bundled 64 px app icon as ARGB32.
fn app_icon() -> Option<ksni::Icon> {
    let d = eframe::icon_data::from_png_bytes(include_bytes!("../assets/hwlens-64.png")).ok()?;
    let data = d.rgba.chunks(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
    Some(ksni::Icon { width: d.width as i32, height: d.height as i32, data })
}

/// Short text that fits in a tray icon.
pub fn compact(unit: Unit, v: f64) -> String {
    match unit {
        Unit::Watt | Unit::Amp if v.abs() < 10.0 => format!("{v:.1}"),
        Unit::Volt => format!("{v:.2}"),
        Unit::Ratio => format!("{v:.0}"),
        Unit::YesNo => (if v >= 0.5 { "Y" } else { "N" }).into(),
        Unit::MBps | Unit::GB if v < 10.0 => format!("{v:.1}"),
        _ => format!("{v:.0}"),
    }
}

fn unit_rgb(u: Unit) -> [u8; 3] {
    match u {
        Unit::Celsius => [255, 140, 60],
        Unit::MHz | Unit::Ratio | Unit::MBps | Unit::KBps => [90, 170, 255],
        Unit::Percent | Unit::Wh => [90, 220, 110],
        Unit::Rpm => [60, 220, 220],
        Unit::Watt | Unit::Amp => [255, 215, 50],
        Unit::Volt => [200, 140, 255],
        _ => [235, 235, 235],
    }
}

/// Renders `text` centered on a dark rounded square. Returns ARGB32 (network order).
pub fn render_icon(text: &str, rgb: [u8; 3], size: u32) -> ksni::Icon {
    let font = FontRef::try_from_slice(epaint_default_fonts::HACK_REGULAR).expect("bundled font");
    let s = size as f32;
    let mut px = s * 0.78;
    // Shrink until the text fits with a small margin.
    let (width, scaled) = loop {
        let sf = font.as_scaled(PxScale::from(px));
        let w: f32 = text.chars().map(|c| sf.h_advance(font.glyph_id(c))).sum();
        if w <= s * 0.94 || px < 6.0 {
            break (w, sf);
        }
        px *= 0.92;
    };
    let mut buf = vec![[0f32; 4]; (size * size) as usize]; // premultiplied-free RGBA as f32

    // Background: dark rounded square.
    let r = s * 0.18;
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (r - fx).max(fx - (s - r)).max(0.0);
            let dy = (r - fy).max(fy - (s - r)).max(0.0);
            let d = (dx * dx + dy * dy).sqrt() - r;
            let a = (0.5 - d).clamp(0.0, 1.0) * 0.86;
            buf[(y * size + x) as usize] = [0.08, 0.08, 0.09, a];
        }
    }

    let mut caret = point((s - width) / 2.0, (s + scaled.ascent() + scaled.descent()) / 2.0);
    let color = [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0];
    for c in text.chars() {
        let id = font.glyph_id(c);
        let glyph = id.with_scale_and_position(scaled.scale(), caret);
        caret.x += scaled.h_advance(id);
        let Some(outlined) = font.outline_glyph(glyph) else { continue };
        let b = outlined.px_bounds();
        outlined.draw(|gx, gy, cov| {
            let x = b.min.x as i32 + gx as i32;
            let y = b.min.y as i32 + gy as i32;
            if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
                return;
            }
            let p = &mut buf[(y as u32 * size + x as u32) as usize];
            let cov = cov.clamp(0.0, 1.0);
            for i in 0..3 {
                p[i] = p[i] * (1.0 - cov) + color[i] * cov;
            }
            p[3] = p[3] + cov * (1.0 - p[3]);
        });
    }

    let data = buf
        .iter()
        .flat_map(|p| {
            let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            [c(p[3]), c(p[0]), c(p[1]), c(p[2])]
        })
        .collect();
    ksni::Icon { width: size as i32, height: size as i32, data }
}

pub struct TrayManager {
    link: Link,
    main: Option<Handle<MainTray>>,
    sensors: Vec<(String, Handle<SensorTray>)>,
    next_n: usize,
    failed: bool,
}

impl TrayManager {
    pub fn new(tx: Sender<TrayCmd>, ctx: egui::Context) -> Self {
        Self { link: Link { tx, ctx }, main: None, sensors: Vec::new(), next_n: 0, failed: false }
    }

    pub fn sync(&mut self, model: &Model, show_main: bool, items: &[(String, String)], firing: &BTreeSet<String>) {
        if self.failed {
            return;
        }
        let value_of = |id: &str| model.find(id).and_then(|s| s.value.map(|v| (s.unit, v)));

        // Main icon; its tooltip lists the tray sensors.
        let lines: Vec<String> = items
            .iter()
            .map(|(id, label)| format!("{label}: {}", value_of(id).map(|(u, v)| u.format(v)).unwrap_or_default()))
            .collect();
        match (&self.main, show_main) {
            (None, true) => match (MainTray { link: self.link.clone(), lines: lines.clone() }).spawn() {
                Ok(h) => self.main = Some(h),
                Err(_) => {
                    self.failed = true; // no StatusNotifierWatcher (no tray host)
                    return;
                }
            },
            (Some(h), true) => {
                h.update(|t| t.lines = lines);
            }
            (Some(_), false) => {
                if let Some(h) = self.main.take() {
                    h.shutdown();
                }
            }
            (None, false) => {}
        }

        // Remove icons no longer wanted, in order to keep ordering stable.
        let wanted: Vec<&str> = items.iter().map(|(id, _)| id.as_str()).collect();
        let mut keep = Vec::new();
        for (id, h) in self.sensors.drain(..) {
            if wanted.contains(&id.as_str()) {
                keep.push((id, h));
            } else {
                h.shutdown();
            }
        }
        self.sensors = keep;

        for (id, label) in items {
            let (text, full, color) = match value_of(id) {
                Some((u, v)) => (compact(u, v), u.format(v), unit_rgb(u)),
                None => ("--".into(), String::new(), [200, 200, 200]),
            };
            let alert = firing.contains(id);
            if let Some((_, h)) = self.sensors.iter().find(|(i, _)| i == id) {
                h.update(|t| {
                    t.text = text;
                    t.full = full;
                    t.label = label.clone();
                    t.color = color;
                    t.alert = alert;
                });
            } else {
                let tray = SensorTray {
                    link: self.link.clone(),
                    n: self.next_n,
                    sensor_id: id.clone(),
                    label: label.clone(),
                    text,
                    full,
                    color,
                    alert,
                };
                self.next_n += 1;
                if let Ok(h) = tray.spawn() {
                    self.sensors.push((id.clone(), h));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_renders() {
        let icon = render_icon("54", [255, 140, 60], 32);
        assert_eq!(icon.data.len(), 32 * 32 * 4);
        // Some pixels must carry the text color (non-gray).
        assert!(icon.data.chunks(4).any(|p| p[1] > 150 && p[1] > p[3].saturating_sub(100) && p[2] < p[1]));
    }

    #[test]
    fn compact_values() {
        assert_eq!(compact(Unit::Celsius, 54.4), "54");
        assert_eq!(compact(Unit::Watt, 7.25), "7.2");
        assert_eq!(compact(Unit::Volt, 1.1234), "1.12");
    }
}

